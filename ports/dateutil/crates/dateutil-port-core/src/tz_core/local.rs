//! The host's local zone as glibc and Python's `time` module see it: the `TZ` variable (read
//! at call time), TZif files and POSIX `TZ` strings.

use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const ZONEINFO: &str = "/usr/share/zoneinfo";
const LOCALTIME: &str = "/etc/localtime";
/// `time.c`'s `YEAR`: `(365 * 24 + 6) * 3600`.
const YEAR_SECS: i64 = (365 * 24 + 6) * 3600;

#[derive(Debug, Clone, PartialEq, Eq)]
enum DayRule {
    /// `Jn`: 1..=365, February 29 never counted.
    Julian(i64),
    /// `n`: 0..=365, February 29 counted.
    Zero(i64),
    /// `Mm.w.d`.
    Month(i64, i64, i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    day: DayRule,
    time: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Dst {
    name: String,
    /// Seconds east of UTC.
    offset: i64,
    start: Rule,
    end: Rule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Posix {
    std_name: String,
    /// Seconds east of UTC.
    std_offset: i64,
    dst: Option<Dst>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TypeInfo {
    offset: i64,
    is_dst: bool,
    name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Rules {
    Posix(Posix),
    File {
        trans: Vec<i64>,
        idx: Vec<usize>,
        types: Vec<TypeInfo>,
        footer: Option<Posix>,
    },
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn year_of_days(days: i64) -> i64 {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    if mp >= 10 {
        y + 1
    } else {
        y
    }
}

fn is_leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        2 if is_leap(y) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl Rule {
    /// UTC timestamp of the transition in `year`, given the offset (east) in effect before it.
    fn at(&self, year: i64, before: i64) -> i64 {
        let jan1 = days_from_civil(year, 1, 1);
        let days = match self.day {
            DayRule::Julian(n) => jan1 + n - 1 + i64::from(is_leap(year) && n >= 60),
            DayRule::Zero(n) => jan1 + n,
            DayRule::Month(m, w, d) => {
                let first = days_from_civil(year, m, 1);
                let wd = (first + 4).rem_euclid(7);
                let mut day = 1 + (d - wd).rem_euclid(7) + (w - 1) * 7;
                let dim = days_in_month(year, m);
                while day > dim {
                    day -= 7;
                }
                first + day - 1
            }
        };
        days * 86_400 + self.time - before
    }
}

struct Cursor<'a> {
    s: &'a [u8],
    pos: usize,
}

impl Cursor<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.pos).copied()
    }

    fn eat(&mut self, b: u8) -> bool {
        if self.peek() == Some(b) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn number(&mut self) -> Option<i64> {
        let start = self.pos;
        let mut n: i64 = 0;
        while let Some(b) = self.peek().filter(u8::is_ascii_digit) {
            n = n.checked_mul(10)?.checked_add(i64::from(b - b'0'))?;
            self.pos += 1;
        }
        (self.pos > start).then_some(n)
    }

    fn name(&mut self) -> Option<String> {
        let start = self.pos;
        if self.eat(b'<') {
            let from = self.pos;
            while self.peek().is_some_and(|b| b != b'>') {
                self.pos += 1;
            }
            let end = self.pos;
            if !self.eat(b'>') {
                return None;
            }
            let bytes = self.s.get(from..end)?;
            return Some(String::from_utf8_lossy(bytes).into_owned());
        }
        while self.peek().is_some_and(|b| b.is_ascii_alphabetic()) {
            self.pos += 1;
        }
        if self.pos - start < 3 {
            return None;
        }
        let bytes = self.s.get(start..self.pos)?;
        Some(String::from_utf8_lossy(bytes).into_owned())
    }

    /// `[+-]hh[:mm[:ss]]` in seconds, sign as written.
    fn hms(&mut self) -> Option<i64> {
        let neg = if self.eat(b'-') {
            true
        } else {
            self.eat(b'+');
            false
        };
        let mut secs = self.number()?.checked_mul(3600)?;
        if self.eat(b':') {
            secs += self.number()?.checked_mul(60)?;
            if self.eat(b':') {
                secs += self.number()?;
            }
        }
        Some(if neg { -secs } else { secs })
    }

    fn rule(&mut self) -> Option<Rule> {
        let day = if self.eat(b'M') {
            let m = self.number()?;
            if !self.eat(b'.') {
                return None;
            }
            let w = self.number()?;
            if !self.eat(b'.') {
                return None;
            }
            let d = self.number()?;
            if !(1..=12).contains(&m) || !(1..=5).contains(&w) || !(0..=6).contains(&d) {
                return None;
            }
            DayRule::Month(m, w, d)
        } else if self.eat(b'J') {
            let n = self.number()?;
            if !(1..=365).contains(&n) {
                return None;
            }
            DayRule::Julian(n)
        } else {
            let n = self.number()?;
            if n > 365 {
                return None;
            }
            DayRule::Zero(n)
        };
        let time = if self.eat(b'/') { self.hms()? } else { 7200 };
        Some(Rule { day, time })
    }
}

fn parse_posix(s: &str) -> Option<Posix> {
    let mut c = Cursor {
        s: s.as_bytes(),
        pos: 0,
    };
    let std_name = c.name()?;
    let std_offset = -c.hms()?;
    if c.peek().is_none() {
        return Some(Posix {
            std_name,
            std_offset,
            dst: None,
        });
    }
    let Some(name) = c.name() else {
        return Some(Posix {
            std_name,
            std_offset,
            dst: None,
        });
    };
    let offset = match c.peek() {
        None | Some(b',') => std_offset + 3600,
        Some(_) => -c.hms()?,
    };
    let (start, end) = if c.eat(b',') {
        let start = c.rule()?;
        if !c.eat(b',') {
            return None;
        }
        (start, c.rule()?)
    } else {
        let mut d = Cursor {
            s: b"M3.2.0,M11.1.0",
            pos: 0,
        };
        let start = d.rule()?;
        d.eat(b',');
        (start, d.rule()?)
    };
    Some(Posix {
        std_name,
        std_offset,
        dst: Some(Dst {
            name,
            offset,
            start,
            end,
        }),
    })
}

impl Posix {
    fn at(&self, ts: i64) -> TypeInfo {
        let std = || TypeInfo {
            offset: self.std_offset,
            is_dst: false,
            name: self.std_name.clone(),
        };
        let Some(dst) = &self.dst else {
            return std();
        };
        let year = year_of_days((ts + self.std_offset).div_euclid(86_400));
        let s = dst.start.at(year, self.std_offset);
        let e = dst.end.at(year, dst.offset);
        let in_dst = if s < e {
            ts >= s && ts < e
        } else {
            ts >= s || ts < e
        };
        if in_dst {
            TypeInfo {
                offset: dst.offset,
                is_dst: true,
                name: dst.name.clone(),
            }
        } else {
            std()
        }
    }
}

fn be(data: &[u8], pos: usize, n: usize) -> Option<i64> {
    let b = data.get(pos..pos.checked_add(n)?)?;
    let mut v: i64 = 0;
    for &x in b {
        v = (v << 8) | i64::from(x);
    }
    if n == 4 {
        v = i64::from(i32::try_from(v - if v >= 1 << 31 { 1 << 32 } else { 0 }).ok()?);
    }
    Some(v)
}

fn parse_tzif(data: &[u8]) -> Option<Rules> {
    if data.get(..4)? != b"TZif" {
        return None;
    }
    let version = *data.get(4)?;
    let counts = |base: usize| -> Option<[usize; 6]> {
        let mut out = [0usize; 6];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = usize::try_from(be(data, base + 20 + 4 * i, 4)?).ok()?;
        }
        Some(out)
    };
    let block_len = |c: &[usize; 6], tsize: usize| {
        let [isut, isstd, leap, time, typ, chars] = *c;
        time * tsize + time + typ * 6 + chars + leap * (tsize + 4) + isstd + isut
    };
    let c1 = counts(0)?;
    let (base, tsize, c) = if version >= b'2' {
        let second = 44 + block_len(&c1, 4);
        (second, 8, counts(second)?)
    } else {
        (0, 4, c1)
    };
    let [_, _, _, timecnt, typecnt, charcnt] = c;
    let mut pos = base + 44;
    let mut trans = Vec::new();
    for i in 0..timecnt {
        let raw = if tsize == 8 {
            let b = data.get(pos + 8 * i..pos + 8 * i + 8)?;
            i64::from_be_bytes(b.try_into().ok()?)
        } else {
            be(data, pos + 4 * i, 4)?
        };
        trans.push(raw);
    }
    pos += timecnt * tsize;
    let mut idx = Vec::new();
    for i in 0..timecnt {
        idx.push(usize::from(*data.get(pos + i)?));
    }
    pos += timecnt;
    let types_at = pos;
    let chars_at = types_at + typecnt * 6;
    let chars = data.get(chars_at..chars_at + charcnt)?;
    let mut types = Vec::new();
    for i in 0..typecnt {
        let off = be(data, types_at + 6 * i, 4)?;
        let is_dst = *data.get(types_at + 6 * i + 4)? != 0;
        let ab = usize::from(*data.get(types_at + 6 * i + 5)?);
        let tail = chars.get(ab..)?;
        let end = tail.iter().position(|&b| b == 0).unwrap_or(tail.len());
        let name = String::from_utf8_lossy(tail.get(..end)?).into_owned();
        types.push(TypeInfo {
            offset: off,
            is_dst,
            name,
        });
    }
    let mut footer = None;
    if tsize == 8 {
        let after = base + 44 + block_len(&c, 8);
        let rest = data.get(after..)?;
        let rest = rest.strip_prefix(b"\n")?;
        let end = rest.iter().position(|&b| b == b'\n')?;
        let text = String::from_utf8_lossy(rest.get(..end)?).into_owned();
        footer = parse_posix(&text);
    }
    Some(Rules::File {
        trans,
        idx,
        types,
        footer,
    })
}

fn utc_rules() -> Rules {
    Rules::Posix(Posix {
        std_name: "UTC".to_string(),
        std_offset: 0,
        dst: None,
    })
}

fn read_zone(path: &str) -> Option<Rules> {
    let data = std::fs::read(path).ok()?;
    parse_tzif(&data)
}

fn load(tz: Option<&str>) -> Rules {
    let utc = utc_rules();
    let Some(raw) = tz else {
        return read_zone(LOCALTIME).unwrap_or(utc);
    };
    if raw.is_empty() {
        return utc;
    }
    let (colon, name) = match raw.strip_prefix(':') {
        Some(rest) => (true, rest),
        None => (false, raw),
    };
    let path = if name.starts_with('/') {
        name.to_string()
    } else {
        format!("{ZONEINFO}/{name}")
    };
    if !name.is_empty() {
        if let Some(r) = read_zone(&path) {
            return r;
        }
    }
    if colon {
        return utc;
    }
    parse_posix(name).map_or(utc, Rules::Posix)
}

impl Rules {
    fn at(&self, ts: i64) -> TypeInfo {
        match self {
            Rules::Posix(p) => p.at(ts),
            Rules::File {
                trans,
                idx,
                types,
                footer,
            } => {
                let fallback = || TypeInfo {
                    offset: 0,
                    is_dst: false,
                    name: "UTC".to_string(),
                };
                let n = trans.partition_point(|&t| t <= ts);
                if n == 0 {
                    let first = types.iter().find(|t| !t.is_dst).or_else(|| types.first());
                    return first.cloned().unwrap_or_else(fallback);
                }
                if n == trans.len() {
                    if let Some(f) = footer {
                        return f.at(ts);
                    }
                }
                idx.get(n - 1)
                    .and_then(|&i| types.get(i))
                    .cloned()
                    .unwrap_or_else(fallback)
            }
        }
    }
}

type Cache = Mutex<Option<(Option<String>, Arc<Rules>)>>;
static CACHE: Cache = Mutex::new(None);

fn current_rules() -> Arc<Rules> {
    let tz = std::env::var_os("TZ").map(|v| v.to_string_lossy().into_owned());
    let Ok(mut guard) = CACHE.lock() else {
        return Arc::new(load(tz.as_deref()));
    };
    if let Some((key, rules)) = guard.as_ref() {
        if *key == tz {
            return Arc::clone(rules);
        }
    }
    let rules = Arc::new(load(tz.as_deref()));
    *guard = Some((tz, Arc::clone(&rules)));
    rules
}

/// `floor(x)` as `i64`, or `None` when out of range.
pub fn floor_to_i64(x: f64) -> Option<i64> {
    use num_traits::ToPrimitive;
    x.floor().to_i64()
}

/// `time.localtime(ts).tm_isdst != 0` in the current local zone.
pub fn local_isdst_at(ts: i64) -> bool {
    current_rules().at(ts).is_dst
}

/// `time.timezone`, `altzone`, `daylight` and `tzname` as Python computes them on glibc.
pub(super) fn current_zone() -> super::LocalZone {
    let rules = current_rules();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    let t = (now / YEAR_SECS) * YEAR_SECS;
    let jan = rules.at(t);
    let jul = rules.at(t + YEAR_SECS / 2);
    let (janzone, julyzone) = (-jan.offset, -jul.offset);
    let (timezone, altzone, names) = if janzone < julyzone {
        (julyzone, janzone, (jul.name, jan.name))
    } else {
        (janzone, julyzone, (jan.name, jul.name))
    };
    super::LocalZone {
        timezone,
        altzone,
        daylight: janzone != julyzone,
        tzname: names,
    }
}
