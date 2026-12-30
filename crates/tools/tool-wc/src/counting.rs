use crate::models::{Counts, Selection};
use anyhow::{Context, Result};
use common_cli::stream_run::{Interrupted, next_chunk, probe_seekable};
use common_utils::constants::SIZE_128KB;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::AtomicBool;
use unicode_width::UnicodeWidthChar;

/// How much work the selected counts need.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountMode {
    /// Only the number of bytes.
    Bytes,
    /// Newlines and bytes, without decoding the text.
    Lines,
    /// All counts, from decoded text.
    Text,
}

impl CountMode {
    /// The cheapest mode that gives every selected count.
    pub fn for_selection(selection: &Selection) -> Self {
        if selection.words || selection.chars || selection.max_line_length {
            CountMode::Text
        } else if selection.lines {
            CountMode::Lines
        } else {
            CountMode::Bytes
        }
    }
}

/// Counts UTF-8 text that arrives in pieces.
#[derive(Debug, Default)]
struct TextCounter {
    lines: u64,
    words: u64,
    chars: u64,
    max_line_length: u64,
    line_width: u64,
    in_word: bool,
}

impl TextCounter {
    /// Counts `window` and returns the length of the unfinished character at its end, which
    /// is not counted: the caller puts those bytes at the start of the next window.
    fn push(&mut self, window: &[u8]) -> usize {
        let mut seen = 0;
        for chunk in window.utf8_chunks() {
            for c in chunk.valid().chars() {
                self.char(c);
            }
            let invalid = chunk.invalid();
            seen += chunk.valid().len() + invalid.len();
            if invalid.is_empty() {
                continue;
            }
            let unfinished = seen == window.len()
                && std::str::from_utf8(invalid).is_err_and(|e| e.error_len().is_none());
            if unfinished {
                return invalid.len();
            }
            self.invalid();
        }
        0
    }

    /// Counts bytes that are not UTF-8: a part of a word, with no character and no width.
    fn invalid(&mut self) {
        self.start_word();
    }

    fn start_word(&mut self) {
        if !self.in_word {
            self.in_word = true;
            self.words += 1;
        }
    }

    fn char(&mut self, c: char) {
        self.chars += 1;
        match c {
            '\n' | '\r' | '\x0c' => {
                self.end_line();
                if c == '\n' {
                    self.lines += 1;
                }
            }
            '\t' => self.line_width += 8 - self.line_width % 8,
            _ => self.line_width += c.width().unwrap_or(0) as u64,
        }
        if separates_words(c) {
            self.in_word = false;
        } else {
            self.start_word();
        }
    }

    fn end_line(&mut self) {
        self.max_line_length = self.max_line_length.max(self.line_width);
        self.line_width = 0;
    }

    /// The counts of the text, with `bytes` left at 0.
    fn finish(mut self) -> Counts {
        // The last line can end without a newline.
        self.end_line();
        Counts {
            lines: self.lines,
            words: self.words,
            chars: self.chars,
            bytes: 0,
            max_line_length: self.max_line_length,
        }
    }
}

/// The space class of glibc plus the no-break characters that the manual of GNU `wc` names.
/// U+2060 WORD JOINER is one of them without the `White_Space` property, and U+0085 NEXT LINE
/// has the property but is not a space in glibc.
fn separates_words(c: char) -> bool {
    c == '\u{2060}' || (c.is_whitespace() && c != '\u{85}')
}

/// Counts everything `reader` yields. `buf` must hold at least 4 bytes, the longest UTF-8
/// character. A read error ends the count early and comes back next to the counts so far.
///
/// # Errors
/// Fails only with the [`Interrupted`] marker, when the shutdown flag is set.
pub fn count_stream<R: Read>(
    reader: &mut R,
    mode: CountMode,
    shutdown: &AtomicBool,
    buf: &mut [u8],
) -> Result<(Counts, Option<anyhow::Error>)> {
    let mut text = TextCounter::default();
    let mut bytes = 0u64;
    let mut lines = 0u64;
    // Bytes of an unfinished character at the start of `buf`.
    let mut carried = 0usize;

    let failure = loop {
        let filled = match next_chunk(reader, shutdown, &mut buf[carried..]) {
            Ok(0) => break None,
            Err(error) if error.is::<Interrupted>() => return Err(error),
            Err(error) => break Some(error),
            Ok(n) => {
                bytes += n as u64;
                carried + n
            }
        };
        match mode {
            CountMode::Bytes => {}
            CountMode::Lines => {
                lines += buf[..filled].iter().filter(|&&b| b == b'\n').count() as u64;
            }
            CountMode::Text => {
                carried = text.push(&buf[..filled]);
                buf.copy_within(filled - carried..filled, 0);
            }
        }
    };

    let mut counts = match mode {
        CountMode::Text => {
            if carried > 0 {
                text.invalid();
            }
            text.finish()
        }
        CountMode::Bytes | CountMode::Lines => Counts {
            lines,
            ..Counts::default()
        },
    };
    counts.bytes = bytes;
    Ok((counts, failure))
}

/// Counts an open file, like [`count_stream`]. In [`CountMode::Bytes`] it reads only the end of
/// a large regular file.
///
/// # Errors
/// Fails with the [`Interrupted`] marker, or when the seek fails.
pub fn count_file(
    file: &mut File,
    mode: CountMode,
    shutdown: &AtomicBool,
    buf: &mut [u8],
) -> Result<(Counts, Option<anyhow::Error>)> {
    if mode != CountMode::Bytes {
        return count_stream(file, mode, shutdown, buf);
    }
    let skipped = skip_ahead(file)?;
    let (mut counts, failure) = count_stream(file, mode, shutdown, buf)?;
    counts.bytes += skipped;
    Ok((counts, failure))
}

/// Seeks to the last `SIZE_128KB` bytes of a larger regular file and returns the number of bytes
/// skipped. Reading the end, and not only the length, keeps the count right for a file that
/// grows, and for a virtual file that reports a small length but yields more.
fn skip_ahead(file: &mut File) -> Result<u64> {
    let kept = SIZE_128KB as u64;
    match probe_seekable(file) {
        Some(length) if length > kept => file
            .seek(SeekFrom::Start(length - kept))
            .context("cannot seek near the end"),
        _ => Ok(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use common_cli::test_readers::EndsOnInterrupt;
    use rstest::rstest;
    use std::io;
    use tempfile::tempdir;

    /// Each expected row is the output of GNU `wc -lwmcL`.
    #[rstest]
    #[case::empty(b"", 0, 0, 0, 0, 0)]
    #[case::no_newline(b"x", 0, 1, 1, 1, 1)]
    #[case::tabs(b"a\tb\n\tc\n", 2, 3, 7, 7, 9)]
    #[case::carriage_return(b"abc\rde\n", 1, 2, 7, 7, 3)]
    #[case::form_feed(b"ab\x0ccde\n", 1, 2, 7, 7, 3)]
    #[case::vertical_tab(b"a\x0bb c\n", 1, 3, 6, 6, 4)]
    #[case::crlf(b"a b\r\n", 1, 2, 5, 5, 3)]
    #[case::control(b"\x01\n", 1, 1, 2, 2, 0)]
    #[case::nul(b"a\x00b c\n", 1, 2, 6, 6, 4)]
    #[case::wide(b"\xc3\xa9\xe4\xb8\xad\n", 1, 1, 3, 6, 3)]
    #[case::combining(b"e\xcc\x81\n", 1, 1, 3, 4, 1)]
    #[case::emoji(b"\xf0\x9f\x98\x80\n", 1, 1, 2, 5, 2)]
    #[case::bom(b"\xef\xbb\xbfhi\n", 1, 1, 4, 6, 2)]
    #[case::no_break_space(b"=\xc2\xa0=\n", 1, 2, 4, 5, 3)]
    #[case::figure_space(b"=\xe2\x80\x87=\n", 1, 2, 4, 6, 3)]
    #[case::narrow_no_break(b"=\xe2\x80\xaf=\n", 1, 2, 4, 6, 3)]
    #[case::word_joiner(b"=\xe2\x81\xa0=\n", 1, 2, 4, 6, 2)]
    #[case::ideographic_space(b"=\xe3\x80\x80=\n", 1, 2, 4, 6, 4)]
    #[case::next_line(b"=\xc2\x85=\n", 1, 1, 4, 5, 2)]
    #[case::zero_width_space(b"=\xe2\x80\x8b=\n", 1, 1, 4, 6, 2)]
    #[case::invalid_word(b"a \xff\xfe b\n", 1, 3, 5, 7, 4)]
    #[case::invalid_joins(b"ab\xffcd \xfe\n", 1, 2, 6, 8, 5)]
    #[case::only_invalid(b"\xff", 0, 1, 0, 1, 0)]
    #[case::cut_at_end(b"x\xe2\x82", 0, 1, 1, 3, 1)]
    #[case::only_cut(b"\xe4\xb8", 0, 1, 0, 2, 0)]
    #[case::cut_in_middle(b"a \xe4\xb8 b\n", 1, 3, 5, 7, 4)]
    #[case::surrogate(b"a\xed\xa0\x80b\n", 1, 1, 3, 6, 2)]
    #[case::overlong(b"a\xc0\xafb\n", 1, 1, 3, 5, 2)]
    fn text_counts_match_gnu_for_every_buffer_size(
        #[case] input: &[u8],
        #[case] lines: u64,
        #[case] words: u64,
        #[case] chars: u64,
        #[case] bytes: u64,
        #[case] max_line_length: u64,
        #[values(4, 5, 7, 64)] size: usize,
    ) {
        let (counts, failure) = count_stream(
            &mut &input[..],
            CountMode::Text,
            &AtomicBool::new(false),
            &mut vec![0u8; size],
        )
        .unwrap();

        assert!(failure.is_none());
        let expected = Counts {
            lines,
            words,
            chars,
            bytes,
            max_line_length,
        };
        assert_eq!(counts, expected);
    }

    #[test]
    fn lines_mode_counts_newlines_and_bytes() {
        let flag = AtomicBool::new(false);

        let (counts, failure) =
            count_stream(&mut &b"x\ny"[..], CountMode::Lines, &flag, &mut [0u8; 8]).unwrap();

        assert!(failure.is_none());
        assert_eq!((counts.lines, counts.bytes), (1, 3));
    }

    #[test]
    fn mode_follows_the_selection() {
        let none = Selection {
            lines: false,
            words: false,
            chars: false,
            bytes: false,
            max_line_length: false,
        };
        let cases = [
            (
                Selection {
                    bytes: true,
                    ..none
                },
                CountMode::Bytes,
            ),
            (
                Selection {
                    lines: true,
                    bytes: true,
                    ..none
                },
                CountMode::Lines,
            ),
            (
                Selection {
                    words: true,
                    ..none
                },
                CountMode::Text,
            ),
            (
                Selection {
                    chars: true,
                    ..none
                },
                CountMode::Text,
            ),
            (
                Selection {
                    max_line_length: true,
                    ..none
                },
                CountMode::Text,
            ),
        ];

        for (selection, mode) in cases {
            assert_eq!(CountMode::for_selection(&selection), mode, "{selection:?}");
        }
    }

    /// Writes a file of `size` bytes and opens it; the folder goes when the first value drops.
    fn file_of(size: usize) -> (tempfile::TempDir, File) {
        let dir = tempdir().unwrap();
        let path = dir.path().join("file");
        std::fs::write(&path, vec![b'a'; size]).unwrap();
        let file = File::open(&path).unwrap();
        (dir, file)
    }

    fn byte_count(file: &mut File) -> u64 {
        let flag = AtomicBool::new(false);
        let (counts, failure) = count_file(file, CountMode::Bytes, &flag, &mut [0u8; 64]).unwrap();
        assert!(failure.is_none());
        counts.bytes
    }

    #[test]
    fn byte_count_of_a_large_file_reads_only_the_end() {
        let (_dir, mut file) = file_of(SIZE_128KB + 5);

        assert_eq!(skip_ahead(&mut file).unwrap(), 5);
        assert_eq!(byte_count(&mut file), SIZE_128KB as u64 + 5);
    }

    #[test]
    fn byte_count_of_a_small_file_reads_it_all() {
        let (_dir, mut file) = file_of(3);

        assert_eq!(byte_count(&mut file), 3);
    }

    #[test]
    fn read_error_returns_the_counts_so_far() {
        /// Yields one line, and then an error.
        struct FailsAfterALine {
            line_read: bool,
        }
        impl Read for FailsAfterALine {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                if self.line_read {
                    return Err(io::Error::other("the disk is gone"));
                }
                self.line_read = true;
                buf[..4].copy_from_slice(b"a b\n");
                Ok(4)
            }
        }
        let mut reader = FailsAfterALine { line_read: false };
        let flag = AtomicBool::new(false);

        let (counts, failure) =
            count_stream(&mut reader, CountMode::Text, &flag, &mut [0u8; 64]).unwrap();

        assert_eq!((counts.lines, counts.words), (1, 2));
        let text = format!("{:#}", failure.unwrap());
        assert!(text.contains("the disk is gone"), "{text}");
    }

    #[test]
    fn shutdown_flag_ends_the_count() {
        let flag = AtomicBool::new(true);

        let error =
            count_stream(&mut &b"a"[..], CountMode::Text, &flag, &mut [0u8; 8]).unwrap_err();

        assert!(error.is::<Interrupted>());
    }

    #[test]
    fn shutdown_during_the_last_read_ends_the_count() {
        let flag = AtomicBool::new(false);
        let mut reader = EndsOnInterrupt(&flag);

        let error = count_stream(&mut reader, CountMode::Lines, &flag, &mut [0u8; 8]).unwrap_err();

        assert!(error.is::<Interrupted>());
    }
}
