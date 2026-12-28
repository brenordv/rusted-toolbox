//! Text shaped for a layout.

use unicode_segmentation::UnicodeSegmentation;

/// `text` with a zero-width space between each two graphemes, so a layout that breaks lines only
/// between words can break it anywhere. A grapheme (a letter with its combining marks, an emoji
/// sequence) is never split.
pub fn breakable(text: &str) -> String {
    let mut graphemes = text.graphemes(true);
    let mut out = String::with_capacity(text.len() * 2);
    if let Some(first) = graphemes.next() {
        out.push_str(first);
    }
    for grapheme in graphemes {
        out.push('\u{200B}');
        out.push_str(grapheme);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::letters("abc", "a\u{200B}b\u{200B}c")]
    #[case::one_letter("a", "a")]
    #[case::empty("", "")]
    #[case::combining_mark("e\u{301}x", "e\u{301}\u{200B}x")]
    #[case::emoji_sequence("\u{1F468}\u{200D}\u{1F469}a", "\u{1F468}\u{200D}\u{1F469}\u{200B}a")]
    fn breakable_puts_a_zero_width_space_between_graphemes(
        #[case] text: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(breakable(text), expected);
    }
}
