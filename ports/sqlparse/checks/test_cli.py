import sys, os
sys.path.insert(0, os.path.dirname(__file__))
from hypothesis import given, settings, strategies as st, HealthCheck
from portwright.compare import same, get, PythonExpression
from portwright.compare.strategies import text
from sqlgen import inst, m

SETTINGS = settings(deadline=None, suppress_health_check=list(HealthCheck))
FILES = "/work/upstream/tests/files/"
REAL = [FILES + n for n in ("begintag.sql", "dashcomment.sql", "function.sql", "function_psql.sql", "casewhen_procedure.sql",
                           "multiple_case_in_begin.sql", "mysql_handler.sql", "stream.sql", "encoding_utf8.sql", "encoding_gbk.sql",
                           "test_cp1251.sql", "begintag_2.sql", "function_psql2.sql", "_Make_DirEntry.sql")]
BAD = ["/nonexistent/x.sql", "/tmp", "", "/work/upstream/tests/files/nope.sql", "/proc/self/mem_nonexistent"]

flags = st.one_of(
    st.sampled_from([["-k", "upper"], ["-k", "lower"], ["--keywords", "capitalize"], ["-k", "bogus"], ["-i", "upper"], ["--identifiers", "lower"],
                     ["-l", "python"], ["-l", "php"], ["--language", "ruby"], ["--strip-comments"], ["-r"], ["--reindent"],
                     ["--indent_width", "4"], ["--indent_width", "0"], ["--indent_width", "x"], ["--indent_width=-3"], ["--indent_after_first"],
                     ["--indent_columns"], ["-a"], ["--reindent_aligned"], ["-s"], ["--use_space_around_operators"],
                     ["--wrap_after", "10"], ["--wrap_after", "-1"], ["--comma_first", "x"], ["--comma_first", ""], ["--comma_first", "False"],
                     ["--compact", "1"], ["--compact", ""], ["--encoding", "latin-1"], ["--encoding", "ascii"], ["--encoding", "bogus"],
                     ["--encoding=utf-16"], ["-o", "/nonexistent/dir/out.sql"], ["--outfile", "/nonexistent/out"], ["--in-place"],
                     ["--version"], ["-h"], ["--help"], ["--bogus"], ["-k"], ["-x"], ["--ind"], ["--indent_w", "3"], ["--rein"], ["--"]]),
    st.just([]))


@SETTINGS
@given(st.lists(flags, max_size=5).map(lambda l: [x for f in l for x in f]), st.lists(st.sampled_from(REAL + BAD), max_size=2))
def test_parse_args(opts, files):
    p = inst("cli.create_parser")
    if p is None:
        return
    p.call("parse_args", opts + files)
    p.call("parse_args", files + opts)
    p.call("parse_args", [])
    p.call("format_usage")
    p.call("format_help")
    p.get("prog")
    p.get("description")
    p.call("parse_args", ["-"] + opts)


@SETTINGS
@given(st.lists(flags, max_size=5).map(lambda l: [x for f in l for x in f]), st.lists(st.sampled_from(REAL), min_size=1, max_size=1))
def test_main_real_files(opts, files):
    # never combine with --in-place on real files
    opts = [o for o in opts if o != "--in-place"]
    same("cli.main", opts + files)
    same("cli.main", files + opts)


@SETTINGS
@given(st.lists(flags, max_size=4).map(lambda l: [x for f in l for x in f]), st.lists(st.sampled_from(BAD), min_size=1, max_size=3),
       st.booleans())
def test_main_missing_files(opts, files, inplace):
    # nonexistent inputs: read errors, argument-combination errors, never writes
    args = opts + files + (["--in-place"] if inplace else [])
    same("cli.main", args)
    same("cli.main", ["-", "--in-place"] + opts)
    same("cli.main", ["--in-place", "-", "/nonexistent/a"])
    same("cli.main", ["/nonexistent/a", "/nonexistent/b"])
    same("cli.main", ["-o", "/nonexistent/o", "/nonexistent/a", "/nonexistent/b"])
    same("cli.main", ["-o", "/nonexistent/o", "/nonexistent/a", "/nonexistent/b", "--in-place"])


@SETTINGS
@given(st.sampled_from(REAL), st.sampled_from(["-o", "--outfile"]), st.sampled_from(["/nonexistent/d/out.sql", "/proc/nope/x", "/"]),
       st.lists(flags, max_size=3).map(lambda l: [x for f in l for x in f]))
def test_main_unwritable_outfile(f, o, out, opts):
    opts = [x for x in opts if x not in ("-o", "--outfile", "--in-place") and not x.startswith("/")]
    same("cli.main", [f, o, out])
    same("cli.main", opts + [f, o, out]) if "--version" not in opts else None


@SETTINGS
@given(st.sampled_from(REAL), st.sampled_from(["python", "php"]), st.sampled_from(["upper", "lower", None]), st.booleans(), st.booleans(), st.booleans(),
       st.sampled_from([1, 2, 4, 8]), st.sampled_from(["utf-8", "latin-1", "cp1251", "gbk", "utf-16"]))
def test_main_combos(f, lang, case, reindent, aligned, strip, width, enc):
    args = [f, "-l", lang, "--encoding", enc, "--indent_width", str(width)]
    if case:
        args += ["-k", case, "-i", case]
    if reindent:
        args.append("-r")
    if aligned:
        args.append("-a")
    if strip:
        args += ["--strip-comments", "-s"]
    same("cli.main", args)
    same("cli.main", [f, "-r", "--indent_columns", "--wrap_after", str(width * 5), "--comma_first", "1", "--compact", "1"])
    same("cli.main", ["--indent_after_first", "-r", f])
    same("cli.main", ["-a", f])


@SETTINGS
@given(st.lists(st.text(max_size=3), max_size=3))
def test_main_garbage_args(args):
    args = [a for a in args if a != "-" and not a.startswith("-o") and "in-place" not in a and not a.startswith("--i")]
    same("cli.main", args)
    same("cli.main", [None])
    same("cli.main", 5)
    same("cli.main", "x")
