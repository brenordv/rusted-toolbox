//! Glue between the pure state machine and the running app: the `App` builder both binaries use
//! and the effect runner.

use crate::archive::ArchiveEffect;
use crate::read::ReadEffect;
use crate::services::Services;
use crate::state::{AppState, Effect, Input, Motion, Outcome};
use crate::views;
use common_gui_rune::notices::{NoticeHost, NoticeInput, Notices, ToastKind, return_toast_focus};
use common_gui_rune::tokens::{WORKSPACE_MIN, WORKSPACE_SIZE};
use common_gui_rune::window::WatchHooks;
use rune::{App, AppHandle, AppSpec, Tx};
use tracing::{debug, error};

/// Builds the app: closing the window keeps the process for a session's at-end pass, the window
/// never gets smaller than [`WORKSPACE_MIN`], and `make_state` builds the first state, services
/// included, before the first frame.
pub fn build_app(
    make_state: impl FnOnce(AppHandle<AppState>) -> AppState + 'static,
) -> App<AppState> {
    let mut spec = AppSpec::new(
        views::OS_TITLE,
        WORKSPACE_SIZE,
        AppState::detached,
        views::view,
    );
    spec.min_size = Some(WORKSPACE_MIN);
    spec.on_key = Some(views::window_key);
    let app = App::new(spec);
    let handle = app.handle();
    with_frame(app)
        .keep_running()
        .on_close(on_close)
        .init(move || make_state(handle))
}

/// macOS: the toolbar is the titlebar, with the traffic lights over it.
#[cfg(target_os = "macos")]
fn with_frame(app: App<AppState>) -> App<AppState> {
    use common_gui_rune::tokens::TOOLBAR_HEIGHT;
    use rune::Titlebar;
    app.titlebar(Titlebar::new(TOOLBAR_HEIGHT))
}

/// Elsewhere the system title bar stays: on Windows 10, Rune's own titlebar leaves a native
/// caption above it whose close button does nothing.
#[cfg(not(target_os = "macos"))]
fn with_frame(app: App<AppState>) -> App<AppState> {
    app
}

/// What the window does when the system appearance is read; its first show needs nothing.
pub fn watch_hooks() -> WatchHooks<AppState> {
    WatchHooks {
        shown: |_, _| false,
        appearance: |state, dark| {
            let outcome = state.apply(Input::AppearanceChanged(dark));
            run_effects(state, outcome.effects);
            outcome.changed
        },
    }
}

pub(crate) fn on_close(state: &mut AppState, tx: &mut Tx) {
    let opener = state.notices().toast_hold();
    dispatch(state, Input::WindowClosed(chrono::Utc::now()));
    return_toast_focus(state, tx, opener);
}

impl NoticeHost for AppState {
    fn notices(&self) -> &Notices {
        AppState::notices(self)
    }

    fn notice(&mut self, input: NoticeInput) {
        let input = match input {
            NoticeInput::Toast(input) => Input::Toast(input),
            NoticeInput::ShowDetails { title, text, toast } => {
                Input::ShowDetails { title, text, toast }
            }
            NoticeInput::CloseDetails => Input::CloseDetails,
            NoticeInput::DetailsCopied(at) => Input::DetailsCopied(at),
        };
        dispatch(self, input);
    }
}

/// Applies `input` to `state` and runs the effects it returns.
pub fn dispatch(state: &mut AppState, input: Input) {
    let outcome = state.apply(input);
    run_effects(state, outcome.effects);
}

/// Carries out the effects a transition returned. Background work goes through the state's
/// services; stopping a session only queues a command, so nothing here blocks the UI thread.
pub fn run_effects(state: &mut AppState, effects: Vec<Effect>) {
    for effect in effects {
        match &state.services {
            Some(services) => run_effect(services.as_ref(), state, effect),
            None => services_missing(state, &effect),
        }
    }
}

fn run_effect(services: &dyn Services, state: &AppState, effect: Effect) {
    match effect {
        Effect::PrepareSession { attempt, request } => services.prepare_session(attempt, request),
        Effect::StopSession => {
            if let Some(session) = state.connection.session() {
                services.stop_session(session);
            }
        }
        Effect::StopOrphan(session) => services.stop_session(&session),
        Effect::SaveConfig(request) => services.save_config(request),
        Effect::SwitchDataFolder(paths) => services.switch_data_folder(paths),
        Effect::ListProfiles { request, workspace } => services.list_profiles(request, workspace),
        Effect::LoadProfile { request, home } => services.load_profile(request, home),
        Effect::CreateProfile(request) => services.create_profile(request),
        Effect::Read(ReadEffect::UpdateFilters(filters)) => match state.connection.session() {
            Some(session) => services.update_filters(session, filters),
            None => debug!("read rules not sent: the session already ended"),
        },
        Effect::Read(ReadEffect::RebuildSearch(request)) => services.rebuild_search(request),
        Effect::Read(ReadEffect::ExportOne(request))
        | Effect::Archive(ArchiveEffect::ExportOne(request)) => services.export_one(request),
        Effect::Archive(ArchiveEffect::Search(request)) => services.search_archive(request),
        Effect::Archive(ArchiveEffect::BulkExport(request)) => services.bulk_export(request),
        Effect::Publish(request) => services.publish(request),
        Effect::ReopenWindow => services.reopen_window(),
        Effect::Quit => services.quit(),
    }
}

/// Applies a commit's motion: a first connect and a toast animate even though no input caused
/// them, and rows land at once.
pub fn apply_motion(outcome: &Outcome, tx: &mut Tx) {
    match outcome.motion {
        Motion::Still => {}
        Motion::Animated => tx.animated(),
        Motion::Instant => tx.instant(),
    }
}

/// The state runs without services only between `AppSpec`'s constructor and `App::init`, which
/// no input can reach; this reports it instead of panicking should that ever change.
fn services_missing(state: &mut AppState, effect: &Effect) {
    let action = match effect {
        Effect::PrepareSession { .. } => "connect",
        Effect::StopSession | Effect::StopOrphan(_) => "stop the session",
        Effect::SaveConfig(_) | Effect::CreateProfile(_) => "save the profile",
        Effect::SwitchDataFolder(_) => "switch the data folder",
        Effect::ListProfiles { .. } => "list the profiles",
        Effect::LoadProfile { .. } => "open the profile",
        Effect::Read(ReadEffect::UpdateFilters(_)) => "change the read rules",
        Effect::Read(ReadEffect::RebuildSearch(_)) => "filter the list",
        Effect::Read(ReadEffect::ExportOne(_)) | Effect::Archive(ArchiveEffect::ExportOne(_)) => {
            "export the message"
        }
        Effect::Archive(ArchiveEffect::Search(_)) => "search the archive",
        Effect::Archive(ArchiveEffect::BulkExport(_)) => "export the messages",
        Effect::Publish(_) => "publish",
        Effect::ReopenWindow => "reopen the window",
        Effect::Quit => "quit",
    };
    error!(action, "the app's services are not set up");
    state.toast(
        ToastKind::Danger,
        format!("Internal error: mqtt-gui could not {action}"),
    );
}

#[cfg(test)]
mod tests;
