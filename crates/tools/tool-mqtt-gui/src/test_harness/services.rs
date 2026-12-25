//! A `Services` that records each request and does nothing else, so a test answers it by
//! delivering what the real task would post.

use crate::archive::{BulkRequest, PageRequest};
use crate::publish::PublishRequest;
use crate::read::{ExportOneRequest, RebuildRequest};
use crate::services::{ConnectRequest, CreateRequest, SaveRequest, Services};
use crate::state::EngineSession;
use common_capture::filters::CaptureFilters;
use common_capture_store::paths::DataPaths;
use common_capture_store::workspace::{ConfigHome, Workspace};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// One call the app made, with its whole request. A password a request carries is a
/// `SecretString`, whose `Debug` prints `<redacted>`.
#[derive(Debug)]
pub enum ServiceCall {
    PrepareSession {
        attempt: u64,
        request: ConnectRequest,
    },
    /// The id of the session asked to stop.
    StopSession(u64),
    /// The id of the session the rules went to.
    UpdateFilters {
        session: u64,
        filters: CaptureFilters,
    },
    RebuildSearch(RebuildRequest),
    ExportOne(ExportOneRequest),
    SearchArchive(PageRequest),
    BulkExport(BulkRequest),
    Publish(PublishRequest),
    SaveConfig(SaveRequest),
    SwitchDataFolder(DataPaths),
    ListProfiles {
        request: u64,
        workspace: Workspace,
    },
    LoadProfile {
        request: u64,
        home: ConfigHome,
    },
    CreateProfile(CreateRequest),
    ReopenWindow,
    Quit,
}

/// The calls recorded so far, shared between the services and the test.
#[derive(Clone, Debug, Default)]
pub struct CallLog(Arc<Mutex<Vec<ServiceCall>>>);

impl CallLog {
    fn lock(&self) -> MutexGuard<'_, Vec<ServiceCall>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn push(&self, call: ServiceCall) {
        self.lock().push(call);
    }

    /// Removes and returns every call recorded so far.
    pub fn take(&self) -> Vec<ServiceCall> {
        std::mem::take(&mut *self.lock())
    }
}

/// Records every call into its [`CallLog`].
pub struct RecordingServices(CallLog);

impl RecordingServices {
    /// Services that record into `log`.
    pub fn new(log: CallLog) -> Self {
        Self(log)
    }
}

impl Services for RecordingServices {
    fn prepare_session(&self, attempt: u64, request: ConnectRequest) {
        self.0
            .push(ServiceCall::PrepareSession { attempt, request });
    }

    /// Records the stop and sends it on, so a test can read it from the session's commands.
    fn stop_session(&self, session: &EngineSession) {
        self.0.push(ServiceCall::StopSession(session.id()));
        session.stop();
    }

    /// Records the rules and sends them on, so a test can read them from the session's commands.
    fn update_filters(&self, session: &EngineSession, filters: CaptureFilters) {
        self.0.push(ServiceCall::UpdateFilters {
            session: session.id(),
            filters: filters.clone(),
        });
        session.update_filters(filters);
    }

    fn rebuild_search(&self, request: RebuildRequest) {
        self.0.push(ServiceCall::RebuildSearch(request));
    }

    fn export_one(&self, request: ExportOneRequest) {
        self.0.push(ServiceCall::ExportOne(request));
    }

    fn search_archive(&self, request: PageRequest) {
        self.0.push(ServiceCall::SearchArchive(request));
    }

    fn bulk_export(&self, request: BulkRequest) {
        self.0.push(ServiceCall::BulkExport(request));
    }

    fn publish(&self, request: PublishRequest) {
        self.0.push(ServiceCall::Publish(request));
    }

    fn save_config(&self, request: SaveRequest) {
        self.0.push(ServiceCall::SaveConfig(request));
    }

    fn switch_data_folder(&self, paths: DataPaths) {
        self.0.push(ServiceCall::SwitchDataFolder(paths));
    }

    fn list_profiles(&self, request: u64, workspace: Workspace) {
        self.0
            .push(ServiceCall::ListProfiles { request, workspace });
    }

    fn load_profile(&self, request: u64, home: ConfigHome) {
        self.0.push(ServiceCall::LoadProfile { request, home });
    }

    fn create_profile(&self, request: CreateRequest) {
        self.0.push(ServiceCall::CreateProfile(request));
    }

    fn reopen_window(&self) {
        self.0.push(ServiceCall::ReopenWindow);
    }

    fn quit(&self) {
        self.0.push(ServiceCall::Quit);
    }
}
