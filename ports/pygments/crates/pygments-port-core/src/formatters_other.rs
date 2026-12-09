//! Core of `pygments.formatters.other`: testcase templates.

/// Text of `TESTCASE_BEFORE` before the `%r` placeholder.
pub const TESTCASE_BEFORE_PREFIX: &str = "    def testNeedsName(lexer):\n        fragment = ";
/// Text of `TESTCASE_BEFORE` after the `%r` placeholder.
pub const TESTCASE_BEFORE_SUFFIX: &str = "\n        tokens = [\n";
/// `TESTCASE_AFTER`.
pub const TESTCASE_AFTER: &str =
    "        ]\n        assert list(lexer.get_tokens(fragment)) == tokens\n";
