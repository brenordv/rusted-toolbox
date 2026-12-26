//! The parts of a written record that every layout shares: the frame of the
//! details block, one-line text, the content-only row, and the file-safe
//! timestamps used in export paths.

use chrono::{DateTime, Local, Utc};
use serde::Serialize;
use std::borrow::Cow;

/// Timestamp format of the details block and the csv/json `timestamp` field.
pub const TIMESTAMP_FORMAT: &str = "%Y-%m-%dT%H:%M:%S%.9fZ";

/// The details block of one record: the `DETAILS` ruler, `fields`, an empty
/// line, the `MESSAGE BODY` ruler, `body` on its own line, and the `EOF`
/// ruler. `fields` is the layout's lines, each ending in a line feed.
pub fn details_frame(fields: &str, body: &str) -> String {
    format!(
        "---| DETAILS      |----------------------------------------------------------\n\
         {fields}\
         \n\
         ---| MESSAGE BODY |----------------------------------------------------------\n\
         {body}\n\
         ---|          EOF |----------------------------------------------------------\n"
    )
}

/// `text` on one line: a line feed is written as `\n`, a carriage return as
/// `\r`, and the line separators U+0085, U+2028, and U+2029 as `\u{85}`,
/// `\u{2028}`, and `\u{2029}`. A backslash is written as `\\`, so a typed
/// backslash followed by `n` reads differently from a line feed.
pub fn one_line(text: &str) -> Cow<'_, str> {
    if !text.contains(['\\', '\n', '\r', '\u{85}', '\u{2028}', '\u{2029}']) {
        return Cow::Borrowed(text);
    }
    let mut line = String::with_capacity(text.len() + 1);
    for character in text.chars() {
        match character {
            '\\' => line.push_str("\\\\"),
            '\n' => line.push_str("\\n"),
            '\r' => line.push_str("\\r"),
            '\u{85}' => line.push_str("\\u{85}"),
            '\u{2028}' => line.push_str("\\u{2028}"),
            '\u{2029}' => line.push_str("\\u{2029}"),
            other => line.push(other),
        }
    }
    Cow::Owned(line)
}

pub(crate) const CONTENT_HEADER: [&str; 1] = ["message_content"];

/// The csv/json row of a record without metadata.
#[derive(Serialize)]
pub(crate) struct ContentRow<'a> {
    pub(crate) message_content: &'a str,
}

/// `at` in UTC or local time, formatted with `format`.
fn format_at(at: DateTime<Utc>, use_local_time: bool, format: &str) -> String {
    if use_local_time {
        at.with_timezone(&Local).format(format).to_string()
    } else {
        at.format(format).to_string()
    }
}

/// The `YYYY-MM` folder and `DD` subfolder of an export path.
pub(crate) fn month_and_day(at: DateTime<Utc>, use_local_time: bool) -> (String, String) {
    (
        format_at(at, use_local_time, "%Y-%m"),
        format_at(at, use_local_time, "%d"),
    )
}

/// The timestamp that starts an individual export file's name.
pub(crate) fn file_timestamp(at: DateTime<Utc>, use_local_time: bool) -> String {
    format_at(at, use_local_time, "%Y-%m-%d-T-%H-%M-%S-%f")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_record::instant;

    #[test]
    fn utc_paths_use_utc_dates() {
        let at = instant(23, 59, 1);

        assert_eq!(
            month_and_day(at, false),
            ("2026-07".to_owned(), "02".to_owned())
        );
        assert_eq!(file_timestamp(at, false), "2026-07-02-T-23-59-01-000000000");
    }

    #[test]
    fn the_details_frame_puts_the_fields_and_the_body_between_its_rulers() {
        let block = details_frame("id: 1\n", "body");

        assert_eq!(
            block,
            "---| DETAILS      |----------------------------------------------------------\n\
             id: 1\n\
             \n\
             ---| MESSAGE BODY |----------------------------------------------------------\n\
             body\n\
             ---|          EOF |----------------------------------------------------------\n"
        );
    }
}
