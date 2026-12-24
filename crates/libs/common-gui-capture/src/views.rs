//! The window parts capture tools draw the same way, each generic over the app's state through a
//! trait and over its sentences through a words struct.

pub mod connect;
pub mod pill;
pub mod profiles;
#[cfg(test)]
pub(crate) mod test_support;

use common_utils::string_utils::display_line;
use std::path::Path;

/// `path` as [`display_line`] shows it: on one line, with nothing that could reorder or hide it.
pub fn display_path(path: &Path) -> String {
    display_line(path.display().to_string().chars())
}
