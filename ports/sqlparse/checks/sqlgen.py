"""Shared strategies and helpers for the sqlparse checks (inputs only; Python supplies answers)."""
from hypothesis import strategies as st
from portwright.compare import PythonExpression, same
from portwright.compare.strategies import text

# ----------------------------------------------------------------- SQL generation

KEYWORDS = [
    "select", "SELECT", "from", "where", "and", "or", "not", "in", "is", "null", "as", "on", "join",
    "left join", "inner join", "left outer join", "cross join", "natural join", "full outer join", "group by",
    "order by", "having", "limit", "offset", "union", "union all", "distinct", "insert", "into", "values",
    "update", "set", "delete", "create table", "create or replace", "drop", "alter", "table", "view", "index",
    "case", "when", "then", "else", "end", "between", "like", "not like", "ilike", "regexp", "exists",
    "if not exists", "begin", "declare", "for", "loop", "end loop", "if", "end if", "while", "end while",
    "asc", "desc", "nulls first", "asc nulls last", "over", "partition by", "with", "recursive", "returning",
    "primary key", "foreign key", "references", "default", "not null", "unique", "check", "constraint",
    "interval", "timestamp", "date", "time", "at time zone 'UTC'", "with time zone", "double precision",
    "int", "varchar", "text", "cast", "using", "except", "intersect", "lateral view explode", "go 3",
    "handler for", "return", "returns", "function", "procedure", "language", "plpgsql", "do", "merge",
    "replace", "explain", "analyze", "commit", "rollback", "grant", "revoke", "truncate", "exec", "call",
    "foreach", "elsif", "elseif", "repeat", "until", "case when", "end case", "window", "filter", "within group",
]
NAMES = ["a", "b", "foo", "bar", "t1", "tbl", "col_1", "x", "Y", "schema", "é", "naïve", "ünï", "a$b", "a#b",
         "@var", "#tmp", "##g", "_u", "id", "name", "count", "sum", "now", "coalesce", "ſ", "ı", "İ", "ß",
         "ordinal", "date", "year", "top", "range", "rows", "first", "last"]
QUOTED = ['"a b"', '"x""y"', '`t`', '`a``b`', '[x y]', "[col]", '"a\\"b"', '´q´', '"unterminated', '`unterminated',
          '""', '"."']
NUMS = ["0", "1", "42", "-1", "3.14", ".5", "5.", "1e10", "1E-5", "0xFF", "-0x1a", "1_000", "1a", "007", "٣", "1.2.3",
        "9" * 30]
STRS = ["'x'", "''", "'it''s'", "'a\\'b'", "'multi\nline'", "'unterminated", "'$$'", "'/*'", "'--'", "'é'",
        "'" + "long" * 20 + "'", "'a;b'", "' '", "'\\'", "'\r\n'"]
PLACEHOLDERS = ["?", "%s", "%(name)s", ":name", "$1", ":1", "$x", "%(a b)s", "?|", "?&", "%", "%(x)"]
OPS = ["+", "-", "*", "/", "%", "||", "&", "|", "^", "<<", ">>", "=", "<>", "!=", "<", ">", "<=", ">=", "~", "!~",
       "->", "->>", "#>", "#>>", "@>", "<@", ":=", "::", "==", "=>", "!", "@", "#", "#-", "-->", "<=>", "&&"]
PUNCT = [",", ";", ".", "(", ")", "[", "]", ":", " . ", ", ", " ,", ";;", "()", "[]", "(,)", ",,", ".."]
COMMENTS = ["-- c\n", "--c", "-- c\r\n", "/* c */", "/**/", "/*+ hint */", "--+ hint\n", "# c\n", "/* a\nb */",
            "/* unclosed", "*/", "/* /* */", "/*/", "-- /* \n", "/* -- */ ", "#+ x\n", "#x\n", "-- \r"]
DOLLAR = ["$$ x $$", "$tag$ body; ; $tag$", "$$", "$a$ $b$ $a$", "$$$$", "$1$", "a$$b$$", "$é$ x $é$", "$_$ y $_$"]
WS = [" ", " ", " ", "\n", "\t", "\r\n", "  ", "\r", "\n\n", "\x0b", "\x0c", " ", " ", " \n "]
SPECIAL = ["\\d", "\\x", "\\", "\\copy t", "GO", "go\n", "END", "end;", "x ::int", "a::b::c", "t.*", "*", "a.b.c",
           "a . b", "a .b", "a. b", ".b", "a.", "a[1]", "a[1][2]", "a[b+1]", "[1]", "a [1]", "x AT TIME ZONE 'UTC'",
           "ts::timestamp with time zone", "date '2020-01-01'", "interval '1 day'", "timestamp '2020' ",
           "f()", "f(a)", "f(a, b)", "f(*)", "f (a)", "f(a) over (partition by b order by c)",
           "f(a) over w", "f(a) filter (where x) over ()", "count(*) as c", "a as b", "a b", "a as", "as b",
           "(select 1)", "(select 1) as s", "(a, b)", "(a)", "((a))", "(", ")", "(()", "[a]", "{a}", "a = 1",
           "a:=1", "a := b", "a = b", "= 1", "a =", "a in (1,2)", "a not in (1)", "a is not null",
           "a between 1 and 2", "x like 'a%'", "case when a then b else c end", "case a when 1 then 2 end",
           "case when a then b when c then d end", "case when", "case end", "end case",
           "if x then y end if", "for i in 1..3 loop z end loop", "begin x; y; end", "begin", "begin end",
           "declare x int; begin y; end", "create function f() returns int as $$ select 1; $$ language sql",
           "-1", "- 1", "a-1", "a - 1", "1-1", "a*-1", "1 -- x\n+ 2", "union select", "values (1, 2), (3, 4)",
           "insert into t values (1)", "insert into t (a, b) values (1, 2)", "select 1 as a, 2 as b",
           "select a,b from t where x=1 and y=2 order by a desc, b asc nulls last",
           "select * from a join b on a.x = b.x left join c using (y)",
           "with q as (select 1) select * from q", "select a from t group by a having count(*) > 1",
           "select 1; select 2;", "select 1;;", ";", "; ;", "x;y", "update t set a = 1, b = 2 where c = 3",
           "delete from t where a = 1", "create table t (a int primary key, b varchar(10) not null)",
           "select a::int, b::text[], c::varchar(3)", "select a order by 1 desc", "a desc", "a asc, b desc",
           "select -x", "select +x", "select x -- trailing", "select 1 /* c */ , 2",
           "select a, -- c1\n b -- c2\n from t", "-- only comment", "/* only */", "select count(*)over()",
           "select \"a b\".c from d.e.f", "foreach x in y", "x.y.z.w", "a.b as c.d", "select ts at time zone 'x'",
           "select a from t where b in (select c from d where e = 1)", "select a || b, c + d * e - f / g % h",
           "select x from y limit 10 offset 5", "select a, b, c, d, e, f, g, h from t",
           "(select a from b) union (select c from d)", "select case when a > 1 then 'x' end as y",
           "case when a then (case when b then c end) end", "create index i on t (a, b desc)",
           "select ARRAY[1,2,3]", "select a[1:2]", "select x::int[]", "set @a = 1", "select @@x", "select #t",
           "'a' 'b'", "n'x'", "x'ab'", "select 1 'alias'", "select a \"alias\"", "select (1)alias",
           "select a, b, from", "select , a", "from from from", "where where", "order by order by",
           "select * from t where a = 1 group by b", "select distinct on (a) b from c",
           "alter table t add column c int", "drop table if exists t", "create view v as select 1",
           "explain select 1", "grant all on t to u", "begin transaction; commit;", "select a from b where c = 'it''s'",
           "select  a  ,  b ", "SELECT A FROM B", "SeLeCt a FrOm b", "select count(distinct a) from t",
           "select a /* x */ as /* y */ b", "select a as -- c\n b", "x --\n,y", "select (a + b) * c",
           "select (a)(b)", "f(a)(b)", "a(b)", "(a)b", "a.b()", "a.b(c)", "a.f(x) as z", "t.* , u.*",
           "select a is null, b is not null", "select not a", "select a and not b or c", "a = ", "= =",
           "end;", "end if;", "if; end", "begin; end;", "BEGIN\nSELECT 1;\nEND;", "case;", "loop; end loop;",
           "create or replace function f() returns trigger as $$ begin return new; end; $$ language plpgsql;",
           ]


def _frag():
    return st.one_of(
        st.sampled_from(KEYWORDS), st.sampled_from(NAMES), st.sampled_from(QUOTED), st.sampled_from(NUMS),
        st.sampled_from(STRS), st.sampled_from(PLACEHOLDERS), st.sampled_from(OPS), st.sampled_from(PUNCT),
        st.sampled_from(COMMENTS), st.sampled_from(DOLLAR), st.sampled_from(SPECIAL),
    )


def _soup():
    """Random tokens joined by random whitespace (or none)."""
    sep = st.sampled_from(WS + ["", ""])
    return st.lists(st.tuples(_frag(), sep), min_size=0, max_size=14).map(
        lambda ps: "".join(a + b for a, b in ps))


def _structured():
    """Mostly well-formed statements built from pieces."""
    ident = st.one_of(st.sampled_from(NAMES), st.sampled_from(QUOTED[:6]),
                      st.tuples(st.sampled_from(NAMES), st.sampled_from(NAMES)).map(lambda t: f"{t[0]}.{t[1]}"),
                      st.tuples(st.sampled_from(NAMES), st.sampled_from(NAMES), st.sampled_from(NAMES)).map(
                          lambda t: ".".join(t)),
                      st.sampled_from(NAMES).map(lambda n: n + ".*"), st.just("*"))
    atom = st.one_of(ident, st.sampled_from(NUMS[:8]), st.sampled_from(STRS[:6]), st.sampled_from(PLACEHOLDERS[:5]))
    expr = st.recursive(
        atom,
        lambda e: st.one_of(
            st.tuples(e, st.sampled_from(["+", "-", "*", "/", "%", "||", "=", "<>", "<", ">=", "and", "or", "like",
                                          "is", "in", "->", "::", "@>", ":="]), e).map(" ".join),
            st.tuples(e, st.sampled_from(["+", "=", "-", "*"]), e).map("".join),
            e.map(lambda x: f"({x})"),
            st.tuples(st.sampled_from(["f", "count", "sum", "coalesce", "x.f", "max"]),
                      st.lists(e, max_size=3)).map(lambda t: f"{t[0]}({', '.join(t[1])})"),
            st.tuples(e, st.sampled_from(["int", "text", "varchar(3)", "int[]", "timestamp with time zone"])).map(
                lambda t: f"{t[0]}::{t[1]}"),
            st.tuples(e, e, e).map(lambda t: f"case when {t[0]} then {t[1]} else {t[2]} end"),
            st.tuples(e, e).map(lambda t: f"case {t[0]} when {t[1]} then 1 end"),
            st.tuples(e, e).map(lambda t: f"{t[0]}[{t[1]}]"),
            e.map(lambda x: f"(select {x})"),
            st.tuples(e, st.sampled_from(["asc", "desc", "desc nulls first", "ASC NULLS LAST"])).map(" ".join),
            st.tuples(e, st.sampled_from(["as z", "z", "AS \"q\"", "as 'lit'", "as"])).map(" ".join),
            e.map(lambda x: f"f({x}) over (partition by a order by b)"),
            e.map(lambda x: f"{x} -- c\n"), e.map(lambda x: f"{x} /* c */"),
            e.map(lambda x: f"date {x}"),
        ),
        max_leaves=5)
    cols = st.lists(expr, min_size=1, max_size=4).map(", ".join)
    ws = st.sampled_from([" ", "\n", "  ", "\t", " \n", "\r\n"])

    def select(c, f, w, extra):
        parts = [f"select {c}"]
        if f:
            parts.append(f"from {f}")
        if w:
            parts.append(f"where {w}")
        parts.extend(extra)
        return "\n".join(parts) if len(c) % 2 else " ".join(parts)

    extra = st.lists(st.one_of(
        expr.map(lambda x: f"group by {x}"), expr.map(lambda x: f"having {x}"),
        st.lists(expr, min_size=1, max_size=3).map(lambda xs: "order by " + ", ".join(xs)),
        st.sampled_from(["limit 10", "limit 5 offset 2", "union select 1", "union all select 2",
                         "for update", "intersect select 3"])), max_size=3)
    frm = st.one_of(
        st.none(), ident,
        st.tuples(ident, st.sampled_from(["join", "left join", "inner join", "cross join", "full outer join"]),
                  ident, expr).map(lambda t: f"{t[0]} {t[1]} {t[2]} on {t[3]}"),
        st.tuples(ident, ident).map(lambda t: f"{t[0]} {t[1]}"),
        st.tuples(ident, ident).map(lambda t: f"{t[0]} as {t[1]}"),
        st.tuples(ident, ident).map(lambda t: f"{t[0]}, {t[1]}"),
        expr.map(lambda x: f"(select {x}) sub"),
    )
    sel = st.builds(select, cols, frm, st.one_of(st.none(), expr), extra)
    other = st.one_of(
        st.tuples(ident, st.lists(ident, max_size=3), st.lists(expr, min_size=1, max_size=3)).map(
            lambda t: f"insert into {t[0]} ({', '.join(t[1])}) values ({', '.join(t[2])})"),
        st.tuples(ident, st.lists(st.tuples(ident, expr), min_size=1, max_size=3), expr).map(
            lambda t: f"update {t[0]} set " + ", ".join(f"{a} = {b}" for a, b in t[1]) + f" where {t[2]}"),
        st.tuples(ident, expr).map(lambda t: f"delete from {t[0]} where {t[1]}"),
        st.tuples(ident, st.lists(st.tuples(ident, st.sampled_from(["int", "text", "varchar(10) not null",
                                                                    "int primary key", "numeric(5, 2) default 0"])),
                                  min_size=1, max_size=4)).map(
            lambda t: f"create table {t[0]} (" + ", ".join(f"{a} {b}" for a, b in t[1]) + ")"),
        st.tuples(ident, sel).map(lambda t: f"with {t[0]} as ({t[1]}) select * from {t[0]}"),
        expr.map(lambda x: f"if {x} then select 1; else select 2; end if"),
        expr.map(lambda x: f"begin select {x}; end"),
        expr.map(lambda x: f"create function f() returns int as $$ select {x}; $$ language sql"),
        expr.map(lambda x: f"for i in 1..10 loop select {x}; end loop"),
        st.lists(st.lists(expr, min_size=1, max_size=3).map(lambda xs: "(" + ", ".join(xs) + ")"),
                 min_size=1, max_size=3).map(lambda rows: "values " + ", ".join(rows)),
        expr,
    )
    stmt = st.one_of(sel, sel, other)
    return st.lists(st.tuples(stmt, st.sampled_from(["", ";", "; ", ";\n", " ;", ";;", "\n;\n"]), ws),
                    min_size=1, max_size=3).map(lambda ps: "".join(a + b + c for a, b, c in ps))


def _mix_text():
    """Real-ish SQL with arbitrary text spliced in."""
    return st.tuples(_structured(), text(max_size=6), st.integers(0, 400)).map(
        lambda t: t[0][:t[2] % (len(t[0]) + 1)] + t[1] + t[0][t[2] % (len(t[0]) + 1):])


sql_text = st.one_of(_structured(), _structured(), _soup(), _soup(), st.sampled_from(SPECIAL), _mix_text(),
                     text(max_size=30), st.just(""), st.sampled_from(WS).map(lambda w: w + "select 1" + w))
# smaller texts for tree walking (each walk makes many calls)
small_sql = st.one_of(_structured().filter(lambda s: len(s) < 160), _soup().filter(lambda s: len(s) < 120),
                      st.sampled_from(SPECIAL), _mix_text().filter(lambda s: len(s) < 140))

encodings = st.one_of(st.none(), st.sampled_from(["utf-8", "latin-1", "ascii", "utf-16", "cp1251", "gbk", "bogus", ""]))


sql_input = st.one_of(
    sql_text, sql_text, sql_text,
    sql_text.map(lambda s: s.encode("utf-8", "surrogatepass")),
    sql_text.map(lambda s: s.encode("latin-1", "replace")),
    sql_text.map(lambda s: bytearray(s.encode("utf-8", "replace"))),
    st.binary(max_size=12),
    st.sampled_from([None, 1, 1.5, [], ["select 1"], ("a",), {}, True, b"", ""]),
)

# ----------------------------------------------------------------- expressions evaluated on each side

IMP = "__import__('sqlparse')"


def lit(s):
    return ascii(s)


def stmt_expr(sql, path=()):
    """parse(sql)[0] (an empty Statement if there is none), then steps into .tokens[i % len]."""
    return PythonExpression(
        f"(lambda P: __import__('functools').reduce(lambda a, i: a.tokens[i % len(a.tokens)] "
        f"if getattr(a, 'tokens', None) else a, {list(path)!r}, P[0] if P else {IMP}.sql.Statement([])))"
        f"({IMP}.parse({lit(sql)}))")


def tokens_expr(sql, path=()):
    """The (grouped) token list of a parsed node."""
    return PythonExpression(f"(lambda n: list(getattr(n, 'tokens', [n])))({stmt_expr(sql, path).source})")


def raw_tokens_expr(sql):
    """An ungrouped statement's tokens, as the splitter makes them."""
    return PythonExpression(
        f"(list({IMP}.engine.StatementSplitter().process({IMP}.lexer.tokenize({lit(sql)}))) "
        f"or [{IMP}.sql.Statement([])])[0].tokens")


def raw_stmt(sql):
    """Statement pair holding ungrouped tokens (None if the statement doesn't exist)."""
    return inst("sql.Statement", raw_tokens_expr(sql))


def grouped_stmt(sql):
    return inst("sql.Statement", tokens_expr(sql))


def tok(ttype="Keyword", value="x"):
    return PythonExpression(f"{IMP}.sql.Token({IMP}.tokens.{ttype}, {lit(value)})")


def cls(name):
    return PythonExpression(f"{IMP}.sql.{name}")


def ttype(name):
    return PythonExpression(f"{IMP}.tokens.{name}")


def dump(pair):
    """Compare tree structure and text of a statement/group pair."""
    pair.call("_pprint_tree")
    pair.call("__str__")


def inst(path, *a, **k):
    """Construct on both sides; returns a Pair, or None when construction raised on both."""
    r = same(path, *a, **k)
    if r is None:
        r = same(path, *a, **k)  # the first call after a worker start returns None
    return r


def m(path, obj, *a, **k):
    """Call an unbound method path with a pair as self."""
    if obj is None:
        return None
    return same(path, obj, *a, **k)
