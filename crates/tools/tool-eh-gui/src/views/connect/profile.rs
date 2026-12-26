//! What eh gives the connection sheet's shared Profile group: the app state behind it, and the
//! rows only eh shows in the Save as profile row (where the profile will send, and the stored
//! secret it gets a copy of).

use crate::app::dispatch;
use crate::form::SecretKind;
use crate::state::{AppState, Input, PICKER_WORDS, ProfileDestination};
use crate::views::INVALID_CONNECTION_STRING;
use common_capture_store::workspace::ConfigHome;
use common_gui_capture::new_profile::{NewProfileRow, RowLine, RowState};
use common_gui_capture::profiles::Profiles;
use common_gui_capture::views::profiles::{ProfilesHost, profile_group};
use common_gui_rune::parts;
use common_gui_rune::tokens::SPACE_XS;
use eh_persistence::config::ToolConfig;
use rune::{El, col};
use rune_kit::Kit;

const EVENT_HUB: &str = "Event hub";
const NO_DESTINATION: &str = "None yet; eh asks for one when sending";

impl ProfilesHost<ToolConfig, SecretKind> for AppState {
    fn profiles(&self) -> &Profiles<ToolConfig, SecretKind> {
        AppState::profiles(self)
    }

    fn new_row(&self) -> &NewProfileRow {
        self.new_profile_row()
    }

    fn new_row_mut(&mut self) -> &mut NewProfileRow {
        self.new_profile_row_mut()
    }

    fn lock(&self) -> Option<&'static str> {
        self.data_folder_lock()
    }

    fn creating(&self) -> bool {
        self.save_status.creating().is_some()
    }

    fn home_caption(&self) -> Option<&str> {
        self.folders_caption.as_deref()
    }

    fn new_profile_folder(&self) -> &str {
        self.new_profile_data_folder()
    }

    fn row_line(&self) -> Option<RowLine> {
        self.new_profile_line()
    }

    fn picker_open(&self) -> bool {
        self.profile_picker_open
    }

    fn set_picker_open(&mut self, open: bool) {
        self.profile_picker_open = open;
    }

    fn picked(&mut self, to: ConfigHome) {
        dispatch(self, Input::ProfilePicked(to));
    }

    fn row_opened(&mut self) {
        dispatch(self, Input::NewProfileOpened);
    }

    fn row_cancelled(&mut self) {
        dispatch(self, Input::NewProfileCancelled);
    }

    fn name_edited(&mut self) {
        dispatch(self, Input::NewProfileNameEdited);
    }

    fn create_pressed(&mut self) {
        dispatch(self, Input::CreateProfilePressed);
    }

    fn name_submitted(&mut self) {
        dispatch(self, Input::NewProfileNameSubmitted);
    }
}

/// The Profile group with eh's words and, in the open Save as profile row, its two extra rows.
pub(super) fn group(s: &AppState, k: &Kit, overlays: &mut Vec<El>) -> El {
    let extra = match s.new_profile_row().state() {
        RowState::Open { .. } => std::iter::once(destination_line(s, k))
            .chain(s.new_profile_secret().map(|copied| copied_line(k, copied)))
            .collect(),
        RowState::Closed => Vec::new(),
    };
    profile_group(s, k, overlays, &PICKER_WORDS, extra)
}

/// Where the new profile will send, as `namespace/hub`: the form's names, or those the typed
/// connection string gives, said in the label; a string that gives none in the issue color;
/// else that `eh send` asks. Not a live region: it changes as the fields are typed.
fn destination_line(s: &AppState, k: &Kit) -> El {
    match s.new_profile_destination() {
        ProfileDestination::Typed(names) => parts::detail_row(k, EVENT_HUB, &names.display()),
        ProfileDestination::FromString(names) => parts::detail_row(
            k,
            "Event hub (from the connection string)",
            &names.display(),
        ),
        ProfileDestination::Invalid => col()
            .gap(SPACE_XS)
            .w_full()
            .child(parts::caption(k, EVENT_HUB))
            .child(parts::issue(k, INVALID_CONNECTION_STRING)),
        ProfileDestination::None => parts::detail_row(k, EVENT_HUB, NO_DESTINATION),
    }
}

/// The stored secret the new profile gets a copy of from the local store.
fn copied_line(k: &Kit, kind: SecretKind) -> El {
    let label = match kind {
        SecretKind::ConnectionString => "Connection string",
        SecretKind::ClientSecret => "Client secret",
    };
    parts::detail_row(k, label, "Copied from local store")
}
