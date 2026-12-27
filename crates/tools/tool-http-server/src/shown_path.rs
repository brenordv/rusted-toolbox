//! Paths as the log shows them.

use std::path::Path;

/// `path` without the `\\?\` prefix that canonical paths have on Windows. The
/// result is only text to read: file access and the containment check need the
/// canonical path itself.
pub fn shown_path(path: &Path) -> String {
    let text = path.display().to_string();
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{share}");
    }

    text.strip_prefix(r"\\?\")
        .map(str::to_string)
        .unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shown_path_drops_only_the_verbatim_prefix() {
        for (path, shown) in [
            (r"\\?\C:\site\big", r"C:\site\big"),
            (r"\\?\UNC\server\share\big", r"\\server\share\big"),
            (r"\\server\share\big", r"\\server\share\big"),
            (r"C:\site\big", r"C:\site\big"),
            ("/srv/site/big", "/srv/site/big"),
            ("site", "site"),
        ] {
            assert_eq!(shown_path(Path::new(path)), shown);
        }
    }
}
