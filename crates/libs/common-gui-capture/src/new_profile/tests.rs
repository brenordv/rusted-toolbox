use super::*;
use crate::test_profiles::{ORDERS, SCRATCH, TestConfig, listing};

const LOCK: &str = "a save is running";
const NEW: &str = "orders-new";

/// What a gate says apart from the listing, which always holds `listing()`.
#[derive(Clone, Copy, Default)]
struct Knows {
    refusal: Option<&'static str>,
    form_has_issues: bool,
    target_recalled: bool,
}

const CLEAR: Knows = Knows {
    refusal: None,
    form_has_issues: false,
    target_recalled: false,
};
const RECALLED: Knows = Knows {
    target_recalled: true,
    ..CLEAR
};

fn press(row: &mut NewProfileRow, knows: Knows) -> PressOutcome {
    let listed = listing();
    row.press(gate(&listed, knows))
}

fn submit(row: &mut NewProfileRow, knows: Knows) -> PressOutcome {
    let listed = listing();
    row.submitted(gate(&listed, knows))
}

fn gate(listed: &[ProfileEntry<TestConfig>], knows: Knows) -> PressGate<'_, TestConfig> {
    PressGate {
        refusal: knows.refusal,
        listed: Some(listed),
        form_has_issues: knows.form_has_issues,
        target_recalled: knows.target_recalled,
    }
}

/// The row open with `name` typed, its focus request taken as the view does.
fn open_with(name: &str) -> NewProfileRow {
    let mut row = NewProfileRow::default();
    assert!(row.open(None));
    row.take_focus();
    row.name_mut().insert(name);
    row
}

fn new_name() -> ProfileName {
    ProfileName::parse(NEW).unwrap()
}

fn clean() -> RowState {
    RowState::Open {
        name_issue: None,
        row_issue: None,
    }
}

fn row_issue(issue: RowIssue) -> RowState {
    RowState::Open {
        name_issue: None,
        row_issue: Some(issue),
    }
}

#[test]
fn the_row_opens_with_an_empty_name_and_asks_for_focus_in_it_once() {
    let mut row = NewProfileRow::default();
    row.name_mut().insert("left over");

    assert!(row.open(None));

    assert_eq!(row.state(), &clean());
    assert!(row.name().text.is_empty());
    assert_eq!(row.take_focus(), Some(ProfileFocus::NameField));
    assert_eq!(row.take_focus(), None);
}

#[test]
fn a_refused_open_and_an_open_of_an_open_row_change_nothing() {
    let mut closed = NewProfileRow::default();
    let mut open = open_with(NEW);

    assert!(!closed.open(Some(LOCK)));
    assert!(!open.open(None));

    assert_eq!(closed.state(), &RowState::Closed);
    assert_eq!(closed.take_focus(), None);
    assert_eq!(open.name().text, NEW);
    assert_eq!(open.take_focus(), None);
}

#[rstest::rstest]
#[case::lock_free(true, Some(ProfileFocus::SaveAsButton))]
#[case::held(false, None)]
fn cancel_closes_the_row_and_asks_for_focus_only_on_a_button_that_takes_it(
    #[case] lock_free: bool,
    #[case] focus: Option<ProfileFocus>,
) {
    let mut row = open_with(NEW);

    assert!(row.cancel(None, lock_free));

    assert_eq!(row.state(), &RowState::Closed);
    assert_eq!(row.take_focus(), focus);
}

#[test]
fn cancel_is_refused_while_the_profile_saves_and_while_the_row_is_closed() {
    let mut saving = open_with(NEW);
    let mut closed = NewProfileRow::default();

    assert!(!saving.cancel(Some(&new_name()), true));
    assert!(!closed.cancel(None, true));

    assert_eq!(saving.state(), &clean());
    assert_eq!(saving.take_focus(), None);
    assert_eq!(closed.take_focus(), None);
}

#[test]
fn a_press_on_a_closed_row_is_ignored_before_the_apps_own_refusal() {
    let mut row = NewProfileRow::default();
    let refused = Knows {
        refusal: Some(LOCK),
        ..CLEAR
    };

    assert_eq!(press(&mut row, refused), PressOutcome::Ignored(ROW_CLOSED));
    assert_eq!(submit(&mut row, CLEAR), PressOutcome::Ignored(ROW_CLOSED));
    assert_eq!(row.state(), &RowState::Closed);
}

#[test]
fn a_refused_press_is_ignored_and_keeps_what_the_row_shows() {
    let mut row = open_with(NEW);
    press(&mut row, RECALLED);
    let refused = Knows {
        refusal: Some(LOCK),
        ..RECALLED
    };

    assert_eq!(press(&mut row, refused), PressOutcome::Ignored(LOCK));
    assert_eq!(submit(&mut row, refused), PressOutcome::Ignored(LOCK));

    assert_eq!(row.state(), &row_issue(RowIssue::RecalledNames));
    assert_eq!(row.take_focus(), None);
}

#[rstest::rstest]
#[case::nothing_else(CLEAR)]
#[case::form_issues(Knows { form_has_issues: true, ..CLEAR })]
#[case::recalled(RECALLED)]
fn a_name_that_cannot_be_saved_comes_before_every_other_issue(#[case] knows: Knows) {
    let mut row = open_with("");

    assert_eq!(press(&mut row, knows), PressOutcome::NameIssue);

    assert_eq!(
        row.state(),
        &RowState::Open {
            name_issue: Some(EMPTY_NAME.to_owned()),
            row_issue: None,
        }
    );
    assert_eq!(row.take_focus(), Some(ProfileFocus::NameField));
}

#[rstest::rstest]
#[case::nothing_recalled(false)]
#[case::recalled(true)]
fn form_issues_come_before_the_confirm(#[case] target_recalled: bool) {
    let mut row = open_with(NEW);
    let knows = Knows {
        form_has_issues: true,
        target_recalled,
        ..CLEAR
    };

    assert_eq!(press(&mut row, knows), PressOutcome::FormIssues);

    assert_eq!(row.state(), &row_issue(RowIssue::FormIssues));
    assert_eq!(row.take_focus(), None);
}

#[test]
fn a_press_with_a_good_name_and_form_starts_the_save() {
    let mut row = open_with(" orders-new ");

    assert_eq!(press(&mut row, CLEAR), PressOutcome::Start(new_name()));
    assert_eq!(row.state(), &clean());
}

#[test]
fn recalled_names_are_asked_about_once_and_the_next_press_starts() {
    let mut row = open_with(NEW);

    let first = press(&mut row, RECALLED);
    let asked = row.state().clone();
    let second = press(&mut row, RECALLED);

    assert_eq!(first, PressOutcome::AskConfirm);
    assert_eq!(asked, row_issue(RowIssue::RecalledNames));
    assert_eq!(second, PressOutcome::Start(new_name()));
}

#[test]
fn a_name_issue_keeps_the_confirm_and_an_edit_drops_only_the_name_issue() {
    let mut row = open_with(NEW);
    press(&mut row, RECALLED);
    row.name_mut().clear();

    press(&mut row, RECALLED);
    let both = row.state().clone();
    let first_edit = row.name_edited();
    let second_edit = row.name_edited();

    assert_eq!(
        both,
        RowState::Open {
            name_issue: Some(EMPTY_NAME.to_owned()),
            row_issue: Some(RowIssue::RecalledNames),
        }
    );
    assert!(first_edit && !second_edit);
    assert_eq!(row.state(), &row_issue(RowIssue::RecalledNames));
}

#[test]
fn return_presses_save_profile_until_the_confirm_shows() {
    let mut row = open_with(NEW);

    assert_eq!(submit(&mut row, CLEAR), PressOutcome::Start(new_name()));
    assert_eq!(submit(&mut row, RECALLED), PressOutcome::AskConfirm);
    assert_eq!(row.take_focus(), None);
}

#[test]
fn return_while_the_confirm_shows_moves_focus_and_saves_nothing() {
    let mut row = open_with(NEW);
    press(&mut row, RECALLED);

    let outcome = submit(&mut row, RECALLED);

    assert_eq!(outcome, PressOutcome::Ignored(CONFIRM_SHOWS));
    assert_eq!(row.take_focus(), Some(ProfileFocus::SaveProfileButton));
    assert_eq!(row.state(), &row_issue(RowIssue::RecalledNames));
}

#[test]
fn return_after_the_recalled_names_were_edited_saves() {
    let mut row = open_with(NEW);
    press(&mut row, RECALLED);

    assert_eq!(submit(&mut row, CLEAR), PressOutcome::Start(new_name()));
}

#[test]
fn clearing_the_issues_keeps_the_row_open_and_the_name() {
    let mut row = open_with("");
    press(&mut row, CLEAR);
    row.name_mut().insert(NEW);
    let mut closed = NewProfileRow::default();

    row.clear_issues();
    closed.clear_issues();

    assert_eq!(row.state(), &clean());
    assert_eq!(row.name().text, NEW);
    assert_eq!(closed.state(), &RowState::Closed);
}

#[test]
fn closing_the_row_drops_its_focus_request() {
    let mut row = NewProfileRow::default();
    row.open(None);

    row.close();

    assert_eq!(row.state(), &RowState::Closed);
    assert_eq!(row.take_focus(), None);
}

#[rstest::rstest]
#[case::enabled(true, Some(ProfileFocus::SaveAsButton))]
#[case::disabled(false, None)]
fn a_saved_profile_closes_the_row_and_empties_the_name(
    #[case] button_enabled: bool,
    #[case] focus: Option<ProfileFocus>,
) {
    let mut row = open_with(NEW);

    row.saved(button_enabled);

    assert_eq!(row.state(), &RowState::Closed);
    assert!(row.name().text.is_empty());
    assert_eq!(row.take_focus(), focus);
}

#[test]
fn a_profile_saved_after_the_row_closed_moves_no_focus() {
    let mut row = open_with(NEW);
    row.close();

    row.saved(true);

    assert_eq!(row.take_focus(), None);
}

#[rstest::rstest]
#[case::blank("   ", "Type a name for the new profile.")]
#[case::device_name("nul", "nul is a device name on Windows; pick another name")]
#[case::listed_in_another_case("ORDERS", "A profile named orders already exists; pick it above.")]
#[case::listed_that_cannot_load(
    SCRATCH,
    "A profile named scratch already exists but can't load; choose another name."
)]
fn a_refused_name_says_why(#[case] typed: &str, #[case] issue: &str) {
    let listed = listing();

    assert_eq!(checked_name(typed, Some(&listed)), Err(issue.to_owned()));
}

#[test]
fn with_nothing_listed_a_name_is_checked_against_the_rules_alone() {
    let checked = checked_name::<TestConfig>(ORDERS, None);

    assert_eq!(checked.as_ref().map(ProfileName::as_str), Ok(ORDERS));
}

#[rstest::rstest]
#[case::relative(" captures ", "captures")]
#[case::outside("../captures", ".data")]
#[case::empty("", ".data")]
fn a_new_profile_keeps_a_plain_relative_data_folder(#[case] form: &str, #[case] folder: &str) {
    assert_eq!(new_profile_data_folder(form, ".data"), folder);
}
