"""Trim a Pygments 2.21.0 clone to the subset Portwright ports, as a local commit.

Pygments has about 1,000 lexers and 1,254 public APIs by intake's count, too many
to port in one run (runs-notes/pygments-decisions.md). The subset is the core
machinery (lexer, RegexLexer, tokens, filters, formatter base, styles, util) plus
the lexers and formatters listed below. Rather than filter every gate, this makes
the reference itself the subset: "Pygments 2.21.0 with only these lexers and
formatters installed". Lookups (``get_lexer_by_name('rust')``) and guessing then
behave the same on both sides for every input, and intake, coverage, planted bugs,
public names and upstream tests all see one consistent library.

Only deletions are made: whole classes, whole files, whole top-level statements the
remaining code no longer uses, registry entries for removed classes, and tests
for removed code. Every remaining line is upstream's text, unchanged, except
rewritten ``__all__`` lists and import lines that lose names.

    python tools/subset/pygments.py target/src/pygments   # a clean clone at 2.21.0

It commits the result on a local branch ``portwright-subset``.
"""

from __future__ import annotations

import ast
import shutil
import subprocess
import sys
from pathlib import Path

UPSTREAM_TAG = "2.21.0"
UPSTREAM_COMMIT = "a43b45dcf081b6010c6ab4428f149f7f6d2499c4"

# Lexer modules kept, and the classes kept in each (None: every class).
LEXERS = {
    "special": None,
    "python": ["PythonLexer", "Python2Lexer", "_PythonConsoleLexerBase", "PythonConsoleLexer",
               "PythonTracebackLexer", "Python2TracebackLexer"],
    "data": None,  # JSON, JSON-LD, YAML
    "javascript": ["JavascriptLexer"],
    "html": ["HtmlLexer"],
    "css": ["CssLexer"],
    "shell": ["BashLexer", "ShellSessionBaseLexer", "BashSessionLexer"],
    "c_cpp": ["CFamilyLexer", "CLexer"],
    "sql": ["SqlLexer"],
    "markup": ["MarkdownLexer"],
    "diff": ["DiffLexer"],
}
# Data modules the kept lexers import.
LEXER_HELPERS = {"_mapping", "_css_builtins", "_sql_builtins", "__init__"}
FORMATTERS = {"__init__", "_mapping", "html", "terminal", "terminal256", "other"}
# Whole modules left out: the command line, Sphinx extension, and Scanner (only
# out-of-scope lexers use it).
DROPPED_MODULES = ["cmdline.py", "__main__.py", "sphinxext.py", "scanner.py"]
# They exec() a Python file; a compiled port can't run new Python source.
DROPPED_FUNCTIONS = {
    "lexers/__init__.py": ["load_lexer_from_file"],
    "formatters/__init__.py": ["load_formatter_from_file"],
}

# Test files for code that is gone.
DROPPED_TESTS = [
    "test_cmdline.py", "test_coffeescript.py", "test_func.py", "test_graphql.py",
    "test_groff_formatter.py", "test_irc_formatter.py", "test_latex_formatter.py",
    "test_mysql.py", "test_pangomarkup_formatter.py", "test_perllexer.py",
    "test_rtf_formatter.py", "test_ruby.py", "test_templates.py", "test_theorem.py",
    "test_tnt.py",
    "test_sql.py",  # T-SQL and MySQL lexers only
    "contrast/test_contrasts.py",  # needs the wcag_contrast_ratio package
]
# Test functions in kept files that exercise removed lexers, formatters or functions.
DROPPED_TEST_FUNCTIONS: dict[str, list[str]] = {
    "test_guess.py": [
        "test_guess_lexer_fsharp", "test_guess_lexer_brainfuck", "test_guess_lexer_singularity",
        "test_guess_lexer_matlab", "test_guess_lexer_hybris", "test_guess_lexer_forth",
        "test_guess_lexer_modula2", "test_guess_lexer_unicon", "test_guess_lexer_ezhil",
        "test_guess_lexer_gdscript", "test_guess_lexer_gap", "test_guess_lexer_easytrieve",
        "test_guess_lexer_jcl", "test_guess_lexer_rexx", "test_easytrieve_can_guess_from_text",
        "test_rexx_can_guess_from_text", "test_guess_cmake_lexer_from_header",
        "test_guess_carbon_lexer", "test_cbmbasicv2_analyse_text", "test_ecl_analyze_text",
    ],
    "test_basic_api.py": ["test_symbols"],  # Isabelle lexer
    "test_markup.py": ["test_rst_code_block_offsets", "test_tiddlywiki_code_block_offsets",
                       "test_tex_math_environments"],
}
# Exact replacements in kept test files whose imports name removed code.
TEST_EDITS = [
    ("test_basic_api.py", "from pygments.formatters.img import FontNotFound\n", ""),
    ("test_basic_api.py", "    except (ImportError, FontNotFound) as e:\n", "    except ImportError as e:\n"),
    ("test_guess.py", "from pygments.lexers.basic import CbmBasicV2Lexer\nfrom pygments.lexers.ecl import ECLLexer\n", ""),
    ("test_markup.py", "from pygments.lexers.markup import (\n    MarkdownLexer, RstLexer, TexLexer, TiddlyWiki5Lexer)\n",
     "from pygments.lexers.markup import MarkdownLexer\n"),
    # PL/pgSQL is gone; plain SQL lexes the same three-line demo.
    ("test_terminal_formatter.py", "from pygments.lexers.sql import PlPgsqlLexer\n", "from pygments.lexers.sql import SqlLexer\n"),
    ("test_terminal_formatter.py", "DEMO_LEXER = PlPgsqlLexer\n", "DEMO_LEXER = SqlLexer\n"),
    ("test_terminal_formatter.py", "    HtmlFormatter, LatexFormatter\n", "    HtmlFormatter\n"),
    ("test_terminal_formatter.py", "    highlight(CODE, Python3Lexer(), LatexFormatter(style=MyStyle))\n", ""),
]


def _bound_names(node: ast.stmt) -> set[str]:
    if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
        return {node.name}
    if isinstance(node, (ast.Import, ast.ImportFrom)):
        return {(alias.asname or alias.name).split(".")[0] for alias in node.names}
    if isinstance(node, ast.Assign):
        return {target.id for target in node.targets if isinstance(target, ast.Name)}
    if isinstance(node, (ast.AnnAssign, ast.AugAssign)) and isinstance(node.target, ast.Name):
        return {node.target.id}
    return set()


def _used_names(nodes) -> set[str]:
    used = set()
    for node in nodes:
        for inner in ast.walk(node):
            if isinstance(inner, ast.Name) and isinstance(inner.ctx, ast.Load):
                used.add(inner.id)
    return used


def _start(node) -> int:
    decorators = getattr(node, "decorator_list", [])
    return min([node.lineno, *(d.lineno for d in decorators)])


def prune_module(path: Path, keep: list[str] | None, drop_functions: list[str] = ()) -> None:
    """Delete classes not in ``keep`` and top-level code that only they used."""
    source = path.read_text(encoding="utf-8")
    lines = source.splitlines(keepends=True)
    tree = ast.parse(source)
    body = list(tree.body)
    removed: set[int] = set()  # indexes into body
    replaced: dict[int, str] = {}

    def is_all(node):
        return isinstance(node, ast.Assign) and any(
            isinstance(t, ast.Name) and t.id == "__all__" for t in node.targets)

    for index, node in enumerate(body):
        if isinstance(node, ast.ClassDef) and keep is not None and node.name not in keep:
            removed.add(index)
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)) and node.name in drop_functions:
            removed.add(index)
    kept_names = {n.name for i, n in enumerate(body) if i not in removed and isinstance(n, ast.ClassDef)}
    if keep is not None:
        # Unused top-level code goes too, until nothing more can go.
        while True:
            alive = [n for i, n in enumerate(body) if i not in removed and not is_all(n)]
            used = _used_names(alive)
            changed = False
            for index, node in enumerate(body):
                if index in removed or is_all(node) or isinstance(node, ast.ClassDef):
                    continue
                names = _bound_names(node)
                if names and not (names & used) and not (names & kept_names):
                    if isinstance(node, (ast.Import, ast.ImportFrom)) and node.names and \
                            getattr(node, "module", None) == "__future__":
                        continue
                    removed.add(index)
                    changed = True
                elif isinstance(node, ast.ImportFrom) and len(node.names) > 1:
                    unused = [a for a in node.names if (a.asname or a.name) not in used]
                    if unused and len(unused) < len(node.names):
                        node.names = [a for a in node.names if a not in unused]
                        replaced[index] = ast.unparse(node) + "\n"
                        changed = True
            if not changed:
                break
    for index, node in enumerate(body):
        if index in removed:
            continue
        if is_all(node):
            try:
                names = ast.literal_eval(node.value)
            except ValueError:
                continue
            bound = set()
            for other_index, other in enumerate(body):
                if other_index not in removed:
                    bound |= _bound_names(other)
            kept = [name for name in names if name in bound and name not in drop_functions]
            if kept == list(names):
                continue
            replaced[index] = f"__all__ = {kept!r}\n"
    out = []
    position = 0
    for index, node in enumerate(body):
        start, end = _start(node) - 1, node.end_lineno
        out.extend(lines[position:start])
        if index in removed and isinstance(node, (ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)):
            # Also drop the blank lines that followed it, so classes stay two lines apart.
            while end < len(lines) and not lines[end].strip():
                end += 1
        elif index in removed:
            pass
        elif index in replaced:
            out.append(replaced[index])
        else:
            out.extend(lines[start:end])
        position = end
    out.extend(lines[position:])
    path.write_text("".join(out), encoding="utf-8")


def filter_mapping(path: Path, keep: set[str]) -> None:
    """Keep only the registry lines for classes that still exist."""
    out = []
    for line in path.read_text(encoding="utf-8").splitlines(keepends=True):
        stripped = line.strip()
        if stripped.startswith("'") and "':" in stripped:
            if stripped.split("'")[1] not in keep:
                continue
        out.append(line)
    path.write_text("".join(out), encoding="utf-8")


def drop_test_functions(path: Path, names: list[str]) -> None:
    source = path.read_text(encoding="utf-8")
    lines = source.splitlines(keepends=True)
    tree = ast.parse(source)
    spans = []
    for node in ast.walk(tree):
        if isinstance(node, (ast.FunctionDef, ast.ClassDef)) and node.name in names:
            spans.append((_start(node) - 1, node.end_lineno))
    missing = set(names) - {n.name for n in ast.walk(tree) if isinstance(n, (ast.FunctionDef, ast.ClassDef))}
    if missing:
        raise SystemExit(f"{path.name}: no test named {sorted(missing)}")
    for start, end in sorted(spans, reverse=True):
        del lines[start:end]
    # A test reads its own file back (test_basic_api's filter round trip), so keep it
    # ending in exactly one newline, as upstream's does.
    path.write_text("".join(lines).rstrip() + "\n", encoding="utf-8")


def main(clone: str) -> None:
    clone = Path(clone).resolve()
    git = lambda *a: subprocess.run(["git", "-C", str(clone), *a], check=True, capture_output=True, text=True).stdout
    if git("rev-parse", "HEAD").strip() != UPSTREAM_COMMIT:
        raise SystemExit(f"{clone} isn't at Pygments {UPSTREAM_TAG} ({UPSTREAM_COMMIT})")
    if git("status", "--porcelain").strip():
        raise SystemExit(f"{clone} has uncommitted changes")
    package = clone / "pygments"

    for name in DROPPED_MODULES:
        (package / name).unlink()
    for relative, functions in DROPPED_FUNCTIONS.items():
        prune_module(package / relative, None, functions)

    lexers = package / "lexers"
    kept_lexer_classes = set()
    for path in sorted(lexers.glob("*.py")):
        module = path.stem
        if module in LEXERS:
            prune_module(path, LEXERS[module])
            tree = ast.parse(path.read_text(encoding="utf-8"))
            kept_lexer_classes |= {n.name for n in tree.body if isinstance(n, ast.ClassDef)}
        elif module not in LEXER_HELPERS:
            path.unlink()
    filter_mapping(lexers / "_mapping.py", kept_lexer_classes)
    init = lexers / "__init__.py"
    text = init.read_text(encoding="utf-8")
    for old, new in (("    'LeanLexer': 'Lean3Lexer',\n", ""),
                     ("'guess_lexer', 'load_lexer_from_file']", "'guess_lexer']")):
        if old not in text:
            raise SystemExit(f"lexers/__init__.py: expected {old!r}")
        text = text.replace(old, new)
    init.write_text(text, encoding="utf-8")

    formatters = package / "formatters"
    kept_formatters = set()
    for path in sorted(formatters.glob("*.py")):
        if path.stem not in FORMATTERS:
            path.unlink()
        elif not path.stem.startswith("_"):
            kept_formatters |= {n.name for n in ast.parse(path.read_text(encoding="utf-8")).body
                                if isinstance(n, ast.ClassDef)}
    filter_mapping(formatters / "_mapping.py", kept_formatters)
    init = formatters / "__init__.py"
    text = init.read_text(encoding="utf-8")
    old = "'get_all_formatters', 'load_formatter_from_file']"
    if old not in text:
        raise SystemExit(f"formatters/__init__.py: expected {old!r}")
    init.write_text(text.replace(old, "'get_all_formatters']"), encoding="utf-8")

    tests = clone / "tests"
    for name in DROPPED_TESTS:
        (tests / name).unlink()
    for name, functions in DROPPED_TEST_FUNCTIONS.items():
        drop_test_functions(tests / name, functions)
    for name, old, new in TEST_EDITS:
        path = tests / name
        text = path.read_text(encoding="utf-8")
        if text.count(old) < 1:
            raise SystemExit(f"{name}: expected {old!r}")
        path.write_text(text.replace(old, new), encoding="utf-8")
    # Golden files are found by directory name, which is a lexer alias.
    sys.path.insert(0, str(clone))
    namespace: dict = {}
    exec(compile((lexers / "_mapping.py").read_text(encoding="utf-8"), "_mapping", "exec"), namespace)
    aliases = {alias for info in namespace["LEXERS"].values() for alias in info[2]}
    for folder in ("snippets", "examplefiles"):
        for path in sorted((tests / folder).iterdir()):
            if path.is_dir() and path.name not in aliases:
                shutil.rmtree(path)

    git("checkout", "-q", "-B", "portwright-subset")
    git("add", "-A")
    # A fixed date (upstream's commit date) makes the commit, and so its hash, reproducible.
    date = git("show", "-s", "--format=%cI", UPSTREAM_COMMIT).strip()
    import os
    os.environ.update(GIT_AUTHOR_DATE=date, GIT_COMMITTER_DATE=date)
    git("-c", "user.name=Portwright", "-c", "user.email=portwright@localhost", "commit", "-q", "-m",
        f"Trim Pygments {UPSTREAM_TAG} to Portwright's subset (tools/subset/pygments.py)")
    print(git("rev-parse", "HEAD").strip())
    print(f"{len(kept_lexer_classes)} lexer classes, {len(kept_formatters)} formatter classes kept")


if __name__ == "__main__":
    main(sys.argv[1])
