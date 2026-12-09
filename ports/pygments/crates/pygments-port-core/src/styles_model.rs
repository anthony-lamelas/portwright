//! Data model for the built-in style tables (`styles_data.rs`).

/// A module-level or class-level constant.
#[derive(Clone, Copy, Debug)]
pub enum Val {
    Str(&'static str),
    Bool(bool),
    Int(i64),
    /// String-to-string dict, in order.
    Dict(&'static [(&'static str, &'static str)]),
    /// A token type by dotted path (`Token.Name`).
    Token(&'static str),
}

/// A style class defined in a built-in style module.
#[derive(Debug)]
pub struct StyleClass {
    pub name: &'static str,
    /// Base class defined in the same module; `None` means `Style`.
    pub base: Option<&'static str>,
    pub doc: Option<&'static str>,
    pub attrs: &'static [(&'static str, Val)],
    /// Token path and definition string, in source order.
    pub styles: &'static [(&'static str, &'static str)],
}

/// A built-in style module.
#[derive(Debug)]
pub struct StyleModule {
    pub module: &'static str,
    pub doc: Option<&'static str>,
    pub all: &'static [&'static str],
    pub classes: &'static [StyleClass],
    pub globals: &'static [(&'static str, Val)],
}

/// One template entry of solarized's `make_style`: token path, optional
/// string prefix to concatenate, and the colour key.
pub type SolarizedEntry = (&'static str, Option<&'static str>, Option<&'static str>);

/// Entries of `make_style(colors)`; the key is `None` for the literal-only values.
pub const SOLARIZED_TEMPLATE: &[SolarizedEntry] = &[
    ("Token", None, Some("base0")),
    ("Token.Comment", Some("italic "), Some("base01")),
    ("Token.Comment.Hashbang", None, Some("base01")),
    ("Token.Comment.Multiline", None, Some("base01")),
    ("Token.Comment.Preproc", Some("noitalic "), Some("magenta")),
    (
        "Token.Comment.PreprocFile",
        Some("noitalic "),
        Some("base01"),
    ),
    ("Token.Keyword", None, Some("green")),
    ("Token.Keyword.Constant", None, Some("cyan")),
    ("Token.Keyword.Declaration", None, Some("cyan")),
    ("Token.Keyword.Namespace", None, Some("orange")),
    ("Token.Keyword.Type", None, Some("yellow")),
    ("Token.Operator", None, Some("base01")),
    ("Token.Operator.Word", None, Some("green")),
    ("Token.Name.Builtin", None, Some("blue")),
    ("Token.Name.Builtin.Pseudo", None, Some("blue")),
    ("Token.Name.Class", None, Some("blue")),
    ("Token.Name.Constant", None, Some("blue")),
    ("Token.Name.Decorator", None, Some("blue")),
    ("Token.Name.Entity", None, Some("blue")),
    ("Token.Name.Exception", None, Some("blue")),
    ("Token.Name.Function", None, Some("blue")),
    ("Token.Name.Function.Magic", None, Some("blue")),
    ("Token.Name.Label", None, Some("blue")),
    ("Token.Name.Namespace", None, Some("blue")),
    ("Token.Name.Tag", None, Some("blue")),
    ("Token.Name.Variable", None, Some("blue")),
    ("Token.Name.Variable.Global", None, Some("blue")),
    ("Token.Name.Variable.Magic", None, Some("blue")),
    ("Token.Literal.String", None, Some("cyan")),
    ("Token.Literal.String.Doc", None, Some("base01")),
    ("Token.Literal.String.Regex", None, Some("orange")),
    ("Token.Literal.Number", None, Some("cyan")),
    ("Token.Generic", None, Some("base0")),
    ("Token.Generic.Deleted", None, Some("red")),
    ("Token.Generic.Emph", Some("italic"), None),
    ("Token.Generic.Error", None, Some("red")),
    ("Token.Generic.Heading", Some("bold"), None),
    ("Token.Generic.Subheading", Some("underline"), None),
    ("Token.Generic.Inserted", None, Some("green")),
    ("Token.Generic.Output", None, Some("base0")),
    ("Token.Generic.Prompt", Some("bold "), Some("blue")),
    ("Token.Generic.Strong", Some("bold"), None),
    ("Token.Generic.EmphStrong", Some("bold italic"), None),
    ("Token.Generic.Traceback", None, Some("blue")),
    ("Token.Error", Some("bg:"), Some("red")),
];
