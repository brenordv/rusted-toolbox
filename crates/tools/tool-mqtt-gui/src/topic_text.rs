//! A topic as one safe line, cut in its middle: the first levels say what a topic is about and the
//! last ones which it is.

use common_utils::string_utils::display_line;

/// `topic` on one line; one of more than `start + end` characters gives its first `start` and its
/// last `end`, with "…" between them.
pub fn two_ends(topic: &str, start: usize, end: usize) -> String {
    let length = topic.chars().count();
    if length <= start + end {
        return display_line(topic.chars());
    }
    let first = topic.chars().take(start);
    let last = topic.chars().skip(length - end);
    display_line(first.chain(std::iter::once('…')).chain(last))
}

/// `topic` on one line of at most `most` characters, "…" included.
pub fn cut_topic(topic: &str, most: usize) -> String {
    if topic.chars().count() <= most {
        return display_line(topic.chars());
    }
    let end = most.saturating_sub(1) / 2;
    two_ends(topic, most.saturating_sub(1) - end, end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::short("a/b", 7, "a/b")]
    #[case::exactly_the_limit("abc/def", 7, "abc/def")]
    #[case::odd_limit("home/kitchen", 7, "hom…hen")]
    #[case::even_limit("home/kitchen", 8, "home…hen")]
    #[case::wide_characters("室内/温度/現在/今日", 7, "室内/…/今日")]
    #[case::control_characters("a\nb", 7, "a b")]
    fn a_topic_keeps_both_its_ends(
        #[case] topic: &str,
        #[case] most: usize,
        #[case] expected: &str,
    ) {
        let shown = cut_topic(topic, most);

        assert_eq!(shown, expected);
        assert!(shown.chars().count() <= most);
    }
}
