//! Experimental, unofficial Rust port of pytimeparse. Contains no Python.
#![forbid(unsafe_code)]

mod parse;
mod types;

pub use parse::{
    parse, parse_with, timeformats, DAYCLOCK, DAYS, HOURCLOCK, HOURS, MINCLOCK, MINS, SECCLOCK,
    SECS, SEPARATORS, SIGN, WEEKS,
};
pub use types::{Granularity, Seconds};
