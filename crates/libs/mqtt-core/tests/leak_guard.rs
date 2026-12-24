//! No log record holds a payload, a body, or a password, and none at `info` or above holds a
//! topic or a user name: not from a session, a publish run, the archive, an export, or a config
//! save. The capture is the process-wide subscriber at `trace`, which also
//! receives what rumqttc writes through the `log` crate, so these tests have a binary of their
//! own.

use common_capture::filters::CaptureFilters;
use common_capture::pacing::Pacing;
use common_capture_store::config_file::{ConfigLoad, StoredSecret};
use common_capture_store::export::{DiskWriteConfig, DiskWriteMode, ExportFormat, ExportOptions};
use common_capture_store::search::SearchQuery;
use common_capture_store::secret_store::SecretsStore;
use common_capture_store::workspace::{ConfigHome, ProfileName, Workspace};
use common_utils::string_utils::SecretString;
use mqtt_core::config::{
    AuthConfig, MqttConfig, PasswordSource, SensitiveValues, TargetConfig, load_config, save_config,
};
use mqtt_core::connection::{BrokerTarget, Qos, TargetInput, Topic, TopicFilter};
use mqtt_core::link::scripted::{ScriptedLink, Step};
use mqtt_core::link::{IncomingPublish, LinkEvent};
use mqtt_core::models::{MqttMessage, ReceivedMessage};
use mqtt_core::publisher::{PublishBody, PublishEnd, PublishPlan, publish_with};
use mqtt_core::session::{
    MessageSink, Session, SessionCommand, SessionConfig, SessionEnd, SessionEvent, ViewDelivery,
};
use mqtt_core::storage::archive::{ArchiveSink, MQTT_TOOL, open_archive};
use mqtt_core::storage::layout::MqttLayout;
use std::io::{self, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::util::SubscriberInitExt;

const PASSWORD: &str = "sentinel-password-7f3a";
const USERNAME: &str = "sentinel-username-91bc";
const TOPIC: &str = "sentinel-topic-42de/kitchen";
const PAYLOAD: &str = "sentinel-payload-c05e";
const BODY: &str = "sentinel-body-d18b";

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Captured {
    fn lines(&self) -> Vec<String> {
        String::from_utf8_lossy(&self.0.lock().unwrap())
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Captured {
    type Writer = Captured;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// The process-wide capture, installed by whichever test asks first.
fn capture() -> &'static Captured {
    static CAPTURE: OnceLock<Captured> = OnceLock::new();
    CAPTURE.get_or_init(|| {
        let captured = Captured::default();
        tracing_subscriber::fmt()
            .with_writer(captured.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::TRACE)
            .finish()
            .try_init()
            .expect("no other subscriber is installed in this binary");
        captured
    })
}

fn at_info_or_above(line: &str) -> bool {
    [" INFO ", " WARN ", "ERROR "]
        .iter()
        .any(|level| line.contains(level))
}

fn assert_no_leak(lines: &[String]) {
    for line in lines {
        for sentinel in [PASSWORD, PAYLOAD, BODY] {
            assert!(!line.contains(sentinel), "{sentinel} in: {line}");
        }
        if at_info_or_above(line) {
            for sentinel in [TOPIC, USERNAME] {
                assert!(!line.contains(sentinel), "{sentinel} in: {line}");
            }
        }
    }
}

async fn target(host: &str, port: Option<u16>) -> BrokerTarget {
    BrokerTarget::resolve(TargetInput {
        host: Some(host.to_owned()),
        port,
        username: Some(USERNAME.to_owned()),
        password: Some(SecretString::from(PASSWORD.to_owned())),
        ..TargetInput::default()
    })
    .await
    .unwrap()
}

async fn config(target: BrokerTarget) -> SessionConfig {
    SessionConfig {
        target,
        subscriptions: vec![(
            TopicFilter::parse("sentinel-topic-42de/#").unwrap(),
            Qos::AtMostOnce,
        )],
        initial_filters: CaptureFilters::default(),
        view: ViewDelivery::Lossless,
    }
}

#[derive(Clone, Default)]
struct CountingSink(Arc<AtomicI64>);

impl MessageSink for CountingSink {
    async fn store(&self, received: ReceivedMessage) -> anyhow::Result<MqttMessage> {
        Ok(received.with_sequence(self.0.fetch_add(1, Ordering::Relaxed)))
    }
}

#[tokio::test(start_paused = true)]
async fn a_scripted_session_and_a_publish_run_leak_nothing() {
    let captured = capture();
    let incoming = IncomingPublish {
        topic: TOPIC.to_owned(),
        qos: Qos::AtMostOnce,
        retain: false,
        dup: false,
        payload: PAYLOAD.as_bytes().to_vec(),
    };
    let link = ScriptedLink::new([
        Step::Event(LinkEvent::ConnAck {
            session_present: false,
        }),
        Step::Event(LinkEvent::SubAck {
            granted: vec![Some(Qos::AtMostOnce)],
        }),
        Step::Event(LinkEvent::Publish(incoming)),
        Step::Pending,
    ]);
    let sink = CountingSink::default();
    let (mut channels, run) = Session::build_with(
        config(target("localhost", None).await).await,
        sink.clone(),
        link,
    );
    let run = tokio::spawn(run);
    let mut shown = None;
    while shown.is_none() {
        if let Some(SessionEvent::Message { message, .. }) = channels.events.recv().await {
            shown = Some(message);
        }
    }
    channels.commands.send(SessionCommand::Stop).await.unwrap();
    let summary = run.await.unwrap().unwrap();

    let plan = PublishPlan::new(
        Topic::parse(TOPIC).unwrap(),
        PublishBody::Fixed(BODY.as_bytes().to_vec()),
        1,
        Pacing::batched(),
        Qos::AtLeastOnce,
        false,
    )
    .unwrap();
    let publish_link = ScriptedLink::new([
        Step::Event(LinkEvent::ConnAck {
            session_present: false,
        }),
        Step::Event(LinkEvent::PublishWritten),
        Step::Event(LinkEvent::PubAck),
        Step::Event(LinkEvent::DisconnectWritten),
        Step::Pending,
    ]);
    let published = publish_with(publish_link, &plan, &AtomicBool::new(false), |_| {}).await;

    assert_eq!(shown.unwrap().body, PAYLOAD);
    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(published.end, PublishEnd::Completed);
    let lines = captured.lines();
    for expected in [
        "Connecting to the broker",
        "Stored a message",
        "Session ended",
        "Publish run starting",
        "Publish run ended",
    ] {
        assert!(
            lines.iter().any(|line| line.contains(expected)),
            "no line holds {expected:?}"
        );
    }
    assert_no_leak(&lines);
}

#[tokio::test]
async fn the_archive_an_export_and_a_config_save_leak_nothing() {
    let captured = capture();
    let root = tempfile::tempdir().unwrap();
    let profile = Workspace::at(root.path().join("profiles"))
        .new_profile(&ProfileName::parse("leak-guard").unwrap())
        .await
        .unwrap();
    let mut saved = MqttConfig::new(TargetConfig {
        auth: AuthConfig {
            username: Some(USERNAME.to_owned()),
            stored: Some(StoredSecret::LocalDb),
        },
        ..TargetConfig::default()
    });
    saved.read.topics = vec!["sentinel-topic-42de/#".to_owned()];
    let paths = ConfigHome::Profile(profile.clone()).data_paths(&saved.storage.base_data_folder);
    let secrets = SecretsStore::open(&paths, &MQTT_TOOL).unwrap();
    let password = SensitiveValues {
        password: Some((
            SecretString::from(PASSWORD.to_owned()),
            PasswordSource::Flag,
        )),
    };

    save_config(&profile, &saved, &secrets, &password).unwrap();
    let ConfigLoad::Loaded(loaded) = load_config(&profile).await.unwrap() else {
        panic!("expected a loaded config");
    };
    let input = loaded
        .target_input(
            Some(&profile),
            &SensitiveValues::default(),
            Some(&secrets),
            None,
        )
        .unwrap();

    let archive = open_archive(&paths).unwrap();
    let sink = ArchiveSink::new(
        archive.clone(),
        DiskWriteConfig {
            mode: DiskWriteMode::Immediate,
            inbound_dir: root.path().join("inbound"),
            content_only: false,
        },
        CaptureFilters::default(),
    );
    let publish = IncomingPublish {
        topic: TOPIC.to_owned(),
        qos: Qos::AtMostOnce,
        retain: false,
        dup: false,
        payload: PAYLOAD.as_bytes().to_vec(),
    };
    let stored = sink
        .store(ReceivedMessage::from_publish(publish, chrono::Utc::now()))
        .await
        .unwrap();
    let options = ExportOptions {
        format: ExportFormat::Json,
        include_metadata: true,
        condense_output: false,
        use_local_time: false,
        export_folder: root.path().join("exports"),
        skip_already_exported: false,
    };
    let exported = archive
        .export(
            &SearchQuery::default(),
            &|_| true,
            &options,
            &MqttLayout,
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();

    assert_eq!(
        input.password.as_ref().map(SecretString::expose),
        Some(PASSWORD)
    );
    assert_eq!(stored.body, PAYLOAD);
    assert_eq!(exported.exported, 1);
    let lines = captured.lines();
    for expected in [
        "Saved config.json",
        "Loaded config.json",
        "Resolved the broker target",
    ] {
        assert!(
            lines.iter().any(|line| line.contains(expected)),
            "no line holds {expected:?}"
        );
    }
    assert_no_leak(&lines);
}

#[tokio::test]
async fn the_real_link_leaks_no_password_when_the_broker_refuses_the_connect() {
    let captured = capture();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let broker = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut connect = [0u8; 1024];
        let read = stream.read(&mut connect).unwrap();
        stream.write_all(&[0x20, 0x02, 0x00, 0x04]).unwrap();
        stream.flush().unwrap();
        connect[..read].to_vec()
    });
    let (_channels, run) = Session::build(
        config(target("127.0.0.1", Some(port)).await).await,
        CountingSink::default(),
    );

    let summary = run.await.unwrap();
    let connect = broker.join().unwrap();

    let SessionEnd::Failed(text) = &summary.end else {
        panic!("expected a failed session, got {:?}", summary.end);
    };
    assert_eq!(text, "the broker refused the user name or password");
    assert!(
        connect
            .windows(PASSWORD.len())
            .any(|window| window == PASSWORD.as_bytes()),
        "the CONNECT did not carry the password, so the test proves nothing"
    );
    assert!(!format!("{summary:?}").contains(PASSWORD));
    let lines = captured.lines();
    assert!(
        lines.iter().any(|line| line.contains("The session failed")),
        "the capture holds no line of this session"
    );
    assert_no_leak(&lines);
}
