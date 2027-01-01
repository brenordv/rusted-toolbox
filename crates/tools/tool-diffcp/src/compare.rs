//! Which files are copied.

use crate::models::{CompareMode, CopyReason, LocalFile, RemoteFile};

/// What happens to a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Copy(CopyReason),
    /// The server keeps the file that it has.
    Skip,
    /// The sizes are equal, and only the hashes can tell.
    CompareHashes,
}

/// What happens to `local` when the server has `existing` at its place.
///
/// Times are equal when they are in the same second. A size or time that one side does not know is
/// different from every other one.
pub fn compare(mode: CompareMode, local: &LocalFile, existing: Option<&RemoteFile>) -> Decision {
    let Some(existing) = existing else {
        return Decision::Copy(CopyReason::New);
    };
    let same_size = existing.size == Some(local.size);
    let same_time = existing
        .modified
        .is_some_and(|time| local.modified == Some(i64::from(time)));
    match mode {
        CompareMode::All => Decision::Copy(CopyReason::Overwrites),
        CompareMode::Missing => Decision::Skip,
        CompareMode::Times | CompareMode::Hashes if !same_size => {
            Decision::Copy(CopyReason::SizeDiffers)
        }
        CompareMode::Times if !same_time => Decision::Copy(CopyReason::TimeDiffers),
        CompareMode::Times => Decision::Skip,
        // Two empty files are equal. The entry on the server can also be a pipe, and a program that hashes
        // it waits forever.
        CompareMode::Hashes if local.size == 0 => Decision::Skip,
        CompareMode::Hashes => Decision::CompareHashes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use CompareMode::{All, Hashes, Missing, Times};
    use CopyReason::{New, Overwrites, SizeDiffers, TimeDiffers};
    use Decision::{CompareHashes, Copy, Skip};
    use rstest::rstest;
    use std::path::PathBuf;

    fn local(modified: Option<i64>) -> LocalFile {
        LocalFile {
            path: PathBuf::from("a.txt"),
            place: "a.txt".to_owned(),
            size: 5,
            modified,
            mode: None,
        }
    }

    fn on_server(size: Option<u64>, modified: Option<u32>) -> RemoteFile {
        RemoteFile {
            size,
            modified,
            mode: None,
        }
    }

    /// The local file has 5 bytes and the time 1000.
    #[rstest]
    #[case::all_missing(All, None, Copy(New))]
    #[case::all_other_size(All, Some((6, 1000)), Copy(Overwrites))]
    #[case::all_same(All, Some((5, 1000)), Copy(Overwrites))]
    #[case::all_other_time(All, Some((5, 1001)), Copy(Overwrites))]
    #[case::missing_missing(Missing, None, Copy(New))]
    #[case::missing_other_size(Missing, Some((6, 1000)), Skip)]
    #[case::missing_same(Missing, Some((5, 1000)), Skip)]
    #[case::missing_other_time(Missing, Some((5, 1001)), Skip)]
    #[case::times_missing(Times, None, Copy(New))]
    #[case::times_other_size(Times, Some((6, 1000)), Copy(SizeDiffers))]
    #[case::times_other_size_and_time(Times, Some((4, 999)), Copy(SizeDiffers))]
    #[case::times_same(Times, Some((5, 1000)), Skip)]
    #[case::times_newer_on_the_server(Times, Some((5, 1001)), Copy(TimeDiffers))]
    #[case::times_older_on_the_server(Times, Some((5, 999)), Copy(TimeDiffers))]
    #[case::hashes_missing(Hashes, None, Copy(New))]
    #[case::hashes_other_size(Hashes, Some((6, 1000)), Copy(SizeDiffers))]
    #[case::hashes_same(Hashes, Some((5, 1000)), CompareHashes)]
    #[case::hashes_other_time(Hashes, Some((5, 1001)), CompareHashes)]
    fn each_mode_decides_by_what_the_server_has(
        #[case] mode: CompareMode,
        #[case] existing: Option<(u64, u32)>,
        #[case] expected: Decision,
    ) {
        let existing = existing.map(|(size, time)| on_server(Some(size), Some(time)));

        let decision = compare(mode, &local(Some(1000)), existing.as_ref());

        assert_eq!(decision, expected);
    }

    #[rstest]
    #[case::size_not_known(Some(1000), None, Some(1000), SizeDiffers)]
    #[case::time_not_known_on_the_server(Some(1000), Some(5), None, TimeDiffers)]
    #[case::local_time_not_known(None, Some(5), Some(1000), TimeDiffers)]
    #[case::no_time_at_all(None, Some(5), None, TimeDiffers)]
    #[case::before_1970(Some(-5), Some(5), Some(4_294_967_291), TimeDiffers)]
    #[case::after_2106(Some(4_294_967_301), Some(5), Some(5), TimeDiffers)]
    fn a_value_that_one_side_does_not_have_is_different(
        #[case] local_time: Option<i64>,
        #[case] size: Option<u64>,
        #[case] time: Option<u32>,
        #[case] expected: CopyReason,
    ) {
        let decision = compare(Times, &local(local_time), Some(&on_server(size, time)));

        assert_eq!(decision, Copy(expected));
    }

    #[test]
    fn a_size_that_the_server_does_not_tell_needs_no_hash() {
        let existing = on_server(None, Some(1000));

        let decision = compare(Hashes, &local(Some(1000)), Some(&existing));

        assert_eq!(decision, Copy(SizeDiffers));
    }

    #[test]
    fn two_empty_files_need_no_hash() {
        let empty = LocalFile {
            size: 0,
            ..local(Some(1000))
        };

        let decision = compare(Hashes, &empty, Some(&on_server(Some(0), Some(1001))));

        assert_eq!(decision, Skip);
    }
}
