//! Core logic for the `rrule` task: the recurrence iteration state machine.
//!
//! The machine mirrors `rrule._iter` of the original. Each call to
//! [`Machine::next_batch`] produces the candidates of one frequency period, in
//! order; filtering against `until`, `dtstart` and `count` is left to the caller
//! because those compare caller-supplied datetime objects.

use std::sync::OnceLock;

/// Largest year a `datetime` can hold.
pub const MAXYEAR: i128 = 9999;

pub const YEARLY: i64 = 0;
pub const MONTHLY: i64 = 1;
pub const WEEKLY: i64 = 2;
pub const DAILY: i64 = 3;
pub const HOURLY: i64 = 4;
pub const MINUTELY: i64 = 5;
pub const SECONDLY: i64 = 6;

/// An error the iteration can raise; the binding maps it to the Python exception.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Fault {
    Value(String),
    Type(String),
    Index(&'static str),
    ZeroDivision,
    /// A Python exception was raised by a callback and is held by the caller.
    External,
}

type Res<T> = Result<T, Fault>;

const ZERO_DIV: &str = "integer division or modulo by zero";

fn fdiv(a: i128, b: i128) -> Res<i128> {
    if b == 0 {
        return Err(Fault::ZeroDivision);
    }
    Ok(a.div_euclid(b) - i128::from(b < 0 && a.rem_euclid(b) != 0))
}

/// Python `divmod` (floor semantics).
fn divmod(a: i128, b: i128) -> Res<(i128, i128)> {
    if b == 0 {
        return Err(Fault::ZeroDivision);
    }
    let mut q = a / b;
    let mut r = a % b;
    if r != 0 && ((r < 0) != (b < 0)) {
        q -= 1;
        r += b;
    }
    Ok((q, r))
}

fn pymod(a: i128, b: i128) -> i128 {
    divmod(a, b).map(|x| x.1).unwrap_or(0)
}

fn gcd(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.abs(), b.abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// Message of `Fault::ZeroDivision`.
pub fn zero_division_message() -> &'static str {
    ZERO_DIV
}

fn isleap(year: i128) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

const MRANGE366: [i128; 13] = [0, 31, 60, 91, 121, 152, 182, 213, 244, 274, 305, 335, 366];
const MRANGE365: [i128; 13] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334, 365];

struct Masks {
    mmask: Vec<i128>,
    mdaymask: Vec<i128>,
    nmdaymask: Vec<i128>,
}

fn build_masks(leap: bool) -> Masks {
    let r = if leap { &MRANGE366 } else { &MRANGE365 };
    let mut m = Masks {
        mmask: Vec::new(),
        mdaymask: Vec::new(),
        nmdaymask: Vec::new(),
    };
    for month in 0..12usize {
        let n = r[month + 1] - r[month];
        for d in 1..=n {
            m.mmask.push(month as i128 + 1);
            m.mdaymask.push(d);
            m.nmdaymask.push(d - n - 1);
        }
    }
    for k in 0..7 {
        m.mmask.push(1);
        m.mdaymask.push(k + 1);
        m.nmdaymask.push(-31 + k);
    }
    m
}

fn masks(leap: bool) -> &'static Masks {
    static A: OnceLock<Masks> = OnceLock::new();
    static B: OnceLock<Masks> = OnceLock::new();
    if leap {
        B.get_or_init(|| build_masks(true))
    } else {
        A.get_or_init(|| build_masks(false))
    }
}

/// Ordinal of a proleptic Gregorian date, with `datetime.date`'s validation errors.
pub fn ymd_ordinal(year: i128, month: i128, day: i128) -> Res<i128> {
    if !(1..=MAXYEAR).contains(&year) {
        return Err(Fault::Value(format!("year {year} is out of range")));
    }
    if !(1..=12).contains(&month) {
        return Err(Fault::Value("month must be in 1..12".to_string()));
    }
    let dim = days_in_month(year, month);
    if !(1..=dim).contains(&day) {
        return Err(Fault::Value("day is out of range for month".to_string()));
    }
    let y = year - 1;
    let before = y * 365 + y / 4 - y / 100 + y / 400;
    let r = if isleap(year) { &MRANGE366 } else { &MRANGE365 };
    let idx = usize::try_from(month - 1).unwrap_or(0);
    Ok(before + r.get(idx).copied().unwrap_or(0) + day)
}

fn days_in_month(year: i128, month: i128) -> i128 {
    match month {
        2 => 28 + i128::from(isleap(year)),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// `date.fromordinal`, with its errors.
pub fn ordinal_to_ymd(ordinal: i128) -> Res<(i128, i128, i128)> {
    if ordinal < 1 {
        return Err(Fault::Value("ordinal must be >= 1".to_string()));
    }
    let n = ordinal - 1;
    let (n400, n) = (n / 146_097, n % 146_097);
    let (n100, n) = (n / 36_524, n % 36_524);
    let (n4, n) = (n / 1461, n % 1461);
    let (n1, n) = (n / 365, n % 365);
    let year = n400 * 400 + 1 + n100 * 100 + n4 * 4 + n1;
    if n1 == 4 || n100 == 4 {
        return Ok((year - 1, 12, 31));
    }
    if year > MAXYEAR {
        return Err(Fault::Value(format!("year {year} is out of range")));
    }
    let r = if isleap(year) { &MRANGE366 } else { &MRANGE365 };
    let mut month = 1usize;
    while month < 12 && r[month] <= n {
        month += 1;
    }
    Ok((year, month as i128, n - r[month - 1] + 1))
}

/// `date.weekday()` of January 1st.
fn jan1_weekday(year: i128) -> Res<i128> {
    Ok((ymd_ordinal(year, 1, 1)? + 6) % 7)
}

/// A Python-style `list[idx]` bound check; returns the real index.
fn py_idx(len: usize, idx: i128, msg: &'static str) -> Res<usize> {
    let len_i = i128::try_from(len).unwrap_or(i128::MAX);
    let real = if idx < 0 { idx + len_i } else { idx };
    if real < 0 || real >= len_i {
        return Err(Fault::Index(msg));
    }
    usize::try_from(real).map_err(|_| Fault::Index(msg))
}

fn set_mask(v: &mut [i128], idx: i128) -> Res<()> {
    let i = py_idx(v.len(), idx, "list assignment index out of range")?;
    if let Some(slot) = v.get_mut(i) {
        *slot = 1;
    }
    Ok(())
}

/// Parameters of a rule, as the original stores them in its `_byxxx` attributes.
#[derive(Debug, Clone, Default)]
pub struct Params {
    pub freq: i64,
    pub interval: i128,
    pub wkst: i128,
    pub bymonth: Vec<i128>,
    pub byweekno: Vec<i128>,
    pub byyearday: Vec<i128>,
    pub byeaster: Vec<i128>,
    pub bymonthday: Vec<i128>,
    pub bynmonthday: Vec<i128>,
    pub bysetpos: Vec<i128>,
    pub byweekday: Vec<i128>,
    pub bynweekday: Vec<(i128, i128)>,
    /// `None` where the original has `None`.
    pub byhour: Option<Vec<i128>>,
    pub byminute: Option<Vec<i128>>,
    pub bysecond: Option<Vec<i128>>,
    /// The sorted `_timeset` (only for frequencies below hourly).
    pub timeset: Vec<Tm>,
    /// `dtstart` fields: year, month, day, hour, minute, second.
    pub start: [i128; 6],
}

/// A time of day.
pub type Tm = (i128, i128, i128);

/// Validate like `datetime.time(h, m, s)`.
pub fn make_time(h: i128, m: i128, s: i128) -> Res<Tm> {
    if !(0..=23).contains(&h) {
        return Err(Fault::Value("hour must be in 0..23".to_string()));
    }
    if !(0..=59).contains(&m) {
        return Err(Fault::Value("minute must be in 0..59".to_string()));
    }
    if !(0..=59).contains(&s) {
        return Err(Fault::Value("second must be in 0..59".to_string()));
    }
    Ok((h, m, s))
}

/// The candidates of one period.
#[derive(Debug)]
pub enum Batch {
    /// Every day index (relative to `yearordinal`) crossed with every time.
    Plain {
        yearordinal: i128,
        days: Vec<i128>,
        times: Vec<Tm>,
    },
    /// Explicit `(ordinal, time)` results, sorted and unique (from `bysetpos`).
    Pos(Vec<(i128, Tm)>),
}

/// `_construct_byset`.
pub fn construct_byset(interval: i128, start: i128, byxxx: &[i128], base: i128) -> Res<Vec<i128>> {
    let mut out: Vec<i128> = Vec::new();
    for &num in byxxx {
        let g = gcd(interval, base);
        if g == 1 || pymod_checked(num - start, g)? == 0 {
            out.push(num);
        }
    }
    if out.is_empty() {
        return Err(Fault::Value(
            "Invalid rrule byxxx generates an empty set.".to_string(),
        ));
    }
    Ok(out)
}

fn pymod_checked(a: i128, b: i128) -> Res<i128> {
    divmod(a, b).map(|x| x.1)
}

struct IterInfo {
    lastyear: Option<i128>,
    lastmonth: Option<i128>,
    yearlen: i128,
    nextyearlen: i128,
    yearordinal: i128,
    yearweekday: i128,
    leap: bool,
    wday0: i128,
    wnomask: Option<Vec<i128>>,
    nwdaymask: Option<Vec<i128>>,
    eastermask: Option<Vec<i128>>,
}

const WDAYMASK_LEN: i128 = 385;

impl IterInfo {
    fn new() -> Self {
        IterInfo {
            lastyear: None,
            lastmonth: None,
            yearlen: 0,
            nextyearlen: 0,
            yearordinal: 0,
            yearweekday: 0,
            leap: false,
            wday0: 0,
            wnomask: None,
            nwdaymask: None,
            eastermask: None,
        }
    }

    /// `wdaymask[k]` with Python list indexing.
    fn wd(&self, k: i128) -> Res<i128> {
        let len = WDAYMASK_LEN - self.wday0;
        let real = if k < 0 { k + len } else { k };
        if real < 0 || real >= len {
            return Err(Fault::Index("list index out of range"));
        }
        Ok((self.wday0 + real) % 7)
    }

    fn mrange(&self) -> &'static [i128; 13] {
        if self.leap {
            &MRANGE366
        } else {
            &MRANGE365
        }
    }

    /// `mrange[month-1:month+1]` unpacked into two values.
    fn mrange_pair(&self, month: i128) -> Res<(i128, i128)> {
        let r = self.mrange();
        let norm = |i: i128| -> i128 {
            let n = 13i128;
            let i = if i < 0 { i + n } else { i };
            i.clamp(0, n)
        };
        let (a, b) = (norm(month - 1), norm(month + 1));
        let len = if b > a { b - a } else { 0 };
        match len {
            2 => Ok((
                r[usize::try_from(a).map_err(|_| Fault::Index("slice"))?],
                r[usize::try_from(a + 1).map_err(|_| Fault::Index("slice"))?],
            )),
            n if n < 2 => Err(Fault::Value(format!(
                "not enough values to unpack (expected 2, got {n})"
            ))),
            _ => Err(Fault::Value(
                "too many values to unpack (expected 2)".to_string(),
            )),
        }
    }

    fn rebuild(
        &mut self,
        p: &Params,
        year: i128,
        mut month: i128,
        easter: &mut dyn FnMut(i128) -> Res<i128>,
    ) -> Res<()> {
        let wkst = p.wkst;
        if self.lastyear != Some(year) {
            self.yearlen = 365 + i128::from(isleap(year));
            self.nextyearlen = 365 + i128::from(isleap(year + 1));
            self.yearordinal = ymd_ordinal(year, 1, 1)?;
            self.yearweekday = jan1_weekday(year)?;
            self.wday0 = self.yearweekday;
            self.leap = self.yearlen != 365;
            if p.byweekno.is_empty() {
                self.wnomask = None;
            } else {
                self.build_wnomask(p, year)?;
            }
        }
        if !p.bynweekday.is_empty()
            && (Some(month) != self.lastmonth || Some(year) != self.lastyear)
        {
            let mut ranges: Vec<(i128, i128)> = Vec::new();
            if p.freq == YEARLY {
                if !p.bymonth.is_empty() {
                    for &m in &p.bymonth {
                        month = m;
                        ranges.push(self.mrange_pair(m)?);
                    }
                } else {
                    ranges.push((0, self.yearlen));
                }
            } else if p.freq == MONTHLY {
                ranges.push(self.mrange_pair(month)?);
            }
            if !ranges.is_empty() {
                let mut mask = vec![0i128; usize::try_from(self.yearlen).unwrap_or(0)];
                for (first, last) in ranges {
                    let last = last - 1;
                    for &(wday, n) in &p.bynweekday {
                        let i = if n < 0 {
                            let i = last + (n + 1) * 7;
                            i - pymod(self.wd(i)? - wday, 7)
                        } else {
                            let i = first + (n - 1) * 7;
                            i + pymod(7 - self.wd(i)? + wday, 7)
                        };
                        if first <= i && i <= last {
                            set_mask(&mut mask, i)?;
                        }
                    }
                }
                self.nwdaymask = Some(mask);
            }
        }
        if !p.byeaster.is_empty() {
            let mut mask = vec![0i128; usize::try_from(self.yearlen + 7).unwrap_or(0)];
            let eyday = easter(year)? - self.yearordinal;
            for &off in &p.byeaster {
                set_mask(&mut mask, eyday + off)?;
            }
            self.eastermask = Some(mask);
        }
        self.lastyear = Some(year);
        self.lastmonth = Some(month);
        let _ = wkst;
        Ok(())
    }

    fn build_wnomask(&mut self, p: &Params, year: i128) -> Res<()> {
        let wkst = p.wkst;
        let mut mask = vec![0i128; usize::try_from(self.yearlen + 7).unwrap_or(0)];
        let mut no1wkst = pymod(7 - self.yearweekday + wkst, 7);
        let firstwkst = no1wkst;
        let wyearlen;
        if no1wkst >= 4 {
            no1wkst = 0;
            wyearlen = self.yearlen + pymod(self.yearweekday - wkst, 7);
        } else {
            wyearlen = self.yearlen - no1wkst;
        }
        let (div, md) = divmod(wyearlen, 7)?;
        let numweeks = div + md / 4;
        for &n0 in &p.byweekno {
            let mut n = n0;
            if n < 0 {
                n += numweeks + 1;
            }
            if !(0 < n && n <= numweeks) {
                continue;
            }
            let mut i = if n > 1 {
                let mut i = no1wkst + (n - 1) * 7;
                if no1wkst != firstwkst {
                    i -= 7 - firstwkst;
                }
                i
            } else {
                no1wkst
            };
            for _ in 0..7 {
                set_mask(&mut mask, i)?;
                i += 1;
                if self.wd(i)? == wkst {
                    break;
                }
            }
        }
        if p.byweekno.contains(&1) {
            let mut i = no1wkst + numweeks * 7;
            if no1wkst != firstwkst {
                i -= 7 - firstwkst;
            }
            if i < self.yearlen {
                for _ in 0..7 {
                    set_mask(&mut mask, i)?;
                    i += 1;
                    if self.wd(i)? == wkst {
                        break;
                    }
                }
            }
        }
        if no1wkst != 0 {
            let lnumweeks;
            if !p.byweekno.contains(&-1) {
                let lyearweekday = jan1_weekday(year - 1)?;
                let mut lno1wkst = pymod(7 - lyearweekday + wkst, 7);
                let lyearlen = 365 + i128::from(isleap(year - 1));
                if lno1wkst >= 4 {
                    lno1wkst = 0;
                    lnumweeks = 52 + pymod(lyearlen + pymod(lyearweekday - wkst, 7), 7) / 4;
                } else {
                    lnumweeks = 52 + pymod(self.yearlen - no1wkst, 7) / 4;
                }
                let _ = lno1wkst;
            } else {
                lnumweeks = -1;
            }
            if p.byweekno.contains(&lnumweeks) {
                for i in 0..no1wkst {
                    set_mask(&mut mask, i)?;
                }
            }
        }
        self.wnomask = Some(mask);
        Ok(())
    }
}

/// The iteration state machine of one rule.
pub struct Machine {
    p: Params,
    ii: IterInfo,
    year: i128,
    month: i128,
    day: i128,
    hour: i128,
    minute: i128,
    second: i128,
    weekday: i128,
    timeset: Vec<Tm>,
    filtered: bool,
    started: bool,
}

impl Machine {
    /// Start the iteration (the part of `_iter` before its main loop).
    pub fn new(p: Params, easter: &mut dyn FnMut(i128) -> Res<i128>) -> Res<Machine> {
        let [year, month, day, hour, minute, second] = p.start;
        let weekday = (ymd_ordinal(year, month, day)? + 6) % 7;
        let mut m = Machine {
            ii: IterInfo::new(),
            year,
            month,
            day,
            hour,
            minute,
            second,
            weekday,
            timeset: Vec::new(),
            filtered: false,
            started: false,
            p,
        };
        let (y, mo) = (m.year, m.month);
        let pp = m.p.clone();
        m.ii.rebuild(&pp, y, mo, easter)?;
        if !(0..=6).contains(&m.p.freq) {
            return Err(Fault::Index("freq"));
        }
        if m.p.freq < HOURLY {
            m.timeset = m.p.timeset.clone();
        } else {
            let p = &m.p;
            let bad = (p.freq >= HOURLY && contains_not(&p.byhour, hour))
                || (p.freq >= MINUTELY && contains_not(&p.byminute, minute))
                || (p.freq >= SECONDLY && contains_not(&p.bysecond, second));
            m.timeset = if bad { Vec::new() } else { m.gettimeset()? };
        }
        Ok(m)
    }

    fn gettimeset(&self) -> Res<Vec<Tm>> {
        let p = &self.p;
        let (h, mi, s) = (self.hour, self.minute, self.second);
        let none = Vec::new();
        let mut t: Vec<Tm> = Vec::new();
        match p.freq {
            HOURLY => {
                for &minute in p.byminute.as_ref().unwrap_or(&none) {
                    for &second in p.bysecond.as_ref().unwrap_or(&none) {
                        t.push(make_time(h, minute, second)?);
                    }
                }
                t.sort_unstable();
            }
            MINUTELY => {
                for &second in p.bysecond.as_ref().unwrap_or(&none) {
                    t.push(make_time(h, mi, second)?);
                }
                t.sort_unstable();
            }
            _ => t.push(make_time(h, mi, s)?),
        }
        Ok(t)
    }

    /// The next period's candidates, or `None` when the rule is exhausted.
    pub fn next_batch(&mut self, easter: &mut dyn FnMut(i128) -> Res<i128>) -> Res<Option<Batch>> {
        if self.started && !self.advance(easter)? {
            return Ok(None);
        }
        self.started = true;
        let (mut days, start_idx_end) = self.dayset()?;
        let _ = start_idx_end;
        let p = &self.p;
        let ii = &self.ii;
        let mut filtered = false;
        let mut kept: Vec<i128> = Vec::with_capacity(days.len());
        for &i in &days {
            if self.excluded(i)? {
                filtered = true;
            } else {
                kept.push(i);
            }
        }
        days = kept;
        self.filtered = filtered;
        if !p.bysetpos.is_empty() && !self.timeset.is_empty() {
            let tl = i128::try_from(self.timeset.len()).unwrap_or(1);
            let mut poslist: Vec<(i128, Tm)> = Vec::new();
            for &pos in &p.bysetpos {
                let (daypos, timepos) = if pos < 0 {
                    divmod(pos, tl)?
                } else {
                    divmod(pos - 1, tl)?
                };
                let dl = days.len();
                let Ok(di) = py_idx(dl, daypos, "list index out of range") else {
                    continue;
                };
                let Some(&i) = days.get(di) else { continue };
                let Some(&time) = usize::try_from(timepos)
                    .ok()
                    .and_then(|t| self.timeset.get(t))
                else {
                    continue;
                };
                let item = (ii.yearordinal + i, time);
                if !poslist.contains(&item) {
                    poslist.push(item);
                }
            }
            poslist.sort_unstable();
            return Ok(Some(Batch::Pos(poslist)));
        }
        Ok(Some(Batch::Plain {
            yearordinal: ii.yearordinal,
            days,
            times: self.timeset.clone(),
        }))
    }

    fn excluded(&self, i: i128) -> Res<bool> {
        let p = &self.p;
        let ii = &self.ii;
        let leap = masks(ii.leap);
        let at = |v: &[i128]| -> Res<i128> {
            let k = py_idx(v.len(), i, "list index out of range")?;
            v.get(k)
                .copied()
                .ok_or(Fault::Index("list index out of range"))
        };
        if !p.bymonth.is_empty() && !p.bymonth.contains(&at(&leap.mmask)?) {
            return Ok(true);
        }
        if !p.byweekno.is_empty() {
            let wno = ii
                .wnomask
                .as_ref()
                .ok_or(Fault::Index("list index out of range"))?;
            if at(wno)? == 0 {
                return Ok(true);
            }
        }
        if !p.byweekday.is_empty() && !p.byweekday.contains(&ii.wd(i)?) {
            return Ok(true);
        }
        if let Some(nw) = &ii.nwdaymask {
            if !nw.is_empty() && at(nw)? == 0 {
                return Ok(true);
            }
        }
        if !p.byeaster.is_empty() {
            let em = ii
                .eastermask
                .as_ref()
                .ok_or(Fault::Index("list index out of range"))?;
            if at(em)? == 0 {
                return Ok(true);
            }
        }
        if (!p.bymonthday.is_empty() || !p.bynmonthday.is_empty())
            && !p.bymonthday.contains(&at(&leap.mdaymask)?)
            && !p.bynmonthday.contains(&at(&leap.nmdaymask)?)
        {
            return Ok(true);
        }
        if !p.byyearday.is_empty() {
            let yl = ii.yearlen;
            let bad = if i < yl {
                !p.byyearday.contains(&(i + 1)) && !p.byyearday.contains(&(-yl + i))
            } else {
                !p.byyearday.contains(&(i + 1 - yl))
                    && !p.byyearday.contains(&(-ii.nextyearlen + i - yl))
            };
            if bad {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// `getdayset(...)`, returning the indices of `dayset[start:end]`.
    fn dayset(&self) -> Res<(Vec<i128>, i128)> {
        let ii = &self.ii;
        match self.p.freq {
            YEARLY => Ok(((0..ii.yearlen).collect(), 0)),
            MONTHLY => {
                let (s, e) = ii.mrange_pair(self.month)?;
                Ok(((s..e).collect(), s))
            }
            WEEKLY => {
                let mut i = ymd_ordinal(self.year, self.month, self.day)? - ii.yearordinal;
                let start = i;
                let size = ii.yearlen + 7;
                let mut out = Vec::new();
                for _ in 0..7 {
                    if i < 0 || i >= size {
                        return Err(Fault::Index("list assignment index out of range"));
                    }
                    out.push(i);
                    i += 1;
                    if ii.wd(i)? == self.p.wkst {
                        break;
                    }
                }
                Ok((out, start))
            }
            _ => {
                let i = ymd_ordinal(self.year, self.month, self.day)? - ii.yearordinal;
                if i < 0 || i >= ii.yearlen {
                    return Err(Fault::Index("list assignment index out of range"));
                }
                Ok((vec![i], i))
            }
        }
    }

    fn rebuild(&mut self, easter: &mut dyn FnMut(i128) -> Res<i128>) -> Res<()> {
        let (y, m) = (self.year, self.month);
        self.ii.rebuild(&self.p, y, m, easter)
    }

    /// `__mod_distance`.
    fn mod_distance(&self, mut value: i128, byxxx: &[i128], base: i128) -> Res<(i128, i128)> {
        let mut acc = 0;
        for _ in 1..=base {
            let (div, v) = divmod(value + self.p.interval, base)?;
            value = v;
            acc += div;
            if byxxx.contains(&value) {
                return Ok((acc, value));
            }
        }
        Err(Fault::Type(
            "cannot unpack non-iterable NoneType object".to_string(),
        ))
    }

    /// The "handle frequency and interval" step. Returns false when exhausted.
    fn advance(&mut self, easter: &mut dyn FnMut(i128) -> Res<i128>) -> Res<bool> {
        let freq = self.p.freq;
        let interval = self.p.interval;
        let mut fixday = false;
        let none: Vec<i128> = Vec::new();
        match freq {
            YEARLY => {
                self.year += interval;
                if self.year > MAXYEAR {
                    return Ok(false);
                }
                self.rebuild(easter)?;
            }
            MONTHLY => {
                self.month += interval;
                if self.month > 12 {
                    let (div, md) = divmod(self.month, 12)?;
                    self.month = md;
                    self.year += div;
                    if self.month == 0 {
                        self.month = 12;
                        self.year -= 1;
                    }
                    if self.year > MAXYEAR {
                        return Ok(false);
                    }
                }
                self.rebuild(easter)?;
            }
            WEEKLY => {
                let wkst = self.p.wkst;
                if wkst > self.weekday {
                    self.day += -(self.weekday + 1 + (6 - wkst)) + interval * 7;
                } else {
                    self.day += -(self.weekday - wkst) + interval * 7;
                }
                self.weekday = wkst;
                fixday = true;
            }
            DAILY => {
                self.day += interval;
                fixday = true;
            }
            HOURLY => {
                if self.filtered {
                    self.hour += fdiv(23 - self.hour, interval)? * interval;
                }
                let byhour = self.p.byhour.clone().unwrap_or_default();
                let (ndays, hour) = if !byhour.is_empty() {
                    self.mod_distance(self.hour, &byhour, 24)?
                } else {
                    divmod(self.hour + interval, 24)?
                };
                self.hour = hour;
                if ndays != 0 {
                    self.day += ndays;
                    fixday = true;
                }
                self.timeset = self.gettimeset()?;
            }
            MINUTELY => {
                if self.filtered {
                    self.minute +=
                        fdiv(1439 - (self.hour * 60 + self.minute), interval)? * interval;
                }
                let byhour = self.p.byhour.clone().unwrap_or_default();
                let byminute = self.p.byminute.clone().unwrap_or_default();
                let mut valid = false;
                let rep_rate = 24 * 60;
                for _ in 0..(rep_rate / gcd(interval, rep_rate)) {
                    let nhours;
                    if !byminute.is_empty() {
                        (nhours, self.minute) = self.mod_distance(self.minute, &byminute, 60)?;
                    } else {
                        (nhours, self.minute) = divmod(self.minute + interval, 60)?;
                    }
                    let (div, hour) = divmod(self.hour + nhours, 24)?;
                    self.hour = hour;
                    if div != 0 {
                        self.day += div;
                        fixday = true;
                        self.filtered = false;
                    }
                    if byhour.is_empty() || byhour.contains(&self.hour) {
                        valid = true;
                        break;
                    }
                }
                if !valid {
                    return Err(Fault::Value(
                        "Invalid combination of interval and byhour resulting in empty rule."
                            .to_string(),
                    ));
                }
                self.timeset = self.gettimeset()?;
            }
            _ => {
                if self.filtered {
                    self.second += fdiv(
                        86399 - (self.hour * 3600 + self.minute * 60 + self.second),
                        interval,
                    )? * interval;
                }
                let byhour = self.p.byhour.clone().unwrap_or_default();
                let byminute = self.p.byminute.clone().unwrap_or_default();
                let bysecond = self.p.bysecond.clone().unwrap_or_else(|| none.clone());
                let rep_rate = 24 * 3600;
                let mut valid = false;
                for _ in 0..(rep_rate / gcd(interval, rep_rate)) {
                    let nminutes;
                    if !bysecond.is_empty() {
                        (nminutes, self.second) = self.mod_distance(self.second, &bysecond, 60)?;
                    } else {
                        (nminutes, self.second) = divmod(self.second + interval, 60)?;
                    }
                    let (div, minute) = divmod(self.minute + nminutes, 60)?;
                    self.minute = minute;
                    if div != 0 {
                        self.hour += div;
                        let (d2, hour) = divmod(self.hour, 24)?;
                        self.hour = hour;
                        if d2 != 0 {
                            self.day += d2;
                            fixday = true;
                        }
                    }
                    if (byhour.is_empty() || byhour.contains(&self.hour))
                        && (byminute.is_empty() || byminute.contains(&self.minute))
                        && (bysecond.is_empty() || bysecond.contains(&self.second))
                    {
                        valid = true;
                        break;
                    }
                }
                if !valid {
                    return Err(Fault::Value(
                        "Invalid combination of interval, byhour and byminute resulting in empty rule."
                            .to_string(),
                    ));
                }
                self.timeset = self.gettimeset()?;
            }
        }
        if fixday && self.day > 28 {
            let mut dim = days_in_month(self.year, self.month);
            if self.day > dim {
                while self.day > dim {
                    self.day -= dim;
                    self.month += 1;
                    if self.month == 13 {
                        self.month = 1;
                        self.year += 1;
                        if self.year > MAXYEAR {
                            return Ok(false);
                        }
                    }
                    dim = days_in_month(self.year, self.month);
                }
                self.rebuild(easter)?;
            }
        }
        Ok(true)
    }
}

fn contains_not(set: &Option<Vec<i128>>, v: i128) -> bool {
    match set {
        Some(s) => !s.is_empty() && !s.contains(&v),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinal_of_epoch() {
        assert_eq!(ymd_ordinal(1, 1, 1).ok(), Some(1));
        assert_eq!(ymd_ordinal(1970, 1, 1).ok(), Some(719163));
    }
}
