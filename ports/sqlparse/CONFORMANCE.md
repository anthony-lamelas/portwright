# Conformance report: sqlparse

**Experimental, unofficial Rust port. Not affiliated with or endorsed by the original authors, and not actively maintained.**

- **Original:** https://github.com/andialbrecht/sqlparse at commit `09dbe1eec31ed1b3cd05366748865f11ba427d32`

- **Result:** matched on what was tested


This report shows the port matched the original on the inputs tested. It doesn't prove the two are equivalent.

## Gates
| Gate | Result | Detail |
| --- | --- | --- |
| canaries | pass | caught 150/150 planted bugs (100%, minimum 85%) |
| cleanup | pass | Rust lines went from 14303 to 14299 (5% growth allowed) |
| coverage | pass | checks reach 86.1% of the original (minimum 80%) |
| differential_py3.13 | FAIL | Python 3.13: 3 kinds of difference |
| drop_in | pass | 2 dependents, 3746 tests: none fails with the port that passed with the original |
| fuzz | pass | no crashes in 6 targets, 120s each |
| holdout_tests | pass | 538/538 upstream tests pass |
| main_build | pass | the Python package builds |
| main_differential | pass | no differences for all APIs across 324205 calls |
| main_integrity | pass | no integrity problems |
| main_license | pass | credit is present and all dependency licenses are allowed |
| main_rust_quality | pass | rustfmt, Clippy, and Rust tests pass |
| main_upstream_tests | pass | 447/447 upstream tests pass |
| performance-1 | pass | 9 faster, 0 slower (noise threshold 5%) |
| performance-2 | FAIL | the agent changed nothing |
| plain_replay | pass | 100 sampled calls match outside the comparison |
| rust_coverage | pass | checks reach 83.3% of Rust lines and 81.9% of functions |
| rust_mutation | pass | checks caught 25/33 Rust mutants (76%, minimum 60%); 7 not viable |
| self_comparison | FAIL | changes discarded, because the checks disagree with the original itself: APIs rarely returning normally: AlignedIndentFilter [round trip], ArgumentParser [round trip], DelimitedSpans [round trip], IdentifierCaseFilter [round trip], KeywordCaseFilter [round trip], Lexer [round trip], OutputPHPFilter [round trip], OutputPythonFilter [round trip], ReindentFilter [round trip], RightMarginFilter [round trip], SerializerUnicode [round trip], SpacesAroundOperatorsFilter [round trip], StripCommentsFilter [round trip], StripTrailingSemicolonFilter [round trip], StripWhitespaceFilter [round trip], Token.tokens, TruncateStringFilter [round trip], _GeneratorContextManager [round trip] |
| self_comparison_after_final_review | FAIL | changes discarded, because the checks disagree with the original itself: APIs rarely returning normally: AlignedIndentFilter [round trip], ArgumentParser [round trip], DelimitedSpans [round trip], IdentifierCaseFilter [round trip], KeywordCaseFilter [round trip], Lexer [round trip], OutputPHPFilter [round trip], OutputPythonFilter [round trip], ReindentFilter [round trip], RightMarginFilter [round trip], SerializerUnicode [round trip], SpacesAroundOperatorsFilter [round trip], StripCommentsFilter [round trip], StripTrailingSemicolonFilter [round trip], StripWhitespaceFilter [round trip], TruncateStringFilter [round trip], _GeneratorContextManager [round trip], cli.__all__, formatter.__all__ |
| self_comparison_after_review | FAIL | changes discarded, because the checks disagree with the original itself: 1 kinds of difference, 1 failed tests; APIs rarely returning normally: AlignedIndentFilter [round trip], ArgumentParser [round trip], DelimitedSpans [round trip], IdentifierCaseFilter [round trip], KeywordCaseFilter [round trip], Lexer [round trip], OutputPHPFilter [round trip], OutputPythonFilter [round trip], ReindentFilter [round trip], RightMarginFilter [round trip], SerializerUnicode [round trip], SpacesAroundOperatorsFilter [round trip], StripCommentsFilter [round trip], StripTrailingSemicolonFilter [round trip], StripWhitespaceFilter [round trip], TruncateStringFilter [round trip], _GeneratorContextManager [round trip] |
| upstream_baseline | pass | 538/538 upstream tests pass |

## Python 3.13
`differential_py3.13` compares the finished port with the original, both on Python 3.13. It is informational: agents don't fix what it finds.

- **Fixed:** 38 kinds where an invalid regex (`sql.Token.match` with `regex=True`, `lexer.Lexer.set_SQL_REGEX`) raised a stand-in class named `error`, while the original raises the interpreter's `re.error` (`re.PatternError` on 3.13). The port now raises the interpreter's own `re.error`, with `re` approved for the bindings by the user. This also fixes `except re.error` in user code on 3.12, which didn't catch the stand-in.
- **Accepted by a person:** 3 kinds of argparse help text (`ArgumentParser.format_help`, `ArgumentParser.parse_args`, and `cli.main` with `-h`). 3.13's argparse lays out help differently, and the port matches 3.12's layout exactly. The difference is layout only, reached through `-h`, and following each Python's layout in Rust would break again with every release. It isn't entered as a harness approval, because an approval applies on every Python and would hide a real `cli.main` output difference on 3.12. So this gate still reports these 3 kinds.

## Bugs the checks didn't catch
Planted bugs that went unnoticed are blind spots in this report.

**In copies of the Python:**
None.

**In the Rust:**
- `crates/sqlparse-port-core/src/grouping.rs:283` in `check_limits`: >=
- `crates/sqlparse-port-py/src/engine.rs:44` in `group_err`: 
- `crates/sqlparse-port-core/src/sql.rs:665` in `Tree::token_at_offset`: ||
- `crates/sqlparse-port-core/src/lexer.rs:108` in `SourceText::first_match`: Ok(Some((0, 1)))
- `crates/sqlparse-port-core/src/grouping.rs:290` in `check_limits`: ==
- `crates/sqlparse-port-py/src/cli.rs:474` in `ArgumentParser::print_to`: true
- `crates/sqlparse-port-core/src/splitter.rs:72` in `Splitter::handle_nested_block`: !=
- `crates/sqlparse-port-py/src/cli.rs:638` in `main`: <

## Upstream tests
64 test functions were held back from agents and run only by the harness.

**Failing tests that use private internals or mocks** (reported, not blocking):
None.

## Approved differences
- engine.grouping outcome.value.repr
- engine outcome.value.repr
- cli outcome.value.repr
- engine.FilterStack.enable_grouping (object, none) outcome.args.v[0].v (approved by the arbiter)
- engine.FilterStack.enable_grouping (object, str) outcome.args.v[0].v (approved by the arbiter)
- engine.FilterStack.enable_grouping (object, list) outcome.args.v[0].v (approved by the arbiter)
- engine.FilterStack.enable_grouping (object, int) outcome.args.v[0].v (approved by the arbiter)

## Held for a person
The arbiter judged these too important to decide itself. Nothing was approved for them; the run went on with everything else.

- [final_parity] integrity ALLOWED_PYTHON_IMPORTS += sys: Two attempts asked to widen the integrity gate's import allowlist so cli.main can use sys.stdin/stdout/stderr. That is a change to a check, not one of the frozen files I may grant, and the missing sys streams cause 9 ordinary upstream test_cli failures (capsys/capfd), so a person should decide. Nothing is approved.
- [final_parity] differences: pickle/copy round-trip kinds, value.length of StatementSplitter.process/__all__/mro, Lexer._keywords, DelimitedSpans.openers, Statement.__str__, Statement._pprint_tree, FilterStack.enable_grouping args: These change observable results or exception kinds on ordinary inputs (output lengths, __str__, pickling), so they are not harmless host artifacts. Each needs a person or a code fix. None approved.
- [final_parity] pickle/copy round-trip kinds and types (all [round trip] signatures), StatementSplitter.process value.v.length (all signatures), ArgumentParser.parse_args mro.length, __all__ length, Lexer._keywords, DelimitedSpans.openers, Statement.__str__, Statement._pprint_tree: They change results or exception kinds on ordinary input (outputs, str(), pickling), and the debuggers haven't fixed them in 5 rounds. A person must decide, or a code fix is needed. None approved.

## Decisions made during the run
The arbiter (an agent) or the harness made these where runs used to stop for a person (#102), each with its reason. Agents followed them; a person can reverse any with `portwright.cli approve --remove`, `decide`, and `--redo`.

- [harness] grant `crates/sqlparse-port-py/src/lib.rs`. Why: routine, as two attempts asked; every change still passes every gate.
- [final_parity] hold `integrity ALLOWED_PYTHON_IMPORTS += sys`. Why: Two attempts asked to widen the integrity gate's import allowlist so cli.main can use sys.stdin/stdout/stderr. That is a change to a check, not one of the frozen files I may grant, and the missing sys streams cause 9 ordinary upstream test_cli failures (capsys/capfd), so a person should decide. Nothing is approved. Rejected: Approving the allowlist change just to pass upstream_tests; rejected because I can't grant it and it loosens an integrity check.
- [final_parity] hold `differences: pickle/copy round-trip kinds, value.length of StatementSplitter.process/__all__/mro, Lexer._keywords, DelimitedSpans.openers, Statement.__str__, Statement._pprint_tree, FilterStack.enable_grouping args`. Why: These change observable results or exception kinds on ordinary inputs (output lengths, __str__, pickling), so they are not harmless host artifacts. Each needs a person or a code fix. None approved. Rejected: Approving them as repr or internal differences; rejected because they affect results.
- [final_parity] rule: For the CLI, read and write through the current sys.stdin.buffer, sys.stdout and sys.stderr objects as the original does (looked up at call time, not cached or replaced by fds 0/1/2), so capsys/capfd and monkeypatched streams work. Use PyO3 to reach them if the integrity gate allows it; otherwise report and wait for a person's decision on the sys import.. Why: Faithfulness to the original's observable behavior under upstream test_cli. Rejected: Using raw file descriptors, which cannot see swapped streams.
- [final_parity] approve_difference `engine.FilterStack.enable_grouping (object, none) outcome.args.v[0].v`. Why: Same TypeError type; only the arity-error text differs (PyO3's wording vs CPython's for a Python def). CPython-internal message text, harmless. Rejected: Hold; rejected because the exception type and args count match.
- [final_parity] approve_difference `engine.FilterStack.enable_grouping (object, str) outcome.args.v[0].v`. Why: Same as above: arity-error wording only. Rejected: Hold.
- [final_parity] approve_difference `engine.FilterStack.enable_grouping (object, list) outcome.args.v[0].v`. Why: Same as above: arity-error wording only. Rejected: Hold.
- [final_parity] approve_difference `engine.FilterStack.enable_grouping (object, int) outcome.args.v[0].v`. Why: Same as above: arity-error wording only. Rejected: Hold.
- [final_parity] rule: Fix, don't excuse, the result-changing differences: (1) pyclass instances must pickle/copy like the original, so a round trip returns an equal object, or raises the same exception type where the original does. (2) StatementSplitter.process must yield the same number of statements as the original, including for an empty list and for token lists built from sqlparse.tokens. (3) Statement.__str__ and _pprint_tree, __all__, Lexer._keywords and DelimitedSpans.openers must return the original's values. (4) ArgumentParser.parse_args results must have the original's class hierarchy (mro length). Run the harness's differential on these before reporting done.. Why: These change ordinary results, so they were held and can't be approved. Agents keep leaving them, so this rule makes them explicit fix targets. Rejected: Approving them as internal differences.
- [final_parity] hold `pickle/copy round-trip kinds and types (all [round trip] signatures), StatementSplitter.process value.v.length (all signatures), ArgumentParser.parse_args mro.length, __all__ length, Lexer._keywords, DelimitedSpans.openers, Statement.__str__, Statement._pprint_tree`. Why: They change results or exception kinds on ordinary input (outputs, str(), pickling), and the debuggers haven't fixed them in 5 rounds. A person must decide, or a code fix is needed. None approved. Rejected: Approve as harmless.
- [long1] rule: A differential timeout (pytest exit -1, 'check run timed out') is a real failure, not a gate problem. Find the call that hangs or is far slower than the original (infinite loop or non-advancing cursor in the lexer/StatementSplitter/grouping loops, repeated re-lexing or re-copying of token lists per call, quadratic token_index/parent lookups, catastrophic backtracking in fancy-regex) by running the upstream tests and the differential per module with a per-test timeout. Fix it so the port has the original's algorithmic complexity and terminates on every input the original terminates on. Don't skip, shrink, or special-case inputs; don't work around the timeout.. Why: The differential reported no differences; it never ran because it timed out, so the cause is a performance or non-termination bug in the port. Nothing here needs a grant: the three frozen files are not implicated by the evidence. Rejected: Granting error.rs, tokens.rs or portwright_submodules.rs: rejected, no evidence they cause the hang. Approving a difference: none was reported.

## Python modules approved for the bindings
The integrity gate lets the PyO3 layer import these, because the original's public API is built on them. Work done inside them is Python, not Rust.
- `re`

## Rulings by a person
Agents had to follow these. Some accept differences that the list above doesn't show.

- Task lexer was given 3 more attempts. Four of its five attempts were spent on a harness bug (#111, fixed): checks building arguments with sqlparse.parse crashed the worker. Two real differences remain: Lexer.set_SQL_REGEX must accept keywords.PROCESS_AS_KEYWORD (and token types) as rule actions, as the original does.
- Task engine was given 5 more attempts. Most remaining differences are in the merged sql code (token_index, token_next_by, token_prev, get_alias): the sql task's gate deferred every call built with sqlparse.parse (#111), so they first appear now that engine ports parse. Fix them in the sql code; match the original's results, exception types and messages (e.g. its TypeError text for += on None).
- Task engine was given 4 more attempts. A full gate of attempt 10 found 518 kinds: 515 are one cause. AttributeError for a missing attribute says 'builtins.Token' object has no attribute X, where the original says 'Token' object ... (PyO3 forces a dotted tp_name). Don't fight tp_name: give the sql pyclasses a __getattr__ (called only after normal lookup fails) that raises AttributeError with the original's exact text, name and obj. The other two: Identifier.get_array_indices and Statement.get_type called unbound on another sql class (a Statement, a Function) must return like the original instead of raising. The grouping module repr difference is approved.
- Task engine was given 3 more attempts. A full gate of attempt 14 (same seed as before) leaves one cause in 253 of 254 kinds: TokenList.token_next called unbound on a leaf Token with a non-int idx (e.g. 'x'). The original does 'if idx is None: return None, None' then 'idx += 1' before it touches self, so it raises CPython's TypeError for += ("can only concatenate str (not \"int\") to str"). The port touches self first and raises AttributeError. Do the None check and the Python += on idx first, exactly as the original orders them, in token_next (and token_prev, which calls it). The engine package repr is approved like grouping's.
- Task engine was given 3 more attempts. Attempt 17 left only TokenList.token_next_by (a few kinds), the same ordering bug as token_next: on a leaf Token with idx='x' the original raises TypeError from its first line 'idx += 1', before self.tokens is touched; the port raises AttributeError. Apply the rule to every sql method: run the original's argument operations in its exact order (None checks, idx += 1, isinstance on funcs, range(start, end)) before touching self, so wrong-type arguments fail the same way. Check token_next_by, token_not_matching, token_matching, _token_matching, token_prev, token_next and token_index.
- Task engine was given 3 more attempts. Correction to my earlier hint (my mistake): follow Python's evaluation order exactly, not 'all argument checks first'. token_next_by is: (1) idx += 1 (TypeError for a str idx); (2) the attribute lookup self._token_matching, which raises AttributeError on a leaf Token ("'Token' object has no attribute '_token_matching'"), before any use of end; (3) only inside _token_matching on a TokenList: 'if start is None: return None', funcs to a tuple, then range(start, end), using len(self.tokens) only when end is None. So token_next_by(leaf, ..., idx=-1, end='x') raises AttributeError, and token_next_by(leaf, ..., idx='x') raises TypeError. Apply the same literal order to token_next, token_prev, token_matching and token_not_matching.
- Task formatter_cli was given 2 more attempts. The only remaining difference, the sqlparse.cli module repr (no source path in a compiled module), is now approved like the grouping and engine reprs. No code change is needed for it.
- Task formatter_cli was given 2 more attempts. Module reprs no longer include the source file path (harness fix #301), so the sqlparse.filters repr difference is gone. No code change is needed for it.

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

## Differences agents proposed (not approved unless listed above)
The final comparison finds no differences outside the approved list. So each proposal below was fixed later, is covered by an approved difference or a ruling, or concerns inputs the comparison doesn't judge, such as calls where the original times out.

- {"signature": "repr(sqlparse.engine.grouping)", "reason": "Original repr includes `from '<path>/grouping.py'` because the module is a source file; the port module is built natively and has no __file__, so repr is `<module 'sqlparse.engine.grouping'>`. A fake path would be misleading."}
- {"signature": "engine() outcome.value.repr", "reason": "Module repr lacks `from '<path>'` since the module is built in Rust with no __file__; same kind as the approved grouping module repr difference."}
- {"signature": "engine() outcome.value.repr", "reason": "repr of the engine submodule lacks \"from '<path>'\" since the port is a native extension with no source file; same kind as the approved grouping module repr difference."}
- {"signature": "engine.grouping outcome.value.repr", "reason": "Native module has no __file__, so repr lacks from-path suffix."}
- {"signature": "repr(sqlparse.engine.grouping)", "reason": "Original module repr includes `from '<path>/grouping.py'` (source file path); the native submodule has no source file, and any path would be a fabricated one."}
- {"signature": "filters.output.OutputFilter.process with a subclass whose _process returns iter(stream)", "reason": "The original stores the raw iterator in stmt.tokens (later consumed by str()); the port's TokenList.tokens setter always materializes a list of tokens."}
- {"signature": "__all__ outcome.value.v.length", "reason": "The wheel's generated __init__ does `from .sqlparse import *` and copies the native module's __all__, so parse/parsestream/format/split/__version__ and the submodule names must be listed for the top-level API to exist. The original's __all__ has only 6 names. Cannot be avoided without changing generated Python."}
- {"signature": "lexer.tokenize / sql.Token.flatten return type (types.GeneratorType)", "reason": "Upstream tests assert isinstance(result, types.GeneratorType). A Rust/PyO3 object cannot be a CPython generator without executing Python source (forbidden by integrity gate). Behavior (lazy iteration, values) matches; only the concrete type differs."}
- {"signature": "__all__", "reason": "The package __init__ is fixed (`from .sqlparse import *; __all__ = sqlparse.__all__`), so the native module's __all__ must also list parse/parsestream/format/split/__version__ for them to be importable from `sqlparse`. The original's __all__ is the 6 submodules only; both cannot hold with the fixed __init__."}
- {"signature": "cli outcome.value.repr", "reason": "repr of the extension submodule lacks the file path ('<module 'cli'>' vs '<module 'sqlparse.cli' from ...>'); same class as the approved grouping/engine module repr"}
- {"signature": "cli outcome.value.repr", "reason": "repr of the sqlparse.cli module: original shows \"from '<path>/cli.py'\" (source file path); the native extension module has no .py file. Same class as the approved grouping/engine module repr differences."}
- {"signature": "cli outcome.value.repr", "reason": "repr of the sqlparse.cli module object: original includes \"from '<path>/cli.py'\" of the upstream checkout; the port is a compiled module with no such file. Same class of module-repr difference already approved for grouping and engine."}
- {"signature": "cli outcome.value.repr: <module 'sqlparse.cli'> vs <module 'sqlparse.cli' from '<upstream path>/sqlparse/cli.py'>", "reason": "Module repr embeds the upstream source file path, which a compiled Rust module has no file for; same kind as the approved grouping/engine module repr difference."}
- {"signature": "cli() differs at outcome.value.repr", "reason": "repr of the sqlparse.cli module object: original shows \"<module 'sqlparse.cli' from '<path of cli.py>'>\"; a compiled extension module has no source file, and the path is host-specific (like the already approved engine/grouping package repr). Same for every port submodule."}
- {"signature": "filters() outcome.value.repr", "reason": "repr of the sqlparse.filters package includes the original's source path ('from .../sqlparse/filters/__init__.py'); a compiled module has no source file. Same cause as the approved grouping, engine and cli module reprs."}
- {"signature": "filters() outcome.value.repr", "reason": "Module repr of sqlparse.filters includes the original's source file path; a compiled module has none. Same class as the approved grouping/engine/cli module reprs."}
- {"signature": "sql.Token/TokenList attribute errors: 'sqlparse.sql.Token' object has no attribute 'foo' (original: 'Token' ...)", "reason": "PyO3 heap types carry the dotted tp_name, which CPython puts in AttributeError messages for setattr/getattr misses; also `.tokens` returns a fresh list (mutating it doesn't change the tree) and `NameAliasMixin.__bases__` is (TokenList,)."}

## Likely bugs in the original
The port reproduces these on purpose.

# Likely upstream bugs (reproduced, not fixed)
- `Function.get_window()`: `token_next_by(i=Over)` returns a tuple `(idx, tok)`, which is always truthy, so `if not over_clause` never fires. A Function without OVER raises AttributeError (`None.tokens`) instead of returning None.
- `formatter.validate_options`: the error for an invalid `reindent_aligned` formats `reindent` (not `reindent_aligned`) into the message.
- `RightMarginFilter.process` always raises NotImplementedError; `OutputFilter._process` too (base class).
- `TokenList.token_index` / `insert_*` with a token that isn't a child raise ValueError whose message embeds a repr with a memory address (checks avoid it).
- `utils.offset`/`utils.indent` (contextmanager without try/finally): an exception in the `with` body leaves the filter attribute changed. Reproduced.
- `Comment.is_multiline()` returns `[]` (not False) for an empty comment (`self.tokens and ...`).
- `Token.is_child_of(None)` is True for parentless tokens (`None == None`).
- `TokenList.token_index(token, start)` returns `start + position in tokens[start:]`, wrong for negative start.
- `RightMarginFilter.process` always raises NotImplementedError; `OutputFilter._process` (base) too. Reproduced.
- `formatter.validate_options`: invalid `reindent_aligned` message shows the `reindent` value (reproduced).
- `cli.main`: `--comma_first`/`--compact` use `type=bool`, so any non-empty string (even "False") is True (reproduced).


## Speed through Python
Median nanoseconds per call on one machine. Below 1.00x means the port is slower.

| Benchmark | Original | Port | Speedup |
| --- | --- | --- | --- |
| format_aligned | 885,794 | 763,383 | 1.16x |
| format_function | 1,487,450 | 704,299 | 2.11x |
| format_python | 8,340,638 | 2,761,254 | 3.02x |
| format_reindent | 18,416,040 | 16,461,134 | 1.12x |
| parse_multi | 28,588,098 | 2,748,250 | 10.40x |
| parse_plpgsql | 1,079,407 | 122,857 | 8.79x |
| parse_short | 358,079 | 48,576 | 7.37x |
| split_many | 22,672,931 | 4,968,353 | 4.56x |
| tokenize | 14,552,008 | 2,850,582 | 5.10x |

## Final design review (advisory, by a reviewer agent)
*The test writer's checks for this review's findings were rejected, so the findings below were not checked or fixed.*

# Rust review: /work/port (sqlparse port: core lib + PyO3 cdylib)

Assumed: `sqlparse-port-core` is a library, pure Rust, no PyO3. `sqlparse-port-py` is the binding. Both forbid `unsafe`. The code is reasonable overall. The core/py split is respected and errors are a real enum. I could not run clippy or tests: cargo failed with a permission error on the target dir. This is a read-only review, plus spot checks of the lines cited below. I did not run the differential, so I'm not claiming any behaviour difference.

## Must fix
1. **Regex errors are swallowed and backtracking is unbounded** (`core/src/pyregex.rs:556-558`, `py/src/sql.rs:1428`). `backtrack_limit(usize::MAX)` mirrors Python, but `fancy_regex` can still return `Err` at match time. Callers turn that into "no match" with `.unwrap_or(false)`. A run-time error then looks like a clean miss, and a pathological pattern or input can hang. The decisions file already records a differential timeout. Fix: return the match error to Python as an exception, and add a lexer regression test on long inputs.
   ```rust
   if re.is_match(&normalized).map_err(|e| SqlParseError::Value(e.to_string()))? { return Ok(true); }
   ```
2. **Held result-changing differences** (pickle/copy round trips, `StatementSplitter.process` count, `Statement.__str__`/`_pprint_tree`, `__all__`, `Lexer._keywords`, `DelimitedSpans.openers`, `parse_args` mro). The decisions file lists these as explicit fix targets. I did not re-verify them. They remain the top item for shipping.

## Should fix
3. **Mutex poisoning is ignored** (`py/src/sql.rs:25-27`). `lock()` uses `into_inner`, so a panic mid-edit leaves a half-updated tree that later calls keep using. Turn poison into a Python exception, or document why the tree is always consistent.
4. **Pattern cache allocates per lookup and is unbounded** (`core/src/pyregex.rs:548-554`, `py/src/lexer.rs:83`). `pattern.to_string()` runs on every hit, which is a hot path for regex-based token matching. Use a per-`fold` `HashMap<String, _>` with `get(&str)`, and cap the size (CPython's `re` cache holds 512).
5. **Oversized files** (`py/src/sql.rs` 2839 lines, `py/src/filters.rs` 1239, `py/src/filters/indent.rs` 1075, `core/src/sql.rs` 1091). Split `py/src/sql.rs` by concern (Token, TokenList, Statement/Identifier, arena and handle plumbing). `filters/indent.rs` and `filters.rs` hold algorithm logic in the PyO3 layer, while `core/src/filters.rs` is only 106 lines. Move the pure logic to the core so Rust users can reuse and test it.
6. **Thin Rust tests.** There are about 9 `#[test]`s in core and none in the py crate. Lexer, splitter, grouping and the `pyregex::translate` rules (Unicode `\d`/`\s`, `$`, `ſ`/`İ` folding) have no Rust-level tests. Add table tests, plus a proptest asserting no panics on arbitrary input. Fuzz targets exist in `fuzz/`, but I did not run them.
7. **Error enum shape** (`core/src/error.rs:8-16`). It is `#[non_exhaustive]` and uses `String` payloads. The variants mirror Python exception classes (`Parse`, `Type`, `Value`, `Recursion`), so Rust callers cannot match on what failed. Acceptable for a port. If the core is meant to be a standalone library, add structured variants. Check that it has `Display` and `std::error::Error` impls, as I only saw the head of the file.

## Consider
8. No `[lints]` table in the workspace `Cargo.toml` or the crates. Add `clippy::pedantic` (a subset), plus `unwrap_used` and `indexing_slicing` for core. This would catch the `unwrap_or(false)` swallowing only partly. It would catch indexing and `as` casts mechanically.
9. Each `tree()` access on `Mutex<Tree>` reconciles live handle lists (`py/src/sql.rs` around line 170). That may be O(live objects) per access. Profile it on large statements before deciding.
10. Offset handling by repeated `chars().count()` is quadratic in loops, e.g. around `get_token_at_offset`. Cache the offsets. I did not measure this.
11. The `#[allow(deprecated)]` uses that read refcounts (`py/src/sql.rs` around 1501 and 1541) depend on interpreter internals. Revisit when PyO3 offers a replacement.
12. `thread_local! DEPTH` (`py/src/utils.rs` around 548) imitates the recursion limit per thread. This is probably fine. Confirm it matches CPython's default of 1000.

## What's already good
- Clean two-crate split. The core has no PyO3 types, and the tree is an arena with ids, not `Rc<RefCell>`.
- `forbid(unsafe_code)` in both crates, and `overflow-checks = true` in release to mirror Python integers.
- The CLI now keeps a `PyOnceLock` stream getter (`py/src/cli.rs:100`), which is the approach the decisions call for.
- I found no special-casing of inputs in the lexer, splitter and grouping code I read. The rules are generic and cite the Python behaviour they copy.


## Usage
Cost is Claude Code's client-side estimate of the API-equivalent price, not a bill.

| Role | Sessions | Output tokens | Estimated cost |
| --- | --- | --- | --- |
| arbiter | 3 | 4,426 | $0.22 |
| cleanup | 1 | 79 | $0.14 |
| debugger | 62 | 453,796 | $23.73 |
| performance | 2 | 13,019 | $0.63 |
| planner | 2 | 19,023 | $0.44 |
| porter | 11 | 323,150 | $11.89 |
| reviewer | 2 | 7,432 | $0.31 |
| test_writer | 8 | 17,838 | $4.00 |

**Total estimate:** $41.35
