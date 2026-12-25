//! The Export and Publish sections in the app state: what each input gets to know about the rest
//! of the window, and what its outcome does to it.

use super::{AppState, Effect, ListSection, Outcome, Section};
use crate::archive::{ArchiveInput, topic_condition};
use crate::publish::{Destination, Ended, PressContext, PublishInput};
use crate::services::ConnectRequest;
use common_gui_capture::archive::ArchiveContext;
use mqtt_core::config::SensitiveValues;
use rune::TextEdit;
use std::sync::Arc;
use tracing::{debug, info};

impl AppState {
    /// What is wrong with the Export section's Topic filter field, if anything.
    pub fn topic_search_issue(&self) -> Option<String> {
        topic_condition(&self.topic_search.text).err()
    }

    pub(super) fn archive_input(&mut self, input: ArchiveInput, out: &mut Outcome) {
        let also = match &input {
            ArchiveInput::SearchPressed => match topic_condition(&self.topic_search.text) {
                Ok(also) => also,
                Err(_) => {
                    debug!("Search ignored: the topic filter has an issue");
                    out.changed = false;
                    return;
                }
            },
            ArchiveInput::ClearForm => {
                self.topic_search = TextEdit::new("");
                None
            }
            ArchiveInput::PageLoaded { .. }
            | ArchiveInput::VisibleRows { .. }
            | ArchiveInput::RetryPage
            | ArchiveInput::Select(_)
            | ArchiveInput::Move(_)
            | ArchiveInput::ClearSelection
            | ArchiveInput::Inspector(_)
            | ArchiveInput::BulkExportPressed
            | ArchiveInput::CancelBulk
            | ArchiveInput::DismissBulk
            | ArchiveInput::BulkProgress { .. }
            | ArchiveInput::BulkDone { .. }
            | ArchiveInput::DestinationPicked(_)
            | ArchiveInput::DestinationFailed(_) => None,
        };
        let paths = self.data_paths();
        let cx = ArchiveContext {
            section: ListSection::Export,
            paths: &paths,
            also,
        };
        let archive = self.archive.apply(input, cx);
        self.settle_results_scroll();
        for (kind, text) in archive.toasts {
            self.toast(kind, text);
        }
        out.effects
            .extend(archive.effects.into_iter().map(Effect::Archive));
        out.changed = archive.changed;
        if let Some(text) = archive.bulk_failure {
            self.failure_toast(Section::Export, text);
        }
        if archive.run_failed && self.window_is_closed() {
            info!("a bulk export failed with the window closed; reopening it");
            self.reopen(out);
        }
    }

    /// Where a publish pressed now goes: the broker of the session while there is one, else the
    /// broker the form names.
    pub fn destination(&self) -> Destination {
        if let Some(config) = self.connection.target() {
            return Destination::Session {
                config: Arc::clone(config),
                password_gone: config.target.auth.stored.is_some()
                    && !self.form.password_is_stored(),
            };
        }
        let issues = self.form.issues();
        let usable = [
            &issues.host,
            &issues.port,
            &issues.username,
            &issues.password,
        ]
        .into_iter()
        .all(Option::is_none);
        if usable {
            Destination::Form(self.form.target())
        } else {
            Destination::Missing
        }
    }

    /// The connection a publish pressed now opens. A running session gives its own config and
    /// no typed password: the form no longer holds one it signed in with.
    fn publish_target(&self) -> Option<ConnectRequest> {
        let (config, given) = match self.destination() {
            Destination::Missing => return None,
            Destination::Form(_) => {
                let (config, given) = self.config_with_rules();
                (Arc::new(config), given)
            }
            Destination::Session { config, .. } => (config, SensitiveValues::default()),
        };
        Some(ConnectRequest {
            config,
            given,
            paths: self.data_paths(),
        })
    }

    /// What a Publish press depends on outside its section, as it stands now.
    fn press_context(&self) -> PressContext {
        PressContext {
            sheet_open: self.sheet.is_some(),
            window_closed: self.window_is_closed(),
            profile_loading: self.profiles.loading(),
            blocked: self.destination().is_blocked(),
            target: self.publish_target(),
        }
    }

    pub(super) fn publish_input(&mut self, input: PublishInput, out: &mut Outcome) {
        let publish = match input {
            PublishInput::PublishPressed => {
                let cx = self.press_context();
                self.publish.press(cx)
            }
            PublishInput::CancelPressed => self.publish.cancel_pressed(),
            PublishInput::Progress { run, progress, at } => {
                self.publish.progressed(run, &progress, at)
            }
            PublishInput::Finished { run, summary } => self.publish.finished(run, summary),
        };
        out.changed = publish.changed;
        out.effects.extend(publish.start.map(Effect::Publish));
        if let Some(ended) = publish.ended {
            self.publish_ended(ended, out);
        }
    }

    /// Reports a run that ended: its section shows it in place, the others toast it, and a
    /// failure reopens a closed window.
    fn publish_ended(&mut self, ended: Ended, out: &mut Outcome) {
        if ended.failed && self.window_is_closed() {
            info!("a publish failed with the window closed; reopening it");
            self.reopen(out);
        }
        if self.section == Section::Publish {
            return;
        }
        if let Some((kind, text)) = ended.toast {
            self.toast(kind, text);
        }
    }
}

#[cfg(test)]
mod tests;
