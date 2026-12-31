//! Shared machinery behind the `head` and `tail` tool crates: the GNU count
//! grammar, and the byte-oriented input drivers and backward scan.

pub mod count_parser;
pub mod io_shared;
pub mod models;
