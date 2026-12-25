//! What the inspector shows of a message body: valid JSON indented, control and bidirectional
//! characters as spaces, and at most [`BODY_DISPLAY_CAP`] bytes. Copying takes the body itself.

use common_utils::string_utils::{display_lines, format_bytes_to_string};
use serde::de::IgnoredAny;
use std::fmt;
use std::iter::repeat_n;

/// The most bytes of body text the inspector shows.
pub(crate) const BODY_DISPLAY_CAP: usize = 256 * 1024;
/// What one tab shows as.
const TAB: &str = "    ";
/// The spaces each level of indented JSON adds.
const INDENT: usize = 2;
/// The caption of a JSON body whose indented text passes [`BODY_DISPLAY_CAP`].
const TOO_LONG_TO_INDENT: &str =
    "The formatted JSON is too long to show, so the body shows as it came.";

/// A body as the inspector shows it. Its `Debug` output never holds the body.
#[derive(Clone)]
pub(crate) struct ShownBody {
    text: String,
    caption: Option<String>,
}

impl fmt::Debug for ShownBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShownBody")
            .field("text_bytes", &self.text.len())
            .field("caption", &self.caption)
            .finish()
    }
}

impl ShownBody {
    /// What the inspector shows of `body`.
    pub(crate) fn of(body: &str) -> Self {
        let json =
            body.len() <= BODY_DISPLAY_CAP && serde_json::from_str::<IgnoredAny>(body).is_ok();
        if json && let Some(indented) = indented(body) {
            return Self {
                text: display_lines(&indented),
                caption: None,
            };
        }
        let (text, taken) = start_of(body);
        let caption = if taken < body.len() {
            Some(format!(
                "Showing the first {}. Copy body copies all {}.",
                format_bytes_to_string(taken as u64),
                format_bytes_to_string(body.len() as u64)
            ))
        } else {
            json.then(|| TOO_LONG_TO_INDENT.to_owned())
        };
        Self {
            text: display_lines(&text),
            caption,
        }
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// What the text leaves out of the body or could not show of it.
    pub(crate) fn caption(&self) -> Option<&str> {
        self.caption.as_deref()
    }
}

/// The start of `body` that takes at most [`BODY_DISPLAY_CAP`] bytes with each tab as [`TAB`],
/// and how many bytes of `body` it covers.
fn start_of(body: &str) -> (String, usize) {
    let mut text = String::with_capacity(body.len().min(BODY_DISPLAY_CAP));
    let mut utf8 = [0; 4];
    for (at, c) in body.char_indices() {
        let shown = if c == '\t' {
            TAB
        } else {
            c.encode_utf8(&mut utf8)
        };
        if text.len() + shown.len() > BODY_DISPLAY_CAP {
            return (text, at);
        }
        text.push_str(shown);
    }
    (text, body.len())
}

/// `json`, which must be valid JSON, with each member and element on a line of its own. Only the
/// whitespace between tokens changes, so numbers, escapes, key order, and repeated keys stay as
/// they came. `None` when the text would pass [`BODY_DISPLAY_CAP`].
fn indented(json: &str) -> Option<String> {
    let mut text = String::with_capacity(json.len());
    let mut depth = 0_usize;
    let mut just_opened = false;
    let mut rest = json;
    while let Some(first) = rest.chars().next() {
        let length = if first == '"' {
            string_length(rest)
        } else {
            first.len_utf8()
        };
        let (token, after) = rest.split_at(length);
        rest = after;
        if matches!(first, ' ' | '\t' | '\n' | '\r') {
            continue;
        }
        let closes = matches!(first, '}' | ']');
        if closes {
            depth = depth.saturating_sub(1);
        }
        if closes != just_opened {
            break_line(&mut text, depth)?;
        }
        text.push_str(token);
        just_opened = matches!(first, '{' | '[');
        match first {
            '{' | '[' => depth += 1,
            ',' => break_line(&mut text, depth)?,
            ':' => text.push(' '),
            _ => {}
        }
    }
    (text.len() <= BODY_DISPLAY_CAP).then_some(text)
}

/// Starts a line indented for `depth`; `None` when that would pass [`BODY_DISPLAY_CAP`].
fn break_line(text: &mut String, depth: usize) -> Option<()> {
    let indent = depth * INDENT;
    if text.len() + 1 + indent > BODY_DISPLAY_CAP {
        return None;
    }
    text.push('\n');
    text.extend(repeat_n(' ', indent));
    Some(())
}

/// How many bytes the string `json` starts with takes, its two quotes included.
fn string_length(json: &str) -> usize {
    let mut escaped = false;
    for (at, byte) in json.bytes().enumerate().skip(1) {
        if escaped {
            escaped = false;
        } else if byte == b'\\' {
            escaped = true;
        } else if byte == b'"' {
            return at + 1;
        }
    }
    json.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    /// The text and the caption `body` shows as.
    fn shown(body: &str) -> (String, Option<String>) {
        let shown = ShownBody::of(body);
        (
            shown.text().to_owned(),
            shown.caption().map(ToOwned::to_owned),
        )
    }

    #[test]
    fn a_small_body_is_shown_whole() {
        assert_eq!(shown("hello"), ("hello".to_owned(), None));
    }

    #[test]
    fn a_large_body_is_cut_on_a_char_boundary_with_a_caption() {
        let body = format!("{}é{}", "a".repeat(BODY_DISPLAY_CAP - 1), "b".repeat(10));

        let (text, caption) = shown(&body);

        assert_eq!(text.len(), BODY_DISPLAY_CAP - 1);
        assert_eq!(
            caption.as_deref(),
            Some("Showing the first 256.00 KB. Copy body copies all 256.01 KB.")
        );
    }

    #[rstest]
    #[case::nested(
        r#"{"a":{"b":[1,2]},"c":null}"#,
        "{\n  \"a\": {\n    \"b\": [\n      1,\n      2\n    ]\n  },\n  \"c\": null\n}"
    )]
    #[case::number_text(
        "[1.0,1e5,-0,12345678901234567890.10]",
        "[\n  1.0,\n  1e5,\n  -0,\n  12345678901234567890.10\n]"
    )]
    #[case::key_order_and_repeated_keys(
        r#"{"b":1,"a":2,"b":3}"#,
        "{\n  \"b\": 1,\n  \"a\": 2,\n  \"b\": 3\n}"
    )]
    #[case::escapes(r#"["\u00e9\n\"\\"]"#, "[\n  \"\\u00e9\\n\\\"\\\\\"\n]")]
    #[case::brackets_in_strings(r#"{"a":"}],:{["}"#, "{\n  \"a\": \"}],:{[\"\n}")]
    #[case::text_past_ascii(r#"["é","日本"]"#, "[\n  \"é\",\n  \"日本\"\n]")]
    #[case::empty_containers(r#"{"a":{},"b":[ ]}"#, "{\n  \"a\": {},\n  \"b\": []\n}")]
    #[case::empty_containers_in_a_list("[[],{}]", "[\n  [],\n  {}\n]")]
    #[case::whitespace_of_its_own("{\r\n\t\"a\" :\t1\r\n}\n", "{\n  \"a\": 1\n}")]
    #[case::scalar("42", "42")]
    #[case::scalar_string(r#""a  b""#, r#""a  b""#)]
    fn valid_json_is_indented_and_keeps_its_own_tokens(#[case] body: &str, #[case] expected: &str) {
        assert_eq!(shown(body), (expected.to_owned(), None));
    }

    #[rstest]
    #[case::plain_text("on, off")]
    #[case::unclosed(r#"{"a":1"#)]
    #[case::trailing_comma("[1,2,]")]
    #[case::bad_escape(r#"["\q"]"#)]
    #[case::text_after_the_value(r#"{"a":1} {"b":2}"#)]
    #[case::single_quotes("{'a':1}")]
    #[case::empty("")]
    fn a_body_that_is_not_json_shows_as_it_came(#[case] body: &str) {
        assert_eq!(shown(body), (body.to_owned(), None));
    }

    #[test]
    fn json_past_the_cap_is_cut_as_any_other_body() {
        let body = format!("[{}1]", "1,".repeat(BODY_DISPLAY_CAP / 2));

        let (text, caption) = shown(&body);

        assert!(text == body[..BODY_DISPLAY_CAP]);
        assert!(caption.unwrap().starts_with("Showing the first 256.00 KB."));
    }

    #[rstest]
    #[case::many_lines(format!("[{}1]", "1,".repeat(100_000)))]
    #[case::deep_nesting(format!("{}{}", "[".repeat(100_000), "]".repeat(100_000)))]
    fn json_whose_indented_text_passes_the_cap_shows_as_it_came(#[case] body: String) {
        let (text, caption) = shown(&body);

        assert!(text == body);
        assert_eq!(caption.as_deref(), Some(TOO_LONG_TO_INDENT));
    }

    #[test]
    fn indented_text_as_long_as_the_cap_shows_and_one_byte_more_does_not() {
        let list = |digits: usize| format!("[{}]", "1".repeat(digits));
        let room = BODY_DISPLAY_CAP - "[\n  \n]".len();

        let (fits, caption) = shown(&list(room));
        let (raw, too_long) = shown(&list(room + 1));

        assert_eq!((fits.len(), caption), (BODY_DISPLAY_CAP, None));
        assert!(raw == list(room + 1));
        assert_eq!(too_long.as_deref(), Some(TOO_LONG_TO_INDENT));
    }

    #[test]
    fn control_and_bidirectional_characters_show_as_spaces() {
        assert_eq!(
            shown("on\u{1b}[31m\u{7}\r\nof\u{202e}f").0,
            "on [31m \nof f"
        );
        assert_eq!(shown("[\"of\u{202e}f\"]").0, "[\n  \"of f\"\n]");
    }

    #[test]
    fn a_tab_shows_as_four_spaces() {
        assert_eq!(shown("a\tb"), ("a    b".to_owned(), None));
    }

    #[test]
    fn tabs_that_pass_the_cap_once_expanded_are_cut_with_a_caption() {
        let (text, caption) = shown(&"\t".repeat(BODY_DISPLAY_CAP));

        assert!(text == " ".repeat(BODY_DISPLAY_CAP));
        assert_eq!(
            caption.as_deref(),
            Some("Showing the first 64.00 KB. Copy body copies all 256.00 KB.")
        );
    }

    #[test]
    fn a_body_of_line_breaks_past_the_cap_shows_no_more_than_the_cap() {
        let (text, caption) = shown(&"\n".repeat(16 * 1024 * 1024));

        assert!(text.len() <= BODY_DISPLAY_CAP, "{}", text.len());
        assert_eq!(
            caption.as_deref(),
            Some("Showing the first 256.00 KB. Copy body copies all 16.00 MB.")
        );
    }

    #[test]
    fn debug_output_never_holds_the_body() {
        let debug = format!("{:?}", ShownBody::of("a private body"));

        assert_eq!(debug, "ShownBody { text_bytes: 14, caption: None }");
    }
}
