use super::*;
use crate::Ds;

#[rstest::rstest]
#[case::one_line("Exported 3 messages", 76.0)]
#[case::two_lines("a\nb", 96.0)]
#[case::three_lines("a\nb\nc", 116.0)]
#[case::four_lines("a\nb\nc\nd", 136.0)]
#[case::five_lines_stop_at_four("a\nb\nc\nd\ne", 136.0)]
fn toast_size_steps_by_a_line_and_stops_at_four(#[case] shown: &str, #[case] expected: f32) {
    let ds = Ds::new();

    let (height, _) = toast_size(ds.kit(true), shown);

    assert!((height - expected).abs() < 0.01, "{height}");
}

#[rstest::rstest]
#[case::short("Exported 3 messages", false)]
#[case::four_lines("a\nb\nc\nd", false)]
#[case::five_lines("a\nb\nc\nd\ne", true)]
#[case::wide_glyphs(&"W".repeat(140), true)]
fn toast_size_reports_a_description_past_four_lines(#[case] shown: &str, #[case] overflows: bool) {
    let ds = Ds::new();

    let (_, overflow) = toast_size(ds.kit(true), shown);

    assert_eq!(overflow, overflows);
}

#[test]
fn a_long_token_with_no_spaces_wraps_inside_the_card() {
    let ds = Ds::new();
    let token = format!("tcp://{}", "a".repeat(135));

    let (height, _) = toast_size(ds.kit(true), &token);

    assert!(height > 76.0, "{height}");
}

#[rstest::rstest]
#[case::details(&details_key(7), Some(7))]
#[case::close(&close_key(7), Some(7))]
#[case::the_card(&"toast-7".to_owned(), None)]
#[case::another_control(&"pill".to_owned(), None)]
#[case::not_a_number(&"toast-x-close".to_owned(), None)]
fn a_control_key_names_its_toast(#[case] key: &str, #[case] expected: Option<u64>) {
    assert_eq!(toast_of_control(key), expected);
}

#[rstest::rstest]
#[case::none(&[], false, 0.0)]
#[case::folded(&[76.0, 136.0, 96.0], false, 76.0 + 2.0 * toast_stack::PEEK)]
#[case::fanned(&[76.0, 136.0, 96.0], true, 308.0 + 2.0 * toast_stack::GAP)]
fn the_stack_extent_covers_its_cards(
    #[case] heights: &[f32],
    #[case] expanded: bool,
    #[case] expected: f32,
) {
    assert!((stack_extent(heights, expanded) - expected).abs() < 0.01);
}

/// In a window of 960 x 600 a stack is from x 608 to 928, and its foot is at y 552.
#[rstest::rstest]
#[case::footer_left_of_the_stack(300.0, [100.0, 500.0, 500.0, 60.0], TOAST_INSET_BOTTOM)]
#[case::footer_under_the_foot(300.0, [280.0, 552.0, 400.0, 48.0], TOAST_INSET_BOTTOM)]
#[case::footer_over_a_short_stack(76.0, [280.0, 400.0, 400.0, 60.0], TOAST_INSET_BOTTOM)]
#[case::the_same_footer_beside_a_tall_stack(300.0, [280.0, 400.0, 400.0, 60.0], 208.0)]
#[case::footer_beside_the_foot(76.0, [280.0, 516.0, 400.0, 60.0], 92.0)]
#[case::footer_meeting_the_left_end_of_the_stack(76.0, [280.0, 516.0, 340.0, 60.0], 92.0)]
#[case::footer_touching_the_stack_on_the_left(76.0, [280.0, 516.0, 328.0, 60.0], TOAST_INSET_BOTTOM)]
#[case::footer_touching_the_stack_on_the_right(76.0, [928.0, 516.0, 20.0, 60.0], TOAST_INSET_BOTTOM)]
#[case::footer_touching_the_top_of_the_stack(300.0, [280.0, 192.0, 400.0, 60.0], TOAST_INSET_BOTTOM)]
fn a_stack_rises_over_a_footer_that_it_would_meet(
    #[case] height: f32,
    #[case] footer: [f32; 4],
    #[case] expected: f32,
) {
    assert_eq!(inset_over_footer((960.0, 600.0), height, footer), expected);
}
