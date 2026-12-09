import sys, os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import pytest
from portwright.compare import same, PythonExpression as PE

MODS = ["lexers", "lexers.c_cpp", "lexers.css", "lexers.data", "lexers.diff", "lexers.html", "lexers.javascript",
        "lexers.markup", "lexers.python", "lexers.shell", "lexers.special", "lexers.sql", "formatters", "formatters.html",
        "formatters.other", "formatters.terminal", "formatters.terminal256", "filters", "filter", "styles", "style", "token",
        "util", "lexer", "styles.abap", "styles.algol", "styles.algol_nu", "styles.arduino", "styles.autumn", "styles.borland", "styles.bw", "styles.coffee", "styles.colorful", "styles.default", "styles.dracula", "styles.emacs", "styles.friendly", "styles.friendly_grayscale", "styles.fruity", "styles.gh_dark", "styles.gruvbox", "styles.igor", "styles.inkpot", "styles.lightbulb", "styles.lilypond", "styles.lovelace", "styles.manni", "styles.material", "styles.monokai", "styles.murphy", "styles.native", "styles.night_owl", "styles.nord", "styles.onedark", "styles.paraiso_dark", "styles.paraiso_light", "styles.pastie", "styles.perldoc", "styles.rainbow_dash", "styles.rrt", "styles.sas", "styles.solarized", "styles.staroffice", "styles.stata_dark", "styles.stata_light", "styles.tango", "styles.trac", "styles.vim", "styles.vs", "styles.xcode", "styles.zenburn", "formatter", "console", "modeline", "plugin", "regexopt", "unistring"]


@pytest.fixture(autouse=True)
def boot():
    imports = ", ".join(f"__import__('pygments.{m}')" for m in MODS)
    same("util.html_escape", PE(f"({imports}, 'x')[-1]"))


def pytest_runtest_logreport(report):
    if report.when == "call":
        try:
            with open("/tmp/durations.txt", "a") as f:
                f.write(f"{report.duration:.1f} {report.nodeid}\n")
        except OSError:
            pass
