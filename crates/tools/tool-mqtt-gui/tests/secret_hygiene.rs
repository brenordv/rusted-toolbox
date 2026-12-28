//! A typed or stored password reaches no log record, toast, status line, accessible text, failure
//! text, or `Debug` output while the window connects, fails to connect, saves a profile, saves a
//! new one, and publishes. The user name reaches no record at `info` or above, no toast, and no
//! failure.
//! The background work is the app's own, over a scripted broker. This is the only test in its
//! binary, so the global subscriber sees every event, those of the `log` crate too.

mod support;

use common_capture_store::config_file::ConfigLoad;
use common_capture_store::paths::DataPaths;
use common_capture_store::secret_store::SecretsStore;
use common_capture_store::workspace::Workspace;
use common_gui_capture::views::profiles::{
    NEW_PROFILE_KEY, NEW_PROFILE_NAME_KEY, NEW_PROFILE_SAVE_KEY,
};
use common_gui_rune::notices::ToastKind;
use common_gui_rune::tokens::WORKSPACE_SIZE;
use mqtt_core::config::{MqttConfig, SensitiveValues, password_secret_name};
use mqtt_core::link::LinkError;
use mqtt_core::link::scripted::{ScriptedLink, Step};
use mqtt_core::publisher::{PublishSummary, publish_with};
use mqtt_core::session::Session;
use mqtt_core::storage::archive::MQTT_TOOL;
use mqtt_gui::publish::PublishInput;
use mqtt_gui::read::ReadInput;
use mqtt_gui::services::publishing::{PublishWork, publish_to_broker, spawn_run};
use mqtt_gui::services::{
    ConnectRequest, CreateRequest, SaveRequest, created_profile, saved_config, session_parts,
    start_session,
};
use mqtt_gui::state::{ConnectionState, Input, Section, SheetPurpose};
use mqtt_gui::tasks::new_slot;
use mqtt_gui::test_harness::Harness;
use mqtt_gui::test_harness::builders::{listing, state};
use mqtt_gui::test_harness::services::ServiceCall;
use mqtt_gui::views::publish::sidebar::TARGET_KEY;
use mqtt_gui::views::publish::{BODY_KEY, PHASE_KEY, PUBLISH_KEY, TOPIC_KEY};
use mqtt_gui::views::{
    CONNECT_KEY, DISCONNECT_KEY, DONE_KEY, HOST_KEY, PASSWORD_KEY, PILL_KEY, SAVE_PROFILE_KEY,
    TLS_KEY, USERNAME_KEY,
};
use std::collections::BTreeSet;
use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use support::{
    ChannelPort, SharedBuffer, confirming_link, holds_a_message, info_and_above, one_message_link,
};
use tokio::runtime::Runtime;
use tokio::sync::{mpsc, oneshot};
use tracing_subscriber::util::SubscriberInitExt;

const PASSWORD: &str = "marker-55219";
const USERNAME: &str = "marker-77310";
const HOST: &str = "broker.example";
const REFUSED: &str = "the broker refused the user name or password";

/// What the windows of the run showed, printed, and sent.
#[derive(Default)]
struct Seen {
    /// Every element and accessibility node, and the `Debug` output of every state, call, and
    /// input.
    anywhere: String,
    /// What a window says about what happened: its toasts, error details, failure, session log,
    /// and publish status line.
    told: String,
}

impl Seen {
    fn look(&mut self, h: &Harness) {
        let s = h.state();
        let notices = format!("{:?}\n", s.notices());
        self.anywhere
            .push_str(&format!("{s:?}\n{}\n{:?}\n", h.a11y(), h.rt.elements()));
        self.anywhere.push_str(&notices);
        self.told.push_str(&notices);
        if let ConnectionState::Failed(failure) = &s.connection {
            self.told.push_str(&failure.text);
        }
        for line in s.session_log.lines() {
            self.told.push_str(&line.text);
        }
        self.told.push_str(&publish_status(h).unwrap_or_default());
    }

    fn deliver(&mut self, h: &mut Harness, input: Input) {
        self.anywhere.push_str(&format!("{input:?}\n"));
        h.deliver(input);
        self.look(h);
    }

    /// What `pick` takes from the calls that `h` recorded.
    fn asked<T>(&mut self, h: &mut Harness, pick: fn(ServiceCall) -> Option<T>) -> T {
        let calls = h.take_calls();
        self.anywhere.push_str(&format!("{calls:?}\n"));
        let mut picked = calls.into_iter().filter_map(pick);
        match (picked.next(), picked.next()) {
            (Some(one), None) => one,
            _ => panic!("the window did not ask for exactly one such thing"),
        }
    }
}

/// The status line of the Publish section, whole when the window shows it cut; `None` in the other
/// sections.
fn publish_status(h: &Harness) -> Option<String> {
    h.description_of(PHASE_KEY).or_else(|| h.name_of(PHASE_KEY))
}

fn prepare(call: ServiceCall) -> Option<(u64, ConnectRequest)> {
    match call {
        ServiceCall::PrepareSession { attempt, request } => Some((attempt, request)),
        _ => None,
    }
}

fn save(call: ServiceCall) -> Option<SaveRequest> {
    match call {
        ServiceCall::SaveConfig(request) => Some(request),
        _ => None,
    }
}

fn create(call: ServiceCall) -> Option<CreateRequest> {
    match call {
        ServiceCall::CreateProfile(request) => Some(request),
        _ => None,
    }
}

fn load(call: ServiceCall) -> Option<u64> {
    match call {
        ServiceCall::LoadProfile { request, .. } => Some(request),
        _ => None,
    }
}

fn list(call: ServiceCall) -> Option<u64> {
    match call {
        ServiceCall::ListProfiles { request, .. } => Some(request),
        _ => None,
    }
}

/// Whether `given` holds the password that was typed.
fn is_typed(given: &SensitiveValues) -> bool {
    given
        .password
        .as_ref()
        .is_some_and(|(password, _)| password.expose() == PASSWORD)
}

/// A window over a workspace under `root`, with no profile open.
fn window(root: &Path) -> Harness {
    let mut s = state();
    let workspace = Workspace::at(root.join("workspace"));
    s.set_launch(root.join("launch"), Ok(workspace));
    Harness::new(s, WORKSPACE_SIZE)
}

/// Opens the sheet with `opener`, answers its listing, and types the broker, the user name, and
/// the password.
fn type_the_sign_in(h: &mut Harness, seen: &mut Seen, opener: &str) {
    h.press(opener);
    let request = seen.asked(h, list);
    let result = Ok(listing());
    seen.deliver(h, Input::ProfilesListed { request, result });
    h.type_into(HOST_KEY, HOST);
    h.type_into(USERNAME_KEY, USERNAME);
    h.type_into(PASSWORD_KEY, PASSWORD);
    seen.look(h);
}

/// Presses Connect in the sheet of `h` and runs the session it asks for over `link`, until the
/// session ends. Disconnect is pressed after the first message. Returns the password that the
/// session was given.
fn connect(h: &mut Harness, seen: &mut Seen, rt: &Runtime, link: ScriptedLink) -> SensitiveValues {
    h.press(CONNECT_KEY);
    seen.look(h);
    let (attempt, request) = seen.asked(h, prepare);
    let slot = new_slot(request.paths.clone());
    let (config, sink) = rt.block_on(session_parts(&request, &slot)).unwrap();
    let (channels, run) = Session::build_with(config, sink.clone(), link);
    let (posted, mut inputs) = mpsc::unbounded_channel();
    let (start, started) = oneshot::channel();
    let port = Arc::new(ChannelPort(posted));
    let session = start_session(rt.handle(), attempt, started, channels, run, sink, port);
    let result = Ok(session);
    seen.deliver(h, Input::SessionReady { attempt, result });
    start.send(()).unwrap();

    while let Some(input) = rt.block_on(inputs.recv()) {
        let ended = matches!(input, Input::SessionDone(_));
        let has_message = holds_a_message(&input);
        seen.deliver(h, input);
        if has_message {
            seen.deliver(h, Input::Read(ReadInput::ListFlush));
            h.press(DISCONNECT_KEY);
        }
        if ended {
            return request.given;
        }
    }
    panic!("the session never ended");
}

/// A session that receives a message, and one that the broker refuses while the Export section
/// shows.
fn connect_journeys(seen: &mut Seen, rt: &Runtime, root: &Path) {
    let mut h = window(root);
    h.rt.state.form.data_folder = root.join("connected").display().to_string();
    type_the_sign_in(&mut h, seen, "empty-connect");
    let link = one_message_link("home/kitchen", "21.4");
    assert!(is_typed(&connect(&mut h, seen, rt, link)));
    h.press(PILL_KEY);
    seen.look(&h);
    assert_a_whole_session(&h);

    let mut h = window(root);
    h.rt.state.form.data_folder = root.join("refused").display().to_string();
    h.section_chord(Section::Export);
    type_the_sign_in(&mut h, seen, "connect");
    let link = ScriptedLink::new([Step::Error(LinkError::Refused(REFUSED.to_owned()))]);
    assert!(is_typed(&connect(&mut h, seen, rt, link)));
    assert!(matches!(h.state().connection, ConnectionState::Failed(_)));
    assert_a_danger_toast(&h, REFUSED);
}

fn assert_a_whole_session(h: &Harness) {
    let line = |text: &str| h.state().session_log.lines().any(|line| line.text == text);
    assert!(line("Connected to broker.example:1883") && line("Stopped"));
}

fn assert_a_danger_toast(h: &Harness, text: &str) {
    let toasts = h.state().notices().toasts().entries();
    assert!(
        toasts.iter().any(|toast| {
            toast.options.kind == ToastKind::Danger && toast.options.text.contains(text)
        }),
        "no danger toast says {text}: {toasts:?}"
    );
}

/// The secrets file in the data folder of profile `name` of `workspace`.
fn secrets_of(workspace: &Workspace, name: &str) -> SecretsStore {
    let paths = DataPaths::new(workspace.root().join(name).join(".mqtt-data"));
    SecretsStore::open(&paths, &MQTT_TOOL).unwrap()
}

/// The password stored in the data folder of profile `name` of `workspace`.
fn stored_password(workspace: &Workspace, name: &str, config: &MqttConfig) -> Option<String> {
    let secrets = secrets_of(workspace, name);
    let password = secrets.get(&password_secret_name(&config.target, USERNAME));
    password
        .unwrap()
        .map(|password| password.expose().to_owned())
}

/// The sheet of a window under `root` over the profile `second`, which it just saved with the
/// typed password.
fn new_profile_window(seen: &mut Seen, rt: &Runtime, root: &Path) -> Harness {
    let mut h = window(root);
    type_the_sign_in(&mut h, seen, "empty-connect");
    let request = save_as(&mut h, seen, "second");
    assert!(is_typed(&request.given));
    let (workspace, config) = (request.workspace.clone(), request.config.clone());
    let answer = rt.block_on(created_profile(request));
    assert!(matches!(
        answer,
        Input::ProfileCreated { result: Ok(_), .. }
    ));
    seen.deliver(&mut h, answer);
    let request = seen.asked(&mut h, load);
    let result = Ok(ConfigLoad::Loaded(Box::new(config.clone())));
    seen.deliver(&mut h, Input::ProfileLoaded { request, result });
    assert_eq!(
        stored_password(&workspace, "second", &config).as_deref(),
        Some(PASSWORD)
    );
    h
}

/// A session with the stored password, a new profile that gets a copy of it, and one that gets
/// none because the password is no longer stored.
fn stored_password_journeys(seen: &mut Seen, rt: &Runtime, root: &Path) {
    let workspace = Workspace::at(root.join("workspace"));
    let mut h = new_profile_window(seen, rt, root);
    let link = one_message_link("home/kitchen", "21.4");
    let given = connect(&mut h, seen, rt, link);
    assert!(given.password.is_none());
    assert_a_whole_session(&h);

    h.press("connect");
    let request = save_as(&mut h, seen, "third");
    assert!(request.given.password.is_none());
    let config = request.config.clone();
    seen.deliver(&mut h, rt.block_on(created_profile(request)));
    assert_eq!(
        stored_password(&workspace, "third", &config).as_deref(),
        Some(PASSWORD)
    );

    let mut h = new_profile_window(seen, rt, &root.join("emptied"));
    let request = save_as(&mut h, seen, "third");
    let emptied = secrets_of(&request.workspace, "second");
    emptied.retain(&BTreeSet::new()).unwrap();
    drop(emptied);
    seen.deliver(&mut h, rt.block_on(created_profile(request)));
    assert_a_danger_toast(&h, "No password is stored for this broker and user name");
}

/// Save as profile, a second one under the same name, and Save profile into the new profile.
fn save_journeys(seen: &mut Seen, rt: &Runtime, root: &Path) {
    let workspace = Workspace::at(root.join("workspace"));
    let mut h = new_profile_window(seen, rt, root);

    h.type_into(HOST_KEY, "other.example");
    h.type_into(PASSWORD_KEY, PASSWORD);
    h.press(SAVE_PROFILE_KEY);
    seen.look(&h);
    let request = seen.asked(&mut h, save);
    assert!(is_typed(&request.given));
    seen.deliver(&mut h, rt.block_on(saved_config(request)));
    assert!(h.has_text("Saved profile second"));

    let config_file = workspace.root().join("second").join("config.json");
    std::fs::write(&config_file, r#"{"tool":"eh"}"#).unwrap();
    h.press_named(PASSWORD_KEY, "Replace");
    h.type_into(PASSWORD_KEY, PASSWORD);
    h.press(SAVE_PROFILE_KEY);
    let request = seen.asked(&mut h, save);
    assert!(is_typed(&request.given));
    seen.deliver(&mut h, rt.block_on(saved_config(request)));
    assert_a_danger_toast(&h, "Could not save the profile: ");

    let mut h = window(root);
    type_the_sign_in(&mut h, seen, "empty-connect");
    let request = save_as(&mut h, seen, "second");
    seen.deliver(&mut h, rt.block_on(created_profile(request)));
    assert_a_danger_toast(&h, "A profile named second already exists");
}

/// Presses Save as profile in the sheet of `h` and saves under `name`.
fn save_as(h: &mut Harness, seen: &mut Seen, name: &str) -> CreateRequest {
    h.press(NEW_PROFILE_KEY);
    h.type_into(NEW_PROFILE_NAME_KEY, name);
    h.press(NEW_PROFILE_SAVE_KEY);
    seen.look(h);
    seen.asked(h, create)
}

/// The Publish section of a window under `root`, with the sign-in typed in its own sheet, which is
/// still open.
fn publish_target_window(seen: &mut Seen, root: &Path) -> Harness {
    let mut h = window(root);
    h.section_chord(Section::Publish);
    type_the_sign_in(&mut h, seen, TARGET_KEY);
    assert_eq!(h.state().sheet, Some(SheetPurpose::PublishTarget));
    h
}

/// Closes the sheet of `h`, publishes one message with `work`, and waits for the end.
fn publish<F>(
    mut h: Harness,
    seen: &mut Seen,
    rt: &Runtime,
    work: impl FnOnce(PublishWork) -> F,
) -> Harness
where
    F: Future<Output = anyhow::Result<PublishSummary>> + Send + 'static,
{
    h.press(DONE_KEY);
    h.type_into(TOPIC_KEY, "home/office");
    h.type_into(BODY_KEY, "21.4");
    h.press(PUBLISH_KEY);
    seen.look(&h);
    let request = seen.asked(&mut h, |call| match call {
        ServiceCall::Publish(request) => Some(request),
        _ => None,
    });
    assert!(is_typed(&request.target.given));

    let (posted, mut inputs) = mpsc::unbounded_channel();
    let post = move |input| posted.send(input).unwrap();
    spawn_run(rt.handle(), request, post, work);
    while let Some(input) = rt.block_on(inputs.recv()) {
        let ended = matches!(input, PublishInput::Finished { .. });
        seen.deliver(&mut h, Input::Publish(input));
        if ended {
            return h;
        }
    }
    panic!("the publish never ended");
}

/// A publish that the broker takes, one that it refuses, and one that ends before it reaches the
/// broker.
fn publish_journeys(seen: &mut Seen, rt: &Runtime, root: &Path) {
    let over = |link: ScriptedLink| {
        |work: PublishWork| async move {
            Ok(publish_with(link, &work.plan, &work.cancel, |progress| {
                work.latest.set(progress);
            })
            .await)
        }
    };
    let h = publish_target_window(seen, root);
    let published = publish(h, seen, rt, over(confirming_link()));
    assert!(published.has_text("Published 1 message to home/office"));

    let refusing = ScriptedLink::new([Step::Error(LinkError::Refused(REFUSED.to_owned()))]);
    let h = publish_target_window(seen, root);
    let refused = publish(h, seen, rt, over(refusing));
    assert!(publish_status(&refused).is_some_and(|text| text.contains(REFUSED)));

    let mut h = publish_target_window(seen, root);
    h.press(TLS_KEY);
    h.rt.state.form.ca_file = Some(root.join("absent-ca.crt").display().to_string());
    let failed = publish(h, seen, rt, publish_to_broker);
    let status = publish_status(&failed).unwrap();
    assert!(status.contains("Cannot open the CA file"), "{status}");
}

#[test]
fn a_password_reaches_nothing_and_a_user_name_no_failure_and_no_line_at_info() {
    let logs = SharedBuffer::default();
    let writer = logs.clone();
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish()
        .init();
    let root = tempfile::tempdir().unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap();
    let mut seen = Seen::default();

    connect_journeys(&mut seen, &rt, root.path());
    save_journeys(&mut seen, &rt, root.path());
    stored_password_journeys(&mut seen, &rt, &root.path().join("stored"));
    publish_journeys(&mut seen, &rt, root.path());

    let written = logs.take();
    let lasting = info_and_above(&written).join("\n");
    for expected in [
        "Connecting to the broker",
        "auth=\"user name and password\"",
        "The session failed",
        "Saved config.json",
        "saving the profile failed",
        "Publish run ended",
        "Publish run failed",
        "the publish could not start",
    ] {
        assert!(lasting.contains(expected), "no {expected} in:\n{lasting}");
    }
    assert!(written.contains("Stored a message"), "no line under info");
    assert!(written.contains("password_from=\"stored\""), "none stored");
    assert!(!written.contains(PASSWORD));
    assert!(!seen.anywhere.contains(PASSWORD));
    assert!(seen.anywhere.contains(USERNAME), "the user name was typed");
    assert!(!lasting.contains(USERNAME), "{lasting}");
    assert!(!seen.told.contains(USERNAME), "{}", seen.told);
}
