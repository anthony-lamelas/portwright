# Conformance report: humanize

**Experimental, unofficial Rust port. Not affiliated with or endorsed by the original authors, and not actively maintained.**

- **Original:** https://github.com/python-humanize/humanize at commit `a95004512dde4e8f0269946bb4af754382347441`

- **Result:** matched on what was tested


This report shows the port matched the original on the inputs tested. It doesn't prove the two are equivalent.

## Gates
| Gate | Result | Detail |
| --- | --- | --- |
| canaries | pass | caught 135/149 planted bugs (91%, minimum 85%) |
| cleanup | FAIL | the agent changed nothing |
| coverage | pass | checks reach 96.1% of the original (minimum 80%) |
| differential_py3.13 | pass | Python 3.13: no differences for all APIs across 12323 calls |
| domain_review | pass | 23 gaps accepted by the arbiter, with 6 rulings; see the report |
| drop_in | pass | 2 dependents, 2638 tests: none fails with the port that passed with the original |
| fuzz | pass | no crashes in 4 targets, 120s each |
| holdout_tests | pass | 876/876 upstream tests pass |
| main_build | pass | the Python package builds |
| main_differential | pass | no differences for all APIs across 12323 calls |
| main_integrity | pass | no integrity problems |
| main_license | pass | credit is present and all dependency licenses are allowed |
| main_rust_quality | pass | rustfmt, Clippy, and Rust tests pass |
| main_upstream_tests | pass | 768/768 upstream tests pass |
| performance-1 | pass | 7 faster, 0 slower (noise threshold 5%) |
| performance-2 | FAIL | 3 faster, 4 slower (noise threshold 5%) |
| plain_replay | pass | 85 sampled calls match outside the comparison; 15 that depend on earlier calls skipped |
| rust_coverage | pass | checks reach 79.3% of Rust lines and 74.7% of functions |
| rust_mutation | pass | checks caught 24/38 Rust mutants (63%, minimum 60%); 2 not viable |
| self_comparison | FAIL | changes discarded, because the checks disagree with the original itself: APIs rarely returning normally: GNUTranslations [round trip], NullTranslations [round trip] |
| self_comparison_after_final_review | FAIL | changes discarded, because the checks disagree with the original itself: APIs rarely returning normally: GNUTranslations [round trip], NullTranslations [round trip] |
| self_comparison_after_review | FAIL | changes discarded, because the checks disagree with the original itself: APIs rarely returning normally: GNUTranslations [round trip], NullTranslations [round trip] |
| upstream_baseline | pass | 876/876 upstream tests pass |

## Bugs the checks didn't catch
Planted bugs that went unnoticed are blind spots in this report.

**In copies of the Python:**
- `humanize/__init__.py:7`: change string
- `humanize/__init__.py:10`: change string
- `humanize/number.py:87`: change 0
- `humanize/number.py:512`: return None
- `humanize/number.py:603`: change string
- `humanize/number.py:609`: change string
- `humanize/time.py:18`: negate condition
- `humanize/time.py:247`: change string
- `humanize/time.py:254`: change string
- `humanize/time.py:620`: swap comparison NotIn
- `humanize/time.py:622`: change 1
- `humanize/time.py:630`: change 24
- `humanize/time.py:635`: change 31
- `humanize/time.py:658`: change 2

**In the Rust:**
- `crates/humanize-port-core/src/i18n.rs:592` in `floor_div`: ==
- `crates/humanize-port-core/src/i18n.rs:546` in `Plural::compile`: ==
- `crates/humanize-port-core/src/i18n.rs:120` in `normalize_locale`: 
- `crates/humanize-port-core/src/i18n.rs:736` in `decode`: >
- `crates/humanize-port-py/src/time.rs:974` in `make_unit`: <
- `crates/humanize-port-core/src/i18n.rs:592` in `floor_div`: >
- `crates/humanize-port-py/src/number.rs:492` in `init`: <=
- `crates/humanize-port-core/src/i18n.rs:604` in `modulo`: ==
- `crates/humanize-port-core/src/i18n.rs:586` in `floor_div`: Ok(0)
- `crates/humanize-port-core/src/i18n.rs:557` in `Plural::compile`: -=
- `crates/humanize-port-core/src/i18n.rs:736` in `decode`: <
- `crates/humanize-port-core/src/i18n.rs:604` in `modulo`: ==
- `crates/humanize-port-core/src/number.rs:25` in `scientific_from_exp_format`: Some("xyzzy".into())
- `crates/humanize-port-py/src/time.rs:117` in `date_and_delta`: true

## Upstream tests
10 test functions were held back from agents and run only by the harness.

**Failing tests that use private internals or mocks** (reported, not blocking):
None.

## Approved differences
None.

## Held for a person
The arbiter judged these too important to decide itself. Nothing was approved for them; the run went on with everything else.

- [task i18n] approved_imports: gettext, threading, importlib.resources: Changing the integrity gate's approved Python imports is not an action available to the arbiter. The earlier i18n ruling requires CPython gettext, threading.local and importlib.resources from the bindings, so a person must decide whether to widen approved_imports. Agents should find another way if possible, e.g. importing through PyO3 PyModule::import rather than Python source imports, if the gate allows that.
- [task time] approved_imports: enum: Two attempts need humanize.time.Unit to be a real enum.Enum (domain ruling), which requires importing the stdlib enum module from the bindings. The integrity gate allows only datetime, decimal, builtins and fractions. Widening the gate's approved imports is not an action available to the arbiter, and reaching enum indirectly (fractions.re.enum, __import__) would evade the gate, so agents must not do that. Same class of request as the held gettext/threading/importlib.resources imports; a person should decide on all of them together. enum is stdlib and low risk, so approval is likely reasonable. Nothing is approved here.

## Decisions made during the run
The arbiter (an agent) or the harness made these where runs used to stop for a person (#102), each with its reason. Agents followed them; a person can reverse any with `portwright.cli approve --remove`, `decide`, and `--redo`.

- [domain review] rule: Numeric inputs: wherever the original calls int()/float()/round()/math.isfinite()/math.log10/math.log on a caller value, the port must do the same through the Python protocol (call PyO3 PyNumber_Long/PyNumber_Float/Index or the Python builtins on the object, so __int__/__index__/__float__/__trunc__/__round__, bytes, str grammar, Decimal and Fraction behave as in CPython) and propagate caller exceptions and CPython's message text. Do not hand-parse numbers when the object is not a plain int/float/str. Use f64 libm log/log10 (never ln(x)/ln(b)) so bucket boundaries match.. Why: Faithful port; delegating to CPython's own conversions is the only way to match exotic types exactly. Rejected: Reimplement the conversion protocol in Rust for a fixed set of types (rejected: misses caller dunder dispatch).
- [domain review] rule: Formatting delegation: str(value), '%'-format (format argument of intword/naturalsize/precisedelta), f-string/format-spec ('{value:,.{n}f}' in intcomma, '{}'-format in clamp), str.format on clamp's format, and datetime.strftime must be executed by calling the equivalent Python operation on the Python objects (e.g. PyAny str(), PyNumber_Remainder on the str, .__format__, str.format, date.strftime) rather than reimplemented, so CPython error text, caller __format__/__str__/__repr__ and glibc strftime extensions in the gate image behave identically. Pure-Rust fast paths are allowed only for exact int/float/str inputs where output is byte-identical (e.g. correctly rounded '.nf' and ',' grouping), and must fall back otherwise.. Why: Complete %-format, format-mini-language and strftime reimplementations are error-prone and unnecessary when the Python operation is callable. Rejected: Full Rust reimplementations of printf-%, str.format and glibc strftime (rejected as default; allowed only as byte-identical fast paths).
- [domain review] rule: Time and tz: now/today/local-time come from Python's datetime (datetime.now, date.today, fromtimestamp, timestamp()) and tzinfo objects are called via their Python methods (utcoffset/fromutc); timedelta construction, round-half-even microsecond rounding, OverflowError text and naive/aware subtraction TypeError come from calling datetime.timedelta / datetime arithmetic, not from Rust re-implementations. Duck-typed date objects: read .year/.month/.day by attribute and propagate AttributeError as the original does (falling back to str(value) only where the original does).. Why: Matches environment ruling (UTC, gate image zoneinfo) and caller-object ruling. Rejected: Own tz database or own timedelta arithmetic (rejected: bundles data / drifts from CPython).
- [domain review] rule: i18n: activate/get_translation/deactivate and plural/format handling must use CPython's gettext machinery (gettext.translation/find, GNUTranslations, locale.normalize alias expansion, ngettext, c2py) called from the bindings, so candidate ordering, .mo parsing, FileNotFoundError/OSError texts, and the returned GNUTranslations object are identical. Active locale and thousands/decimal separators are per-thread (thread-local state); the translation cache is process-wide and keyed by locale string as in the original. '%' applied to translated templates uses Python's % operator.. Why: Returned object is a caller-visible gettext.GNUTranslations; re-implementing .mo parsing and plural expressions is needless risk. Rejected: Native Rust .mo parser and plural-expression evaluator (rejected: cannot return a real GNUTranslations, text drift).
- [domain review] rule: Enum/Unit and package root: humanize.time.Unit must be a real Python enum.Enum (created via Python's enum module from the bindings, with functools.total_ordering semantics, __lt__ returning NotImplemented for other types, same member order, repr, hashing and pickling by qualified name). minimum_unit/suppress handling must go through Unit[name.upper()] so KeyError(uppercased) and AttributeError ('... has no attribute upper') arise naturally; a str 'suppress' iterates by characters. Submodules and __version__ are exposed with __wrapper_names__/__wrapper_lazy__ as the harness instructions describe.. Why: Observable enum behavior is best matched by using the real Enum. Rejected: Rust pyclass emulating Enum (rejected: repr/pickle/ordering drift).
- [domain review] rule: natural_list: iterate via the Python iterator protocol once (generators consumed once, str iterated by characters, caller __iter__/__next__ errors propagate, non-iterables raise CPython's "'int' object is not iterable"), calling str() on each item. Order of a set/frozenset of str depends on PYTHONHASHSEED and cannot be matched: tests must not depend on it, and iterating the set object in whatever order Python yields is the required behavior (no sorting, no proposed difference needed).. Why: Nondeterministic in the original too; any order the same Python set iteration yields is correct. Rejected: Sort items or file a difference (rejected: sorting would change deterministic cases such as sets of ints; difference unnecessary because the port iterates the same Python object).
- [domain review] accept_domain. Why: All gaps are CPython-protocol, environment or caller-object behavior already covered by default rulings or the new rulings above; none is security-sensitive or an unavoidable difference, so no person needs to see them before porting begins. Rejected: Hold the review for a person (rejected: nothing crucial; can be delegated to CPython calls).
- [task i18n] grant `crates/humanize-port-py/src/lib.rs`. Why: Root __all__ lists names owned by tasks not yet ported, so `from .humanize import *` fails and the differential check can't start for any single task. Letting the bindings skip not-yet-defined names unblocks per-task checks and has no effect once every task lands. Every change must still pass every gate. Rejected: Leave the file frozen (the differential gate can never start while other tasks are stubs).
- [task i18n] rule: Any __all__ filtering in humanize-port-py/src/lib.rs (keeping only names where root.hasattr(name)) is a temporary scaffold: it may only drop names that no task has defined yet, must keep the original's order and full ROOT_ALL/SUBMODULES lists in source, and once all tasks are ported the module's __all__ must equal the original's exactly.. Why: Keeps the scaffold from permanently hiding missing public names. Rejected: Permanent silent filtering.
- [task i18n] hold `approved_imports: gettext, threading, importlib.resources`. Why: Changing the integrity gate's approved Python imports is not an action available to the arbiter. The earlier i18n ruling requires CPython gettext, threading.local and importlib.resources from the bindings, so a person must decide whether to widen approved_imports. Agents should find another way if possible, e.g. importing through PyO3 PyModule::import rather than Python source imports, if the gate allows that. Rejected: Approve the imports myself (not permitted here); reimplement gettext natively (contradicts the domain ruling).
- [task time] hold `approved_imports: enum`. Why: Two attempts need humanize.time.Unit to be a real enum.Enum (domain ruling), which requires importing the stdlib enum module from the bindings. The integrity gate allows only datetime, decimal, builtins and fractions. Widening the gate's approved imports is not an action available to the arbiter, and reaching enum indirectly (fractions.re.enum, __import__) would evade the gate, so agents must not do that. Same class of request as the held gettext/threading/importlib.resources imports; a person should decide on all of them together. enum is stdlib and low risk, so approval is likely reasonable. Nothing is approved here. Rejected: Approve enum myself (not permitted here). Rule that Unit may be a Rust pyclass emulating Enum (rejected: contradicts the domain ruling; repr/pickle/ordering drift). Grant a frozen file (neither listed file affects the import allowlist).

## Rulings by a person
Agents had to follow these. Some accept differences that the list above doesn't show.

- humanize.time.Unit is not public (not in humanize.time.__all__), and importing enum from the bindings is a person's decision that is held for the end. Do not wait for it: build Unit natively in py/src/time.rs as a pyclass (or a class built with the builtins type()) with the same member names and values in the same order, name/value attributes, Unit[NAME] lookup raising KeyError(NAME) for unknown names, iteration in member order, the original's ordering semantics (__lt__ etc. return NotImplemented for other types) and repr '<Unit.DAYS: 5>'. minimum_unit/suppress must still behave exactly as in the original for str inputs (KeyError of the uppercased name, AttributeError for non-str). Remaining differences that only a real enum.Enum gives (isinstance(Unit.DAYS, enum.Enum), type(Unit) being EnumMeta, pickling) are acceptable: the checks should not compare them. Never reach enum indirectly (fractions.re.enum, __import__).
- A person declined the Python-import approvals for enum, gettext, threading and importlib.resources: the bindings must not import them. Keep the native Rust implementations (humanize.time.Unit as a native class; i18n's own .mo parser, plural evaluator and translation classes; a Rust thread-local for the active locale). Do not request these imports again; they are no longer held for a person.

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

- `ordinal/intword/apnumber/fractional/scientific/naturaldelta/naturalsize/metric/clamp` with `bytes b'12', Decimal('12.5'), Fraction, '1_0', '  1e1 ', Unicode digits, objects with __float__/__int__/__index__/__trunc__`: CPython int()/float() protocol: caller's __int__/__index__/__float__/__trunc__, bytes/bytearray parsing, underscores, whitespace stripping, Decimal/Fraction conversions (ordinal(Decimal('12.5'))->'12th'; scientific(b'1.5') works)
- `ordinal/intword/apnumber/natural*/precisedelta/intcomma` with `any non-convertible object (e.g. list, custom class)`: str(value) -> caller's __str__/__repr__ (fallback return str(value))
- `intcomma` with `Decimal, Fraction, custom number, any object with __float__ and not int/str; ndigits as str ('2'), bool, negative or huge int`: f'{value:,.{ndigits}f}' -> value.__format__ (Decimal's own, Fraction raises 'Invalid format specifier'); ndigits is interpolated into a format-spec so strings like '2f}...' reach CPython's format-spec parser and its error text
- `intword/naturalsize/precisedelta` with `format argument: '%s', '%r', '%d', '%(a)s', '%5.2e', '%c', '%%', non-str format`: Python printf-style `%` operator on float (float repr for %s/%r, TypeError texts 'not enough arguments for format string', 'format requires a mapping', 'must be real number'); precisedelta's _rounding_by_fmt then does int()/float() on the result
- `clamp` with `format str such as '{0.__class__.__doc__}', '{:%}', '{0.real}', '{!r}', '{:,}'; format callable; value/floor/ceil of any type (Decimal, bool, custom with __lt__/__gt__/__format__)`: str.format into Python object model (attribute/index lookup on float/int), format-spec mini-language, caller's __format__, comparisons via caller's __lt__/__gt__, math.isfinite(value) -> __float__
- `naturalday/naturaldate` with `strftime format: '%-d','%e','%P','%k','%^a','%Ez','%5Y','%s','%c','%x','%Q', embedded NUL, lone surrogates, non-str format`: datetime.date.strftime -> C library strftime (glibc extensions and locale; unknown directives pass through; %c/%x/%b are C-locale names); strftime TypeError/ValueError text for bad format
- `naturalday/naturaldate` with `any object with .year/.month/.day (e.g. duck-typed class, pandas Timestamp, date subclass overriding strftime); datetime with tzinfo`: value.year/.month/.day attribute access (AttributeError -> str(value)); tz-aware: dt.datetime.now(tzinfo) calls caller tzinfo.utcoffset/fromutc; dt.date(...) with out-of-range ints; format applied to a plain date (subclass strftime ignored)
- `naturaltime/naturaldelta/naturalday/naturaldate/precisedelta` with `value None-now: now=None, when=None, datetime.now(), date.today()`: System clock and local time zone (naive local time; TZ env / /etc/localtime); aware datetimes converted with datetime.fromtimestamp(value.timestamp()) -> local zone and C mktime; naive datetimes with fold/gap semantics
- `naturaltime/precisedelta/_date_and_delta` with `numeric value types: str, Decimal, Fraction, numpy-like with __round__, bool, huge ints/floats, nan/inf; datetime vs aware datetime mix; timedelta subclasses`: round(value) -> caller's __round__; dt.timedelta(seconds=value) accepts int/float/Decimal/Fraction (not str) with CPython rounding (round-half-even on microseconds) and its OverflowError text ('days=...; must have magnitude <= 999999999'); now - value raises TypeError for naive/aware mix with CPython text
- `naturaldelta` with `Decimal/Fraction/bytes/'5' string values`: int(value) then float(value) (strings accepted via float: naturaldelta('5')->'5 seconds' though comment says unsupported; Decimal/Fraction accepted); timedelta(seconds=float) overflow -> OverflowError CPython text
- `naturaldelta/precisedelta` with `minimum_unit non-str (int, None) or unknown name; suppress as a str ('days') or iterable of non-str; Enum lookup`: Enum.__getitem__ KeyError(name uppercased), e.g. KeyError 'X' / precisedelta(suppress='days') -> KeyError 'D'; AttributeError "'int' object has no attribute 'upper'" from str.upper on non-str; str.upper uses Unicode case rules ('ı'.upper() -> 'I')
- `naturaldelta/naturaltime/precisedelta` with `translation locale active, plural counts, bool/huge year counts`: gettext ngettext plural-forms expression evaluation from .mo header (gettext.c2py), message lookup; `%d` % value in translated templates (translations may contain %s/%(x)s formats, or other plural placeholders) ; `%` TypeError texts
- `activate/get_translation` with `locale arg: 'de', 'de_DE.UTF-8', 'zh', 'xx', '', '../../etc', non-str (int), uppercase; path arg: str/PathLike/bytes/nonexistent/relative; custom directory with caller .mo files`: gettext.translation -> gettext.find(): _expand_lang uses locale.normalize alias table (so 'de' finds de_DE, 'zh' may find zh_CN), os.environ is not read but os.path.exists; GNUTranslations parses .mo (struct, charset, codec lookup, byte-swap, bad-magic OSError 'Bad magic number'); FileNotFoundError text with errno strerror 'No translation file found for domain'; AttributeError text from locale.startswith on non-str; importlib.resources.files for default path; returned object is a gettext.GNUTranslations (caller can call .gettext/.info/.charset/.add_fallback)
- `activate/deactivate/thousands_separator/decimal_separator` with `calls from multiple threads`: threading.local per-thread locale state; _TRANSLATIONS global cache shared across threads
- `intcomma` with `strings with locale separators (activate fr_FR: '1 234,5'; de_DE: '1.234,5'), Unicode digits, 'nan', 'inf', '1e5', ' 12 ', '1_000'`: str.replace of separators then float()/int() of arbitrary str (CPython number grammar incl. underscores, Unicode digits/whitespace, exponent, 'infinity'); int() 4300-digit ValueError; f'{value:,}' of Python int/float formatting; result.translate with str.maketrans
- `intword/metric/scientific/fractional` with `very large ints (>1e308), floats near powers, format '%.1f' with value/power true division of ints`: int/int true division (correctly rounded even for huge ints), OverflowError 'integer division result too large for a float' / 'int too large to convert to float' text; math.log10 on huge ints; float.__round__/round(x,digits) CPython correctly-rounded algorithm; Fraction.limit_denominator (exact big-rational algorithm); float.__format__ 'e' with precision up to huge values
- `metric/scientific/intword` with `precision as str/float/bool/negative/huge ('3', 2.5, True, -1, 10**10)`: int(precision) coercion, f'{{:.{n}e}}' format spec -> CPython ValueError ('Too many decimal digits in format string' for huge, 'Invalid format specifier' for negative sign), metric: max(0, precision-..) with float precision
- `natural_list` with `set/frozenset of str, generator, dict, str, iterator that raises, items with custom __str__`: iterating a set of str: order depends on PYTHONHASHSEED (nondeterministic); str(item) calls caller __str__/__repr__ (and nan/None/float repr); single pass over generators; a str is iterated by characters; non-iterables raise "TypeError: 'int' object is not iterable"
- `naturalsize` with `value as str ('1_000', ' 12 '), bytes, Decimal, bool, huge/neg ints, float('nan'), None; binary/gnu truthiness of arbitrary objects; format arg`: float(value) CPython conversion with its error text ('could not convert string to float: ...', "float() argument must be a string or a real number, not 'NoneType'"); `if gnu`/`if binary` call caller __bool__/__len__; math.log(x, base) libm result decides suffix at exact powers (log(1000**k,1000) rounding, e.g. log(10**15,1000)=4.999..); nan: int(nan) ValueError text; inf: OverflowError 'cannot convert float infinity to integer'
- `metric/intword/naturalsize` with `values where math.log10/math.log hit libm rounding at exact powers of ten (1e15, 1e23, 999999.9999999)`: C libm log10/log results (glibc) determine bucket
- `clamp` with `floor_token/ceil_token non-str; format returning non-str; value bool/NaN/inf/-inf; value str`: token + format(...) -> str.__add__/TypeError text "can only concatenate str (not "int") to str"; callable format output type; math.isfinite('x') TypeError 'must be real number, not str'
- `fractional` with `values like float(1/3), 1e22, -2.9999999, Decimal, '0x10', huge ints, 1e300`: float(value) conversion; int(float); Fraction(float) exact binary expansion + limit_denominator(1000); f'{x:.0f}' formatting of big ints/floats (exact digits for 1e22+)
- `__version__ / package root` with `humanize.__version__, lazy submodules (humanize.time, humanize.number, humanize.i18n, humanize.filesize, humanize.lists, humanize._version) and __lazy_modules__ (PEP 810 lazy imports)`: Python import machinery / module attribute laziness; __version__ read from _version.py; humanize.time.Unit enum (Enum class with total_ordering, hashable, picklable, Unit['X'], iteration order, reversed(Unit)) 

## Differences agents proposed (not approved unless listed above)
None.

## Likely bugs in the original
The port reproduces these on purpose.

None reported.

## Speed through Python
Median nanoseconds per call on one machine. Below 1.00x means the port is slower.

| Benchmark | Original | Port | Speedup |
| --- | --- | --- | --- |
| intcomma | 2,244 | 1,000 | 2.24x |
| intword | 2,761 | 4,238 | 0.65x |
| metric | 2,373 | 3,917 | 0.61x |
| natural_list | 739 | 677 | 1.09x |
| naturaldelta | 2,850 | 2,641 | 1.08x |
| naturalsize | 2,192 | 2,809 | 0.78x |
| ordinal | 1,074 | 897 | 1.20x |
| precisedelta | 24,757 | 22,598 | 1.10x |

## Final design review (advisory, by a reviewer agent)
*The test writer's checks for this review's findings were rejected, so the findings below were not checked or fixed.*

# Rust review: humanize-port (core + PyO3 bindings)

Assumed: core crate is a library, `humanize-port-py` is a cdylib binding layer; edition 2021. I read the code by hand and spot-checked the risky paths (`.mo` parser, plural parser/evaluator, filesize math). `cargo clippy` could not run: the sandbox denies creating `/work/target*`. No tests were run. I did not run both versions side by side, so I list no behavior differences.

Verdict: careful, panic-averse code. Both crates use `forbid(unsafe_code)`. The `.mo` parsing is bounds-checked (`u32_at` uses `get`/`checked_add`). Plural parsing has a depth cap (200 in `core/src/i18n.rs:296`, 20 on the paren scan at `:558`). Plural arithmetic uses `checked_*`. No sign of gaming: I found no input-specific branches or hard-coded answers. The main weakness is layering: the core is nearly empty and the logic is in the bindings. Most of that follows the run rulings, which say to delegate to CPython.

## Must fix
None.

## Should fix
### 1. Core is thin; logic lives in the PyO3 layer
`core/src/filesize.rs` is 1 line, `core/src/time.rs` 37, `core/src/number.rs` 76. In the bindings, `py/src/time.rs` is 1074 lines, `py/src/number.rs` 544 and `py/src/filesize.rs` 115. A Rust user of the core can't format a filesize or a delta. The rulings force Python-protocol calls, so a full move is impossible. The pure parts can move with unit tests: suffix tables (`py/src/filesize.rs:7-11`, `py/src/number.rs:146,218`), threshold and unit selection, and the ordinal and metric tables. Bindings then call the core.

### 2. Unchecked `as` casts in filesize (`py/src/filesize.rs:85,94,99`)
`(base as i128).pow(exp as u32)` and `exp as i64 - 1` are safe only because `exp <= len <= 10`. The code never states that bound. Use `u32::try_from(exp)` and `checked_pow` with `?`/a `PyOverflowError`, and add a comment on the invariant.

### 3. `round_half_even` saturates silently (`core/src/time.rs:18`)
`x.round_ties_even() as i64` gives 0 for NaN and clamps huge values. Python's `round` raises or returns a big int. `fuzzy_months` (`:23`) also does `days as f64`. Return `Option<i64>` (check `is_finite` and range) and have the caller fall back to Python's `round`.

### 4. `ordinal_digit` hides bad input (`core/src/number.rs:52-57`)
It takes two loosely related ints, and `unwrap_or(0)` turns a negative `mod10` into suffix "th". Take one `i64` and use `rem_euclid` inside. Also `metric_prefix` re-walks a `chars().nth()` string each call; a `const [char; N]` is cheaper and clearer.

### 5. Silent error-text loss (`py/src/i18n.rs:277,280,342,413`; `py/src/number.rs:484`)
`CString::new(..).unwrap_or_default()` returns an empty string if the text has an interior NUL, so the exception message or encoding name is lost. Map `\0` to `\u{fffd}` first, or build the Python string directly.

### 6. Tests are thin
Only 5 `#[test]` in the whole core (i18n 2, number 2, time 1); none in lists/filesize and none in the bindings. The `.mo` parser and plural evaluator take untrusted bytes. They have fuzz targets in `fuzz/` but no unit tests for truncated headers, offsets near `u32::MAX`, deep nesting, or `masteridx.wrapping_add` (`core/src/i18n.rs:848`). Add those.

## Consider
### 7. Temporary `__all__` filter (`py/src/lib.rs:70-76`)
It drops any name with no attribute. The decisions call it a scaffold. Remove it once every task has landed, so a missing public name fails loudly, and add a test that `__all__` equals `ROOT_ALL + SUBMODULES`.

### 8. `natural_list` double allocation (`py/src/lists.rs:11-21`)
It collects a `Vec<Bound<PyString>>`, copies it into `Vec<String>`, then `join_natural` allocates again. `join_natural` takes `&[String]` and clones for a single item. Take `&[impl AsRef<str>]` and return a `Cow` or build into one buffer. The surrogate fallback is a sensible design and is untested.

### 9. Core API polish
Public types (`MoError`, plural `Expr`/errors, tables) should carry `#[non_exhaustive]` where they may grow. Confirm `MoError` implements `Display` and `std::error::Error` (thiserror is approved). `parse` takes `i32`-style sentinel arguments (`-1`, `0`) in `core/src/i18n.rs:306-351`; an `Option` or an enum would be clearer.

### 10. File size
`py/src/time.rs` (1074), `core/src/i18n.rs` (925) and `py/src/i18n.rs` (897) should be split, e.g. `i18n/{locale,plural,mo}.rs` and `time/unit.rs`. `core/src/i18n/tables.rs` already shows the right shape.

### 11. Value clones (`py/src/number.rs:418,426`; `py/src/time.rs` various)
`value.clone()` on `Bound` is a refcount bump, so it is cheap. `unwrap_or_else(|| value.clone())` hides intent; a `match` states it better. Not a performance issue.

### 12. Lints
There is no `[lints]` table in `Cargo.toml`. Adding clippy pedantic (or the BeautifulRust lints config, https://github.com/morganlinton/BeautifulRust) would catch findings 2, 3 and 5 (`cast_possible_truncation`, `unwrap_or_default` on fallible calls) automatically.

## What's already good
- Untrusted-input paths are defensive: bounded recursion, `checked_*` arithmetic, `get()` slicing in the `.mo` reader, and `forbid(unsafe_code)` in both crates.
- `overflow-checks = true` in the release profile (`Cargo.toml`) fits Python's no-overflow integers.
- The code delegates to CPython (int/float/str/%/gettext-like behavior) as the rulings require, and keeps pure-Rust fast paths only where they are byte-identical.
- Big static data is separated (`core/src/i18n/tables.rs`).


## Optimization changes rejected by the harness
- performance-2: 3 faster, 4 slower (noise threshold 5%)

## Usage
Cost is Claude Code's client-side estimate of the API-equivalent price, not a bill.

| Role | Sessions | Output tokens | Estimated cost |
| --- | --- | --- | --- |
| arbiter | 3 | 4,996 | $0.22 |
| cleanup | 1 | 835 | $0.08 |
| debugger | 4 | 34,138 | $1.15 |
| domain_reviewer | 1 | 8,350 | $0.25 |
| performance | 2 | 16,445 | $0.65 |
| planner | 1 | 5,765 | $0.17 |
| porter | 7 | 128,228 | $3.01 |
| reviewer | 3 | 7,885 | $0.29 |
| test_writer | 9 | 97,868 | $2.64 |

**Total estimate:** $8.45
