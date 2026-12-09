//! Core (Python-free) logic for `humanize.lists`.

/// Join items as `a, b and c`.
#[must_use]
pub fn join_natural(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {}", init.join(", "), last),
    }
}
