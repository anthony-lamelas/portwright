# Conformance report: tomli

**Experimental, unofficial Rust port. Not affiliated with or endorsed by the original authors, and not actively maintained.**

- **Original:** https://github.com/hukkin/tomli at commit `a2a578949199336ebc3884eeba4aede87da41ef2`

- **Result:** matched on what was tested


This report shows the port matched the original on the inputs tested. It doesn't prove the two are equivalent.

## Gates
| Gate | Result | Detail |
| --- | --- | --- |
| canaries | pass | caught 141/147 planted bugs (96%, minimum 85%) |
| cleanup | pass | Rust lines went from 1672 to 1675 (5% growth allowed) |
| coverage | pass | checks reach 99.5% of the original (minimum 80%) |
| differential_py3.13 | pass | Python 3.13: no differences for all APIs across 26603 calls |
| domain_review | pass | 9 gaps accepted by the arbiter, with 3 rulings; see the report |
| drop_in | pass | 2 dependents, 896 tests: none fails with the port that passed with the original |
| fuzz | pass | no crashes in 1 targets, 120s each |
| holdout_tests | pass | 17/17 upstream tests pass |
| main_build | pass | the Python package builds |
| main_differential | pass | no differences for all APIs across 26603 calls |
| main_integrity | pass | no integrity problems |
| main_license | pass | credit is present and all dependency licenses are allowed |
| main_rust_quality | pass | rustfmt, Clippy, and Rust tests pass |
| main_upstream_tests | pass | 14/14 upstream tests pass |
| performance-1 | FAIL | 1 faster, 5 slower (noise threshold 5%) |
| plain_replay | pass | 100 sampled calls match outside the comparison |
| rust_coverage | pass | checks reach 98.5% of Rust lines and 100.0% of functions |
| rust_mutation | pass | checks caught 34/39 Rust mutants (87%, minimum 60%); 1 not viable |
| self_comparison | pass | no differences across 26344 calls to 3 APIs |
| self_comparison_after_final_review | pass | no differences across 26603 calls to 3 APIs |
| self_comparison_after_review | pass | no differences across 26576 calls to 3 APIs |
| upstream_baseline | pass | 17/17 upstream tests pass |

## Bugs the checks didn't catch
Planted bugs that went unnoticed are blind spots in this report.

**In copies of the Python:**
- `tomli/_parser.py:9`: change string
- `tomli/_parser.py:25`: flip boolean
- `tomli/_parser.py:69`: change string
- `tomli/_parser.py:312`: change string
- `tomli/_parser.py:321`: change string
- `tomli/_parser.py:563`: flip boolean

**In the Rust:**
- `crates/tomli-port-core/src/parser.rs:960` in `Parser<'_, H>::match_number`: *
- `crates/tomli-port-core/src/parser.rs:945` in `Parser<'_, H>::match_number`: *=
- `crates/tomli-port-core/src/parser.rs:821` in `Parser<'_, H>::parse_value_inner`: 
- `crates/tomli-port-py/src/api.rs:41` in `parse_f64`: 
- `crates/tomli-port-core/src/parser.rs:693` in `Parser<'_, H>::parse_basic_str_escape`: *=

## Upstream tests
3 test functions were held back from agents and run only by the harness.

**Failing tests that use private internals or mocks** (reported, not blocking):
None.

## Approved differences
None.

## Decisions made during the run
The arbiter (an agent) or the harness made these where runs used to stop for a person (#102), each with its reason. Agents followed them; a person can reverse any with `portwright.cli approve --remove`, `decide`, and `--redo`.

- [domain review] rule: Caller objects in load/loads: load() must call fp.read() then .decode() via Python attribute lookup (any object with decode returning str; real bytes.decode() is strict UTF-8, BOM kept) and propagate caller/UnicodeDecodeError exceptions; loads() must call __s.replace('\r\n','\n') via attribute lookup and parse its result, converting AttributeError/TypeError to the library's TypeError 'Expected str object, not <type qualname>'. parse_float is called per float with the matched str, its result kept as-is, isinstance dict/list (subclasses too) -> ValueError 'parse_float must not return dicts or lists'; 'parse_float is float' keeps the fast default path, which must equal CPython float(str).. Why: Match the original's observable use of caller objects. Rejected: Accepting only bytes/str/float callables; rejected as unfaithful.
- [domain review] rule: Values and containers: loads() returns real Python dict/list/int/float/str/datetime.date/time/datetime/timezone objects. Strings, comments and keys must accept any Python str including lone surrogates (do not require valid Rust String; work on code points or PyString data). Date/time validation must match datetime constructors (month lengths, leap years, year 1..9999, 24:00 invalid, offsets); failure raises TOMLDecodeError('Invalid date or datetime') with __cause__ a ValueError carrying CPython's message text; equal offsets should reuse the same timezone object as the original's lru_cache. Fractions beyond 6 digits are truncated. Decimal int literals over 4300 digits raise plain ValueError with CPython's message; other bases are unlimited.. Why: Faithful types and validation per original. Rejected: Rust-native date types or String-only strings; rejected.
- [domain review] rule: Error message text: any {key} tuple or !r of a character/string in messages must use exact Python repr (quote choice, escapes, \x/\u/\U for non-printable per CPython's Unicode printable table, surrogates, 1-tuple trailing comma). TOMLDecodeError must be a real ValueError subclass with msg/doc/pos/lineno/colno, the original's legacy-argument DeprecationWarning issued via Python warnings (stacklevel as original), and str.count/rindex semantics for odd pos (including rindex ValueError for negative pos). Recursion: nest level >400 and key parts >1000 raise the library's RecursionError as the original; no dependence on actual CPython stack.. Why: Messages and exception shape are observable by callers and tests. Rejected: Approximate repr; rejected.
- [domain review] accept_domain. Why: No gap needs a person before porting: all are covered by the default rulings plus the rulings above (match the original, call caller objects via Python, exact repr, lone surrogates supported). Rejected: Hold; not warranted since nothing is security-critical or unmatchable.
- [harness] grant `crates/tomli-port-py/src/lib.rs`. Why: routine, as two attempts asked; every change still passes every gate.

## Rulings by a person
Agents had to follow these. Some accept differences that the list above doesn't show.

- Benchmarks (checks/benchmarks.json) must measure loads() on realistic whole TOML documents, because speed on real files is this port's main value. Include: (1) tomli's own pyproject.toml verbatim; (2) two or three other realistic pyproject.toml files of the kind popular projects ship ([build-system], [project] with dependency arrays, optional-dependencies, urls and scripts tables, and [tool.*] sections such as pytest, mypy, ruff, coverage and setuptools_scm with nested tables, inline tables, arrays of strings, comments and multi-line strings); (3) a mixed document using every value type (basic and literal strings with escapes and Unicode, multi-line strings, integers in all bases, floats including inf/nan, offset/local datetimes, dates and times, nested arrays, inline tables, arrays of tables, dotted keys); (4) one large generated document of at least 100 KB (for example hundreds of [[package]] array-of-tables entries like a lock file, each with strings, version numbers, integers, floats, dates, arrays and inline tables), written inline as one string argument. At most two benchmarks may be small snippets.

## Default rulings
Every run applies these unless a person ruled otherwise, so some differences they allow aren't listed above.

- Unicode digits and whitespace: match the original. `\d`, `\s`, `int()`, `float()` and `Decimal()` accept what CPython accepts in str patterns and conversions, including non-ASCII digits and mixed scripts.
- Case folding: match the original. `re.IGNORECASE`, `str.lower()` and friends use CPython's Unicode rules, so `'ſ'` matches `'s'` and `'ı'`/`'İ'` match `'i'` where CPython says so.
- Integers over 4,300 digits: match CPython's default `sys.int_info.default_max_str_digits` only. Converting a longer number between str and int raises `ValueError` with CPython's message; ignore limits a process changed with `sys.set_int_max_str_digits` or `PYTHONINTMAXSTRDIGITS`.
- Floats and decimals: match the original under the default `decimal` context only (28 digits, `ROUND_HALF_EVEN`). Float overflow gives `inf` where CPython's does, and float sums keep the original's order. Ignore a caller-changed decimal context.
- Recursion: match CPython's default recursion limit (1000) only; ignore `sys.setrecursionlimit`.
- Input of the wrong type: raise the exception type the original raises. Match its message too when it is the library's own text; when it comes from CPython's internals (a `re` function given bytes, `len()` of an int), match CPython's message for the same call.
- Callers' objects: when the original calls a caller object's `__eq__`, `__hash__`, `__str__` or `__repr__`, the port must call it for the same purpose and propagate what it raises, but the number of calls may differ.
- The environment: match the original as it runs in the gate image (TZ unset, `/etc/localtime` is UTC, the image's `/usr/share/zoneinfo` and `tzdata` package, the C.UTF-8 locale, glibc). Read files, environment variables, the time zone database and the system clock the way the original does; don't bundle data of your own in their place. Behavior on other hosts, zones, locales or platforms isn't compared.
- Time and memory: differences caused only by the clock moving between calls, or by when the garbage collector clears a weak cache, aren't differences. Match what callers can observe: hashability, pickling round trips, and a cached object's identity while a caller holds it.
- Process-wide settings a caller changed, such as `calendar.setfirstweekday` or `warnings.filterwarnings`, are ignored like the decimal context: match the defaults. Issue warnings through Python's `warnings` module, with the original's categories and text, so filters and `-W error` behave the same.
- Callers' objects in general (callables, mappings, file-like objects, subclasses of the library's classes or of built-in types): call them for the same purposes as the original and keep the result types it returns. If matching one turns out to be impossible, propose a difference; don't refuse such objects silently.

## Domain gaps accepted
A reviewer found these inputs reach behavior outside the library's own code before the checks were written, and a person or the arbiter let the run go on with them:

- `load` with `fp object of any type whose read() returns any object with a .decode() method returning str (not only bytes); bytes decoded with strict UTF-8`: caller's read()/decode() and CPython's UnicodeDecodeError text/attrs (e.g. "'utf-8' codec can't decode byte 0xff in position 0: invalid start byte"); non-bytes lacking decode -> TypeError via AttributeError swallow (also hides AttributeError raised inside caller's decode)
- `loads` with `str subclass or any object with a replace(str,str) method (e.g. class with replace returning 'z=3')`: caller's __s.replace('\r\n','\n') is run; its return value is parsed as the document; AttributeError/TypeError raised inside it are converted to TypeError 'Expected str object, not ...' with type(__s).__qualname__
- `loads/load` with `parse_float callable`: caller's callable invoked with the matched str (numbers and inf/nan/+inf/-nan text); any return type allowed (Decimal, str, ...) except dict/list (isinstance check, subclasses included -> ValueError 'parse_float must not return dicts or lists'); its exceptions propagate; parse_float is float is identity-checked
- `loads` with `numbers: integer literals of >4300 digits; hex/oct/bin with underscores`: int(str,0) on CPython raises ValueError 'Exceeds the limit (4300 digits) for integer string conversion: value has N digits; use sys.set_int_max_str_digits() to increase the limit' (plain ValueError, not TOMLDecodeError); non-decimal bases are unlimited; float() of long digit strings has no limit
- `loads` with `dates/datetimes: 2024-02-30, 0000-01-01, 2023-02-29, 24:00 etc., offsets +23:59, fractions >6 digits truncated`: Python datetime/date/time constructors validate (leap years, year>=1) and produce datetime.datetime/date/time/timezone objects; the ValueError is wrapped in TOMLDecodeError('Invalid date or datetime') with __cause__ set to CPython's ValueError ('day is out of range for month' etc.); timezone objects cached via lru_cache (identity shared)
- `loads` with `error messages containing {key} tuple and !r of characters/strings: 'Cannot declare ('a', 'b') twice', "Found invalid character '\x00'", "Illegal character '\x7f'", "Expected \"'\""`: CPython repr() of tuple of str and of str: quote choice (' vs \"), escapes, \x/\u/\U for non-printable per Unicode database, lone surrogates (\ud800)
- `TOMLDecodeError` with `TOMLDecodeError(msg, doc, pos) with non-str/int args, extra args, defaults, bool/float pos, negative or oversize pos; subclasses`: warnings.warn DeprecationWarning (stacklevel=2) text, falls back to ValueError args; lineno/colno from doc.count/rindex (negative pos gives rindex ValueError 'substring not found' or odd colno); isinstance(pos,int) accepts bool/int subclasses; exception pickling/args behaviour of ValueError
- `loads` with `parsed result container types`: returns plain dict/list with insertion-ordered keys; strings may contain lone surrogates via \\ud800? (rejected: not scalar) but raw lone surrogates in input str are accepted in strings/comments; duplicate-key checks use Python str hashing/equality; set iteration in Flags.finalize_pending is hash-order dependent but idempotent (no observable effect)
- `loads` with `deeply nested arrays/inline tables and keys with >1000 parts`: RecursionError raised by library when nest_lvl>400 (message own) or key parts > sys.getrecursionlimit() at import (1000); pure-Python recursion could raise CPython's own 'maximum recursion depth exceeded' earlier for deep nesting under 400 only if stack is already deep; also deep nested results make dict/list repr/eq recursive (caller side)

## Differences agents proposed (not approved unless listed above)
None.

## Likely bugs in the original
The port reproduces these on purpose.

None reported.

## Speed through Python
Median nanoseconds per call on one machine. Below 1.00x means the port is slower.

| Benchmark | Original | Port | Speedup |
| --- | --- | --- | --- |
| lock_file_large | 123,469,887 | 20,132,351 | 6.13x |
| mixed_all_types | 379,412 | 49,049 | 7.74x |
| requests_like_pyproject | 266,238 | 40,820 | 6.52x |
| ruff_mypy_pyproject | 332,464 | 54,530 | 6.10x |
| tiny_kv | 13,779 | 1,748 | 7.88x |
| tomli_pyproject | 220,364 | 31,632 | 6.97x |

## Final design review (advisory, by a reviewer agent)
*This review's behavior findings were turned into checks, and the port already passed them. The checks reproduced none of the findings below, so any that are real still stand.*

# Rust review: tomli port (`tomli-port-core`, `tomli-port-py`)

Assumed: library (core crate) plus PyO3 binding. About 1.8k lines: `parser.rs` (1140), `types.rs`, `api.rs`, `decode_error.rs`. Edition 2021.
`cargo clippy` could not run (the sandbox denied writes to `/work/target*`), and I did not run tests. This is a read-through plus a grep for panics and casts. I found no behavior difference that I confirmed by running both versions, so I report none.

Verdict: the layering is good and I found no reachable panics or unsafe code. The main concern is speed, which the person running this said is the port's main value. I did not measure it.

## Must fix
None found by reading. Both crates use `#![forbid(unsafe_code)]`, and the greps for `unwrap`, `expect` and indexing turned up nothing alarming on input paths.

## Should fix
### 1. Per-string and per-document conversion cost (`api.rs:71-99`)
- `code_points` encodes the whole document through a Python call, `s.encode("utf-32-le", "surrogatepass")`. That allocates a byte buffer, then a `Vec<u32>`.
- `text_to_py` builds a Rust `String` for every key and value. Surrogate-containing text takes a `PyBytes` plus `decode` round trip.
- Every key is stored as `Vec<u32>` (4 bytes per char). It is cloned on table insertion in `parser.rs:70-72,112,138,445-483,637`.
- Fix: keep the fast path for valid text. Use a PyO3 UTF-8 read (`PyString::to_str`) and fall back to the surrogatepass path only on error. Return a `Cow`/`&str` where possible.
- Better: make the parser generic over a char slice or `&str` plus byte offsets. Convert positions to code points only when building errors.
- Time `lock_file_large` (818 KB) against CPython tomli before deciding how much of this to do.

### 2. Header key clones (`parser.rs:445,449,479`)
`header.to_vec()` and `Key` clones are made per header or per key-value. On a lock file with hundreds of `[[package]]` tables, the key `Vec`s are copied repeatedly. Use `Rc<[u32]>`/`Arc<[u32]>` keys or borrow slices from the source.

### 3. `parse_f64` hides failure (`api.rs:33-50`)
`body.parse::<f64>().unwrap_or(f64::NAN)` turns any parse failure into NaN silently. The tokenizer should guarantee valid input, but this is a quiet fallback. Replace it with a `debug_assert!` or a returned error. It also builds a `String` per float even when there are no underscores, so use `Cow` and skip the allocation when no `_` is present.

### 4. Public-API polish on the core crate (`types.rs`)
- `ParseError` has public fields and `#[non_exhaustive]`, but no `Display` or `std::error::Error` impl (C-GOOD-ERR). Add them, using `thiserror`, which is approved. `Failure<E>` needs the same.
- `Value::Custom(usize)` is a host handle leaking into the core API. It is deliberate, but it is a stringly-typed "magic index". Document it, or make `Value` generic over a host type `V`.
- `Value::BigInt { digits: String, radix: u32 }` carries unparsed digits. `num-bigint` is approved and would let the core own the conversion. Today the binding re-parses.
- `Temporal`'s `DateTime` variant has 10 fields. Consider a `Date` struct and a `Time` struct reused inside `DateTime` (reduces duplication).

## Consider
### 5. `make_int` (`parser.rs:1098-1139`)
- `c.to_digit(radix).unwrap_or(0)` would hide a bug if the tokenizer ever let a bad digit through. Prefer an explicit error or `debug_assert`.
- `(a as i128).wrapping_neg() as i64` is correct for `i64::MIN`, but the casts are hard to audit. `i64::try_from(-(a as i128))` is clearer.
- `overflow-checks = true` in the release profile (workspace `Cargo.toml`) is a good defensive choice. Note that it costs some speed.

### 6. Narrowing casts (`parser.rs:1043,1073`)
`year as i32`, `month as u8` and `day as u8` are safe because the values were range-checked before the cast. A short comment or `try_from` would make that obvious.

### 7. Hand-coded magic code points (`parser.rs:1052-1062`)
Literals like `0x54 | 0x74 | 0x20` and `0x5a | 0x7a` are used next to a `ch('-')` helper. Use `ch('T')` and similar, or named constants, for readability.

### 8. Single 1140-line `parser.rs`
It is cohesive, but split it into `scan` (tokenizer helpers), `datetime`, `number` and `flags` modules. `lib.rs` is frozen, but submodules are allowed.

### 9. Lints
There is no `[lints]` table. Enabling `clippy::pedantic` (selectively), `missing_docs` on the core, and `clippy::cast_possible_truncation` would flag items 3, 5 and 6 mechanically. The BeautifulRust config is an option.

### 10. Benchmarks (`/work/checks/benchmarks.json`)
- All six `loads()` benchmarks use whole documents, as the person required.
- There is one small snippet (`tiny_kv`), within the allowed two.
- `lock_file_large` is 818 KB, above the 100 KB minimum.
- I did not confirm that `tomli_pyproject` is tomli's pyproject.toml verbatim. Its name and first lines look right, but note that `version = "2.3.0"` does not match the `2.5.0` that the notes give for `__version__`.

## What's already good
- Layering is clean. The core has no Python types and is generic over a `FloatHost` trait. The binding owns the callbacks, the datetime construction, the error conversion and the timezone cache (a `PyOnceLock` dict, matching `lru_cache` reuse).
- `forbid(unsafe_code)` in both crates, and error-position logic works on code points. That supports lone surrogates faithfully instead of requiring valid `String`.
- `#[non_exhaustive]` on the public enums and error struct, and nesting and key-part limits implemented as counters instead of relying on the real stack, which avoids overflow on hostile input.
- No sign of gaming (no input-specific cases) in the parts I read. `make_int` implements the 4300-digit limit and the `i64`/`BigInt` split generically.


## Optimization changes rejected by the harness
- performance-1: 1 faster, 5 slower (noise threshold 5%)

## Usage
Cost is Claude Code's client-side estimate of the API-equivalent price, not a bill.

| Role | Sessions | Output tokens | Estimated cost |
| --- | --- | --- | --- |
| arbiter | 1 | 1,572 | $0.06 |
| cleanup | 1 | 938 | $0.08 |
| debugger | 2 | 20,006 | $0.66 |
| domain_reviewer | 1 | 5,082 | $0.16 |
| performance | 4 | 6,708 | $0.35 |
| planner | 1 | 6,140 | $0.19 |
| porter | 2 | 58,165 | $1.18 |
| reviewer | 2 | 10,659 | $0.45 |
| test_writer | 6 | 42,099 | $1.04 |

**Total estimate:** $4.16
