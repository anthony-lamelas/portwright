//! POSIX TZ footer strings (`std[offset[dst[offset],start[/time],end[/time]]]`).

use super::{is_leap, post_epoch_days_before_year, Ttinfo, EPOCH_ORDINAL};

/// One transition rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    /// `n` or `Jn`.
    Day {
        /// Day number.
        d: i64,
        /// Whether `Jn`.
        julian: bool,
        /// Seconds after midnight.
        secs: i64,
    },
    /// `Mm.w.d`.
    Calendar {
        /// Month.
        m: i64,
        /// Week.
        w: i64,
        /// Weekday, 0 = Sunday.
        d: i64,
        /// Seconds after midnight.
        secs: i64,
    },
}

const DAYS_BEFORE_MONTH: [i64; 13] = [-1, 0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
const NEW_YEAR_MARGIN: i64 = 10 * 86400;

fn ymd2ord(year: i64, month: i64, day: i64) -> i64 {
    let idx = usize::try_from(month).unwrap_or(0);
    post_epoch_days_before_year(year)
        + DAYS_BEFORE_MONTH.get(idx).copied().unwrap_or(0)
        + i64::from(month > 2 && is_leap(year))
        + day
        - 1
}

impl Rule {
    fn year_to_epoch(&self, year: i64) -> i64 {
        match *self {
            Rule::Day { d, julian, secs } => {
                let mut d = d;
                if julian {
                    d -= 1;
                    if d >= 59 && is_leap(year) {
                        d += 1;
                    }
                }
                (post_epoch_days_before_year(year) + d) * 86400 + secs
            }
            Rule::Calendar { m, w, d, secs } => {
                let first_ordinal = ymd2ord(year, m, 1);
                let first_day = (first_ordinal + 3).rem_euclid(7);
                let next_ordinal = if m == 12 {
                    ymd2ord(year + 1, 1, 1)
                } else {
                    ymd2ord(year, m + 1, 1)
                };
                let days_in_month = next_ordinal - first_ordinal;
                let mut month_day = (d - (first_day + 1)).rem_euclid(7) + 1;
                month_day += (w - 1) * 7;
                if month_day > days_in_month {
                    month_day -= 7;
                }
                ymd2ord(year, m, month_day) * 86400 + secs
            }
        }
    }
}

/// A parsed TZ string with DST rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TzStr {
    /// Standard time.
    pub std: Ttinfo,
    /// Daylight time.
    pub dst: Ttinfo,
    /// `dst offset - std offset`.
    pub dst_diff: i64,
    /// DST start rule.
    pub start: Rule,
    /// DST end rule.
    pub end: Rule,
}

/// Result of parsing the footer.
pub(super) enum Parsed {
    Fixed(Ttinfo),
    Rules(Box<TzStr>),
}

// ---- parsing -------------------------------------------------------------------------

struct Cur<'a> {
    s: &'a [u8],
    i: usize,
}

impl Cur<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }
    fn take_while(&mut self, f: impl Fn(u8) -> bool) -> &[u8] {
        let start = self.i;
        while self.peek().is_some_and(&f) {
            self.i += 1;
        }
        self.s.get(start..self.i).unwrap_or_default()
    }
    fn done(&self) -> bool {
        self.i >= self.s.len()
    }
}

/// `[a-zA-Z]+|<[a-zA-Z0-9+-]+>`.
fn abbr(c: &mut Cur<'_>) -> Option<String> {
    let start = c.i;
    if c.peek() == Some(b'<') {
        c.i += 1;
        let n = c
            .take_while(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'-')
            .len();
        if n == 0 || c.peek() != Some(b'>') {
            c.i = start;
            return None;
        }
        c.i += 1;
    } else if c.take_while(|b| b.is_ascii_alphabetic()).is_empty() {
        return None;
    }
    let raw = c.s.get(start..c.i).unwrap_or_default();
    let text = String::from_utf8_lossy(raw);
    Some(text.trim_matches(|ch| ch == '<' || ch == '>').to_string())
}

/// `[+-]?\d{1,3}(?::\d{2}(?::\d{2})?)?`, returned as (negative, h, m, s).
fn delta(c: &mut Cur<'_>) -> Option<(bool, i64, i64, i64)> {
    let start = c.i;
    let neg = c.peek() == Some(b'-');
    if matches!(c.peek(), Some(b'+' | b'-')) {
        c.i += 1;
    }
    let digits = |c: &mut Cur<'_>, max: usize| -> Option<i64> {
        let mut n = 0usize;
        let mut v = 0i64;
        while n < max && c.peek().is_some_and(|b| b.is_ascii_digit()) {
            v = v * 10 + i64::from(c.peek().unwrap_or(b'0') - b'0');
            c.i += 1;
            n += 1;
        }
        if n == 0 {
            None
        } else {
            Some(v)
        }
    };
    let Some(h) = digits(c, 3) else {
        c.i = start;
        return None;
    };
    let (mut m, mut s) = (0, 0);
    if c.peek() == Some(b':') {
        let save = c.i;
        c.i += 1;
        let two = |c: &mut Cur<'_>| -> Option<i64> {
            let a = c.peek().filter(u8::is_ascii_digit)?;
            let b = c.s.get(c.i + 1).copied().filter(u8::is_ascii_digit)?;
            c.i += 2;
            Some(i64::from(a - b'0') * 10 + i64::from(b - b'0'))
        };
        match two(c) {
            Some(mm) => {
                m = mm;
                if c.peek() == Some(b':') {
                    let save2 = c.i;
                    c.i += 1;
                    match two(c) {
                        Some(ss) => s = ss,
                        None => c.i = save2,
                    }
                }
            }
            None => c.i = save,
        }
    }
    Some((neg, h, m, s))
}

/// Port of `_parse_tz_delta`: the sign is inverted (`+5` is -5h).
fn tz_delta(d: (bool, i64, i64, i64)) -> Option<i64> {
    let (neg, h, m, s) = d;
    if h > 24 {
        return None;
    }
    let total = h * 3600 + m * 60 + s;
    Some(if neg { total } else { -total })
}

fn full_delta(s: &str) -> Option<(bool, i64, i64, i64)> {
    let mut c = Cur {
        s: s.as_bytes(),
        i: 0,
    };
    let d = delta(&mut c)?;
    c.done().then_some(d)
}

/// Port of `_parse_transition_time` (also used for the `/time` part).
fn transition_time(s: &str) -> Option<i64> {
    let (neg, h, m, sec) = full_delta(s)?;
    if h > 167 {
        return None;
    }
    let total = h * 3600 + m * 60 + sec;
    Some(if neg { -total } else { total })
}

fn dst_start_end(s: &str) -> Option<Rule> {
    let (date, time) = match s.split_once('/') {
        Some((d, t)) => (d, Some(t)),
        None => (s, None),
    };
    let secs = match time {
        Some(t) => transition_time(t)?,
        None => 2 * 3600,
    };
    let b = date.as_bytes();
    if b.first() == Some(&b'M') {
        // M(\d{1,2})\.(\d)\.(\d)
        let rest = date.get(1..)?;
        let mut parts = rest.split('.');
        let (m, w, d) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some()
            || !(1..=2).contains(&m.len())
            || w.len() != 1
            || d.len() != 1
            || ![m, w, d]
                .iter()
                .all(|p| p.bytes().all(|c| c.is_ascii_digit()))
        {
            return None;
        }
        let (m, w, d) = (m.parse().ok()?, w.parse().ok()?, d.parse().ok()?);
        if !(1..=12).contains(&m) || !(1..=5).contains(&w) || !(0..=6).contains(&d) {
            return None;
        }
        Some(Rule::Calendar { m, w, d, secs })
    } else {
        let (julian, digits) = if b.first() == Some(&b'J') {
            (true, date.get(1..)?)
        } else {
            (false, date)
        };
        if !(1..=3).contains(&digits.len()) || !digits.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let d: i64 = digits.parse().ok()?;
        if !(i64::from(julian)..=365).contains(&d) {
            return None;
        }
        Some(Rule::Day { d, julian, secs })
    }
}

/// Port of `_parse_tz_str`; errors carry the `ValueError` text.
pub(super) fn parse_tz_str(tz_str: &str) -> Result<Parsed, String> {
    let (offset_str, rest) = match tz_str.split_once(',') {
        Some((a, b)) => (a, Some(b)),
        None => (tz_str, None),
    };
    let invalid = || format!("{tz_str} is not a valid TZ string");
    let mut c = Cur {
        s: offset_str.as_bytes(),
        i: 0,
    };
    let std_abbr = abbr(&mut c).ok_or_else(invalid)?;
    let mut std_off = None;
    let mut dst_abbr = None;
    let mut dst_off = None;
    if !c.done() {
        let start = c.i;
        std_off = delta(&mut c);
        if std_off.is_none() {
            c.i = start;
        } else if !c.done() {
            dst_abbr = abbr(&mut c);
            if dst_abbr.is_none() {
                return Err(invalid());
            }
            if !c.done() {
                dst_off = delta(&mut c);
            }
        }
    }
    if !c.done() {
        return Err(invalid());
    }
    let Some(std_raw) = std_off else {
        return Err(format!("Invalid STD offset in {tz_str}"));
    };
    let std_offset = tz_delta(std_raw).ok_or_else(|| format!("Invalid STD offset in {tz_str}"))?;

    if let Some(dst_abbr) = dst_abbr {
        let dst_offset = match dst_off {
            Some(d) => tz_delta(d).ok_or_else(|| format!("Invalid DST offset in {tz_str}"))?,
            None => std_offset + 3600,
        };
        let Some(rest) = rest else {
            return Err(format!("Missing transition rules: {tz_str}"));
        };
        let bad = || format!("Invalid TZ string: {tz_str}");
        let (s, e) = rest.split_once(',').ok_or_else(bad)?;
        let start = dst_start_end(s).ok_or_else(bad)?;
        let end = dst_start_end(e).ok_or_else(bad)?;
        let dst_diff = dst_offset - std_offset;
        Ok(Parsed::Rules(Box::new(TzStr {
            std: Ttinfo {
                utcoff: std_offset,
                dstoff: 0,
                tzname: std_abbr,
            },
            dst: Ttinfo {
                utcoff: dst_offset,
                dstoff: dst_diff,
                tzname: dst_abbr,
            },
            dst_diff,
            start,
            end,
        })))
    } else if rest.is_some() {
        Err(format!("Transition rule present without DST: {tz_str}"))
    } else {
        Ok(Parsed::Fixed(Ttinfo {
            utcoff: std_offset,
            dstoff: 0,
            tzname: std_abbr,
        }))
    }
}

// ---- evaluation ----------------------------------------------------------------------

/// Year of a timestamp, clamped to 1..=9999 like the original's OverflowError fallback.
fn clamped_year(ts: i64) -> i64 {
    let ordinal = ts.div_euclid(86400) + EPOCH_ORDINAL;
    if ordinal < 1 {
        return 1;
    }
    if ordinal > 3_652_059 {
        return 9999;
    }
    // Gregorian ordinal -> year.
    let n = ordinal - 1;
    let n400 = n.div_euclid(146_097);
    let r = n.rem_euclid(146_097);
    let n100 = (r / 36_524).min(3);
    let r = r - n100 * 36_524;
    let n4 = r / 1461;
    let r = r % 1461;
    let n1 = (r / 365).min(3);
    n400 * 400 + n100 * 100 + n4 * 4 + n1 + 1
}

impl TzStr {
    /// DST start and end of `year` as local timestamps.
    pub fn transitions(&self, year: i64) -> (i64, i64) {
        (self.start.year_to_epoch(year), self.end.year_to_epoch(year))
    }

    fn near_new_year(&self, ts: i64, year: i64) -> bool {
        let year_start = post_epoch_days_before_year(year) * 86400;
        let year_end = post_epoch_days_before_year(year + 1) * 86400;
        ts < year_start + NEW_YEAR_MARGIN || ts >= year_end - NEW_YEAR_MARGIN
    }

    fn pick(&self, dst: bool) -> &Ttinfo {
        if dst {
            &self.dst
        } else {
            &self.std
        }
    }

    /// `_get_trans_info(ts, year, fold)`.
    pub fn get_trans_info(&self, ts: i64, year: i64, fold: i64) -> &Ttinfo {
        if self.near_new_year(ts, year) {
            return self.pick(self.near_new_year_local(ts, fold));
        }
        let (mut start, mut end) = self.transitions(year);
        if (fold == 1) == (self.dst_diff >= 0) && fold <= 1 {
            end -= self.dst_diff;
        } else {
            start += self.dst_diff;
        }
        let isdst = if start < end {
            start <= ts && ts < end
        } else {
            !(end <= ts && ts < start)
        };
        self.pick(isdst)
    }

    /// Returns whether the DST type applies.
    fn near_new_year_local(&self, ts: i64, fold: i64) -> bool {
        let mut valid = Vec::new();
        for is_dst in [false, true] {
            let utc_ts = ts - self.pick(is_dst).utcoff;
            let (actual, _) = self.fromutc_near_new_year(utc_ts, clamped_year(utc_ts));
            if actual == is_dst {
                valid.push(is_dst);
            }
        }
        if valid.len() == 1 {
            return valid.first().copied().unwrap_or(false);
        }
        let (smaller, larger) = if self.dst.utcoff < self.std.utcoff {
            (true, false)
        } else {
            (false, true)
        };
        if valid.is_empty() {
            if fold == 0 {
                smaller
            } else {
                larger
            }
        } else if fold == 0 {
            larger
        } else {
            smaller
        }
    }

    /// `_get_trans_info_fromutc_near_new_year`: (is_dst, fold).
    fn fromutc_near_new_year(&self, ts: i64, year: i64) -> (bool, bool) {
        let std_utcoff = self.std.utcoff;
        let dst_utcoff = self.dst.utcoff;
        let mut transitions: Vec<(i64, bool)> = Vec::with_capacity(6);
        for y in [year - 1, year, year + 1] {
            let (start, end) = self.transitions(y);
            transitions.push((start - std_utcoff, true));
            transitions.push((end - dst_utcoff, false));
        }
        transitions.sort();
        let mut isdst = !transitions.first().is_some_and(|t| t.1);
        let mut last_change = None;
        let mut i = 0;
        while let Some(&(trans_ts, _)) = transitions.get(i) {
            if trans_ts > ts {
                break;
            }
            let mut new_isdst = isdst;
            while let Some(&(t, flag)) = transitions.get(i) {
                if t != trans_ts {
                    break;
                }
                new_isdst = flag;
                i += 1;
            }
            if new_isdst != isdst {
                isdst = new_isdst;
                last_change = Some(trans_ts);
            }
        }
        let (tti, prev) = if isdst {
            (&self.dst, &self.std)
        } else {
            (&self.std, &self.dst)
        };
        let mut fold = false;
        if let Some(lc) = last_change {
            fold = prev.utcoff - tti.utcoff > ts - lc;
        }
        (isdst, fold)
    }

    /// `_get_trans_info_fromutc(ts, year)`.
    pub fn get_trans_info_fromutc(&self, ts: i64, year: i64) -> (&Ttinfo, bool) {
        if self.near_new_year(ts, year) {
            let (d, f) = self.fromutc_near_new_year(ts, year);
            return (self.pick(d), f);
        }
        let (mut start, mut end) = self.transitions(year);
        start -= self.std.utcoff;
        end -= self.dst.utcoff;
        let isdst = if start < end {
            start <= ts && ts < end
        } else {
            !(end <= ts && ts < start)
        };
        let (ambig_start, ambig_end) = if self.dst_diff > 0 {
            (end, end + self.dst_diff)
        } else {
            (start, start - self.dst_diff)
        };
        let fold = ambig_start <= ts && ts < ambig_end;
        (self.pick(isdst), fold)
    }
}
