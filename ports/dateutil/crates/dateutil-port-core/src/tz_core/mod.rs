//! Pure logic for the `tz` core classes: Python-style argument binding for the
//! factory metaclasses' `__call__` and `repr` formatting.

use crate::error::{DateutilError, Result};

/// Where a bound parameter's value comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The n-th positional argument.
    Pos(usize),
    /// The n-th keyword argument (in call order).
    Kw(usize),
}

/// Bind a call to the parameters `params` the way CPython does for a Python function
/// `fname(*params)` (the first `required` parameters have no default), where `npos` counts every positional argument, `self`/`cls` included,, with the error messages CPython produces.
///
/// `fname` is the qualified name (e.g. `_TzOffsetFactory.__call__`).
pub fn bind_args(
    fname: &str,
    params: &[&str],
    required: usize,
    npos: usize,
    kw_names: &[String],
) -> Result<Vec<Option<Source>>> {
    let n = params.len();
    if npos > n && required < n {
        return Err(DateutilError::Type(format!(
            "{fname}() takes from {required} to {n} positional arguments but {npos} {} given",
            if npos == 1 { "was" } else { "were" },
        )));
    }
    if npos > n {
        return Err(DateutilError::Type(format!(
            "{fname}() takes {n} positional argument{} but {npos} {} given",
            if n == 1 { "" } else { "s" },
            if npos == 1 { "was" } else { "were" },
        )));
    }
    let mut slots: Vec<Option<Source>> = vec![None; n];
    for (i, slot) in slots.iter_mut().enumerate().take(npos) {
        *slot = Some(Source::Pos(i));
    }
    for (k, name) in kw_names.iter().enumerate() {
        match params.iter().position(|p| *p == name) {
            None => {
                return Err(DateutilError::Type(format!(
                    "{fname}() got an unexpected keyword argument '{name}'"
                )))
            }
            Some(i) => {
                if slots[i].is_some() {
                    return Err(DateutilError::Type(format!(
                        "{fname}() got multiple values for argument '{name}'"
                    )));
                }
                slots[i] = Some(Source::Kw(k));
            }
        }
    }
    let missing: Vec<String> = params
        .iter()
        .zip(&slots)
        .take(required)
        .filter(|(_, s)| s.is_none())
        .map(|(p, _)| format!("'{p}'"))
        .collect();
    if !missing.is_empty() {
        let list = match missing.len() {
            1 => missing[0].clone(),
            2 => format!("{} and {}", missing[0], missing[1]),
            m => format!("{}, and {}", missing[..m - 1].join(", "), missing[m - 1]),
        };
        return Err(DateutilError::Type(format!(
            "{fname}() missing {} required positional argument{}: {list}",
            missing.len(),
            if missing.len() == 1 { "" } else { "s" },
        )));
    }
    Ok(slots)
}

/// `"%s(%s, %s)"` of `tzoffset.__repr__`.
pub fn tzoffset_repr(class_name: &str, name_repr: &str, seconds: i64) -> String {
    format!("{class_name}({name_repr}, {seconds})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binds_positional_and_keyword() {
        let r = bind_args("f", &["a", "b"], 2, 1, &["b".to_string()]);
        assert_eq!(r, Ok(vec![Some(Source::Pos(0)), Some(Source::Kw(0))]));
    }

    #[test]
    fn missing_and_extra() {
        let e = bind_args("f", &["a", "b"], 2, 0, &[]);
        assert_eq!(
            e,
            Err(DateutilError::Type(
                "f() missing 2 required positional arguments: 'a' and 'b'".into()
            ))
        );
        let e = bind_args("f", &["a"], 1, 2, &[]);
        assert_eq!(
            e,
            Err(DateutilError::Type(
                "f() takes 1 positional argument but 2 were given".into()
            ))
        );
    }
}

/// The `time` module's view of the local zone (`timezone`, `altzone`, `daylight`, `tzname`).
///
/// The gate environment runs with `TZ` unset and `/etc/localtime` = UTC, where the original
/// reads `timezone == altzone == 0`, `daylight == 0` and `tzname == ('UTC', 'UTC')`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalZone {
    /// `time.timezone`, seconds west of UTC.
    pub timezone: i64,
    /// `time.altzone`, seconds west of UTC during DST.
    pub altzone: i64,
    /// `time.daylight`.
    pub daylight: bool,
    /// `time.tzname`.
    pub tzname: (String, String),
}

impl LocalZone {
    /// The host zone of the gate image: UTC.
    pub fn host() -> Self {
        LocalZone {
            timezone: 0,
            altzone: 0,
            daylight: false,
            tzname: ("UTC".to_string(), "UTC".to_string()),
        }
    }
}

/// Days to add after replacing fields, for `relativedelta(weekday=wd(nth))` applied to a
/// date whose `datetime.weekday()` is `current` (Monday = 0).
pub fn weekday_jump_days(weekday: i64, nth: i64, current: i64) -> i64 {
    let mut jump = (nth.abs() - 1) * 7;
    if nth > 0 {
        jump += (7 - current + weekday).rem_euclid(7);
    } else {
        jump += (current - weekday).rem_euclid(7);
        jump = -jump;
    }
    jump
}

/// The private default DST start/end rule of `tzrange`: replace `month`/`day`, add `hours`,
/// then move to the `nth` Sunday. Returns the final (year, month, day, extra_hours, jump) pieces.
pub fn clamp_day(year: i32, month: u32, day: u32) -> u32 {
    day.min(crate::types::days_in_month(year, month))
}
