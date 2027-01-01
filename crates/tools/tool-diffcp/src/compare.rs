//! Which files are copied.

use crate::models::{CompareMode, CopyReason, LocalFile, RemoteFile};

/// Why `local` is copied. `None` when the server keeps `existing`, the file that it has there.
///
/// Times are equal when they are in the same second. A size or time that one side does not know is
/// different from every other one.
pub fn compare(
    mode: CompareMode,
    local: &LocalFile,
    existing: Option<&RemoteFile>,
) -> Option<CopyReason> {
    let Some(existing) = existing else {
        return Some(CopyReason::New);
    };
    let same_size = existing.size == Some(local.size);
    let same_time = existing
        .modified
        .is_some_and(|time| local.modified == Some(i64::from(time)));
    match mode {
        CompareMode::All => Some(CopyReason::Overwrites),
        CompareMode::Missing => None,
        CompareMode::Times if !same_size => Some(CopyReason::SizeDiffers),
        CompareMode::Times if !same_time => Some(CopyReason::TimeDiffers),
        CompareMode::Times => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use CompareMode::{All, Missing, Times};
    use CopyReason::{New, Overwrites, SizeDiffers, TimeDiffers};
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
    #[case::all_missing(All, None, Some(New))]
    #[case::all_other_size(All, Some((6, 1000)), Some(Overwrites))]
    #[case::all_same(All, Some((5, 1000)), Some(Overwrites))]
    #[case::all_other_time(All, Some((5, 1001)), Some(Overwrites))]
    #[case::missing_missing(Missing, None, Some(New))]
    #[case::missing_other_size(Missing, Some((6, 1000)), None)]
    #[case::missing_same(Missing, Some((5, 1000)), None)]
    #[case::missing_other_time(Missing, Some((5, 1001)), None)]
    #[case::times_missing(Times, None, Some(New))]
    #[case::times_other_size(Times, Some((6, 1000)), Some(SizeDiffers))]
    #[case::times_other_size_and_time(Times, Some((4, 999)), Some(SizeDiffers))]
    #[case::times_same(Times, Some((5, 1000)), None)]
    #[case::times_newer_on_the_server(Times, Some((5, 1001)), Some(TimeDiffers))]
    #[case::times_older_on_the_server(Times, Some((5, 999)), Some(TimeDiffers))]
    fn each_mode_decides_by_what_the_server_has(
        #[case] mode: CompareMode,
        #[case] existing: Option<(u64, u32)>,
        #[case] expected: Option<CopyReason>,
    ) {
        let existing = existing.map(|(size, time)| on_server(Some(size), Some(time)));

        let reason = compare(mode, &local(Some(1000)), existing.as_ref());

        assert_eq!(reason, expected);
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
        let reason = compare(Times, &local(local_time), Some(&on_server(size, time)));

        assert_eq!(reason, Some(expected));
    }
}
