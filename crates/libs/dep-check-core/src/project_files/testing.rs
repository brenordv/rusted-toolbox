//! Helpers the reader tests share.

use super::{Ctx, Entries, FileKind};
use std::path::{Path, PathBuf};

fn ctx(shown: &str, quote: bool) -> Ctx<'_> {
    Ctx {
        shown,
        kind: FileKind::of(Path::new(shown)).unwrap(),
        quote,
    }
}

/// A file named `shown` whose refusals may quote it.
pub(crate) fn quoting(shown: &str) -> Ctx<'_> {
    ctx(shown, true)
}

/// A file named `shown` whose refusals may not quote it.
pub(crate) fn silent(shown: &str) -> Ctx<'_> {
    ctx(shown, false)
}

/// Each taken package as `name@version`, or its name alone, in the order taken.
pub(crate) fn names(entries: &Entries) -> Vec<&str> {
    entries
        .packages
        .iter()
        .map(|package| package.input.as_str())
        .collect()
}

/// Writes `text` to `name` under `dir`, making its folders, and returns the path.
pub(crate) fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}
