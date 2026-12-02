//! Built zone data: DST inference, transition tables and lookup (`tzfile._load_from_data`).

use super::loader::RawData;
use super::tzstr::{parse_tz_str, Parsed};
use super::{Ttinfo, TzStr};

/// How long after the end of the TZif data the footer applies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TzAfter {
    /// A single local time type.
    Fixed(Ttinfo),
    /// A POSIX TZ rule.
    Rule(Box<TzStr>),
}

/// Why building failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildError {
    /// `ValueError(msg)`.
    Value(String),
    /// The footer was not valid UTF-8.
    Decode(Vec<u8>),
    /// Inconsistent input (index out of range).
    Index,
}

/// Result of a lookup: a time type, or `_NO_TTINFO`.
pub type Found = Ttinfo;

/// Everything `_load_from_data` computes.
#[derive(Debug, Clone)]
pub struct TzData {
    /// Local time types.
    pub ttinfo_list: Vec<Ttinfo>,
    /// Transition times (UTC).
    pub trans_utc: Vec<i64>,
    /// Transition times as local timestamps for `fold` 0 and 1. Wider than the file's
    /// 64-bit times, so adding an offset can't overflow (Python integers don't).
    pub trans_local: [Vec<i128>; 2],
    /// Time type of each transition (with inferred DST offsets).
    pub ttinfos: Vec<Ttinfo>,
    /// Time type before the first transition.
    pub tti_before: Option<Ttinfo>,
    /// Footer string bytes.
    pub tz_str: Option<Vec<u8>>,
    /// Behaviour after the last transition.
    pub tz_after: TzAfter,
    /// Whether the offset never changes.
    pub fixed_offset: bool,
}

/// `bisect.bisect_right`, probing in the same order (the lists are not validated as sorted).
fn bisect_right<T: Ord + Copy>(a: &[T], x: T) -> usize {
    let (mut lo, mut hi) = (0, a.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        if a.get(mid).is_some_and(|&m| x < m) {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    lo
}

const DST_CONSENSUS_WINDOW: i64 = 10 * 365 * 86400;

fn utcoff_to_dstoff(
    trans_idx: &[u8],
    trans_utc: &[i64],
    utcoffsets: &[i64],
    isdsts: &[i64],
) -> Result<Vec<i64>, BuildError> {
    let n = trans_idx.len();
    let type_at = |i: usize| -> Result<usize, BuildError> {
        trans_idx
            .get(i)
            .map(|&b| usize::from(b))
            .ok_or(BuildError::Index)
    };
    let off = |idx: usize| utcoffsets.get(idx).copied().ok_or(BuildError::Index);
    let dst = |idx: usize| isdsts.get(idx).copied().ok_or(BuildError::Index);

    let first_std = {
        let mut f = None;
        for (u, d) in utcoffsets.iter().zip(isdsts) {
            if *d == 0 {
                f = Some(*u);
                break;
            }
        }
        f
    };
    let mut before: Vec<Option<i64>> = vec![None; n];
    let mut after: Vec<Option<i64>> = vec![None; n];
    let mut std_utcoff = first_std;
    for i in 0..n {
        let idx = type_at(i)?;
        if dst(idx)? == 0 {
            std_utcoff = Some(off(idx)?);
        } else if let Some(s) = std_utcoff {
            if let Some(slot) = before.get_mut(i) {
                *slot = Some(off(idx)? - s);
            }
        }
    }
    let mut std_utcoff = None;
    for i in (0..n).rev() {
        let idx = type_at(i)?;
        if dst(idx)? == 0 {
            std_utcoff = Some(off(idx)?);
        } else if let Some(s) = std_utcoff {
            if let Some(slot) = after.get_mut(i) {
                *slot = Some(off(idx)? - s);
            }
        }
    }
    let truthy = |v: Option<i64>| v.filter(|&x| x != 0);
    let mut clear_cut = Vec::new();
    for i in 0..n {
        let b = before.get(i).copied().flatten();
        let a = after.get(i).copied().flatten();
        if let Some(b) = truthy(b) {
            if Some(b) == a {
                clear_cut.push((trans_utc.get(i).copied().ok_or(BuildError::Index)?, b));
            }
        }
    }
    let mut dstoffs = vec![0i64; n];
    for i in 0..n {
        if dst(type_at(i)?)? == 0 {
            continue;
        }
        let b = truthy(before.get(i).copied().flatten());
        let a = truthy(after.get(i).copied().flatten());
        let mut candidates: Vec<i64> = Vec::new();
        for c in [b, a].into_iter().flatten() {
            if !candidates.contains(&c) {
                candidates.push(c);
            }
        }
        if candidates.len() > 1 {
            let plausible: Vec<i64> = candidates
                .iter()
                .copied()
                .filter(|c| c.rem_euclid(300) == 0)
                .collect();
            if !plausible.is_empty() {
                candidates = plausible;
            }
        }
        if candidates.len() > 1 {
            let ti = trans_utc.get(i).copied().ok_or(BuildError::Index)?;
            let consensus: Vec<i64> = candidates
                .iter()
                .copied()
                .filter(|c| {
                    clear_cut.iter().any(|(ts, d)| {
                        d == c
                            && (i128::from(*ts) - i128::from(ti)).abs()
                                <= i128::from(DST_CONSENSUS_WINDOW)
                    })
                })
                .collect();
            if consensus.len() == 1 {
                candidates = consensus;
            }
        }
        let slot = dstoffs.get_mut(i).ok_or(BuildError::Index)?;
        *slot = candidates
            .iter()
            .copied()
            .min_by_key(|&c| (c < 0, c.abs()))
            .unwrap_or(3600);
    }
    Ok(dstoffs)
}

fn ts_to_local(
    trans_idx: &[u8],
    trans_utc: &[i64],
    utcoffsets: &[i64],
) -> Result<[Vec<i128>; 2], BuildError> {
    if trans_utc.is_empty() {
        return Ok([Vec::new(), Vec::new()]);
    }
    let off = |idx: usize| utcoffsets.get(idx).copied().ok_or(BuildError::Index);
    let wide: Vec<i128> = trans_utc.iter().map(|&t| i128::from(t)).collect();
    let mut wall = [wide.clone(), wide];
    let first = usize::from(*trans_idx.first().ok_or(BuildError::Index)?);
    let (mut o0, mut o1) = if utcoffsets.len() > 1 {
        (off(0)?, off(first)?)
    } else {
        (off(0)?, off(0)?)
    };
    if utcoffsets.len() > 1 && o1 > o0 {
        std::mem::swap(&mut o0, &mut o1);
    }
    let [w0, w1] = &mut wall;
    *w0.first_mut().ok_or(BuildError::Index)? += i128::from(o0);
    *w1.first_mut().ok_or(BuildError::Index)? += i128::from(o1);
    for i in 1..trans_idx.len() {
        let mut o0 = off(usize::from(*trans_idx.get(i - 1).ok_or(BuildError::Index)?))?;
        let mut o1 = off(usize::from(*trans_idx.get(i).ok_or(BuildError::Index)?))?;
        if o1 > o0 {
            std::mem::swap(&mut o0, &mut o1);
        }
        *w0.get_mut(i).ok_or(BuildError::Index)? += i128::from(o0);
        *w1.get_mut(i).ok_or(BuildError::Index)? += i128::from(o1);
    }
    Ok(wall)
}

impl TzData {
    /// Port of `tzfile._load_from_data`.
    pub fn build(raw: &RawData) -> Result<TzData, BuildError> {
        let RawData {
            trans_idx,
            trans_utc,
            utcoff,
            isdst,
            abbr,
            tz_str,
        } = raw;
        let trans_dstoff = utcoff_to_dstoff(trans_idx, trans_utc, utcoff, isdst)?;
        let mut dstoff: Vec<i64> = isdst
            .iter()
            .map(|&d| if d != 0 { 3600 } else { 0 })
            .collect();
        for (&idx, &off) in trans_idx.iter().zip(&trans_dstoff) {
            *dstoff.get_mut(usize::from(idx)).ok_or(BuildError::Index)? = off;
        }
        let trans_local = ts_to_local(trans_idx, trans_utc, utcoff)?;

        let ttinfo_list: Vec<Ttinfo> = utcoff
            .iter()
            .zip(&dstoff)
            .zip(abbr)
            .map(|((&u, &d), a)| Ttinfo {
                utcoff: u,
                dstoff: d,
                tzname: a.clone(),
            })
            .collect();

        let mut ttinfos = Vec::with_capacity(trans_idx.len());
        for (&idx, &off) in trans_idx.iter().zip(&trans_dstoff) {
            let mut tti = ttinfo_list
                .get(usize::from(idx))
                .cloned()
                .ok_or(BuildError::Index)?;
            tti.dstoff = off;
            ttinfos.push(tti);
        }

        let tti_before = match isdst.iter().position(|&d| d == 0) {
            Some(i) => ttinfo_list.get(i).cloned(),
            None => ttinfos.first().cloned(),
        };

        let tz_after = match tz_str {
            Some(s) if !s.is_empty() => {
                let text = std::str::from_utf8(s).map_err(|_| BuildError::Decode(s.clone()))?;
                match parse_tz_str(text).map_err(BuildError::Value)? {
                    Parsed::Fixed(t) => TzAfter::Fixed(t),
                    Parsed::Rules(r) => TzAfter::Rule(r),
                }
            }
            _ => {
                if ttinfos.is_empty() && ttinfo_list.is_empty() {
                    return Err(BuildError::Value(
                        "No time zone information found.".to_string(),
                    ));
                }
                match ttinfos.last().or_else(|| ttinfo_list.first()) {
                    Some(t) => TzAfter::Fixed(t.clone()),
                    None => return Err(BuildError::Index),
                }
            }
        };

        let fixed_offset = if ttinfo_list.len() > 1 {
            false
        } else {
            match (&tz_after, ttinfo_list.first()) {
                (TzAfter::Rule(_), _) => false,
                (TzAfter::Fixed(_), None) => true,
                (TzAfter::Fixed(t), Some(first)) => first == t,
            }
        };
        Ok(TzData {
            ttinfo_list,
            trans_utc: trans_utc.clone(),
            trans_local,
            ttinfos,
            tti_before,
            tz_str: tz_str.clone(),
            tz_after,
            fixed_offset,
        })
    }

    /// `_find_trans(None)`.
    pub fn find_trans_none(&self) -> Option<&Ttinfo> {
        if self.fixed_offset {
            match &self.tz_after {
                TzAfter::Fixed(t) => Some(t),
                TzAfter::Rule(_) => None,
            }
        } else {
            None
        }
    }

    /// `_find_trans(dt, fold, timestamp)`; `year` yields `dt.year` lazily.
    pub fn find_trans<E>(
        &self,
        ts: i64,
        fold: i64,
        year: impl FnOnce() -> Result<i64, E>,
    ) -> Result<Option<Ttinfo>, E> {
        let lt = if fold == 0 {
            &self.trans_local[0]
        } else {
            &self.trans_local[1]
        };
        let (Some(&first), Some(&last)) = (lt.first(), lt.last()) else {
            return self.after_last(ts, fold, year, false);
        };
        let wide = i128::from(ts);
        if wide < first {
            Ok(self.tti_before.clone())
        } else if wide > last {
            self.after_last(ts, fold, year, true)
        } else {
            let idx = bisect_right(lt, wide).saturating_sub(1);
            Ok(self.ttinfos.get(idx).cloned())
        }
    }

    fn after_last<E>(
        &self,
        ts: i64,
        fold: i64,
        year: impl FnOnce() -> Result<i64, E>,
        has_trans: bool,
    ) -> Result<Option<Ttinfo>, E> {
        match &self.tz_after {
            TzAfter::Rule(rule) => {
                let tti = rule.get_trans_info(ts, year()?, fold);
                let last_tti = if has_trans { self.ttinfos.last() } else { None };
                if let (Some(last), Some(&last_trans)) = (last_tti, self.trans_utc.last()) {
                    if tti.utcoff != last.utcoff
                        && i128::from(ts) - i128::from(tti.utcoff) < i128::from(last_trans)
                    {
                        return Ok(Some(last.clone()));
                    }
                }
                Ok(Some(tti.clone()))
            }
            TzAfter::Fixed(t) => Ok(Some(t.clone())),
        }
    }

    /// `_is_ambiguous_or_imaginary` (the caller handles `dt is None`).
    pub fn is_ambiguous_or_imaginary<E>(
        &self,
        ts: i64,
        mut year: impl FnMut() -> Result<i64, E>,
    ) -> Result<i64, E> {
        if self.fixed_offset {
            return Ok(0);
        }
        let t0 = self.find_trans(ts, 0, &mut year)?;
        let t1 = self.find_trans(ts, 1, &mut year)?;
        let (a, b) = (t0.map_or(0, |t| t.utcoff), t1.map_or(0, |t| t.utcoff));
        Ok(i64::from(a > b) - i64::from(b > a))
    }

    /// The core of `fromutc`: the new time type and fold flag. `Ok(None)` means the data is
    /// inconsistent (should not happen).
    pub fn fromutc<E>(
        &self,
        ts: i64,
        year: impl FnOnce() -> Result<i64, E>,
    ) -> Result<Option<(Ttinfo, bool)>, E> {
        let num = self.trans_utc.len();
        let (Some(&first), last) = (self.trans_utc.first(), self.trans_utc.last()) else {
            return match &self.tz_after {
                TzAfter::Rule(r) => {
                    let (tti, fold) = r.get_trans_info_fromutc(ts, year()?);
                    Ok(Some((tti.clone(), fold)))
                }
                TzAfter::Fixed(t) => Ok(Some((t.clone(), false))),
            };
        };
        let Some(&last) = last else {
            return Ok(None);
        };
        if ts < first {
            return Ok(self.tti_before.clone().map(|t| (t, false)));
        }
        if let (true, TzAfter::Rule(rule)) = (ts > last, &self.tz_after) {
            let (tti, mut fold) = rule.get_trans_info_fromutc(ts, year()?);
            if !fold {
                let prev = if num > 1 {
                    self.ttinfos.get(num - 2)
                } else {
                    self.tti_before.as_ref()
                };
                let Some(prev) = prev else { return Ok(None) };
                fold = i128::from(prev.utcoff) - i128::from(tti.utcoff)
                    > i128::from(ts) - i128::from(last);
            }
            return Ok(Some((tti.clone(), fold)));
        }
        let idx = bisect_right(&self.trans_utc, ts);
        let (prev, tti): (Option<Ttinfo>, Option<Ttinfo>) =
            if num > 1 && self.trans_utc.get(1).is_some_and(|&t1| ts >= t1) {
                (
                    self.ttinfos.get(idx.wrapping_sub(2)).cloned(),
                    self.ttinfos.get(idx.wrapping_sub(1)).cloned(),
                )
            } else if ts > last {
                let after = match &self.tz_after {
                    TzAfter::Fixed(t) => Some(t.clone()),
                    TzAfter::Rule(_) => None,
                };
                (self.tti_before.clone(), after)
            } else {
                (self.tti_before.clone(), self.ttinfos.first().cloned())
            };
        let (Some(prev), Some(tti)) = (prev, tti) else {
            return Ok(None);
        };
        let at = idx.checked_sub(1).and_then(|i| self.trans_utc.get(i));
        let Some(&at) = at else { return Ok(None) };
        let fold =
            i128::from(prev.utcoff) - i128::from(tti.utcoff) > i128::from(ts) - i128::from(at);
        Ok(Some((tti, fold)))
    }
}

#[cfg(test)]
mod overflow_tests {
    use super::*;
    use crate::tz_file::{load_data, MemStream};

    /// The fuzz gate's tzfile_load crash: extreme 64-bit transition times made the DST
    /// consensus window's `(ts - ti).abs()` overflow. Python integers don't (D10).
    #[test]
    fn fuzz_crash_input_builds_without_overflow() {
        let bytes = include_bytes!("overflow-crash.tzif").to_vec();
        let mut stream = MemStream::new(bytes);
        if let Ok(raw) = load_data(&mut stream) {
            let _ = TzData::build(&raw);
        }
    }

    fn raw(trans_utc: Vec<i64>) -> RawData {
        RawData {
            trans_idx: vec![0, 1],
            trans_utc,
            utcoff: vec![3600, -3600],
            isdst: vec![0, 1],
            abbr: vec!["A".to_string(), "B".to_string()],
            tz_str: None,
        }
    }

    #[test]
    fn local_transition_times_past_i64_are_exact() {
        let data = TzData::build(&raw(vec![i64::MIN, i64::MAX])).expect("builds");
        let max = i128::from(i64::MAX);
        let min = i128::from(i64::MIN);
        assert_eq!(data.trans_local[0], vec![min + 3600, max + 3600]);
        assert_eq!(data.trans_local[1], vec![min + 3600, max - 3600]);
    }

    #[test]
    fn lookups_against_extreme_transitions_do_not_overflow() {
        let data = TzData::build(&raw(vec![i64::MIN, i64::MIN + 1])).expect("builds");
        let ok = |_: ()| -> Result<i64, ()> { Ok(2020) };
        assert!(data.fromutc(1_600_000_000, || ok(())).is_ok());
        assert!(data.find_trans(1_600_000_000, 0, || ok(())).is_ok());
    }
}
