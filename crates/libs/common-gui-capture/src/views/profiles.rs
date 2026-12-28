//! The connect sheet's Profile group: which home the sheet edits, where a save writes, what the
//! last pick left to say, the profiles that can't load, and the Save as profile row that saves
//! the form into a new profile.

use super::display_path;
use crate::new_profile::{NewProfileRow, ProfileFocus, RowLine, RowState};
use crate::profiles::{
    NO_PROFILES, ProfileList, ProfileNote, ProfileSwitch, Profiles, SecretLabel, home_label,
};
use common_capture_store::config_file::{CONFIG_FILE_NAME, ToolConfigFile};
use common_capture_store::workspace::ConfigHome;
use common_gui_rune::notices::{NoticeHost, NoticeInput, details_button};
use common_gui_rune::parts::{self, KeepsFocus};
use common_gui_rune::tokens::{SHEET_FIELD_WIDTH, SPACE_SM};
use common_utils::string_utils::{display_line, error_preview};
use rune::{El, Key, KeyEvent, LiveRegion, TextEdit, Tx, col, row, spacer};
use rune_kit::{Button, ButtonVariant, Kit, Select, SelectAppearance, TextInput};
use tracing::debug;

/// The group's key; its accessible name is "Profile".
pub const GROUP_KEY: &str = "profile-group";
/// The picker's key; its trigger is keyed `{PICKER_KEY}-trigger`.
pub const PICKER_KEY: &str = "profile-picker";
/// The note line's key: a polite live region.
pub const NOTE_KEY: &str = "profile-note";
/// Save as profile…, at the end of the Saves to row.
pub const NEW_PROFILE_KEY: &str = "new-profile";
/// The Save as profile row: a group named "New profile".
pub const NEW_PROFILE_ROW_KEY: &str = "new-profile-row";
/// The profile name field.
pub const NEW_PROFILE_NAME_KEY: &str = "new-profile-name";
/// The name's issue line: a polite live region.
pub const NAME_ISSUE_KEY: &str = "new-profile-name-issue";
/// The row's issue or confirm line: a polite live region.
pub const ROW_ISSUE_KEY: &str = "new-profile-issue";
/// The row's Cancel.
pub const NEW_PROFILE_CANCEL_KEY: &str = "new-profile-cancel";
/// The row's Save profile.
pub const NEW_PROFILE_SAVE_KEY: &str = "new-profile-save";
const NOTE_DETAILS_KEY: &str = "profile-note-details";
const PROFILE: &str = "Profile";
const PROFILE_NAME: &str = "Profile name";
const NOT_SAVED: &str = "Not saved. Save as profile… keeps these settings.";

/// The picker's tool words.
#[derive(Clone, Copy, Debug)]
pub struct PickerWords {
    /// The launch home's entry in the picker, and its label everywhere else.
    pub launch: &'static str,
    /// The command the line about profiles that can't load names.
    pub list_command: &'static str,
    /// Whether the launch home saves a `config.json`. When false, the launch home shows that
    /// nothing is saved in place of a path.
    pub launch_saves: bool,
}

/// What an app state gives the Profile group. `C` is the tool's config, `K` its kinds of typed
/// secret. Each handler applies its input through the app's own transition function.
pub trait ProfilesHost<C: ToolConfigFile + 'static, K: SecretLabel>: NoticeHost {
    fn profiles(&self) -> &Profiles<C, K>;
    fn new_row(&self) -> &NewProfileRow;
    fn new_row_mut(&mut self) -> &mut NewProfileRow;
    /// What holds the data folder now, if anything: the picker and both save buttons are
    /// disabled meanwhile, with this reason shown.
    fn lock(&self) -> Option<&'static str>;
    /// Whether a new profile is being saved.
    fn creating(&self) -> bool;
    /// What the home's `config.json` named that was not used, if anything.
    fn home_caption(&self) -> Option<&str>;
    /// The data folder a profile saved now names.
    fn new_profile_folder(&self) -> &str;
    /// The Save as profile row's line as the form stands now, if any.
    fn row_line(&self) -> Option<RowLine>;
    fn picker_open(&self) -> bool;
    fn set_picker_open(&mut self, open: bool);
    fn picked(&mut self, to: ConfigHome);
    fn row_opened(&mut self);
    fn row_cancelled(&mut self);
    fn name_edited(&mut self);
    fn create_pressed(&mut self);
    fn name_submitted(&mut self);
}

/// The group: its label, the picker (when there is more than the launch home to pick) with the
/// lock's reason under it, the note, the home's caption, where a save writes with Save as
/// profile… at its end (the lock's reason under it when no picker shows), the Save as profile
/// row while it is open, the listing's caption, and a hairline. `extra` rows sit in the open row
/// after the name's issue. `overlays` receives the picker's open list, which must be painted
/// after the scrim of any modal the group sits in.
pub fn profile_group<S, C, K>(
    s: &S,
    k: &Kit,
    overlays: &mut Vec<El>,
    words: &PickerWords,
    extra: Vec<El>,
) -> El
where
    S: ProfilesHost<C, K>,
    C: ToolConfigFile + 'static,
    K: SecretLabel,
{
    let profiles = s.profiles();
    let lock = s.lock();
    let labels = picker_labels(profiles, words);
    let picker_shown = labels.len() > 1;
    let mut group = col()
        .key(GROUP_KEY)
        .role("group")
        .label(PROFILE)
        .gap(SPACE_SM)
        .w_full()
        .child(parts::field_label(k, PROFILE).a11y_hidden());
    if picker_shown {
        group = group.child(picker(s, k, &labels, lock.is_some(), overlays, words));
        if let Some(reason) = lock {
            group = group.child(parts::caption(k, reason));
        }
    }
    if let Some(note) = profiles.note() {
        group = group.child(note_line::<S, C, K>(k, note));
    }
    if let Some(caption) = s.home_caption() {
        group = group.child(parts::caption(k, caption));
    }
    group = group.child(saves_to(s, k, lock, words));
    if let (false, Ok(_), Some(reason)) = (picker_shown, profiles.workspace(), lock) {
        group = group.child(parts::caption(k, reason));
    }
    match s.new_row().state() {
        RowState::Open { name_issue, .. } => {
            group = group.child(new_profile_row(s, k, name_issue.as_deref(), lock, extra));
        }
        RowState::Closed => {}
    }
    if let Some(caption) = list_caption(profiles, words) {
        group = group.child(parts::caption(k, &caption));
    }
    group.child(parts::hairline(k).mt(SPACE_SM))
}

/// "Saves to" with the home's `config.json` (or that nothing is saved), and Save as profile… at
/// the row's end while there is a workspace and the Save as profile row is closed: disabled
/// while the data folder is held (the save ends in a folder change), with the reason as its
/// description.
fn saves_to<S, C, K>(s: &S, k: &Kit, lock: Option<&'static str>, words: &PickerWords) -> El
where
    S: ProfilesHost<C, K>,
    C: ToolConfigFile + 'static,
    K: SecretLabel,
{
    let home = s.profiles().home();
    let unsaved = match home {
        ConfigHome::CurrentFolder(_) => !words.launch_saves,
        ConfigHome::Profile(_) => false,
    };
    let line = row().gap(SPACE_SM).w_full();
    let mut line = if unsaved {
        line.center_y()
            .child(parts::caption(k, NOT_SAVED).grow(1.0).min_w(0.0))
    } else {
        let file = display_path(&home.dir().join(CONFIG_FILE_NAME));
        line.items_end()
            .child(parts::detail_row(k, "Saves to", &file).grow(1.0))
    };
    let closed = match s.new_row().state() {
        RowState::Closed => true,
        RowState::Open { .. } => false,
    };
    if closed && s.profiles().workspace().is_ok() {
        let mut button = Button::new("Save as profile…")
            .variant(ButtonVariant::Outline)
            .disabled(lock.is_some())
            .on_press(|s: &mut S, tx: &mut Tx| {
                s.row_opened();
                move_profile_focus(s, tx);
            })
            .build(k)
            .key(NEW_PROFILE_KEY);
        if let Some(reason) = lock {
            button = button.description(reason);
        }
        line = line.child(button);
    }
    line
}

/// The Save as profile row: the profile name with its issue, the app's `extra` rows, where the
/// profile keeps its data, the row's issue or confirm line, and Cancel / Save profile (Save
/// anyway while the confirm shows). Both buttons are disabled while the profile saves; Save
/// profile is also disabled while the data folder is held.
fn new_profile_row<S, C, K>(
    s: &S,
    k: &Kit,
    name_issue: Option<&str>,
    lock: Option<&'static str>,
    extra: Vec<El>,
) -> El
where
    S: ProfilesHost<C, K>,
    C: ToolConfigFile + 'static,
    K: SecretLabel,
{
    let creating = s.creating();
    let mut block = col()
        .key(NEW_PROFILE_ROW_KEY)
        .role("group")
        .label("New profile")
        .gap(SPACE_SM)
        .w_full()
        .child(parts::field_label(k, PROFILE_NAME).a11y_hidden())
        .child(
            TextInput::new(s.new_row().name())
                .label(PROFILE_NAME)
                .width(None)
                .invalid(name_issue.is_some())
                .on_edit(name_edit::<S, C, K>)
                .on_change(|s: &mut S, _: &mut Tx| s.name_edited())
                .on_submit(submit_name::<S, C, K>)
                .on_key(name_key::<S, C, K>)
                .build(k)
                .key(NEW_PROFILE_NAME_KEY),
        );
    if let Some(issue) = name_issue {
        block = block.child(issue_line(k, NAME_ISSUE_KEY, issue));
    }
    for line in extra {
        block = block.child(line);
    }
    let folder = display_line(s.new_profile_folder().chars());
    block = block.child(parts::detail_row(k, "Data folder in the profile", &folder));
    let line = s.row_line();
    let confirm = match &line {
        Some(RowLine::Confirm(text)) => {
            block = block.child(status_line(ROW_ISSUE_KEY, text, parts::warning(k, text)));
            Some(text.as_str())
        }
        Some(RowLine::Issue(text)) => {
            block = block.child(issue_line(k, ROW_ISSUE_KEY, text));
            None
        }
        None => None,
    };
    let mut save = Button::new(if confirm.is_some() {
        "Save anyway"
    } else {
        "Save profile"
    })
    .variant(ButtonVariant::Outline)
    .disabled(creating || lock.is_some())
    .on_press(press_create::<S, C, K>)
    .build(k)
    .key(NEW_PROFILE_SAVE_KEY)
    .keep_focus_while(creating);
    if let Some(text) = confirm {
        save = save.description(text);
    }
    let actions = row()
        .gap(SPACE_SM)
        .w_full()
        .child(spacer())
        .child(
            Button::new("Cancel")
                .variant(ButtonVariant::Ghost)
                .disabled(creating)
                .on_press(|s: &mut S, tx: &mut Tx| {
                    s.row_cancelled();
                    move_profile_focus(s, tx);
                })
                .build(k)
                .key(NEW_PROFILE_CANCEL_KEY),
        )
        .child(save);
    parts::reveal(block.child(actions))
}

fn name_edit<S, C, K>(s: &mut S) -> &mut TextEdit
where
    S: ProfilesHost<C, K>,
    C: ToolConfigFile + 'static,
    K: SecretLabel,
{
    s.new_row_mut().name_mut()
}

/// Save profile, then focus where the press asked for it (the name field, when the name has an
/// issue).
fn press_create<S, C, K>(s: &mut S, tx: &mut Tx)
where
    S: ProfilesHost<C, K>,
    C: ToolConfigFile + 'static,
    K: SecretLabel,
{
    s.create_pressed();
    move_profile_focus(s, tx);
}

/// Return in the name field, then focus where it asked for it (Save anyway, while the confirm
/// shows).
fn submit_name<S, C, K>(s: &mut S, tx: &mut Tx)
where
    S: ProfilesHost<C, K>,
    C: ToolConfigFile + 'static,
    K: SecretLabel,
{
    s.name_submitted();
    move_profile_focus(s, tx);
}

/// Escape in the name field closes the row and is taken there, so the sheet's own Escape never
/// closes the sheet with a name typed; while the profile saves it changes nothing.
fn name_key<S, C, K>(s: &mut S, key: &KeyEvent, tx: &mut Tx) -> bool
where
    S: ProfilesHost<C, K>,
    C: ToolConfigFile + 'static,
    K: SecretLabel,
{
    if key.key != Key::Escape {
        return false;
    }
    s.row_cancelled();
    move_profile_focus(s, tx);
    true
}

/// Moves focus to the Save as profile control the row asked for, once.
pub fn move_profile_focus<S, C, K>(s: &mut S, tx: &mut Tx)
where
    S: ProfilesHost<C, K>,
    C: ToolConfigFile + 'static,
    K: SecretLabel,
{
    let Some(focus) = s.new_row_mut().take_focus() else {
        return;
    };
    let key = match focus {
        ProfileFocus::NameField => NEW_PROFILE_NAME_KEY,
        ProfileFocus::SaveAsButton => NEW_PROFILE_KEY,
        ProfileFocus::SaveProfileButton => NEW_PROFILE_SAVE_KEY,
    };
    let ring = tx.focus_visible();
    tx.focus(key, ring);
}

/// An issue in the danger caption, as a polite live region named by the whole line.
fn issue_line(k: &Kit, key: &str, text: &str) -> El {
    status_line(key, text, parts::issue(k, text))
}

/// `visible` showing `text`, as a polite live region keyed `key` and named by the whole line.
fn status_line(key: &str, text: &str, visible: El) -> El {
    col()
        .key(key)
        .role("status")
        .label(text)
        .live_region(LiveRegion::Polite)
        .w_full()
        .child(visible.a11y_hidden())
}

/// The launch home, the listed profiles that load, and the current home when it is a profile the
/// listing no longer shows.
fn picker_labels<C, K: SecretLabel>(profiles: &Profiles<C, K>, words: &PickerWords) -> Vec<String> {
    let mut labels = vec![words.launch.to_owned()];
    if let Some(entries) = profiles.list().entries() {
        labels.extend(
            entries
                .iter()
                .filter(|entry| entry.state.is_ready())
                .map(|entry| display_line(entry.profile.name().chars())),
        );
    }
    let home = home_label(profiles.home(), words);
    if !labels.contains(&home) {
        labels.push(home);
    }
    labels
}

/// The kit select over `labels`, naming the home a load is heading to, else the current one;
/// `disabled` while the data folder is held.
fn picker<S, C, K>(
    s: &S,
    k: &Kit,
    labels: &[String],
    disabled: bool,
    overlays: &mut Vec<El>,
    words: &PickerWords,
) -> El
where
    S: ProfilesHost<C, K>,
    C: ToolConfigFile + 'static,
    K: SecretLabel,
{
    let words = *words;
    let current = match s.profiles().switch() {
        ProfileSwitch::Loading { to, .. } => home_label(to, &words),
        ProfileSwitch::Idle => home_label(s.profiles().home(), &words),
    };
    Select::new(PICKER_KEY, labels)
        .label(PROFILE)
        .appearance(SelectAppearance::Field)
        .width(SHEET_FIELD_WIDTH)
        .current(Some(&current))
        .open(s.picker_open() && !disabled)
        .disabled(disabled)
        .on_toggle(|s: &mut S| {
            let open = !s.picker_open();
            s.set_picker_open(open);
        })
        .on_close(|s: &mut S| s.set_picker_open(false))
        .on_choose(move |s: &mut S, label: &str, _: &mut Tx| {
            s.set_picker_open(false);
            match s.profiles().home_for_label(label, &words) {
                Some(home) => s.picked(home),
                // A listing that lands between the frame that drew this option and the press
                // can drop its profile; the press then picks nothing, and the list shows the
                // new entries.
                None => debug!("the picked profile is no longer listed"),
            }
        })
        .build(k, overlays)
}

/// The note in caption type (a failure in the danger color, cut short with View details), as
/// a polite live region whose name is the whole note.
fn note_line<S, C, K>(k: &Kit, note: &ProfileNote<K>) -> El
where
    S: ProfilesHost<C, K>,
    C: ToolConfigFile + 'static,
    K: SecretLabel,
{
    let text = note.text();
    let preview = error_preview(&text);
    let line = if note.is_failure() {
        parts::issue(k, &preview.shown)
    } else {
        parts::caption(k, &preview.shown)
    };
    let mut block = col().gap(SPACE_SM).w_full().child(
        col()
            .key(NOTE_KEY)
            .role("status")
            .label(text)
            .live_region(LiveRegion::Polite)
            .w_full()
            .child(line.a11y_hidden()),
    );
    if preview.cut {
        block = block.child(details_button(k, NOTE_DETAILS_KEY, open_note::<S, C, K>));
    }
    block
}

/// Opens the whole note; nothing once it is gone.
fn open_note<S, C, K>(s: &mut S, _: &mut Tx)
where
    S: ProfilesHost<C, K>,
    C: ToolConfigFile + 'static,
    K: SecretLabel,
{
    let Some(text) = s.profiles().note().map(ProfileNote::text) else {
        return;
    };
    s.notice(NoticeInput::ShowDetails {
        title: PROFILE.to_owned(),
        text,
        toast: None,
    });
}

/// What the listing says: why there is no workspace or no listing, that there are no profiles
/// yet, or how many can't load; nothing while the first listing runs or when all load.
fn list_caption<C, K: SecretLabel>(
    profiles: &Profiles<C, K>,
    words: &PickerWords,
) -> Option<String> {
    if let Err(reason) = profiles.workspace() {
        return Some(display_line(reason.chars()));
    }
    let entries = match profiles.list() {
        ProfileList::Failed(reason) => {
            let line = format!("Profiles could not be listed: {reason}");
            return Some(display_line(line.chars()));
        }
        ProfileList::NotLoaded | ProfileList::Loading { previous: None, .. } => return None,
        ProfileList::Loading {
            previous: Some(entries),
            ..
        }
        | ProfileList::Loaded(entries) => entries,
    };
    let list_command = words.list_command;
    let cannot = entries
        .iter()
        .filter(|entry| !entry.state.is_ready())
        .count();
    match cannot {
        0 if entries.is_empty() => Some(NO_PROFILES.to_owned()),
        0 => None,
        1 => Some(format!("1 profile can't load; {list_command} shows why.")),
        many => Some(format!(
            "{many} profiles can't load; {list_command} shows why."
        )),
    }
}

#[cfg(test)]
mod tests;
