//! Experimental, unofficial Rust port of dateutil. Contains no Python.
#![forbid(unsafe_code)]

pub mod easter;
pub mod error;
pub mod isoparser;
pub mod parser;
pub mod relativedelta;
pub mod rrule;
pub mod types;
pub mod tz_core;
pub mod tz_file;
pub mod utils;
pub mod zoneinfo;

pub use error::{DateutilError, Result};
pub use types::{NaiveDateTime, Weekday};
