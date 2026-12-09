//! Thin Python layer over pygments-port-core. Python-specific behavior belongs here.
//!
//! FROZEN. Every submodule is created here, then each plan task's `register`
//! fills in its own modules (see `tasks/`). Dotted submodules are also set on
//! the root under their dotted name so `register_submodules` puts them in
//! `sys.modules` (it only looks at the root's attributes).
#![forbid(unsafe_code)]

use std::collections::HashMap;

use pygments_port_core as _;
use pyo3::prelude::*;
use pyo3::types::PyModule;

mod portwright_submodules;
mod tasks;

/// Every submodule of the original that users can import, parents first.
const SUBMODULES: &[&str] = &[
    "console",
    "filter",
    "filters",
    "formatter",
    "formatters",
    "formatters.html",
    "formatters.other",
    "formatters.terminal",
    "formatters.terminal256",
    "lexer",
    "lexers",
    "lexers.c_cpp",
    "lexers.css",
    "lexers.data",
    "lexers.diff",
    "lexers.html",
    "lexers.javascript",
    "lexers.markup",
    "lexers.python",
    "lexers.shell",
    "lexers.special",
    "lexers.sql",
    "modeline",
    "plugin",
    "regexopt",
    "style",
    "styles",
    "token",
    "unistring",
    "util",
    "styles.abap",
    "styles.algol",
    "styles.algol_nu",
    "styles.arduino",
    "styles.autumn",
    "styles.borland",
    "styles.bw",
    "styles.coffee",
    "styles.colorful",
    "styles.default",
    "styles.dracula",
    "styles.emacs",
    "styles.friendly",
    "styles.friendly_grayscale",
    "styles.fruity",
    "styles.gh_dark",
    "styles.gruvbox",
    "styles.igor",
    "styles.inkpot",
    "styles.lightbulb",
    "styles.lilypond",
    "styles.lovelace",
    "styles.manni",
    "styles.material",
    "styles.monokai",
    "styles.murphy",
    "styles.native",
    "styles.night_owl",
    "styles.nord",
    "styles.onedark",
    "styles.paraiso_dark",
    "styles.paraiso_light",
    "styles.pastie",
    "styles.perldoc",
    "styles.rainbow_dash",
    "styles.rrt",
    "styles.sas",
    "styles.solarized",
    "styles.staroffice",
    "styles.stata_dark",
    "styles.stata_light",
    "styles.tango",
    "styles.trac",
    "styles.vim",
    "styles.vs",
    "styles.xcode",
    "styles.zenburn",
];

/// The module tree built by the `#[pymodule]` function.
pub struct Mods<'py> {
    root: Bound<'py, PyModule>,
    map: HashMap<&'static str, Bound<'py, PyModule>>,
}

impl<'py> Mods<'py> {
    /// The root module `pygments`.
    pub fn root(&self) -> &Bound<'py, PyModule> {
        &self.root
    }

    /// A submodule by dotted path below the root, e.g. `"lexers.python"`.
    /// A name missing from `SUBMODULES` falls back to the root module.
    pub fn get(&self, dotted: &str) -> &Bound<'py, PyModule> {
        self.map.get(dotted).unwrap_or(&self.root)
    }
}

#[pymodule(name = "pygments")]
fn module_init(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    let mut map = HashMap::new();
    let mut all: Vec<String> = vec!["lex".into(), "format".into(), "highlight".into()];
    for &dotted in SUBMODULES {
        let full = format!("pygments.{dotted}");
        let sub = PyModule::new(py, dotted.rsplit('.').next().unwrap_or(dotted))?;
        sub.setattr("__name__", &full)?;
        match dotted.rsplit_once('.') {
            Some((parent, leaf)) => {
                let parent_mod: &Bound<'_, PyModule> = &map[parent];
                parent_mod.add(leaf, &sub)?;
                module.add(dotted, &sub)?;
            }
            None => module.add(dotted, &sub)?,
        }
        all.push(dotted.to_owned());
        map.insert(dotted, sub);
    }
    module.add("__version__", "2.21.0")?;
    module.add("__docformat__", "restructuredtext")?;
    module.setattr("__wrapper_names__", ("__version__", "__docformat__"))?;
    let mods = Mods {
        root: module.clone(),
        map,
    };
    tasks::core_misc::register(&mods)?;
    tasks::util::register(&mods)?;
    tasks::filters::register(&mods)?;
    tasks::style::register(&mods)?;
    tasks::styles_all::register(&mods)?;
    tasks::lexer_base::register(&mods)?;
    tasks::lexer_regex::register(&mods)?;
    tasks::lexers_c::register(&mods)?;
    tasks::lexers_web::register(&mods)?;
    tasks::lexers_python::register(&mods)?;
    tasks::lexers_data::register(&mods)?;
    tasks::lexers_shell_sql_diff::register(&mods)?;
    tasks::lexers_registry::register(&mods)?;
    tasks::formatters_basic::register(&mods)?;
    tasks::formatters_terminal::register(&mods)?;
    tasks::formatter_html::register(&mods)?;
    tasks::top_level::register(&mods)?;
    drop(mods);
    module.add("__all__", all)?;
    portwright_submodules::register_submodules(module)?;
    Ok(())
}
