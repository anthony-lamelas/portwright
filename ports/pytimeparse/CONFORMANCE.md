# Conformance report: pytimeparse

**Experimental, unofficial Rust port. Not affiliated with or endorsed by the original authors, and not actively maintained.**

- **Original:** https://github.com/wroberts/pytimeparse at commit `549b3ace169a9d5434e9efc34565e02bd79b042f`

- **Result:** matched on what was tested


This report shows the port matched the original on the inputs tested. It doesn't prove the two are equivalent.

## Re-checked since this report (by hand, not a new run)

- **Re-gated with the gates of 2026-11-29** (`tools/recheck.py`: integrity, Rust quality, license, build and the differential, now with the public-names comparison and the subclass and round-trip probes, harness issues #93 and #101; CPython 3.12.14, seed 20261101, 150 examples). Integrity, Rust quality, license and build pass, and every call matches. Five module constants of `timeparse` are missing: `COMPILED_SIGN`, `COMPILED_TIMEFORMATS`, `MULTIPLIERS`, `OPT` and `OPTSEP` (the compiled patterns and helpers the original builds its regexes from). None approved.

## Gates
| Gate | Result | Detail |
| --- | --- | --- |
| canaries | pass | caught 111/126 planted bugs (88%, minimum 85%) |
| cleanup | pass | Rust lines went from 494 to 500 (5% growth allowed) |
| coverage | pass | checks reach 94.2% of the original (minimum 80%) |
| domain_review | FAIL | 7 inputs reach behavior outside the library's own code, in timeparse |
| fuzz | pass | no crashes in 2 targets, 120s each |
| holdout_tests | pass | 60/60 upstream tests pass |
| main_build | pass | the Python package builds |
| main_differential | pass | no differences for all APIs across 33716 calls; 6 not compared because the original timed out or crashed |
| main_integrity | pass | no integrity problems |
| main_license | pass | credit is present and all dependency licenses are allowed |
| main_rust_quality | pass | rustfmt, Clippy, and Rust tests pass |
| main_upstream_tests | pass | 47/47 upstream tests pass |
| performance-1 | pass | 5 faster, 0 slower (noise threshold 5%) |
| performance-2 | pass | 5 faster, 0 slower (noise threshold 5%) |
| performance-3 | FAIL | the agent changed nothing |
| rust_coverage | pass | checks reach 98.5% of Rust lines and 100.0% of functions |
| rust_mutation | pass | checks caught 33/35 Rust mutants (94%, minimum 60%); 5 not viable |
| self_comparison | pass | no differences across 14783 calls to 2 APIs |
| self_comparison_after_final_review | pass | no differences across 33715 calls to 2 APIs; 6 calls not compared because the original timed out or crashed |
| self_comparison_after_review | pass | no differences across 16733 calls to 2 APIs |
| upstream_baseline | pass | 60/60 upstream tests pass |

## Bugs the checks didn't catch
Planted bugs that went unnoticed are blind spots in this report.

**In copies of the Python:**
- `pytimeparse/__init__.py:20`: change string
- `pytimeparse/__init__.py:22`: swap operator Mod
- `pytimeparse/__init__.py:22`: change string
- `pytimeparse/__init__.py:17`: change string
- `pytimeparse/timeparse.py:218`: return None
- `pytimeparse/timeparse.py:125`: change string
- `pytimeparse/timeparse.py:111`: swap comparison Is
- `pytimeparse/timeparse.py:112`: swap comparison Is
- `pytimeparse/timeparse.py:113`: swap comparison Is
- `pytimeparse/timeparse.py:111`: change string
- `pytimeparse/timeparse.py:112`: change string
- `pytimeparse/timeparse.py:113`: change string
- `pytimeparse/timeparse.py:111`: change string
- `pytimeparse/timeparse.py:112`: change string
- `pytimeparse/timeparse.py:113`: change string

**In the Rust:**
- `crates/pytimeparse-port-core/src/parse.rs:213` in `Dec::rounded`: *=
- `crates/pytimeparse-port-core/src/parse.rs:212` in `Dec::rounded`: %=

## Upstream tests
13 test functions were held back from agents and run only by the harness.

**Failing tests that use private internals or mocks** (reported, not blocking):
None.

## Approved differences
None.

## Rulings by a person
Agents had to follow these. Some accept differences that the list above doesn't show.

- Unicode digits: match the original. \d, int(), float() and Decimal() accept any Unicode decimal digit (e.g. '١٢ s' parses to 12), including mixed scripts.
- Unicode whitespace: match the original. \s matches every character CPython's re treats as whitespace in str patterns.
- Case folding: match the original. re.IGNORECASE uses CPython's Unicode case folding, so 'ſ' matches 's' and 'ı' and 'İ' match 'i' (e.g. '1 mın' parses to 60).
- Numbers over 4300 digits: match CPython's default int max str digits (4300) only. A longer number raises ValueError, which pytimeparse turns into None; exactly 4300 digits returns the int. Ignore limits changed with sys.set_int_max_str_digits or PYTHONINTMAXSTRDIGITS.
- Float overflow and Decimal rounding: match the original under the default decimal context only (28 digits, ROUND_HALF_EVEN). Float overflow gives inf, the int-with-fraction path rounds like Decimal's default context, and float sums keep the original's order. Ignore a caller-changed decimal context.
- Non-str input: match the exception type CPython raises (TypeError from re), not its message text. For granularity, match the result for str and None; how often a caller object's __eq__ is called may differ.
- Granted: you may now change crates/pytimeparse-port-core/src/lib.rs, crates/pytimeparse-port-py/src/lib.rs. Expose the upstream pattern constants (SIGN, WEEKS, DAYS, HOURS, MINS, SECS, SEPARATORS, SECCLOCK, MINCLOCK, HOURCLOCK, DAYCLOCK, TIMEFORMATS) on pytimeparse.timeparse for the upstream tests; the TypeError message may also gain ", got '<type>'".

## Domain gaps a person accepted
A reviewer found these inputs reach behavior outside the library's own code before the checks were written, and a person let the run go on with them:

- `timeparse` with `'١:٢٣', '1.5٣s', '1٠s' (non-ASCII Unicode decimal digits)`: Python re \d/[\d.] Unicode Nd class, str.isdigit, int(), Decimal(), float() all accept any Unicode decimal digit
- `timeparse` with `'1\xa0m', '1\u2003min', '1\x1c s', '1\x85s'`: re \s Unicode whitespace set (incl. \x1c-\x1f, \x85, NBSP, U+2003)
- `timeparse` with `'1ſ' (long s -> 1), '1 mın' (dotless i -> 60)`: re.IGNORECASE with Unicode simple case folding: ſ~s, ı~i, K(Kelvin)~k etc.
- `timeparse` with `'9'*400+'.5s' -> inf; '9'*5000+'s' -> None (int digit limit 4300 -> ValueError swallowed)`: float() overflow to inf, int() max-str-digits limit (sys.int_info / PYTHONINTMAXSTRDIGITS env), Decimal arbitrary precision
- `timeparse` with `float results like '1.5s', '1'*30+'.5s'`: float() and float sum/multiply rounding, repr of float
- `timeparse` with `non-str sval: None, b'1s', 5, list, str subclass`: re.match TypeError text ('expected string or bytes-like object, got ...', 'cannot use a string pattern on a bytes-like object'); str subclasses accepted
- `timeparse` with `granularity=None/other non-str/any value`: only compared == 'minutes'; caller's __eq__ would run for arbitrary objects

## Differences agents proposed (not approved unless listed above)
None.

## Likely bugs in the original
The port reproduces these on purpose.

None reported.

## Speed through Python
Median nanoseconds per call on one machine. Below 1.00x means the port is slower.

| Benchmark | Original | Port | Speedup |
| --- | --- | --- | --- |
| clock | 5,064 | 2,379 | 2.13x |
| decimal | 3,341 | 3,547 | 0.94x |
| full | 6,203 | 5,353 | 1.16x |
| invalid | 1,767 | 1,064 | 1.66x |
| minutes_gran | 3,566 | 1,872 | 1.90x |
| simple | 3,376 | 2,166 | 1.56x |

## Final design review (advisory, by a reviewer agent)
*This review was written before its fix round. New checks reproduced these differences, and the fix round fixed all of them: `parse outcome.args.v[0].v`. A finding below that none of these covers wasn't reproduced and may still stand.*

# Review: pytimeparse-port (core `parse.rs`, PyO3 `lib.rs`)

Library core plus a thin PyO3 binding; edition 2021. The core has no panics on untrusted input I could find, it forbids `unsafe`, and it keeps the CPython-shaped parts (regex semantics, Decimal rounding, float sum order) in small helpers. I found no gaming and no hard-coded answers. I ran `cargo clippy --offline -W clippy::pedantic`. The two port crates give only about 4 groups of style warnings, and most of the warning count comes from vendor `pc_re`, which I did not review. I did not run the tests.
I did not check behavior against upstream, so these are code-quality findings only.

## Must fix
None.

## Should fix
1. **A failed pattern build looks like "no match"** (`parse.rs:79-98, 354-356`). `build()` uses `.ok()?` and `parse_with` then returns `Ok(None)` for every input. If the pattern strings or `pc_re` ever regress, the library quietly returns `None` for all inputs, and tests that expect `None` would still pass. Fix: `OnceLock<Result<Compiled, CompileError>>` and `expect` with a clear message at first use, or a `debug_assert!`. These patterns are constants, so a compile failure is a bug. Panicking on it is acceptable, or return an error type.
2. **The core API is shaped around Python's `__eq__`** (`parse.rs:339-352`). `parse_with<E>(…, FnMut() -> Result<bool,E>)` exists only so the binding can call `granularity == "minutes"` lazily, once per matching format. That is Python-specific behavior inside the core, and `Granularity` is already there. The person ruled that the `__eq__` call count may differ. Suggestion: the binding evaluates `is_minutes` once up front and calls `parse(&cps, Granularity)`. Make `parse_with` private or delete it. This also removes the `Infallible` workaround at line 340.
3. **Thin test coverage** (`parse.rs:398-425`). There is one test with 4 asserts. The risky code has no direct tests: `Dec::rounded` (28-digit half-even, carry past 28 digits), `float_sum` compensation, the 4300-digit cutoff (4300 ok, 4301 gives `None`), `collapse_spaces`, and Unicode digits or whitespace. Add table tests for these. Add a proptest that compares the output with and without `collapse_spaces`, since the safety of that optimization rests on a doc comment.
4. **`Mdict` is `Vec<(&str, Option<Vec<u32>>)>` with linear `get`/`set`/`take`** (`parse.rs:100-143`). This is stringly-typed and imitates a Python dict. A small struct or enum-keyed array (`Field::{Weeks,Days,Hours,Mins,Secs}`) would remove the string comparisons, the `multiplier(k)?` lookups that can fail, and the `push` branch in `set`. It also makes the `Option` returned by `multiplier` unnecessary.

## Consider
5. **Allocation per call** (`parse.rs:150, 189-198, 322, 383`). `collapse_spaces` copies the text into an `Arc<[u32]>` on every call, even if there is nothing to collapse (use `Cow` and skip the copy). Each field then goes through `ascii()` into a `String`, and `Dec::parse` does `format!` again. `Dec::rounded` calls `coef.to_string()` after every operation just to count digits (use `coef.bits()` as a cheap pre-check, or `to_str_radix`). None of this matters for short strings, but the 4300-digit path pays for it. `m.group_text(0).unwrap_or_default()` copies the whole match just to test for whitespace; ask for the span instead.
6. **Public API polish** (`types.rs`, `lib.rs`). `Seconds` and `Granularity` are public enums with no `#[non_exhaustive]`. Doc the `timeformats()` return and the pub constants (clippy `missing_docs`). Add `# Errors` to `parse_with`, or remove it (see 2). `timeformats()` rebuilds 5 `String`s on each call, and `build()` calls it once, which is fine. Plain `pub const`s are exposed only for the binding, so a doc comment should say so. `types.rs` is marked frozen, so changing it needs a shared_change request.
7. **Small idioms.** `parse.rs:191-194`: `s.split_once('.').unwrap_or((s.as_str(), ""))`. `parse.rs:213`: `q.bit(0)` or `q.is_odd()`, not `% 2 == BigUint::from(1)`. `parse.rs:176`: `BigUint::pow(u32)` lets an enormous `n` fail through `try_from`, which is safe. Replace the `i32` `sign` with `bool` or `Sign`. The `BigInt::from(2)` for IGNORECASE flags (`parse.rs:84`) is a magic number; name it. `float_sum`: say in the comment which CPython version's algorithm it copies (3.12 compensated sum; 3.11 and earlier are plain addition).
8. **Binding** (`py/lib.rs`). It is properly thin: it decodes `str` to code points (with the surrogatepass fallback), builds the `TypeError`, and converts the result. `code_points` collects a `Vec<u32>` in the fast path; that is fine. `is_minutes` swallows a lone-surrogate `str` as "not minutes", which is correct because it cannot equal "minutes". Error-message text now includes the type, as allowed.

## What's already good
- Core and binding are separated with no Python types in the core. `forbid(unsafe_code)` is on in both crates, and `overflow-checks = true` in release is a sensible choice for a port of an arbitrary-precision language.
- Every numeric edge path (int limit, Decimal context, float sum order, inf) is a named helper that returns `Option` instead of panicking or using `unwrap`.
- Regexes are compiled once in a `OnceLock` and reused. The upstream pattern strings are kept verbatim, so Unicode `\d`, `\s` and case folding come from the CPython-conformant engine and not from hand-written logic.
- Comments explain *why* for the unusual choices (`collapse_spaces`, hand-coded sign match).


## Usage
Cost is Claude Code's client-side estimate of the API-equivalent price, not a bill.

| Role | Sessions | Output tokens | Estimated cost |
| --- | --- | --- | --- |
| cleanup | 1 | 1,194 | $0.08 |
| debugger | 7 | 21,275 | $0.90 |
| domain_reviewer | 1 | 2,736 | $0.09 |
| performance | 3 | 13,804 | $0.48 |
| planner | 1 | 7,138 | $0.24 |
| porter | 2 | 13,928 | $0.39 |
| reviewer | 3 | 14,145 | $0.51 |
| test_writer | 6 | 14,164 | $0.73 |

**Total estimate:** $3.41
