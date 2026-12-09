//! Text representation: Python `str` is a sequence of code points that may
//! hold lone surrogates, so everything that runs regexes (lexers) and every
//! token value is a [`PyStr`] (`Vec<u32>`, one element per code point), the
//! same type `pc_re` uses. Formatters may convert to `String` with
//! [`to_string_lossy`] (lone surrogates become U+FFFD there; accepted).

pub use pc_re_port_core::text::{cps, push_str, to_string, to_string_lossy, PyStr};
