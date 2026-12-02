# Conformance report: dateutil

**Experimental, unofficial Rust port. Not affiliated with or endorsed by the original authors, and not actively maintained.**

- **Original:** https://github.com/dateutil/dateutil at commit `a78cbd81d5d03b5f126eb36edb92bca78972c804`

- **Result:** not conforming


This report shows the port matched the original on the inputs tested. It doesn't prove the two are equivalent.

## Why this isn't a full pass
- `fuzz` failed: crashes in tzfile_load

## Gates
| Gate | Result | Detail |
| --- | --- | --- |
| canaries | pass | caught 150/150 planted bugs (100%, minimum 85%) |
| cleanup | FAIL | the agent changed nothing |
| coverage | pass | checks reach 86.3% of the original (minimum 80%) |
| differential_py3.13 | pass | Python 3.13: no differences for all APIs across 118588 calls |
| domain_review | FAIL | 23 inputs reach behavior outside the library's own code, in any API receiving int arguments (relativedelta, rrule, easter, tzoffset), easter.easter, parser.ParserError / UnknownTimezoneWarning / tz warnings / rebuild, parser.isoparser.isoparse / parse_isodate / parse_isotime / parse_tzstr, parser.parse, parser.parse / parser.parser.parse, parser.parse / parserinfo, parser.parse / parserinfo / isoparse / rrule / utils.today / tz.tzlocal, parser.parse tzinfos, relativedelta.relativedelta, rrule.rrule / rrulestr / rruleset, rrule.rrule.between / after / before / rruleset.rdate/exdate/rrule/exrule / rrule.count |
| fuzz | FAIL | crashes in tzfile_load |
| holdout_tests | pass | 5061/5061 upstream tests pass |
| main_build | pass | the Python package builds |
| main_differential | pass | no differences for all APIs across 118006 calls |
| main_integrity | pass | no integrity problems |
| main_license | pass | credit is present and all dependency licenses are allowed |
| main_rust_quality | pass | rustfmt, Clippy, and Rust tests pass |
| main_upstream_tests | pass | 4352/4352 upstream tests pass |
| performance-1 | FAIL | the agent changed nothing |
| plain_replay | pass | 100 sampled calls match outside the comparison |
| rust_coverage | pass | checks reach 81.5% of Rust lines and 79.8% of functions |
| rust_mutation | FAIL | checks caught 15/37 Rust mutants (41%, minimum 60%); 3 not viable |
| self_comparison | pass | no differences across 118006 calls to 251 APIs |
| upstream_baseline | pass | 5061/5061 upstream tests pass |

## Bugs the checks didn't catch
Planted bugs that went unnoticed are blind spots in this report.

**In copies of the Python:**
None.

**In the Rust:**
- `crates/dateutil-port-py/src/mods/rrule.rs:115` in `num`: ==
- `crates/dateutil-port-core/src/easter/mod.rs:33` in `<impl FloorPy for f64>::floor_py`: /
- `crates/dateutil-port-core/src/tz_core/local.rs:111` in `Rule::at`: -
- `crates/dateutil-port-core/src/types.rs:50` in `is_leap`: /
- `crates/dateutil-port-core/src/rrule/mod.rs:868` in `Machine::advance`: ==
- `crates/dateutil-port-core/src/zoneinfo/tar.rs:233` in `Reader<'_>::member`: !=
- `crates/dateutil-port-core/src/tz_file/tzstr.rs:396` in `TzStr::get_trans_info`: +=
- `crates/dateutil-port-core/src/tz_file/tzstr.rs:364` in `clamped_year`: +
- `crates/dateutil-port-py/src/mods/rrule/tzical.rs:425` in `tzical_parse_rfc`: &&
- `crates/dateutil-port-core/src/tz_file/tzstr.rs:262` in `dst_start_end`: 
- `crates/dateutil-port-core/src/easter/mod.rs:152` in `easter_float`: +
- `crates/dateutil-port-py/src/mods/parser_mod.rs:966` in `Ymd<'py>::resolve`: 
- `crates/dateutil-port-core/src/zoneinfo/json.rs:112` in `Parser<'_>::number`: ||
- `crates/dateutil-port-core/src/tz_file/tzstr.rs:204` in `full_delta`: Some((true, 1, -1, 1))
- `crates/dateutil-port-core/src/zoneinfo/inflate.rs:239` in `gunzip`: ==
- `crates/dateutil-port-core/src/tz_file/data.rs:197` in `ts_to_local`: -=
- `crates/dateutil-port-core/src/types.rs:57` in `days_in_month`: 
- `crates/dateutil-port-core/src/tz_core/local.rs:335` in `parse_tzif`: -
- `crates/dateutil-port-core/src/tz_file/loader.rs:156` in `get_abbr`: *
- `crates/dateutil-port-core/src/parser/tzparse.rs:237` in `parse_inner`: -=
- `crates/dateutil-port-core/src/tz_core/local.rs:119` in `Rule::at`: /
- `crates/dateutil-port-core/src/tz_file/data.rs:430` in `TzData::fromutc`: +

## Upstream tests
230 test functions were held back from agents and run only by the harness.

**Failing tests that use private internals or mocks** (reported, not blocking):
None.

## Approved differences
None.

## Held for a person
The arbiter judged these too important to decide itself. Nothing was approved for them; the run went on with everything else.

- [final_parity] lib.rs changes beyond tz._tzfile/parser._parser registration (__version__, __all__, _version/_tzdata_impl wiring): The person's grant explicitly said change nothing else in lib.rs. The fix is reasonable and faithful, so a person should confirm at the end; the mods/mod.rs grant lets work proceed meanwhile.
- [final_parity] Allowing sys, time, importlib.resources in the integrity ALLOWED_PYTHON_IMPORTS: This relaxes an integrity check; I won't change a check to let a gate pass. The need (tzdata blocking via sys.modules, time.tzset, resources) may be legitimate for the original's observable behavior, so a person should judge it. Agents should try reading TZ/tzdata through Rust (env, filesystem) first.
- [final_parity] Any of the 17 differences that still fails after the next debugger round: I approve nothing now. If a pickle, easter, TZFILES, relativedelta or rrule difference persists, a person should judge it at the end. All of them change ordinary documented behavior.
- [final_parity] Adding `warnings` to the integrity ALLOWED_PYTHON_IMPORTS (needed for tests.test_tzfile::test_gettz_key_outside_tzpath_is_an_error x3): It is an integrity-check allowlist change, which only a person can decide. It looks legitimate because the original itself imports warnings for this, but it is not mine to approve. No difference is approved for the 3 failing tests.
- [final_parity] Any of the 17 reported differences still failing after the next round (pickle round trips, TZFILES, relativedelta.__radd__, rrule.__iter__, easter): All change ordinary documented behavior and none is a host artifact. Earlier rulings require matching the original. A person should decide at the end if they persist. No difference is approved.

## Decisions made during the run
The arbiter (an agent) or the harness made these where runs used to stop for a person (#102), each with its reason. Agents followed them; a person can reverse any with `portwright.cli approve --remove`, `decide`, and `--redo`.

- [final_parity] grant `crates/dateutil-port-py/src/mods/mod.rs`. Why: Lets agents add the missing original modules dateutil._version (__version__ '4.0.0') and dateutil._tzdata_impl (_load_tzdata_keys, _open_binary) as mods, matching the original layout, without widening the person's narrow lib.rs grant. Rejected: Widening the person's lib.rs grant myself; the person limited it to registering tz._tzfile and parser._parser.
- [final_parity] rule: Match the original's package surface: dateutil.__version__ equals the original _version value, module __all__ is exactly [easter, parser, relativedelta, rrule, tz, utils] (zoneinfo stays lazily importable but not in __all__). Implement in mods/* where possible. Any further lib.rs edit beyond the person's grant needs it only for the one-line wiring of these items; keep everything else in lib.rs unchanged.. Why: These are original-visible behaviors that upstream tests check; faithfulness requires them. Rejected: Leaving the failures.
- [final_parity] hold `lib.rs changes beyond tz._tzfile/parser._parser registration (__version__, __all__, _version/_tzdata_impl wiring)`. Why: The person's grant explicitly said change nothing else in lib.rs. The fix is reasonable and faithful, so a person should confirm at the end; the mods/mod.rs grant lets work proceed meanwhile. Rejected: Approving the wider lib.rs edit myself against the person's wording.
- [final_parity] hold `Allowing sys, time, importlib.resources in the integrity ALLOWED_PYTHON_IMPORTS`. Why: This relaxes an integrity check; I won't change a check to let a gate pass. The need (tzdata blocking via sys.modules, time.tzset, resources) may be legitimate for the original's observable behavior, so a person should judge it. Agents should try reading TZ/tzdata through Rust (env, filesystem) first. Rejected: Approving the imports now.
- [final_parity] rule: easter.easter must evaluate in the original's order: check `1 <= method <= 3` first (raising the original's ValueError for out-of-range ints, and CPython's TypeError "'<=' not supported between instances of 'int' and 'NoneType'" for a non-int method such as None), and only then use year. So easter(2, None), easter(0.0, None), easter('', None), easter((), None) and easter({}, None) must all raise that TypeError with CPython's exact message. Do not let year arithmetic run before the method check.. Why: These are wrong-type inputs on documented arguments. The exception type and the CPython-internal message must match under the default rulings. They are real behavior differences, not harmless artifacts. Rejected: Approving the 10 easter signatures as harmless message differences. Rejected: the exception type and outcome kind differ (int,None returns instead of raising), so they are not harmless.
- [final_parity] rule: Pickle round trips for tzfile, ZoneInfoFile, isoparser and parserinfo must work as in the original. Classes must report __module__ as the original does (dateutil.tz._tzfile, dateutil.parser._parser, dateutil.parser.isoparser) and be reachable by that dotted path via sys.modules. Their __reduce__/__getstate__ must match the original so pickle.dumps and pickle.loads return an equal object.. Why: Pickling round trips are observable behavior that real tests exercise. The person granted lib.rs registration of the submodules for this purpose. Rejected: Approving the four round-trip differences. Rejected: pickling ordinary library objects must not fail.
- [final_parity] rule: Add the module attribute tz.TZFILES = ['/etc/localtime', 'localtime'] (a list, as in the original), and use it the way the original does when tzlocal/gettz look up local zone files. Match the original's relativedelta.__radd__ result for non-datetime objects (return what the original returns, including NotImplemented or the delegated __add__ result) and rrule.__iter__ error type and message for the failing input exactly as CPython raises them.. Why: These are missing or divergent public surface and error behavior on ordinary input. Matching the original is possible, so no difference is justified. Rejected: Approving tz.TZFILES missing, relativedelta.__radd__ (object) and the rrule.__iter__ error differences. Rejected: none is a host artifact or a repr nobody parses.
- [final_parity] rule: All 17 reported differences stay open; none is a host artifact. Fix by matching the original: (1) easter.easter checks `1 <= method <= 3` first, so a non-int method like None raises TypeError "'<=' not supported between instances of 'int' and 'NoneType'" before year is touched, for every year type. (2) tzfile, ZoneInfoFile, isoparser and parserinfo must pickle via the original's __reduce__/__getstate__ with __module__ set to the original dotted path, and the submodule must be in sys.modules. (3) Add tz.TZFILES = ['/etc/localtime', 'localtime'] as a list. (4) relativedelta.__radd__ and rrule.__iter__ must match the original's results and exceptions exactly, found by running the Python source on the failing input.. Why: Each difference is a different exception type, outcome kind, or missing public name on ordinary input. The earlier final_parity rulings already require matching, so this restates them as one checklist for the debuggers. Rejected: Approving the easter message differences as CPython-internal text. I rejected that because the exception type and outcome kind also differ.
- [final_parity] hold `Any of the 17 differences that still fails after the next debugger round`. Why: I approve nothing now. If a pickle, easter, TZFILES, relativedelta or rrule difference persists, a person should judge it at the end. All of them change ordinary documented behavior. Rejected: Approving a difference only so the gate passes.
- [final_parity] rule: The original's tz.py imports `warnings` and calls warnings.filterwarnings('error', category=DeprecatedTzKeyWarning, append=True) before warning when a gettz/zoneinfo key escapes TZPATH. The port may do the same with a single py.import("warnings") at that point, and only there (and the equivalent zoneinfo.rebuild spot), with no other logic delegated to Python. Do not edit or bypass the integrity check to do this; if the check rejects the import, stop and leave the 3 test_gettz_key_outside_tzpath_is_an_error cases failing for a person.. Why: The person's ruling allows the import machinery where the original imports a module itself, and `warnings` is imported by the original for exactly this behavior. Default rulings require warnings to go through Python's warnings module with the original's categories. I can't change the integrity check's allowed list. Rejected: Approving a blanket relaxation of the integrity allowed imports; rejected because I can't change a check and the person declined relaxing it.
- [final_parity] hold `Adding `warnings` to the integrity ALLOWED_PYTHON_IMPORTS (needed for tests.test_tzfile::test_gettz_key_outside_tzpath_is_an_error x3)`. Why: It is an integrity-check allowlist change, which only a person can decide. It looks legitimate because the original itself imports warnings for this, but it is not mine to approve. No difference is approved for the 3 failing tests. Rejected: Approving a difference for the 3 tests; rejected since it is documented behavior (key escaping TZPATH raises by default) and security-adjacent path handling.
- [final_parity] rule: Port each Python function body in the original's statement order. For easter.easter, the first statement is `if not (1 <= method <= 3)`: evaluate it before touching year. Chained comparison `1 <= method` raises CPython's TypeError "'<=' not supported between instances of 'int' and 'NoneType'" for method=None. Use the same pattern for any non-int method (type name of the actual operand). Year arithmetic starts only after the check passes. A year-type failure (e.g. `year % 19` on str/tuple/dict) is raised only after a valid method, with CPython's own message for that operation.. Why: Earlier rulings already require this, but the debuggers kept failing the 10 easter signatures. This restates the rule in a checkable form (check order). Source: upstream easter.py lines 51-52. Rejected: Approving the easter message differences as CPython-internal text; rejected because the exception type and outcome kind also differ.
- [final_parity] hold `Any of the 17 reported differences still failing after the next round (pickle round trips, TZFILES, relativedelta.__radd__, rrule.__iter__, easter)`. Why: All change ordinary documented behavior and none is a host artifact. Earlier rulings require matching the original. A person should decide at the end if they persist. No difference is approved. Rejected: Approving differences just so the gate passes.

## Python modules approved for the bindings
The integrity gate lets the PyO3 layer import these, because the original's public API is built on them. Work done inside them is Python, not Rust.
- `zoneinfo`
- `tzdata`
- `importlib.resources`

## Rulings by a person
Agents had to follow these. Some accept differences that the list above doesn't show.

- dateutil domain: match the original as it runs in the gate image (TZ unset, /etc/localtime = UTC, the image's /usr/share/zoneinfo and tzdata package, the C.UTF-8 locale, glibc). Read the tz database, TZ, TZPATH and the system clock the way the original does, and call caller objects (tzinfos callables and mappings, tzinfo objects, parserinfo subclasses, file-like objects, datetime subclasses, operator duck typing) for the same purposes. Behavior on other hosts, zones, locales or platforms isn't compared. Differences caused only by the clock moving between calls, or by when the garbage collector clears weak caches, aren't differences. Ignore process-global settings a caller changed (calendar.setfirstweekday), as for the decimal context. Issue warnings through Python's warnings module with the original's categories. If matching a caller-object behavior turns out to be impossible, propose a difference; don't refuse silently.
- Answer to tz_core's request 'tzrange default relativedelta': no grant is needed. crates/dateutil-port-py/src/mods/relativedelta.rs is not frozen (only the files listed under shared in control/run.json are), and it already exposes pub fns other modules call (weekday_instances). Add a pub Rust constructor there (e.g. make_relativedelta) and call it from tz_core so tzrange's default deltas are real relativedelta objects, not a look-alike. Keep relativedelta's own behavior unchanged; its checks still run.
- Granted: you may now change crates/dateutil-port-py/src/lib.rs. Register dateutil.tz._tzfile and dateutil.parser._parser as dotted submodules in lib.rs (module.add next to tz.tz / parser.isoparser), so pickle finds tzfile, ZoneInfoFile and parserinfo. Change nothing else in lib.rs.
- Answer to the request to allow sys, time and importlib.resources in the integrity check's allowed imports: declined. The integrity rules aren't relaxed for a port. Follow TZ, TZPATH and tzdata from Rust: read the TZ environment variable at call time, use libc (tzset/localtime_r) where the original relies on time.timezone/altzone/tzname, and use the import machinery only where the original imports a module itself. If an upstream test still can't be matched without CPython's sys or time modules, propose a difference naming the test and why; don't work around the integrity check.
- Widening the earlier grant of crates/dateutil-port-py/src/lib.rs (requests lib_rs_version_all and lib_rs_root_attrs): besides registering tz._tzfile and parser._parser, you may set the root module's package surface to match the original: __version__ = '4.0.0'; __all__ = [easter, parser, relativedelta, rrule, tz, utils], with zoneinfo importable but not in __all__; zoneinfo as a lazy attribute that warns as the original does; and dateutil._version and dateutil._tzdata_impl registered as importable modules. Keep lib.rs changes to the package surface.
- Use zoneinfo, tzdata and importlib.resources only to read TZPATH and load tzdata resources the way the original does; all other logic stays in Rust.
- warnings is refused (it exposes sys). For keys that leave TZPATH, gettz raises the same exception, with the same type and message, as the original does under its filterwarnings('error') path, directly in Rust. Where the original only warns, use PyO3's PyErr::warn (the C warning API, no import). All other logic stays in Rust.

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

- `tz.gettz / tz.tzfile / tz.tzlocal / tz.tzstr` with `any name: 'America/New_York', 'EST5EDT', absolute path '/etc/hostname', '../../etc/passwd', name with spaces, name=None/'' with TZ env set`: the machine's filesystem (os.path.isfile, open, directory walk of TZPATH /usr/share/zoneinfo etc.), env var TZ, the installed `tzdata` package via importlib.resources, and zoneinfo.TZPATH (which reads PYTHONTZPATH). Results (transitions, repr path like tzfile('/usr/share/zoneinfo/America/New_York'), tzdata version) depend on the host tz database; absolute paths read arbitrary files and raise 'Invalid TZif file' for non-TZif.
- `tz.tzlocal / tz.gettz(None) / parser.parse with a tz name` with `tz.tzlocal().utcoffset(dt); parse('12:00 UTC'); parse('12:00 EST')`: C library via time.timezone, time.altzone, time.daylight, time.tzname, time.localtime() (depends on process TZ/ /etc/localtime). parse() compares res.tzname against time.tzname and returns tzlocal() when it matches (e.g. 'UTC' on a UTC host gives tzlocal(), elsewhere tz.UTC or a warning).
- `parser.parse / parserinfo / isoparse / rrule / utils.today / tz.tzlocal` with `parse('Jan 5') or parse('12:00') without default; parse('Jan 5 99'); rrule(DAILY,count=1) without dtstart; utils.today(); two-digit years`: current time: datetime.now() (default date = today at midnight), time.localtime().tm_year in parserinfo.__init__ (two-digit-year century window), datetime.now(tz=until.tzinfo) in rrule.
- `parser.parse / parser.parser.parse` with `parse(io.StringIO('2020-01-01')), parse(file-like object with read()), parse(b'...'), parse(bytearray)`: caller's stream object: its .read() is called char by char (_timelex); bytes decoded via bytes.decode() (utf-8 default, UnicodeDecodeError text from CPython). Objects with __str__ only are refused (TypeError).
- `parser.parse tzinfos` with `tzinfos=callable(name, offset) returning int/str/tzinfo/None; tzinfos=dict-like with .get; dict value that is a caller tzinfo`: caller's callable, mapping .get, caller's tzinfo (utcoffset/dst/tzname are invoked later by datetime), `in` on tzinfos; isinstance(datetime.tzinfo) and bool/int subclasses. Any datetime.tzinfo subclass is accepted as result.
- `parser.parse / parserinfo` with `parserinfo subclass overriding JUMP/WEEKDAYS/MONTHS/HMS/AMPM/UTCZONE/PERTAIN, convertyear, validate, jump/weekday/month/hms/ampm/pertain/utczone/tzoffset methods; dayfirst=object()/yearfirst with __bool__`: caller's subclass methods and attribute lists (v.lower() on any str subclass; caller's __bool__ via truthiness); Unicode lower() per CPython; str subclasses with overridden lower/__hash__/__eq__.
- `parser.parse` with `numeric tokens via float()/Decimal/int (e.g. '1e5', Arabic-Indic digits, '1_0' inputs, very long digit strings, '.5')`: CPython float()/Decimal()/int() parsing (underscores, unicode digits, 4300-digit limit) used by _parse_numeric_token/_to_decimal; and float repr/str via '%s'. Error text from decimal.InvalidOperation is converted to the library's 'Could not convert' ValueError, but float('1_0') succeeds.
- `parser.ParserError / UnknownTimezoneWarning / tz warnings / rebuild` with `ParserError('Unknown string format: %s', timestr) -> str(e)`: Python's warnings module (filters, stderr output, once-per-location registry, '-W' flags/PYTHONWARNINGS, catch_warnings) and Exception.args/str formatting with a %s template left unformatted. DeprecatedTzKeyWarning/UnknownTimezoneWarning/RebuildDeprecationWarning (the latter is turned into an error by a filter appended at call time).
- `rrule.rrule / rrulestr / rruleset` with `byweekday='MO' (AttributeError: 'str' object has no attribute 'n'); bymonth='3' (silently []), bymonth={3,1,2}, generator, any iterable; freq=1.0; interval/count float; wkst default`: CPython's own error text (AttributeError message) and duck typing of any iterable/ integer-like (float, str, bool, generators, sets of ints iterated in hash order but then sorted?). bymonth='3' iterates the str chars and compares to ints. wkst=None uses calendar.firstweekday() (process-global, mutable by calendar.setfirstweekday).
- `rrule.rrule.between / after / before / rruleset.rdate/exdate/rrule/exrule / rrule.count` with `dt as non-datetime (int, str), naive vs aware datetime comparisons, caller's datetime subclass, rdate with date objects`: datetime's own comparison/error: "'>=' not supported between instances of 'datetime.datetime' and 'int'", 'can't compare offset-naive and offset-aware datetimes'; datetime arithmetic overflow (OverflowError 'date value out of range'); caller __eq__/__lt__/__hash__ in rruleset heap (heapq) and exdate set; tzinfo.utcoffset of caller tz objects.
- `rrule.rrulestr` with `'DTSTART;TZID=America/New_York:20200101T000000\nRRULE:...' ; TZID=Foo/Bar; tzinfos=callable/dict; unfold=True; forceset`: tz.gettz (filesystem/tzdata, see above) for TZID; caller tzinfos callable/dict .get; invalid TZID silently yields tz None or raises depending; str.split/splitlines on Unicode line breaks (str.splitlines splits on \x1c, \x85, \u2028) and upper() Unicode.
- `relativedelta.relativedelta` with `relativedelta(days=1.5); days='1'; weeks=float; weekday=MO(+1); dt1/dt2 as date/datetime subclasses; + with caller's date subclass; hash(); repr with %g`: CPython float arithmetic/rounding (round-half-even, int()/divmod of floats), float repr/format '{value:+g}', str-concatenation TypeError text 'can only concatenate str (not "int") to str', calendar.monthrange/isleap, datetime/timedelta overflow errors, caller-subclass of datetime via .replace / __add__ semantic (subclass type preserved).
- `easter.easter` with `easter('2020'), easter(2020.7), easter(True), huge int, year<1 or >9999`: CPython str '%' formatting error ('not all arguments converted during string formatting') and datetime.date(int(y)...) range error 'year 10000 is out of range'; floats go through // and % arithmetic and are int()'d.
- `tz.tzoffset / tz.tzutc / tz.tzrange / tz.tzstr / tz.enfold / tz.datetime_exists / datetime_ambiguous / resolve_imaginary` with `tzoffset(object, 3600) (any name object stored, repr via repr()), tzoffset('x', 3600.5) (truncated), tzoffset('x','3600') (TypeError from timedelta), tzoffset(name, timedelta); tzrange with timedelta/int/float; datetime arguments of caller subclasses; dt with a tzinfo not from dateutil`: datetime.timedelta constructor semantics and message ("unsupported type for timedelta seconds component: str"), caller's repr(name) (tzoffset.__repr__ uses repr(self._name)), caller's __eq__/__hash__ in the tz instance cache (_TzOffsetFactory uses weakref dict keyed (name, offset) -> hash of arbitrary name), tzinfo.utcoffset()/dst() of foreign tzinfo in datetime_exists/ambiguous, datetime.replace(fold=).
- `tz.tzoffset / tz.tzutc / tzrangebase` with `hash(tzutc()), tz instances used as dict keys, instance identity/weak caching, pickling, copy`: CPython object identity, weakref.WeakValueDictionary and gc (cache entries vanish when unreferenced), __hash__=None on tzutc/tzoffset... (tz objects explicitly unhashable ; TypeError text "unhashable type: 'tzutc'"), threading locks (_thread).
- `tz.tzical` with `tzical(fileobj or filename) with VTIMEZONE content; tz.tzical.get(tzid); keys()`: builtin open() on a path (filesystem, locale-dependent default encoding for text mode), file-object .read/.name, and at parse time dateutil.rrule/relativedelta; repr(fileobj) used as fallback name; caller's file object.
- `tz.available_iana_timezones / tz.tz.available_iana_timezones / zoneinfo.get_zonefile_instance / zoneinfo.gettz / ZoneInfoFile.get / gettz_db_metadata` with `available_iana_timezones(); zoneinfo.gettz('America/New_York'); zoneinfo.gettz_db_metadata()`: directory walk over the machine's TZPATH (os.walk order, filesystem), importlib.resources read of the installed tzdata package (version, 'zones' file), and a returned sorted set; tzfile repr contains tzdata install path (/usr/local/lib/python3.12/site-packages/tzdata/...). Also issues DeprecationWarning on import of dateutil.zoneinfo.
- `tz.TZPATH / tz.reset_tzpath` with `reset_tzpath(['/abs'], ['rel']), reset_tzpath(to='str') , env PYTHONTZPATH`: stdlib zoneinfo.reset_tzpath / zoneinfo.TZPATH (reads PYTHONTZPATH env, os.pathsep splitting, InvalidTZPathWarning for relative paths, TypeError/ValueError text from CPython).
- `tz.tzwin / tz.tzwinlocal / tz.win.*` with `any call on Linux`: winreg / ctypes / Windows registry (not available on non-Windows; tz.tzwin is None, tzwinlocal likewise).
- `parser.isoparser.isoparse / parse_isodate / parse_isotime / parse_tzstr` with `isoparse(b'2020-01-01') (bytes accepted), non-ASCII digits, isoparser(sep=...) with str/bytes/long sep; date outside calendar (week 53, ordinal 366); tzstr with large offsets '+25:00'; sep as non-ASCII`: bytes.decode/encode('ascii') with CPython's UnicodeEncodeError/ValueError path (message 'ISO-8601 strings should contain only ASCII characters'), int() of bytes digits, calendar.isleap, datetime(…) constructor limits (month/day range error texts 'day is out of range for month', 'year 0 is out of range'), tz.tzoffset construct (offset up to 25h accepted by tzoffset but datetime requires <24h on utcoffset(): ValueError from datetime later).
- `utils.default_tzinfo / utils.within_delta / utils.today` with `default_tzinfo(dt_without_tz, tz) with dt of caller subclass; within_delta(d1,d2,delta) with non-datetime objects / timedelta-like; today(tzinfo=caller tz)`: caller object's attributes: dt.tzinfo, dt.replace(), abs(d1 - d2) with caller __sub__, __abs__, __le__ of delta (duck-typed), tzinfo.utcoffset of caller tz, current time (datetime.now(tzinfo)).
- `tz.tz.tzlocal.dst / is_ambiguous / tzname / utcoffset / tzrange.transitions / tzstr` with `tzlocal().dst(dt) with dt before 1970 or after 2038 or year >9999; dt=None; naive/aware dt`: libc via time.localtime(timestamp) (platform-dependent for out-of-range timestamps: OverflowError/OSError 'Value too large for defined data type' text from strerror; negative timestamps), time.tzname text of the host, calendar/_datetime_to_timestamp.
- `any API receiving int arguments (relativedelta, rrule, easter, tzoffset)` with `ints > 4300 digits, huge ints (relativedelta(years=10**30)), bool values, numpy-like __index__/__int__ objects, floats with is_integer`: CPython int overflow errors ('Python int too large to convert to C int', 'OverflowError: date value out of range', 'int too large to convert to C long'), int() on caller objects calling __int__/__index__/__trunc__, isinstance(x, int) with bool.

## Differences agents proposed (not approved unless listed above)
The final comparison finds no differences outside the approved list. So each proposal below was fixed later, is covered by an approved difference or a ruling, or concerns inputs the comparison doesn't judge, such as calls where the original times out.

- {"signature": "easter outcome.value.repr", "reason": "API name `easter` resolves to the module object; original repr embeds the host-specific upstream file path (<module 'dateutil.easter' from '.../easter.py'>). Port module is built-in submodule with no __file__; matching needs a hardcoded host path. Probable harness artifact: normalize module reprs."}
- {"signature": "dateutil.__all__ includes 'zoneinfo'", "reason": "The maturin wrapper does `from .dateutil import *`, which exports only names in __all__; to make `dateutil.zoneinfo` resolve as an attribute (as the original's lazy __getattr__ does) it must be listed. The extension may not import `dateutil` to set the attribute itself (integrity)."}
- {"signature": "tests.test_tzfile::test_gettz_key_outside_tzpath_is_an_error[x3]: tz.gettz('../outside/Outside') after warnings.resetwarnings()", "reason": "The original appends filterwarnings('error', DeprecatedTzKeyWarning) via the warnings module, so with no earlier user filter it raises. The port can only call PyErr::warn, which honours existing filters but cannot append one or tell whether a user filter matched (warnings/sys imports are barred by the integrity check, and the person declined relaxing it). Raising unconditionally would break test_gettz_key_outside_tzpath_can_be_allowed (simplefilter('always') must warn and return a tzfile). Needs a person's decision."}
- {"signature": "tests test_tzfile::test_gettz_utc_without_time_zone_data, test_available_iana_timezones_*, test_zoneinfo::test_zoneinfofile_no_tzdata, test_tzfile::test_gettz_key_outside_tzpath_is_an_error, test_tzpath_setting", "reason": "Needs imports the integrity check forbids (sys.modules tzdata blocking, warnings.filterwarnings, importlib.resources) or an import-time DeprecationWarning for an eagerly built submodule; a person declined relaxing ALLOWED_PYTHON_IMPORTS."}
- {"signature": "tests.test_imports test_lazy_import_zoneinfo, test_import_zone_info_direct/from/star", "reason": "Needs imports the integrity check forbids (sys.modules tzdata blocking, warnings.filterwarnings, importlib.resources) or an import-time DeprecationWarning for an eagerly built submodule; a person declined relaxing ALLOWED_PYTHON_IMPORTS."}
- {"signature": "dateutil.__version__, dateutil.zoneinfo lazy attribute, exact dateutil.__all__ (tests test_imports::{test_import_version_root,test_version_matches_distribution_metadata,test_lazy_import_zoneinfo,test_import_zone_info_*}, test_import_star::test_imported_modules)", "reason": "maturin's generated dateutil/__init__.py does `from .dateutil import *` and copies __all__, so only names listed in __all__ reach the package. __version__ and zoneinfo can't be attributes without being in __all__, and test_import_star needs __all__ to be exactly the six modules. Reaching the wrapper object would need sys.modules (import of sys is not allowed). The port keeps zoneinfo in __all__ so dateutil.zoneinfo works."}
- {"signature": "tests: test_tz::TzLocalNixTest::{testTimeOnlyDSTLocalDST,testTimeOnlyOffsetLocalDST}, test_tz::test_tzlocal_utc_unequal[*], test_parser::TestTZVar::test_tzlocal_parse_fold, test_tzfile::{test_tzpath_setting,test_gettz_utc_without_time_zone_data[*],test_available_iana_timezones_{tzpath_only,missing_path,empty},test_gettz_key_outside_tzpath_is_an_error[*]}, test_zoneinfo::test_zoneinfofile_no_tzdata", "reason": "They change the zone with time.tzset(), block tzdata through sys.modules['tzdata']=None, or rely on warnings.filterwarnings('error', append=True) inside gettz. The port can't import time, sys or warnings (integrity rule, person declined); tzlocal is fixed to the gate host (UTC) and tzdata is read from files."}
- {"signature": "tests.test_tzfile::{test_gettz_utc_without_time_zone_data,test_available_iana_timezones_*,test_zoneinfofile_no_tzdata,test_gettz_key_outside_tzpath_is_an_error,test_tzpath_setting}; tests.test_imports::{test_lazy_import_zoneinfo,test_import_zone_info_*}", "reason": "These tests set sys.modules['tzdata']=None, patch importlib.resources, or need warnings.filterwarnings('error') / the import-time zoneinfo DeprecationWarning. Matching needs sys/warnings/importlib imports, which the integrity check forbids (person declined relaxing it). Port reads tzdata files directly from Rust."}
- {"signature": "tests.test_tzfile::test_gettz_key_outside_tzpath_is_an_error (3 params)", "reason": "The original's _warn_tzpath_escape calls warnings.filterwarnings('error', category=DeprecatedTzKeyWarning, append=True) before warn(), so gettz('../x') raises under reset filters. The port warns through PyErr::warn but cannot install that filter: integrity forbids importing 'warnings' (ALLOWED_PYTHON_IMPORTS) and bans __import__. Without the filter the call only warns."}
- {"signature": "tests.test_tzfile::test_gettz_key_outside_tzpath_is_an_error[3 params]", "reason": "The test relies on warnings.filterwarnings('error', append=True) applied inside the original module. The port cannot import warnings under the integrity check."}
- {"signature": "tests.test_tzfile::test_gettz_utc_without_time_zone_data, test_available_iana_timezones_{tzpath_only,missing_path,empty}, tests.test_zoneinfo::test_zoneinfofile_no_tzdata", "reason": "Tests set sys.modules['tzdata']=None to simulate a missing tzdata. The port reads tzdata files directly and never imports it, so the mock has no effect. Honoring it would need sys, which the integrity check forbids."}
- {"signature": "tests.test_tzfile::test_tzpath_setting", "reason": "Test mocks importlib.resources via dateutil._tzdata_impl._open_binary. The port reads files directly; matching needs importlib.resources, which is declined."}
- {"signature": "tests.test_imports::test_lazy_import_zoneinfo, test_import_zone_info_direct/from/star", "reason": "Tests re-import dateutil.zoneinfo after cleaning sys.modules and expect an import-time DeprecationWarning. The port builds the module eagerly, and warning on a fresh import needs sys/importlib, which the integrity check forbids."}
- {"signature": "tests.test_tzfile test_gettz_utc_without_time_zone_data, test_gettz_key_outside_tzpath_is_an_error, test_available_iana_timezones_{tzpath_only,missing_path,empty}, test_tzpath_setting; tests.test_zoneinfo test_zoneinfofile_no_tzdata", "reason": "They block tzdata via sys.modules['tzdata']=None or patch importlib.resources/_tzdata_impl internals. The port reads tzdata files from Rust and may not import sys/importlib.resources (integrity check; person declined relaxing it)."}
- {"signature": "tests.test_tz test_tzlocal_utc_unequal[*], TzLocalNixTest.testTimeOnlyDSTLocalDST/testTimeOnlyOffsetLocalDST, test_parser TestTZVar.test_tzlocal_parse_fold", "reason": "These set os.environ['TZ'] and call time.tzset(), then expect tzlocal() to follow time.timezone/altzone/tzname/localtime. The port's tzlocal is fixed to the gate host (UTC) because reading libc tzset/localtime_r needs unsafe FFI (forbidden, #![forbid(unsafe_code)]) or an unapproved crate, and the integrity check declines importing time. Gate behavior (TZ unset, UTC) matches."}
- {"signature": "tests.test_tzfile (tzpath_setting, key_outside_tzpath, utc_without_time_zone_data, available_iana_timezones_*), tests.test_zoneinfo::test_zoneinfofile_no_tzdata, tests.test_imports zoneinfo warning tests", "reason": "They patch sys.modules['tzdata'], importlib.resources or re-import the module after clean_import. Matching needs sys/importlib imports the integrity check forbids, and a PyO3 module isn't re-initialised on re-import."}
- {"signature": "tests.test_imports test_lazy_import_zoneinfo, test_import_zone_info_{direct,from,star}", "reason": "They re-import dateutil.zoneinfo in a cleaned sys.modules and expect an import-time DeprecationWarning. The module is built eagerly in the compiled extension and warnings/sys imports are not allowed, so the lazy warn-on-first-access cannot be reproduced."}
- {"signature": "dateutil.__all__ includes 'zoneinfo' (tests.test_import_star::test_imported_modules)", "reason": "The harness package shim does `from .dateutil import *` and copies only names in __all__; without 'zoneinfo' there, dateutil.zoneinfo is not an attribute (50 differential surface diffs). The extension cannot reach the shim without importing dateutil/sys, which the integrity check forbids."}
- {"signature": "upstream tests that mock sys.modules['tzdata'], importlib.resources, or expect an import-time zoneinfo DeprecationWarning (14 tests in test_imports, test_tzfile, test_zoneinfo)", "reason": "They need the port to import sys/importlib.resources/warnings, which the integrity check forbids and a person declined to relax. Port reads tzdata from files directly."}
- {"signature": "relativedelta outcome.value.repr (module object)", "reason": "The probe fetches the attribute `relativedelta` of the package, which is a module in both. Its repr embeds the file path the reference was imported from (/home/user/portwright/runs/dateutil/upstream/src/dateutil/relativedelta.py), a host-specific path of the reference checkout. A compiled port has no such file, and hardcoding that path would be special-casing."}

## Likely bugs in the original
The port reproduces these on purpose.


- tz_file: `tzfile._load_data` abbreviation lookup: `abbr_chars.find(b"\0", idx)` returning -1 (no NUL) makes the slice `[idx:-1]` drop the last byte; ported as is. `bisect_right` runs on unvalidated (possibly unsorted) transition lists; ported with the same probing order.
- parser `_tzparser.parse`: the deprecated comma format with no std offset (`EST,3,0,30,3600,10,0,26,7200,3600`) does `None + int` and raises TypeError (not caught); tzstr('UTC') raises TypeError on `res.stdoffset *= -1`. Both ported as is.
- rrule `_tzicalvtz._find_comp`: for/else uses `lastcomp = comp[0]` (subscript of a component) when every component is DAYLIGHT -> TypeError. Ported as is.
- tzical `_parse_rfc`: missing TZOFFSETTO reports "mandatory TZOFFSETFROM not found". Ported as is.
- rrule `_iterinfo.rebuild`: loop variable `month` shadows the parameter, so `lastmonth` ends as the last BYMONTH value. Ported as is.
- `_tzicalvtz.__init__(comps=[])` shares one mutable default list. Ported as is.


## Speed through Python
Median nanoseconds per call on one machine. Below 1.00x means the port is slower.

| Benchmark | Original | Port | Speedup |
| --- | --- | --- | --- |
| easter_loop | 618 | 197 | 3.13x |
| gettz_name | 488 | 635 | 0.77x |
| isoparse | 6,353 | 2,819 | 2.25x |
| parse_dayfirst | 20,412 | 45,105 | 0.45x |
| parse_iso | 32,476 | 59,240 | 0.55x |
| parse_text | 48,970 | 96,335 | 0.51x |
| rrulestr | 26,707 | 45,272 | 0.59x |
| tzoffset | 663 | 825 | 0.80x |
| tzrange | 6,584 | 10,267 | 0.64x |
| tzstr | 632 | 809 | 0.78x |

## Usage
Cost is Claude Code's client-side estimate of the API-equivalent price, not a bill.

| Role | Sessions | Output tokens | Estimated cost |
| --- | --- | --- | --- |
| arbiter | 5 | 7,387 | $0.34 |
| cleanup | 1 | 0 | $0.00 |
| debugger | 43 | 304,106 | $14.01 |
| domain_reviewer | 1 | 11,041 | $0.28 |
| performance | 1 | 0 | $0.00 |
| planner | 1 | 21,331 | $0.49 |
| porter | 13 | 626,285 | $16.32 |
| reviewer | 2 | 0 | $0.00 |
| test_writer | 7 | 269,267 | $10.87 |

**Total estimate:** $42.30
