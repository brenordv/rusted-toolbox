//! Atomic file replacement: write into a temporary file in the destination's
//! directory, then rename it over the destination. A failed write never
//! touches the destination. It also removes the temp file, or logs a warning
//! that names it when the system refuses that.

use anyhow::{Context, Result};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tempfile::{PathPersistError, TempPath};
use tracing::{debug, warn};

/// How long a refused replacement is tried again before it fails.
const REPLACE_PATIENCE: Duration = Duration::from_millis(500);
/// The pause between two tries of a refused replacement.
const REPLACE_PAUSE: Duration = Duration::from_millis(20);

/// Builds the temp-file builder used for the staged output. On Unix the mode
/// is widened to 0o666 before the umask applies, matching what a plain
/// `File::create` would produce; tempfile's default 0o600 would otherwise
/// survive the rename and tighten every output.
#[cfg(unix)]
fn output_temp_builder() -> tempfile::Builder<'static, 'static> {
    use std::os::unix::fs::PermissionsExt;
    let mut builder = tempfile::Builder::new();
    builder.permissions(std::fs::Permissions::from_mode(0o666));
    builder
}

/// Builds the temp-file builder used for the staged output. Windows derives
/// effective permissions from the directory's ACL, so the default builder is
/// already right.
#[cfg(not(unix))]
fn output_temp_builder() -> tempfile::Builder<'static, 'static> {
    tempfile::Builder::new()
}

/// Whether `error` can mean that another program has the destination (access denied, 5) or the
/// temp file (sharing violation, 32) open. Windows gives the first one for a destination that can
/// never be replaced too, such as a folder.
#[cfg(windows)]
fn may_be_open_elsewhere(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(5 | 32))
}

/// Whether `error` can mean that another program has a file of the replacement open, which
/// refuses no rename on this system.
#[cfg(not(windows))]
fn may_be_open_elsewhere(_error: &io::Error) -> bool {
    false
}

/// Renames `temp` over `output_path`. Windows refuses the rename while another program, such as a
/// virus scanner, has one of the two files open. That often lasts only a moment, so a refusal that
/// can mean an open file is tried again for [`REPLACE_PATIENCE`].
fn replace(mut temp: TempPath, output_path: &Path) -> Result<(), PathPersistError> {
    let started = Instant::now();
    loop {
        let refused = match temp.persist(output_path) {
            Ok(()) => return Ok(()),
            Err(refused) => refused,
        };
        if !may_be_open_elsewhere(&refused.error) || started.elapsed() >= REPLACE_PATIENCE {
            return Err(refused);
        }
        debug!(
            path = %output_path.display(),
            error = %refused.error,
            "The destination could not be replaced; trying again"
        );
        std::thread::sleep(REPLACE_PAUSE);
        temp = refused.path;
    }
}

/// Runs `write` against a temporary file in the destination's directory, then
/// renames it over `output_path`. A failed `write` leaves the destination
/// untouched and removes the temp file, which matters most when the
/// destination is also the input: a truncating write there would destroy the
/// only copy. The temp file lives next to the destination because the rename
/// must not cross filesystems. A destination being replaced keeps its own
/// permissions rather than inheriting the temp file's. On Windows, a destination
/// that another program has open blocks the calling thread for up to half a
/// second while the rename is tried again. A destination that can never be
/// replaced, such as a folder, also fails only after that time.
///
/// # Errors
/// Fails when the temp file cannot be created, when `write` fails (its error
/// is returned unchanged), or when the rename over `output_path` fails.
pub fn write_via_temp(
    output_path: &Path,
    write: impl FnOnce(&PathBuf) -> Result<()>,
) -> Result<()> {
    // A bare filename has an empty parent, which tempfile would reject.
    // Only root paths have no parent at all; those stage in the current
    // directory and fail at the rename.
    let output_dir = match output_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };

    let temp = output_temp_builder()
        .tempfile_in(output_dir)
        .with_context(|| {
            format!(
                "Cannot create a temporary file in '{}'",
                output_dir.display()
            )
        })?
        .into_temp_path();
    let temp_file = temp.to_path_buf();

    if let Err(write_error) = write(&temp_file) {
        if let Err(close_error) = temp.close() {
            warn!(
                path = %temp_file.display(),
                error = %close_error,
                "Failed to remove the temporary output file"
            );
        }
        return Err(write_error);
    }

    if let Ok(existing) = std::fs::metadata(output_path)
        && let Err(error) = std::fs::set_permissions(&temp_file, existing.permissions())
    {
        warn!(
            path = %output_path.display(),
            error = %error,
            "Failed to copy the destination's permissions to the new output"
        );
    }

    // The failed-rename arm removes the temp file itself: a caller can exit
    // through process::exit, which skips Drop, so deletion-on-drop cannot be
    // relied on, and the staged file may hold plaintext.
    if let Err(persist_error) = replace(temp, output_path) {
        if let Err(close_error) = persist_error.path.close() {
            warn!(
                path = %temp_file.display(),
                error = %close_error,
                "Failed to remove the temporary output file"
            );
        }
        return Err(anyhow::Error::new(persist_error.error).context(format!(
            "Cannot move temporary file '{}' over '{}'",
            temp_file.display(),
            output_path.display()
        )));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory_entry_count(dir: &Path) -> usize {
        std::fs::read_dir(dir).unwrap().count()
    }

    #[test]
    fn write_via_temp_failure_leaves_an_existing_destination_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("out.bin");
        std::fs::write(&dest, b"original").unwrap();

        let result = write_via_temp(&dest, |_| anyhow::bail!("writer failed"));

        assert!(result.is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"original");
        assert_eq!(
            directory_entry_count(dir.path()),
            1,
            "the failed write must not leave a temp file behind"
        );
    }

    #[test]
    fn write_via_temp_success_replaces_the_destination_without_leftovers() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("out.bin");
        std::fs::write(&dest, b"old").unwrap();

        write_via_temp(&dest, |temp_file| {
            std::fs::write(temp_file, b"new").map_err(Into::into)
        })
        .unwrap();

        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
        assert_eq!(directory_entry_count(dir.path()), 1);
    }

    #[test]
    fn write_via_temp_creates_a_missing_destination() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("fresh.bin");

        write_via_temp(&dest, |temp_file| {
            std::fs::write(temp_file, b"fresh").map_err(Into::into)
        })
        .unwrap();

        assert_eq!(std::fs::read(&dest).unwrap(), b"fresh");
        assert_eq!(directory_entry_count(dir.path()), 1);
    }

    #[test]
    fn write_via_temp_rename_failure_removes_the_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("occupied");
        std::fs::create_dir(&dest).unwrap();

        let result = write_via_temp(&dest, |temp_file| {
            std::fs::write(temp_file, b"staged").map_err(Into::into)
        });

        assert!(result.is_err(), "renaming over a directory must fail");
        assert!(dest.is_dir());
        assert_eq!(
            directory_entry_count(dir.path()),
            1,
            "the failed rename must not leave a temp file behind"
        );
    }

    /// Runs `write_via_temp` over `dest` while the handle that `open` gives for the temp file's
    /// path, opened just before the rename, stays open for `held_for`.
    #[cfg(windows)]
    fn replace_while_open(
        dest: &Path,
        held_for: Duration,
        open: impl FnOnce(&Path) -> io::Result<std::fs::File>,
    ) -> Result<()> {
        let mut holder = None;
        let result = write_via_temp(dest, |temp_file| {
            std::fs::write(temp_file, b"new")?;
            let open = open(temp_file)?;
            holder = Some(std::thread::spawn(move || {
                std::thread::sleep(held_for);
                drop(open);
            }));
            Ok(())
        });
        holder.unwrap().join().unwrap();
        result
    }

    #[cfg(windows)]
    #[test]
    fn a_destination_another_program_has_open_for_a_moment_is_still_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("out.bin");
        std::fs::write(&dest, b"old").unwrap();

        replace_while_open(&dest, Duration::from_millis(100), |_| {
            std::fs::File::open(&dest)
        })
        .unwrap();

        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
        assert_eq!(directory_entry_count(dir.path()), 1);
    }

    #[cfg(windows)]
    #[test]
    fn a_temp_file_another_program_has_open_for_a_moment_still_replaces_the_destination() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("out.bin");
        std::fs::write(&dest, b"old").unwrap();

        replace_while_open(&dest, Duration::from_millis(100), |temp_file| {
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(temp_file)
        })
        .unwrap();

        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
        assert_eq!(directory_entry_count(dir.path()), 1);
    }

    #[cfg(windows)]
    #[test]
    fn a_destination_that_stays_open_fails_with_its_content_kept() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("out.bin");
        std::fs::write(&dest, b"old").unwrap();

        let error = replace_while_open(&dest, REPLACE_PATIENCE * 3, |_| std::fs::File::open(&dest))
            .unwrap_err();

        assert!(format!("{error:#}").contains("out.bin"), "{error:#}");
        assert_eq!(std::fs::read(&dest).unwrap(), b"old");
        assert_eq!(directory_entry_count(dir.path()), 1);
    }
}
