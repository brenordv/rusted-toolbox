use super::*;
use crate::new_profile::{PressGate, PressOutcome, RowIssue};
use crate::profiles::PickOutcome;
use crate::test_profiles::{
    BILLING, ORDERS, Password, SAVING_WORDS, SCRATCH, TestConfig, UNSAVED_WORDS, cannot_load,
    launch_folder, listing, profile_home, test_workspace,
};
use crate::views::test_support::{press_labeled, top_of_text, with_role};
use common_capture_store::workspace::{ProfileEntry, ProfileName};
use common_gui_rune::Ds;
use common_gui_rune::notices::{Notices, details_sheet};
use common_gui_rune::test_harness::{
    a11y_node, deliver, focus_is_inside, focused_key, has_key, has_text, is_disabled, press,
    press_key, runtime_at, type_into,
};
use rune::{Cx, Runtime};

const SIZE: (f32, f32) = (640.0, 900.0);
const TRIGGER: &str = "profile-picker-trigger";
const LOCK: &str = "The data folder can change once the session ends.";
const NEW: &str = "orders-new";
const CONFIRM: &str = "The broker came from the launch folder.";
const EXTRA: [&str; 2] = ["Broker", "Password copied"];

/// An app that is the Profile group and the details sheet.
struct Host {
    ds: Ds,
    notices: Notices,
    profiles: Profiles<TestConfig, Password>,
    row: NewProfileRow,
    words: PickerWords,
    lock: Option<&'static str>,
    creating: bool,
    home_caption: Option<&'static str>,
    target_recalled: bool,
    picker_open: bool,
    picks: Vec<PickOutcome>,
    presses: Vec<PressOutcome>,
}

impl Host {
    fn gate(&self) -> PressGate<'_, TestConfig> {
        PressGate {
            refusal: self.lock,
            listed: self.profiles.list().entries(),
            form_has_issues: false,
            target_recalled: self.target_recalled,
        }
    }
}

impl NoticeHost for Host {
    fn notices(&self) -> &Notices {
        &self.notices
    }

    fn notice(&mut self, input: NoticeInput) {
        match input {
            NoticeInput::ShowDetails { title, text, toast } => {
                self.notices.show_details(title, &text, toast);
            }
            other @ (NoticeInput::Toast(_)
            | NoticeInput::CloseDetails
            | NoticeInput::DetailsCopied(_)) => panic!("the group asks for no {other:?}"),
        }
    }
}

impl ProfilesHost<TestConfig, Password> for Host {
    fn profiles(&self) -> &Profiles<TestConfig, Password> {
        &self.profiles
    }

    fn new_row(&self) -> &NewProfileRow {
        &self.row
    }

    fn new_row_mut(&mut self) -> &mut NewProfileRow {
        &mut self.row
    }

    fn lock(&self) -> Option<&'static str> {
        self.lock
    }

    fn creating(&self) -> bool {
        self.creating
    }

    fn home_caption(&self) -> Option<&str> {
        self.home_caption
    }

    fn new_profile_folder(&self) -> &str {
        ".test-data"
    }

    fn row_line(&self) -> Option<RowLine> {
        match self.row.state() {
            RowState::Open {
                row_issue: Some(RowIssue::RecalledNames),
                ..
            } => Some(RowLine::Confirm(CONFIRM.to_owned())),
            RowState::Open { .. } | RowState::Closed => None,
        }
    }

    fn picker_open(&self) -> bool {
        self.picker_open
    }

    fn set_picker_open(&mut self, open: bool) {
        self.picker_open = open;
    }

    fn picked(&mut self, to: ConfigHome) {
        let outcome = self.profiles.picked(to, self.lock);
        self.picks.push(outcome);
    }

    fn row_opened(&mut self) {
        self.row.open(self.lock);
    }

    fn row_cancelled(&mut self) {
        let saving = self
            .creating
            .then(|| ProfileName::parse(NEW).unwrap_or_else(|error| panic!("{error:#}")));
        self.row.cancel(saving.as_ref(), self.lock.is_none());
    }

    fn name_edited(&mut self) {
        self.row.name_edited();
    }

    fn create_pressed(&mut self) {
        let mut row = std::mem::take(&mut self.row);
        let outcome = row.press(self.gate());
        self.row = row;
        self.presses.push(outcome);
    }

    fn name_submitted(&mut self) {
        let mut row = std::mem::take(&mut self.row);
        let outcome = row.submitted(self.gate());
        self.row = row;
        self.presses.push(outcome);
    }
}

fn view(host: &Host, _: &mut Cx<Host>) -> El {
    let k = host.ds.kit(true);
    let mut layer = Vec::new();
    let extra = EXTRA.map(|line| parts::caption(k, line)).to_vec();
    let group = profile_group(host, k, &mut layer, &host.words, extra);
    details_sheet(host, k, &mut layer);
    rune_kit::root(col().w_full().h_full().child(group), layer)
}

fn host(words: PickerWords) -> Host {
    let mut profiles = Profiles::new(launch_folder());
    profiles.set_launch(launch_folder(), Ok(test_workspace()));
    Host {
        ds: Ds::new(),
        notices: Notices::default(),
        profiles,
        row: NewProfileRow::default(),
        words,
        lock: None,
        creating: false,
        home_caption: None,
        target_recalled: false,
        picker_open: false,
        picks: Vec::new(),
        presses: Vec::new(),
    }
}

/// [`host`] with `entries` listed.
fn listing_of(words: PickerWords, entries: Vec<ProfileEntry<TestConfig>>) -> Host {
    let mut host = host(words);
    let (request, _) = host.profiles.refresh().unwrap();
    assert!(host.profiles.listed(request, Ok(entries)));
    host
}

fn listed(words: PickerWords) -> Host {
    listing_of(words, listing())
}

fn show(host: Host) -> Runtime<Host> {
    runtime_at(host, view, SIZE)
}

fn options(rt: &Runtime<Host>) -> Vec<String> {
    with_role(rt, "option")
        .into_iter()
        .filter_map(|element| element.label)
        .collect()
}

fn config_path(home: &ConfigHome) -> String {
    display_path(&home.dir().join(CONFIG_FILE_NAME))
}

/// The row open with [`NEW`] typed into its name.
fn named_row(host: Host) -> Runtime<Host> {
    let mut rt = show(host);
    press(&mut rt, NEW_PROFILE_KEY);
    type_into(&mut rt, NEW_PROFILE_NAME_KEY, NEW);
    rt
}

#[test]
fn a_tool_that_saves_at_launch_shows_the_path_and_one_launch_entry() {
    let mut rt = show(listed(SAVING_WORDS));

    press(&mut rt, TRIGGER);

    assert_eq!(options(&rt), ["Launch folder", BILLING, ORDERS]);
    assert!(has_text(&rt, "Saves to"));
    assert!(has_text(&rt, &config_path(rt.state.profiles.home())));
    assert!(!has_text(&rt, NOT_SAVED));
    assert!(has_text(
        &rt,
        "1 profile can't load; capture profile list shows why."
    ));
}

#[test]
fn a_tool_that_saves_only_into_profiles_says_so_and_names_no_file() {
    let mut rt = show(listed(UNSAVED_WORDS));

    press(&mut rt, TRIGGER);

    assert_eq!(options(&rt), ["No profile", BILLING, ORDERS]);
    assert!(has_text(&rt, NOT_SAVED));
    assert!(!has_text(&rt, CONFIG_FILE_NAME));
    assert!(!has_text(&rt, "Saves to"));
    assert!(has_key(&rt, NEW_PROFILE_KEY));
    assert!(has_text(
        &rt,
        "1 profile can't load; mqtt profile list shows why."
    ));
}

#[test]
fn a_profile_home_shows_its_file_whatever_the_launch_home_saves() {
    let mut host = listed(UNSAVED_WORDS);
    let orders = profile_home(ORDERS);
    let (request, _) = host.profiles.start_load(orders.clone());
    match host
        .profiles
        .loaded(request, Err("unread".to_owned()), None)
    {
        crate::profiles::LoadOutcome::Apply { change, .. } => host.profiles.apply_home(change),
        _ => panic!("the load was not applied"),
    }

    let rt = show(host);

    assert!(has_text(&rt, &config_path(&orders)));
    assert!(!has_text(&rt, NOT_SAVED));
}

#[test]
fn with_no_workspace_the_reason_shows_and_nothing_can_be_picked_or_saved() {
    let mut host = host(SAVING_WORDS);
    host.profiles
        .set_launch(launch_folder(), Err("No home folder was found".to_owned()));
    host.lock = Some(LOCK);

    let rt = show(host);

    assert!(has_text(&rt, "No home folder was found"));
    assert!(!has_key(&rt, TRIGGER));
    assert!(!has_key(&rt, NEW_PROFILE_KEY));
    assert!(!has_text(&rt, LOCK), "no control the lock explains");
}

#[test]
fn a_workspace_with_no_profiles_has_no_picker_and_offers_the_first_save() {
    let rt = show(listing_of(SAVING_WORDS, Vec::new()));

    assert!(has_text(&rt, NO_PROFILES));
    assert!(!has_key(&rt, TRIGGER));
    assert!(has_key(&rt, NEW_PROFILE_KEY));
}

#[test]
fn many_profiles_that_cannot_load_are_counted() {
    let rt = show(listing_of(
        SAVING_WORDS,
        vec![cannot_load(SCRATCH), cannot_load(ORDERS)],
    ));

    assert!(has_text(
        &rt,
        "2 profiles can't load; capture profile list shows why."
    ));
    assert!(!has_key(&rt, TRIGGER), "only the launch home can be picked");
}

#[test]
fn a_failed_listing_says_why() {
    let mut host = host(SAVING_WORDS);
    let (request, _) = host.profiles.refresh().unwrap();
    host.profiles
        .listed(request, Err("access denied".to_owned()));

    let rt = show(host);

    assert!(has_text(&rt, "Profiles could not be listed: access denied"));
}

#[test]
fn a_pick_starts_one_load_and_the_picker_names_where_it_heads() {
    let mut rt = show(listed(SAVING_WORDS));
    let launch = config_path(rt.state.profiles.home());

    press(&mut rt, TRIGGER);
    press_labeled(&mut rt, "option", ORDERS);

    assert!(
        matches!(rt.state.picks.as_slice(), [PickOutcome::Load { home, .. }]
            if *home == profile_home(ORDERS)),
        "{:?}",
        rt.state.picks
    );
    assert!(!rt.state.picker_open);
    let tree = common_gui_rune::test_harness::a11y_json(&rt);
    let trigger = a11y_node(&tree, TRIGGER).unwrap();
    assert!(trigger.to_string().contains(ORDERS), "{trigger}");
    assert!(has_text(&rt, &launch), "a load moves no home");
}

#[test]
fn the_lock_disables_the_picker_and_both_saves_with_its_reason() {
    let mut rt = show(listed(SAVING_WORDS));
    press(&mut rt, NEW_PROFILE_KEY);
    deliver(&mut rt, |host, _| {
        host.lock = Some(LOCK);
        true
    });

    assert!(is_disabled(&rt, TRIGGER));
    assert!(is_disabled(&rt, NEW_PROFILE_SAVE_KEY));
    assert!(!is_disabled(&rt, NEW_PROFILE_CANCEL_KEY));
    assert!(has_text(&rt, LOCK));

    press(&mut rt, NEW_PROFILE_CANCEL_KEY);

    let tree = common_gui_rune::test_harness::a11y_json(&rt);
    let button = a11y_node(&tree, NEW_PROFILE_KEY).unwrap();
    assert!(is_disabled(&rt, NEW_PROFILE_KEY));
    assert_eq!(button["description"], LOCK);
}

#[test]
fn with_no_picker_the_lock_reason_shows_under_the_saves_to_row() {
    let mut host = listing_of(SAVING_WORDS, Vec::new());
    host.lock = Some(LOCK);

    let rt = show(host);

    assert!(!has_key(&rt, TRIGGER));
    assert!(is_disabled(&rt, NEW_PROFILE_KEY));
    assert!(top_of_text(&rt, LOCK) > top_of_text(&rt, "Saves to"));
}

#[test]
fn the_apps_rows_sit_between_the_name_issue_and_the_data_folder_line() {
    let mut rt = show(listed(SAVING_WORDS));
    press(&mut rt, NEW_PROFILE_KEY);
    press(&mut rt, NEW_PROFILE_SAVE_KEY);

    let order = [
        top_of_text(&rt, "Type a name for the new profile."),
        top_of_text(&rt, EXTRA[0]),
        top_of_text(&rt, EXTRA[1]),
        top_of_text(&rt, "Data folder in the profile"),
    ];

    assert!(
        order.is_sorted_by(|above, below| above < below),
        "{order:?}"
    );
    assert!(has_text(&rt, ".test-data"));
    assert!(focus_is_inside(&rt, NEW_PROFILE_NAME_KEY));
}

#[test]
fn a_closed_row_shows_none_of_the_apps_rows() {
    let rt = show(listed(SAVING_WORDS));

    assert!(!has_text(&rt, EXTRA[0]));
    assert!(!has_key(&rt, NEW_PROFILE_ROW_KEY));
}

#[test]
fn return_in_the_name_field_saves() {
    let mut rt = named_row(listed(SAVING_WORDS));

    press_key(&mut rt, Key::Enter);

    let name = ProfileName::parse(NEW).unwrap();
    assert_eq!(rt.state.presses, [PressOutcome::Start(name)]);
}

#[test]
fn return_asks_to_confirm_then_only_moves_focus_to_save_anyway() {
    let mut host = listed(SAVING_WORDS);
    host.target_recalled = true;
    let mut rt = named_row(host);

    press_key(&mut rt, Key::Enter);
    let kept_focus = focus_is_inside(&rt, NEW_PROFILE_NAME_KEY);
    press_key(&mut rt, Key::Enter);

    assert!(kept_focus);
    assert!(
        matches!(
            rt.state.presses.as_slice(),
            [PressOutcome::AskConfirm, PressOutcome::Ignored(_)]
        ),
        "{:?}",
        rt.state.presses
    );
    assert_eq!(focused_key(&rt).as_deref(), Some(NEW_PROFILE_SAVE_KEY));
    let tree = common_gui_rune::test_harness::a11y_json(&rt);
    let save = a11y_node(&tree, NEW_PROFILE_SAVE_KEY).unwrap();
    assert_eq!(save["name"], "Save anyway");
    assert_eq!(save["description"], CONFIRM);
}

#[test]
fn escape_in_the_name_field_closes_the_row_and_returns_focus_to_its_button() {
    let mut rt = named_row(listed(SAVING_WORDS));

    press_key(&mut rt, Key::Escape);

    assert_eq!(rt.state.row.state(), &RowState::Closed);
    assert_eq!(focused_key(&rt).as_deref(), Some(NEW_PROFILE_KEY));
}

#[test]
fn while_a_profile_saves_both_buttons_are_disabled_and_escape_keeps_the_row() {
    let mut rt = named_row(listed(SAVING_WORDS));
    deliver(&mut rt, |host, _| {
        host.creating = true;
        true
    });

    press_key(&mut rt, Key::Escape);

    assert!(is_disabled(&rt, NEW_PROFILE_SAVE_KEY));
    assert!(is_disabled(&rt, NEW_PROFILE_CANCEL_KEY));
    assert!(matches!(rt.state.row.state(), RowState::Open { .. }));
}

#[test]
fn save_profile_keeps_the_focus_while_the_profile_saves() {
    let mut rt = named_row(listed(SAVING_WORDS));
    press(&mut rt, NEW_PROFILE_SAVE_KEY);
    deliver(&mut rt, |host, _| {
        host.creating = true;
        host.lock = Some(LOCK);
        true
    });
    press_key(&mut rt, Key::Text(" ".to_owned()));
    let saving = (is_disabled(&rt, NEW_PROFILE_SAVE_KEY), focused_key(&rt));
    deliver(&mut rt, |host, _| {
        host.creating = false;
        host.lock = None;
        true
    });
    let failed = (is_disabled(&rt, NEW_PROFILE_SAVE_KEY), focused_key(&rt));

    let save = Some(NEW_PROFILE_SAVE_KEY.to_owned());
    assert_eq!(rt.state.presses.len(), 1);
    assert_eq!((saving, failed), ((true, save.clone()), (false, save)));
}

#[test]
fn a_long_note_is_cut_with_the_whole_text_in_its_details_and_its_name() {
    let mut host = listed(SAVING_WORDS);
    let note = ProfileNote::LoadFailed {
        name: ORDERS.to_owned(),
        text: "word ".repeat(60),
    };
    let whole = note.text();
    host.profiles.set_note(Some(note));
    let mut rt = show(host);
    let shown_whole = has_text(&rt, &whole);
    let tree = common_gui_rune::test_harness::a11y_json(&rt);
    let live = a11y_node(&tree, NOTE_KEY).unwrap().clone();

    press(&mut rt, NOTE_DETAILS_KEY);

    assert!(!shown_whole);
    assert_eq!(live["name"], whole);
    let details = rt.state.notices.details().cloned().unwrap();
    assert_eq!(details.title, PROFILE);
    assert_eq!(details.text, whole);
}

#[test]
fn a_short_note_and_the_homes_caption_show_whole_above_the_saves_to_row() {
    let mut host = listed(SAVING_WORDS);
    host.profiles
        .set_note(Some(ProfileNote::SecretCleared(Password)));
    host.home_caption = Some("A folder outside this one was not used.");

    let rt = show(host);

    let order = [
        top_of_text(&rt, "The password you typed was cleared"),
        top_of_text(&rt, "A folder outside this one was not used."),
        top_of_text(&rt, "Saves to"),
    ];
    assert!(
        order.is_sorted_by(|above, below| above < below),
        "{order:?}"
    );
    assert!(!has_key(&rt, NOTE_DETAILS_KEY));
}
