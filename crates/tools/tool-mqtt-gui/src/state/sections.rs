//! The sections of the window, and the connection sheet with what it is open for.

use super::{AppState, Outcome};
use tracing::debug;

/// The sections of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    Read,
    Export,
    Publish,
}

impl Section {
    pub const ALL: [Section; 3] = [Self::Read, Self::Export, Self::Publish];
    pub const LABELS: [&'static str; 3] = ["Read", "Export", "Publish"];

    pub fn index(self) -> usize {
        match self {
            Self::Read => 0,
            Self::Export => 1,
            Self::Publish => 2,
        }
    }

    /// The message list this section shows, when it shows one.
    pub fn list(self) -> Option<ListSection> {
        match self {
            Self::Read => Some(ListSection::Read),
            Self::Export => Some(ListSection::Export),
            Self::Publish => None,
        }
    }
}

/// The sections that show a message list and an inspector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListSection {
    Read,
    Export,
}

/// What the connection sheet is open for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetPurpose {
    /// Connect to read; the footer's primary action is Connect.
    Connect,
    /// Choose where the Publish section publishes; the footer's primary action is Done.
    PublishTarget,
}

impl AppState {
    /// Shows `section`; the one in the window already changes nothing.
    pub(super) fn section_picked(&mut self, section: Section, out: &mut Outcome) {
        out.changed = self.section != section;
        self.section = section;
    }

    /// Opens the sheet for `purpose`; refused while a session prepares, runs, or finishes, and
    /// while a publish runs: both use the broker the form names. A sheet for the Publish section
    /// shows the form's issues at once when the sign-in has one.
    pub(super) fn open_sheet(&mut self, purpose: SheetPurpose, out: &mut Outcome) {
        let session = self.connection.is_active();
        let publish = self.publish.run.is_running();
        if session || publish {
            debug!(session, publish, "the connection sheet stays closed");
            out.changed = false;
            return;
        }
        self.sheet = Some(purpose);
        self.show_issues |= match purpose {
            SheetPurpose::Connect => false,
            SheetPurpose::PublishTarget => self.destination().sign_in_issue().is_some(),
        };
        self.refresh_profiles(out);
    }

    /// Closes the sheet and what belongs to it. The form keeps its values.
    pub(super) fn close_sheet(&mut self) {
        self.sheet = None;
        self.profile_picker_open = false;
        self.profiles.set_note(None);
        self.new_profile.close();
        self.form.hide_password();
    }
}

#[cfg(test)]
mod tests;
