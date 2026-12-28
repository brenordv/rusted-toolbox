use super::*;
use rstest::rstest;

#[rstest]
#[case::plain("connection refused", "connection refused.")]
#[case::sentence("Connection refused.", "Connection refused.")]
#[case::cut("connection ref…", "connection ref…")]
#[case::question("Is it up?", "Is it up?")]
fn a_sentence_gets_an_end_only_when_it_has_none(#[case] text: &str, #[case] expected: &str) {
    assert_eq!(ended_sentence(text), expected);
}
