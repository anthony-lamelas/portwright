//! `pygments.unistring`: Unicode category tables (Unicode 11.0.0 data).

use crate::text::PyStr;
use crate::unistring_data::TABLES;

/// `unistring.cats`: the category names `allexcept` works on.
pub const CATS: [&str; 30] = [
    "Cc", "Cf", "Cn", "Co", "Cs", "Ll", "Lm", "Lo", "Lt", "Lu", "Mc", "Me", "Mn", "Nd", "Nl", "No",
    "Pc", "Pd", "Pe", "Pf", "Pi", "Po", "Ps", "Sc", "Sk", "Sm", "So", "Zl", "Zp", "Zs",
];

/// Every table (the categories, then `xid_continue`, `xid_start`) as
/// (name, text) in the original's order.
#[must_use]
pub fn tables() -> Vec<(&'static str, PyStr)> {
    TABLES
        .iter()
        .map(|(name, blob)| {
            let text = blob
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| u32::from_le_bytes(*c))
                .collect();
            (*name, text)
        })
        .collect()
}
