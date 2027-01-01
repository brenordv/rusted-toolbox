use super::*;
use rstest::rstest;

const EMPTY_FILE: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// The hash whose digits are all `digit`.
fn hash(digit: u8) -> Option<Hash> {
    Some([digit * 0x11; 32])
}

/// Replaces `HASH_1` with the digits of `hash(1)` and so on, and `EMPTY` with those of an empty file.
fn with_hashes(text: &str) -> String {
    let mut text = text.replace("EMPTY", EMPTY_FILE);
    for digit in 1..=9 {
        let digits = digit.to_string().repeat(HASH_DIGITS);
        text = text.replace(&format!("HASH_{digit}"), &digits);
    }
    text
}

/// Reads `text`, the output for a list of `files`, in pieces of `size` bytes.
fn read_in_pieces(text: &str, files: usize, size: usize) -> Option<Vec<Option<Hash>>> {
    let mut lines = Lines::default();
    let mut hashes = Hashes::of_list(files);
    for piece in with_hashes(text).as_bytes().chunks(size) {
        lines.read(piece, |line| hashes.read(line));
    }
    hashes.finish()
}

fn read(text: &str, files: usize) -> Option<Vec<Option<Hash>>> {
    let at_once = read_in_pieces(text, files, usize::MAX);
    assert_eq!(read_in_pieces(text, files, 1), at_once);
    at_once
}

/// `line` is what the system writes for the second of three files.
#[rstest]
#[case::gnu_space("  ", "HASH_2  /srv/two words")]
#[case::gnu_brackets("  ", "HASH_2  /srv/report (1).txt")]
#[case::gnu_ampersand("  ", "HASH_2  /srv/a&b")]
#[case::gnu_backslash("  ", r"\HASH_2  /srv/back\\slash")]
#[case::gnu_accent("  ", "HASH_2  /srv/é")]
#[case::gnu_line_break("  ", r"\HASH_2  /srv/line\nbreak")]
#[case::gnu_carriage_return("  ", r"\HASH_2  /srv/return\r")]
#[case::gnu_false_hash("  ", r"\HASH_2  /srv/line\nHASH_9  break")]
#[case::gnu_binary_mode(" *", "HASH_2 */srv/two words")]
#[case::busybox_backslash("  ", r"HASH_2  /srv/back\slash")]
#[case::busybox_accent("  ", "HASH_2  /srv/é")]
#[case::busybox_line_break("  ", "HASH_2  /srv/line\nbreak")]
#[case::busybox_carriage_return("  ", "HASH_2  /srv/return\r")]
#[case::busybox_false_hash("  ", "HASH_2  /srv/line\nHASH_9  break")]
#[case::shasum_brackets("  ", "HASH_2  /srv/report (1).txt")]
#[case::shasum_backslash("  ", r"\HASH_2  /srv/back\\slash")]
#[case::shasum_line_break("  ", r"\HASH_2  /srv/line\nbreak")]
#[case::shasum_carriage_return("  ", "HASH_2  /srv/return\r")]
#[case::shasum_false_hash("  ", r"\HASH_2  /srv/line\nHASH_9  break")]
#[case::freebsd_space(" ", r"HASH_2 /srv/two\ words")]
#[case::freebsd_brackets(" ", r"HASH_2 /srv/report\ \(1\).txt")]
#[case::freebsd_ampersand(" ", r"HASH_2 /srv/a\&b")]
#[case::freebsd_backslash(" ", r"HASH_2 /srv/back\\slash")]
#[case::freebsd_line_break(" ", r"HASH_2 /srv/line\nbreak")]
#[case::freebsd_carriage_return(" ", r"HASH_2 /srv/return\r")]
#[case::freebsd_false_hash(" ", r"HASH_2 /srv/line\nHASH_9\ break")]
#[case::openbsd_brackets(" ", "HASH_2 /srv/report (1).txt")]
#[case::openbsd_backslash(" ", r"HASH_2 /srv/back\slash")]
#[case::openbsd_line_break(" ", "HASH_2 /srv/line\nbreak")]
#[case::openbsd_carriage_return(" ", "HASH_2 /srv/return\r")]
#[case::openbsd_false_hash(" ", "HASH_2 /srv/line\nHASH_9 break")]
fn each_system_writes_names_in_its_own_way(#[case] gap: &str, #[case] line: &str) {
    let marker = format!("EMPTY{gap}/dev/null");
    let output = format!(
        "HASH_1{gap}/srv/first\n{marker}\n{line}\n{marker}\nHASH_3{gap}/srv/last\n{marker}\n"
    );

    assert_eq!(read(&output, 3), Some(vec![hash(1), hash(2), hash(3)]));
}

#[test]
fn a_file_without_an_answer_has_no_hash() {
    let output = "HASH_1  a\nEMPTY  /dev/null\nEMPTY  /dev/null\nHASH_3  c\nEMPTY  /dev/null\n";

    assert_eq!(read(output, 3), Some(vec![hash(1), None, hash(3)]));
}

#[test]
fn an_empty_file_is_no_marker() {
    let output = "HASH_1  a\nEMPTY  /dev/null\nEMPTY  empty\nEMPTY  /dev/null\nHASH_3  c\n\
                  EMPTY  /dev/null\n";

    let empty = Hash::from(Sha256::digest(b""));
    assert_eq!(read(output, 3), Some(vec![hash(1), Some(empty), hash(3)]));
}

#[test]
fn text_before_the_first_hash_changes_nothing() {
    let output = "Welcome!\n\nLast login: today\nHASH_1  a\nEMPTY  /dev/null\n";

    assert_eq!(read(output, 1), Some(vec![hash(1)]));
}

#[rstest]
#[case::nothing("")]
#[case::too_few("HASH_1  a\nEMPTY  /dev/null\nHASH_2  b\n")]
#[case::last_marker_without_an_end("HASH_1  a\nEMPTY  /dev/null\nHASH_2  b\nEMPTY  /dev/null")]
#[case::too_many("HASH_1  a\nEMPTY  /dev/null\nHASH_2  b\nEMPTY  /dev/null\nEMPTY  /dev/null\n")]
fn a_wrong_number_of_markers_gives_no_file_a_hash(#[case] output: &str) {
    assert_eq!(read(output, 2), None);
}

/// The list has two normal names, and two with a line break. The first of these looks like a marker in
/// the output. The command ends before it reads the last one, so the number of markers is right.
#[test]
fn a_false_marker_and_an_early_end_leave_the_normal_names_alone() {
    let output = "HASH_1  a\nEMPTY  /dev/null\nHASH_2  b\nEMPTY  /dev/null\n\
                  HASH_3  c\nEMPTY  /dev/null\nEMPTY  /dev/null\n";

    let hashes = read(output, 4).unwrap();

    assert_eq!(hashes[..2], [hash(1), hash(2)]);
}

#[rstest]
#[case::another_hash("HASH_1  /dev/null")]
#[case::another_file("EMPTY  /dev/null2")]
#[case::file_in_a_folder("EMPTY  /srv/dev/null")]
#[case::standard_input("EMPTY  -")]
#[case::text_in_front("EMPTY  x /dev/null")]
fn only_the_empty_file_is_a_marker(#[case] line: &str) {
    assert_eq!(read(&format!("{line}\n"), 0), Some(vec![]));
}

#[rstest]
#[case::too_short(&format!("{}  a", "1".repeat(63)))]
#[case::too_long(&format!("{}  a", "1".repeat(65)))]
#[case::no_name(&"1".repeat(64))]
#[case::other_letters(&format!("{}  a", "g".repeat(64)))]
#[case::signs(&format!("{}  a", "+1".repeat(32)))]
#[case::two_escapes(r"\\HASH_1  a")]
fn a_line_without_a_hash_is_no_answer(#[case] line: &str) {
    let output = format!("{line}\nEMPTY  /dev/null\n");

    assert_eq!(read(&output, 1), Some(vec![None]));
}

#[test]
fn a_line_of_several_megabytes_is_not_kept() {
    let mut lines = Lines::default();
    let mut hashes = Hashes::of_list(1);
    let start = with_hashes("HASH_1  ");
    let more = vec![b'x'; 64 * 1024];

    lines.read(start.as_bytes(), |line| hashes.read(line));
    for _ in 0..64 {
        lines.read(&more, |line| hashes.read(line));
        assert_eq!(lines.line.len(), LINE_LIMIT);
    }
    let rest = with_hashes("\nEMPTY  /dev/null\n");
    lines.read(rest.as_bytes(), |line| hashes.read(line));

    assert_eq!(hashes.finish(), Some(vec![hash(1)]));
    assert_eq!(lines.first().unwrap().len(), LINE_LIMIT);
}

#[test]
fn more_answers_than_files_are_not_kept() {
    let mut hashes = Hashes::of_list(1);
    let lines = [with_hashes("HASH_1  a"), with_hashes("EMPTY  /dev/null")];

    for _ in 0..1000 {
        for line in &lines {
            hashes.read(line.as_bytes());
        }
    }

    assert_eq!(hashes.found, [hash(1)]);
    assert_eq!(hashes.finish(), None);
}

#[rstest]
#[case::nothing("", None)]
#[case::only_blank_lines("\n \r\n", None)]
#[case::first_of_two("\n one \ntwo\n", Some("one"))]
#[case::no_line_break("Welcome", Some("Welcome"))]
#[case::control_characters("\u{1b}[2J\u{7}no\n", Some(r"\u{1b}[2J\u{7}no"))]
fn the_first_line_is_safe_to_print(#[case] text: &str, #[case] expected: Option<&str>) {
    let mut lines = Lines::default();

    lines.read(text.as_bytes(), |_| {});

    assert_eq!(lines.first().as_deref(), expected);
}
