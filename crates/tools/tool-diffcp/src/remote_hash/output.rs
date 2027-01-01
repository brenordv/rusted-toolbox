//! Reads what a hash command writes. It needs little memory, whatever the server sends.

use crate::local_hash::Hash;
use common_utils::string_utils::{escape_for_terminal_display, non_blank};
use sha2::{Digest, Sha256};

/// An empty file that every server has. The list of a command has it after each path, so its line ends
/// the answer for that path.
pub const MARKER: &str = "/dev/null";

/// The number of hex digits of a hash.
const HASH_DIGITS: usize = 64;

/// How many bytes of a line are kept. The hash is at the start, and the line of a marker is shorter.
const LINE_LIMIT: usize = 1024;

/// The lines of a text that arrives in pieces.
#[derive(Default)]
pub struct Lines {
    /// The start of the line that has no end yet.
    line: Vec<u8>,
    /// The first line that is not blank.
    first: Option<String>,
}

impl Lines {
    /// Calls `on_line` with the start of each line that ends in `piece`.
    pub fn read(&mut self, piece: &[u8], mut on_line: impl FnMut(&[u8])) {
        let mut parts = piece.split(|byte| *byte == b'\n');
        // The last part has no line break after it.
        let rest = parts.next_back().unwrap_or_default();
        for part in parts {
            self.keep(part);
            on_line(&self.line);
            if self.first.is_none() {
                self.first = shown(&self.line);
            }
            self.line.clear();
        }
        self.keep(rest);
    }

    fn keep(&mut self, part: &[u8]) {
        let room = LINE_LIMIT - self.line.len();
        self.line.extend_from_slice(&part[..part.len().min(room)]);
    }

    /// The first line that is not blank, also without a line break after it. Safe to print.
    pub fn first(&self) -> Option<String> {
        self.first.clone().or_else(|| shown(&self.line))
    }
}

/// `line` as text that is safe to print. `None` when it is blank.
fn shown(line: &[u8]) -> Option<String> {
    let text = non_blank(&String::from_utf8_lossy(line))?;
    Some(escape_for_terminal_display(&text))
}

/// The hashes of a list of files, by their position in the list. The names in the output are not read,
/// because the programs write them in different ways.
pub struct Hashes {
    /// The hash of each file of the list, when it has one.
    found: Vec<Option<Hash>>,
    /// How many lines of a marker there were.
    markers: usize,
}

impl Hashes {
    pub fn of_list(files: usize) -> Self {
        Self {
            found: vec![None; files],
            markers: 0,
        }
    }

    /// Reads one line of the output. The first hash between two markers is the one of the file. A later
    /// one is part of a name with a line break.
    pub fn read(&mut self, line: &[u8]) {
        let Some((hash, name)) = split_line(line) else {
            return;
        };
        if is_marker(hash, name) {
            self.markers += 1;
        } else if let Some(found) = self.found.get_mut(self.markers) {
            found.get_or_insert(hash);
        }
    }

    pub fn has_marker(&self) -> bool {
        self.markers > 0
    }

    /// The hash of each file. `None` when the number of markers is not the number of files, because then
    /// the position of a hash says nothing.
    pub fn finish(self) -> Option<Vec<Option<Hash>>> {
        (self.markers == self.found.len()).then_some(self.found)
    }
}

/// The hash at the start of `line`, and the rest after its digits. A `\` in front of the digits says that
/// the name is escaped.
fn split_line(line: &[u8]) -> Option<(Hash, &[u8])> {
    let line = line.strip_prefix(b"\\").unwrap_or(line);
    let (digits, rest) = line.split_at_checked(HASH_DIGITS)?;
    if !rest.starts_with(b" ") {
        return None;
    }
    let digit = |byte: u8| char::from(byte).to_digit(16);
    let (pairs, _) = digits.as_chunks();
    let mut hash = Hash::default();
    for (byte, [high, low]) in hash.iter_mut().zip(pairs) {
        *byte = u8::try_from(digit(*high)? * 16 + digit(*low)?).ok()?;
    }
    Some((hash, rest))
}

fn is_marker(hash: Hash, name: &[u8]) -> bool {
    let marks = name.iter().take_while(|byte| matches!(byte, b' ' | b'*'));
    &name[marks.count()..] == MARKER.as_bytes() && hash == Hash::from(Sha256::digest(b""))
}

#[cfg(test)]
mod tests;
