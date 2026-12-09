//! Pure parts of `pygments.lexer`'s regex lexers: the state-stack arithmetic
//! of `RegexLexer.get_tokens_unprocessed` and the spelling of state actions.

/// The kind of a state-name string (`'#pop'`, `'#push'` or a real state).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameKind {
    /// `'#pop'`
    Pop,
    /// `'#push'`
    Push,
    /// Anything else.
    State,
}

/// Classifies a state name.
#[must_use]
pub fn name_kind(name: &[u32]) -> NameKind {
    let text = |s: &str| name.iter().copied().eq(s.chars().map(u32::from));
    if text("#pop") {
        NameKind::Pop
    } else if text("#push") {
        NameKind::Push
    } else {
        NameKind::State
    }
}

/// Whether `name` starts with `#pop:` (the number follows).
#[must_use]
pub fn has_pop_prefix(name: &[u32]) -> bool {
    name.iter()
        .copied()
        .take(5)
        .eq("#pop:".chars().map(u32::from))
}

/// The index `start` of the `del stack[start:]` that a numeric state action performs: the
/// lexers first reduce `abs(n) >= len` to `del stack[1:]` ("keep at least one state").
#[must_use]
pub fn int_pop_start(len: usize, n: i64) -> usize {
    let magnitude = n.unsigned_abs();
    let Ok(magnitude) = usize::try_from(magnitude) else {
        return 1;
    };
    if magnitude >= len {
        return 1;
    }
    if n < 0 {
        len - magnitude
    } else {
        magnitude
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pops() {
        assert_eq!(int_pop_start(3, -1), 2);
        assert_eq!(int_pop_start(3, -2), 1);
        assert_eq!(int_pop_start(3, -3), 1);
        assert_eq!(int_pop_start(1, -1), 1);
        assert_eq!(int_pop_start(3, 0), 0);
        assert_eq!(int_pop_start(3, 1), 1);
        assert_eq!(int_pop_start(3, 2), 2);
        assert_eq!(int_pop_start(3, i64::MIN), 1);
    }

    #[test]
    fn names() {
        let v = |s: &str| s.chars().map(u32::from).collect::<Vec<_>>();
        assert_eq!(name_kind(&v("#pop")), NameKind::Pop);
        assert_eq!(name_kind(&v("#push")), NameKind::Push);
        assert_eq!(name_kind(&v("root")), NameKind::State);
        assert!(has_pop_prefix(&v("#pop:2")));
        assert!(!has_pop_prefix(&v("#pop")));
    }
}
