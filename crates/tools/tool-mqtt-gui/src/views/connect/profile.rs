//! What mqtt gives the connection sheet's shared Profile group: the app state behind it, and the
//! rows only mqtt shows in the Save as profile row (the broker, and the stored password it gets
//! a copy of).

use crate::app::dispatch;
use crate::state::{AppState, Input, PICKER_WORDS, PasswordLabel};
use crate::views::form_broker;
use common_capture_store::workspace::ConfigHome;
use common_gui_capture::new_profile::{NewProfileRow, RowLine, RowState};
use common_gui_capture::profiles::Profiles;
use common_gui_capture::views::profiles::{ProfilesHost, profile_group};
use common_gui_rune::parts;
use mqtt_core::config::MqttConfig;
use rune::El;
use rune_kit::Kit;

impl ProfilesHost<MqttConfig, PasswordLabel> for AppState {
    fn profiles(&self) -> &Profiles<MqttConfig, PasswordLabel> {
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

    /// "No profile" reads no file, and a profile uses every folder it names.
    fn home_caption(&self) -> Option<&str> {
        None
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

/// The Profile group with mqtt's words and, in the open Save as profile row, its own rows.
pub(super) fn group(s: &AppState, k: &Kit, overlays: &mut Vec<El>) -> El {
    let extra = match s.new_profile_row().state() {
        RowState::Open { .. } => {
            let broker = parts::detail_row(k, "Broker", &form_broker(s));
            let copied = s
                .form
                .password_is_stored()
                .then(|| parts::detail_row(k, "Password", "Copied from local store"));
            std::iter::once(broker).chain(copied).collect()
        }
        RowState::Closed => Vec::new(),
    };
    profile_group(s, k, overlays, &PICKER_WORDS, extra)
}
