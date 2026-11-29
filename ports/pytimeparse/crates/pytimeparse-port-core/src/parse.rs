//! `timeparse.timeparse`. Owned by the `timeparse` task.

use std::sync::{Arc, OnceLock};

use num_bigint::{BigInt, BigUint};
use pc_re_port_core::api::compile_cached;
use pc_re_port_core::matching::Mode;
use pc_re_port_core::text::cps;
use pc_re_port_core::unicode::{decimal_value, is_space};
use pc_re_port_core::{Match, Pattern, Value};

use crate::{Granularity, Seconds};

pub const WEEKS: &str = r"(?P<weeks>[\d.]+)\s*(?:w|wks?|weeks?)";
pub const DAYS: &str = r"(?P<days>[\d.]+)\s*(?:d|dys?|days?)";
pub const HOURS: &str = r"(?P<hours>[\d.]+)\s*(?:h|hrs?|hours?)";
pub const MINS: &str = r"(?P<mins>[\d.]+)\s*(?:m|(mins?)|(minutes?))";
pub const SECS: &str = r"(?P<secs>[\d.]+)\s*(?:s|secs?|seconds?)";
pub const SEPARATORS: &str = r"[,/]";
pub const SECCLOCK: &str = r":(?P<secs>\d{2}(?:\.\d+)?)";
pub const MINCLOCK: &str = r"(?P<mins>\d{1,2}):(?P<secs>\d{2}(?:\.\d+)?)";
pub const HOURCLOCK: &str = r"(?P<hours>\d+):(?P<mins>\d{2}):(?P<secs>\d{2}(?:\.\d+)?)";
pub const DAYCLOCK: &str =
    r"(?P<days>\d+)[:-](?P<hours>\d{2}):(?P<mins>\d{2}):(?P<secs>\d{2}(?:\.\d+)?)";

const MULTIPLIERS: [(&str, u32); 5] = [
    ("weeks", 604_800),
    ("days", 86_400),
    ("hours", 3_600),
    ("mins", 60),
    ("secs", 1),
];

/// Python's default `sys.get_int_max_str_digits()`.
const MAX_STR_DIGITS: usize = 4300;
/// Default decimal context precision.
const PREC: usize = 28;

fn opt(x: &str) -> String {
    format!("(?:{x})?")
}

fn optsep(x: &str) -> String {
    format!(r"(?:{x}\s*(?:{SEPARATORS}\s*)?)?")
}

struct Format {
    pat: Arc<Pattern>,
    /// Multiplier groups of the pattern as (name, group index), by index.
    groups: Vec<(&'static str, usize)>,
}

struct Compiled {
    formats: Vec<Format>,
}

/// Upstream `SIGN` pattern.
pub const SIGN: &str = r"(?P<sign>[+-])?";

/// Upstream `TIMEFORMATS` pattern strings.
#[must_use]
pub fn timeformats() -> [String; 5] {
    [
        format!(
            r"{}\s*{}\s*{}\s*{}\s*{}",
            optsep(WEEKS),
            optsep(DAYS),
            optsep(HOURS),
            optsep(MINS),
            opt(SECS)
        ),
        MINCLOCK.to_owned(),
        format!(r"{}\s*{}\s*{}", optsep(WEEKS), optsep(DAYS), HOURCLOCK),
        DAYCLOCK.to_owned(),
        SECCLOCK.to_owned(),
    ]
}

fn build() -> Option<Compiled> {
    let formats = timeformats();
    let mut out = Vec::new();
    for f in &formats {
        let pat = cps(&format!(r"\s*{f}\s*$"));
        let pat = compile_cached(&pat, &Value::Int(BigInt::from(2))).ok()?;
        let mut groups: Vec<(&'static str, usize)> = MULTIPLIERS
            .iter()
            .filter_map(|(k, _)| pat.groupindex().get(&cps(k)).map(|&i| (*k, i)))
            .collect();
        groups.sort_unstable_by_key(|&(_, i)| i);
        out.push(Format { pat, groups });
    }
    Some(Compiled { formats: out })
}

fn compiled() -> Option<&'static Compiled> {
    static C: OnceLock<Option<Compiled>> = OnceLock::new();
    C.get_or_init(build).as_ref()
}

type Mdict = Vec<(&'static str, Option<Vec<u32>>)>;

fn mdict_of(m: &Match, groups: &[(&'static str, usize)]) -> Mdict {
    groups.iter().map(|&(k, i)| (k, m.group_text(i))).collect()
}

fn get<'a>(d: &'a Mdict, key: &str) -> Option<&'a Option<Vec<u32>>> {
    d.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
}

fn is_set(d: &Mdict, key: &str) -> bool {
    matches!(get(d, key), Some(Some(_)))
}

fn interpret_as_minutes(sval: &[u32], d: &mut Mdict) {
    let colons = sval.iter().filter(|&&c| c == u32::from(b':')).count();
    if colons == 1
        && !sval.contains(&u32::from(b'.'))
        && !is_set(d, "hours")
        && !is_set(d, "days")
        && !is_set(d, "weeks")
        && is_set(d, "mins")
    {
        let mins = take(d, "mins");
        let secs = take(d, "secs");
        set(d, "hours", mins);
        set(d, "mins", secs);
        d.retain(|(k, _)| *k != "secs");
    }
}

fn take(d: &mut Mdict, key: &str) -> Option<Vec<u32>> {
    d.iter_mut()
        .find(|(k, _)| *k == key)
        .and_then(|(_, v)| v.take())
}

fn set(d: &mut Mdict, key: &'static str, v: Option<Vec<u32>>) {
    if let Some(slot) = d.iter_mut().find(|(k, _)| *k == key) {
        slot.1 = v;
    } else {
        d.push((key, v));
    }
}

fn is_digits(v: &[u32]) -> bool {
    v.iter().all(|&c| decimal_value(c).is_some())
}

/// ASCII form of a `[\d.]+` string.
fn ascii(v: &[u32]) -> Option<String> {
    v.iter()
        .map(|&c| {
            if c == u32::from(b'.') {
                Some('.')
            } else {
                char::from_digit(decimal_value(c)?, 10)
            }
        })
        .collect()
}

/// `int(v, 10)` for digit-only text, with the default digit limit.
fn py_int(v: &[u32]) -> Option<BigUint> {
    if v.len() > MAX_STR_DIGITS {
        return None;
    }
    BigUint::parse_bytes(ascii(v)?.as_bytes(), 10)
}

/// A non-negative `Decimal` under the default context.
struct Dec {
    coef: BigUint,
    exp: i64,
}

fn pow10(n: u64) -> Option<BigUint> {
    Some(BigUint::from(10u8).pow(u32::try_from(n).ok()?))
}

impl Dec {
    fn zero() -> Self {
        Self {
            coef: BigUint::from(0u8),
            exp: 0,
        }
    }

    /// `Decimal(v)`; `None` where it raises `InvalidOperation`.
    fn parse(v: &[u32]) -> Option<Self> {
        let s = ascii(v)?;
        let (int, frac) = match s.split_once('.') {
            Some((i, f)) => (i, f),
            None => (s.as_str(), ""),
        };
        if frac.contains('.') || (int.is_empty() && frac.is_empty()) {
            return None;
        }
        let digits = format!("{int}{frac}");
        Some(Self {
            coef: BigUint::parse_bytes(digits.as_bytes(), 10)?,
            exp: -i64::try_from(frac.len()).ok()?,
        })
    }

    fn rounded(mut self) -> Option<Self> {
        let n = self.coef.to_string().len();
        if n > PREC {
            let k = u64::try_from(n - PREC).ok()?;
            let p = pow10(k)?;
            let q = &self.coef / &p;
            let r = &self.coef % &p;
            let half = pow10(k - 1)? * BigUint::from(5u8);
            let odd = &q % BigUint::from(2u8) == BigUint::from(1u8);
            let up = r > half || (r == half && odd);
            let mut q = if up { q + BigUint::from(1u8) } else { q };
            self.exp += i64::try_from(k).ok()?;
            if q.to_string().len() > PREC {
                q /= BigUint::from(10u8);
                self.exp += 1;
            }
            self.coef = q;
        }
        Some(self)
    }

    fn mul_int(&self, m: u32) -> Option<Self> {
        Self {
            coef: &self.coef * BigUint::from(m),
            exp: self.exp,
        }
        .rounded()
    }

    fn add(&self, o: &Self) -> Option<Self> {
        let exp = self.exp.min(o.exp);
        let a = &self.coef * pow10(u64::try_from(self.exp - exp).ok()?)?;
        let b = &o.coef * pow10(u64::try_from(o.exp - exp).ok()?)?;
        Self { coef: a + b, exp }.rounded()
    }

    /// `int(d)`: truncation toward zero.
    fn to_int(&self) -> Option<BigUint> {
        if self.exp < 0 {
            Some(&self.coef / pow10(u64::try_from(-self.exp).ok()?)?)
        } else {
            Some(&self.coef * pow10(u64::try_from(self.exp).ok()?)?)
        }
    }
}

/// CPython 3.12 `sum()` over floats, starting from int 0 (compensated).
fn float_sum(items: &[f64]) -> f64 {
    let mut result = 0.0_f64;
    let mut c = 0.0_f64;
    for &x in items {
        let t = result + x;
        if result.abs() >= x.abs() {
            c += (result - t) + x;
        } else {
            c += (x - t) + result;
        }
        result = t;
    }
    if c != 0.0 && c.is_finite() {
        result += c;
    }
    result
}

fn multiplier(k: &str) -> Option<u32> {
    MULTIPLIERS.iter().find(|(n, _)| *n == k).map(|&(_, m)| m)
}

fn signed(sign: i32, n: BigUint) -> Seconds {
    let n = BigInt::from(n);
    Seconds::Int(if sign < 0 { -n } else { n })
}

/// One format's numeric evaluation; `None` means ValueError/InvalidOperation.
fn evaluate(sign: i32, d: &Mdict) -> Option<Seconds> {
    let present: Vec<(&'static str, &Vec<u32>)> = d
        .iter()
        .filter_map(|(k, v)| v.as_ref().map(|v| (*k, v)))
        .collect();
    if present.iter().all(|(_, v)| is_digits(v)) {
        let mut total = BigUint::from(0u8);
        for (k, v) in &present {
            total += BigUint::from(multiplier(k)?) * py_int(v)?;
        }
        return Some(signed(sign, total));
    }
    let secs_int = match get(d, "secs") {
        None | Some(None) => true,
        Some(Some(s)) => is_digits(s),
    };
    if secs_int {
        let mut acc = Dec::zero();
        for (k, v) in present.iter().filter(|(k, _)| *k != "secs") {
            let term = Dec::parse(v)?.mul_int(multiplier(k)?)?;
            acc = acc.add(&term)?;
        }
        let mut total = acc.to_int()?;
        if let Some(Some(s)) = get(d, "secs") {
            total += py_int(s)?;
        }
        return Some(signed(sign, total));
    }
    let mut items = Vec::new();
    for (k, v) in &present {
        let f: f64 = ascii(v)?.parse().ok()?;
        items.push(f64::from(multiplier(k)?) * f);
    }
    Some(Seconds::Float(f64::from(sign) * float_sum(&items)))
}

/// Replaces each run of whitespace by one space.
///
/// Whitespace only ever matches the adjacent `\s*` nodes of the format
/// patterns, so the length of a run changes neither whether a format matches
/// nor any captured group; it only makes failing matches explode
/// polynomially in the run length.
fn collapse_spaces(text: &[u32]) -> Arc<[u32]> {
    let mut out = Vec::with_capacity(text.len());
    let mut prev_space = false;
    for &c in text {
        let sp = is_space(c);
        if !(sp && prev_space) {
            out.push(if sp { u32::from(b' ') } else { c });
        }
        prev_space = sp;
    }
    Arc::from(out)
}

/// Parses a time expression (code points of a Python `str`) into seconds.
///
/// Returns `None` where the original returns `None`.
#[must_use]
pub fn parse(sval: &[u32], granularity: Granularity) -> Option<Seconds> {
    let r: Result<_, std::convert::Infallible> =
        parse_with(sval, || Ok(granularity == Granularity::Minutes));
    r.unwrap_or(None)
}

/// Like [`parse`], but `is_minutes` is evaluated lazily, once per matching
/// format, as the original evaluates `granularity == "minutes"`.
///
/// # Errors
/// Propagates the error of `is_minutes`.
pub fn parse_with<E>(
    sval: &[u32],
    mut is_minutes: impl FnMut() -> Result<bool, E>,
) -> Result<Option<Seconds>, E> {
    let Some(c) = compiled() else {
        return Ok(None);
    };
    // Hand-coded `\s*(?P<sign>[+-])?\s*(?P<unsigned>.*)$` (DOTALL, match semantics).
    let mut i = 0;
    while i < sval.len() && is_space(sval[i]) {
        i += 1;
    }
    let mut sign = 1;
    if i < sval.len() && (sval[i] == u32::from(b'+') || sval[i] == u32::from(b'-')) {
        if sval[i] == u32::from(b'-') {
            sign = -1;
        }
        i += 1;
        while i < sval.len() && is_space(sval[i]) {
            i += 1;
        }
    }
    let rest = &sval[i..];
    let unsigned = collapse_spaces(rest);
    let has_colon = unsigned.contains(&u32::from(b':'));
    for (idx, fmt) in c.formats.iter().enumerate() {
        // Every format but the first requires a literal colon.
        if idx > 0 && !has_colon {
            continue;
        }
        let Ok(Some(m)) = Match::run(&fmt.pat, &unsigned, 0, unsigned.len(), Mode::Match) else {
            continue;
        };
        let whole = m.group_text(0).unwrap_or_default();
        if whole.iter().all(|&ch| is_space(ch)) {
            continue;
        }
        let mut d = mdict_of(&m, &fmt.groups);
        if is_minutes()? {
            interpret_as_minutes(&unsigned, &mut d);
        }
        if let Some(r) = evaluate(sign, &d) {
            return Ok(Some(r));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str, g: Granularity) -> Option<Seconds> {
        parse(&cps(s), g)
    }

    #[test]
    fn basics() {
        assert_eq!(
            p("1:24", Granularity::Seconds),
            Some(Seconds::Int(BigInt::from(84)))
        );
        assert_eq!(
            p("1:30", Granularity::Minutes),
            Some(Seconds::Int(BigInt::from(5400)))
        );
        assert_eq!(
            p("1.2 seconds", Granularity::Seconds),
            Some(Seconds::Float(1.2))
        );
        assert_eq!(
            p("- 1.2 minutes", Granularity::Seconds),
            Some(Seconds::Int(BigInt::from(-72)))
        );
    }
}
