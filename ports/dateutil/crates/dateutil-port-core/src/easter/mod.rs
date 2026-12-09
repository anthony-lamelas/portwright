//! Easter computation (Western, Orthodox, Julian) ported from `dateutil.easter`.

use crate::error::{DateutilError, Result};

/// Julian method.
pub const EASTER_JULIAN: i64 = 1;
/// Orthodox method.
pub const EASTER_ORTHODOX: i64 = 2;
/// Western method.
pub const EASTER_WESTERN: i64 = 3;

/// Python's `float // float` and `float % float` for a positive divisor.
fn fdiv(x: f64, w: f64) -> f64 {
    (x / w).floor_py(x, w)
}

trait FloorPy {
    fn floor_py(self, x: f64, w: f64) -> f64;
}

impl FloorPy for f64 {
    fn floor_py(self, x: f64, w: f64) -> f64 {
        let m = fmod(x, w);
        let div = (x - m) / w;
        if div.is_nan() {
            return div;
        }
        let mut div = div;
        if m != 0.0 && (w < 0.0) != (m < 0.0) {
            div -= 1.0;
        }
        let fl = div.floor();
        if div - fl > 0.5 {
            fl + 1.0
        } else {
            fl
        }
    }
}

fn fmod(x: f64, w: f64) -> f64 {
    x % w
}

fn fmodpy(x: f64, w: f64) -> f64 {
    let m = x % w;
    if m != 0.0 && (w < 0.0) != (m < 0.0) {
        m + w
    } else {
        m
    }
}

/// Validate the method as `1 <= method <= 3` was already checked by the caller; returns
/// `(method < 3, method == 2)`.
fn flags(method: f64) -> (bool, bool) {
    (method < 3.0, method == 2.0)
}

/// Check that the resulting year/month/day make a valid `datetime.date`.
fn make_date(year: i128, month: i64, day: i64) -> Result<(i32, u8, u8)> {
    if year > i128::from(i32::MAX) {
        if year > i128::from(i64::MAX) {
            return Err(DateutilError::Overflow(
                "Python int too large to convert to C long".into(),
            ));
        }
        return Err(DateutilError::Overflow(
            "signed integer is greater than maximum".into(),
        ));
    }
    if year < i128::from(i32::MIN) {
        if year < i128::from(i64::MIN) {
            return Err(DateutilError::Overflow(
                "Python int too large to convert to C long".into(),
            ));
        }
        return Err(DateutilError::Overflow(
            "signed integer is less than minimum".into(),
        ));
    }
    if !(1..=9999).contains(&year) {
        return Err(DateutilError::Value(format!("year {year} is out of range")));
    }
    let y = year as i32;
    let (Ok(m), Ok(d)) = (u8::try_from(month), u8::try_from(day)) else {
        return Err(DateutilError::Value("invalid date".into()));
    };
    Ok((y, m, d))
}

/// Easter for an integer year; `method` is any number in `[1, 3]`.
pub fn easter_int(y: i128, method: f64) -> Result<(i32, u8, u8)> {
    let (old, orthodox) = flags(method);
    let g = y.rem_euclid(19);
    let mut e = 0;
    let (i, j);
    if old {
        i = (19 * g + 15).rem_euclid(30);
        j = (y + y.div_euclid(4) + i).rem_euclid(7);
        if orthodox {
            e = 10;
            if y > 1600 {
                let c = y.div_euclid(100) - 16;
                e += c - c.div_euclid(4);
            }
        }
    } else {
        let c = y.div_euclid(100);
        let h = (c - c.div_euclid(4) - (8 * c + 13).div_euclid(25) + 19 * g + 15).rem_euclid(30);
        let q = h.div_euclid(28);
        i = h - q * (1 - q * (29_i128.div_euclid(h + 1)) * ((21 - g).div_euclid(11)));
        j = (y + y.div_euclid(4) + i + 2 - c + c.div_euclid(4)).rem_euclid(7);
    }
    let p = i - j + e;
    let d = 1 + (p + 27 + (p + 6).div_euclid(40)).rem_euclid(31);
    let m = 3 + (p + 26).div_euclid(30);
    make_date(y, m as i64, d as i64)
}

/// Easter for a float year (Python float arithmetic, then `int()` truncation).
pub fn easter_float(y: f64, method: f64) -> Result<(i32, u8, u8)> {
    let (old, orthodox) = flags(method);
    let g = fmodpy(y, 19.0);
    let mut e = 0.0;
    let (i, j);
    if old {
        i = fmodpy(19.0 * g + 15.0, 30.0);
        j = fmodpy(y + fdiv(y, 4.0) + i, 7.0);
        if orthodox {
            e = 10.0;
            if y > 1600.0 {
                let c = fdiv(y, 100.0) - 16.0;
                e = e + c - fdiv(c, 4.0);
            }
        }
    } else {
        let c = fdiv(y, 100.0);
        let h = fmodpy(
            c - fdiv(c, 4.0) - fdiv(8.0 * c + 13.0, 25.0) + 19.0 * g + 15.0,
            30.0,
        );
        let q = fdiv(h, 28.0);
        if h + 1.0 == 0.0 {
            return Err(DateutilError::ZeroDivision(
                "float floor division by zero".into(),
            ));
        }
        i = h - q * (1.0 - q * fdiv(29.0, h + 1.0) * fdiv(21.0 - g, 11.0));
        j = fmodpy(y + fdiv(y, 4.0) + i + 2.0 - c + fdiv(c, 4.0), 7.0);
    }
    let p = i - j + e;
    let d = 1.0 + fmodpy(p + 27.0 + fdiv(p + 6.0, 40.0), 31.0);
    let m = 3.0 + fdiv(p + 26.0, 30.0);
    if y.is_nan() {
        return Err(DateutilError::Value(
            "cannot convert float NaN to integer".into(),
        ));
    }
    if y.is_infinite() {
        return Err(DateutilError::Overflow(
            "cannot convert float infinity to integer".into(),
        ));
    }
    let yt = y.trunc();
    // |yt| beyond i64 range is clamped; make_date maps it to the same overflow message.
    let yi = if yt >= 9.3e18 {
        i128::MAX / 2
    } else if yt <= -9.3e18 {
        i128::MIN / 2
    } else {
        yt as i128
    };
    make_date(yi, m.trunc() as i64, d.trunc() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_dates() {
        assert_eq!(easter_int(2024, 3.0).ok(), Some((2024, 3, 31)));
        assert_eq!(easter_int(2024, 2.0).ok(), Some((2024, 5, 5)));
    }
}
