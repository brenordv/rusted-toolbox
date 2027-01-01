//! What the sources on this machine are.

use crate::models::{LocalFile, shown_path};
use anyhow::{Context, Result, bail};
use std::fs::Metadata;
use std::path::Path;
use std::time::UNIX_EPOCH;

/// Looks at the file `path`. A link counts as the file that it points to.
///
/// # Errors
/// When `path` does not exist, cannot be looked at, is not a regular file, or has a name that is
/// not valid UTF-8.
pub fn read_source(path: &Path) -> Result<LocalFile> {
    let shown = shown_path(path);
    let metadata =
        std::fs::metadata(path).with_context(|| format!("cannot read the source {shown}"))?;
    if metadata.is_dir() {
        bail!("the source {shown} is a folder, and only a file can be copied");
    }
    if !metadata.is_file() {
        bail!("the source {shown} is not a regular file");
    }
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .with_context(|| format!("the name of the source {shown} is not valid UTF-8"))?;
    Ok(LocalFile {
        path: path.to_owned(),
        name: name.to_owned(),
        size: metadata.len(),
        modified: seconds_since_1970(&metadata),
        mode: permission_bits(&metadata),
    })
}

/// The modification time in whole seconds, rounded down, so a time before 1970 is negative.
fn seconds_since_1970(metadata: &Metadata) -> Option<i64> {
    let modified = metadata.modified().ok()?;
    match modified.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).ok(),
        Err(before) => {
            let before = before.duration();
            let part_of_a_second = i64::from(before.subsec_nanos() > 0);
            Some(-i64::try_from(before.as_secs()).ok()? - part_of_a_second)
        }
    }
}

#[cfg(unix)]
fn permission_bits(metadata: &Metadata) -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    Some(metadata.mode() & 0o777)
}

#[cfg(not(unix))]
fn permission_bits(_metadata: &Metadata) -> Option<u32> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;
    use std::fs::{self, File};
    use std::time::Duration;
    use tempfile::tempdir;

    #[test]
    fn read_source_gives_the_name_and_the_size_of_a_file() {
        let folder = tempdir().unwrap();
        let path = folder.path().join("a.txt");
        fs::write(&path, "hello").unwrap();

        let file = read_source(&path).unwrap();

        assert_eq!(file.name, "a.txt");
        assert_eq!(file.size, 5);
        assert_eq!(file.path, path);
    }

    #[test]
    fn read_source_names_a_missing_file() {
        let folder = tempdir().unwrap();

        let error = read_source(&folder.path().join("missing.txt")).unwrap_err();

        assert!(error.to_string().contains("cannot read"), "{error}");
        assert!(error.to_string().contains("missing.txt"), "{error}");
    }

    #[test]
    fn read_source_refuses_a_folder() {
        let folder = tempdir().unwrap();

        let error = read_source(folder.path()).unwrap_err();

        assert!(error.to_string().contains("is a folder"), "{error}");
    }

    #[rstest]
    #[case::after_1970(UNIX_EPOCH + Duration::from_millis(5_900), 5)]
    #[case::before_1970(UNIX_EPOCH - Duration::from_millis(5_900), -6)]
    #[case::before_1970_on_the_second(UNIX_EPOCH - Duration::from_secs(5), -5)]
    fn the_time_is_rounded_down_to_the_second(
        #[case] time: std::time::SystemTime,
        #[case] expected: i64,
    ) {
        let folder = tempdir().unwrap();
        let path = folder.path().join("a.txt");
        File::create(&path).unwrap().set_modified(time).unwrap();

        assert_eq!(read_source(&path).unwrap().modified, Some(expected));
    }

    #[cfg(unix)]
    #[test]
    fn read_source_never_opens_a_socket() {
        let folder = tempdir().unwrap();
        let path = folder.path().join("socket");
        let _listener = std::os::unix::net::UnixListener::bind(&path).unwrap();

        let error = read_source(&path).unwrap_err();

        assert!(error.to_string().contains("not a regular file"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn the_mode_has_the_nine_permission_bits_only() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempdir().unwrap();
        let path = folder.path().join("tool");
        fs::write(&path, "").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o4751)).unwrap();

        assert_eq!(read_source(&path).unwrap().mode, Some(0o751));
    }

    #[cfg(windows)]
    #[test]
    fn a_windows_file_has_no_mode() {
        let folder = tempdir().unwrap();
        let path = folder.path().join("a.txt");
        fs::write(&path, "").unwrap();

        assert_eq!(read_source(&path).unwrap().mode, None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn read_source_refuses_a_name_that_is_not_utf8() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let folder = tempdir().unwrap();
        let path = folder.path().join(OsStr::from_bytes(b"caf\xe9.txt"));
        fs::write(&path, "").unwrap();

        let error = read_source(&path).unwrap_err();

        assert!(error.to_string().contains("not valid UTF-8"), "{error}");
    }
}
