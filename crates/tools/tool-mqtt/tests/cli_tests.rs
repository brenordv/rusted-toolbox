use chrono::Utc;
use common_capture::filters::CaptureFilters;
use common_capture_store::paths::DataPaths;
use mqtt_core::config::MqttConfig;
use mqtt_core::connection::Qos;
use mqtt_core::link::IncomingPublish;
use mqtt_core::models::ReceivedMessage;
use mqtt_core::session::MessageSink;
use mqtt_core::storage::archive::{ArchiveSink, MQTT_TOOL, open_archive};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

#[path = "cli_tests/exporting.rs"]
mod exporting;
#[cfg(unix)]
#[path = "cli_tests/interrupt.rs"]
mod interrupt;
#[path = "cli_tests/live.rs"]
mod live;
#[path = "cli_tests/profiles.rs"]
mod profiles;

const EXE: &str = env!("CARGO_BIN_EXE_mqtt");
const PASSWORD: &str = "password-sentinel-never-printed";
/// A loopback port nothing listens on, so a connection attempt is refused at once.
const CLOSED_PORT: &str = "1";

/// The command that runs mqtt in `cwd` with the workspace `<cwd>/profiles`, so no test reads
/// or writes the real one.
fn mqtt_command(cwd: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(EXE);
    command
        .args(args)
        .current_dir(cwd)
        .env("MQTT_WORKSPACE", cwd.join("profiles"))
        .env_remove("MQTT_PASSWORD")
        .env_remove("RUST_LOG");
    command
}

fn mqtt(cwd: &Path, args: &[&str]) -> Output {
    mqtt_command(cwd, args)
        .output()
        .expect("failed to run mqtt")
}

fn mqtt_with_password(cwd: &Path, args: &[&str]) -> Output {
    mqtt_command(cwd, args)
        .env("MQTT_PASSWORD", PASSWORD)
        .output()
        .expect("failed to run mqtt")
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn files_under(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(files_under(&path));
        } else {
            files.push(path);
        }
    }
    files.sort();
    files
}

fn read_all(files: &[PathBuf]) -> String {
    files
        .iter()
        .map(|file| std::fs::read_to_string(file).unwrap())
        .collect::<Vec<_>>()
        .join("\n")
}

fn received(topic: &str, body: &str) -> ReceivedMessage {
    let publish = IncomingPublish {
        topic: topic.to_owned(),
        qos: Qos::AtMostOnce,
        retain: false,
        dup: false,
        payload: body.as_bytes().to_vec(),
    };
    ReceivedMessage::from_publish(publish, Utc::now())
}

/// An open archive in `data`, as a read holds it.
fn open_sink(data: &Path) -> ArchiveSink {
    let paths = DataPaths::new(data);
    let archive = open_archive(&paths).unwrap();
    ArchiveSink::new(
        archive,
        MqttConfig::defaults().disk_write_config(&paths),
        CaptureFilters::default(),
    )
}

/// Archives `messages` (topic and body) in `data`, then closes the archive so the binary can
/// open it.
async fn seed_archive(data: &Path, messages: &[(&str, &str)]) {
    let sink = open_sink(data);
    for (topic, body) in messages {
        sink.store(received(topic, body)).await.unwrap();
    }
    sink.close().await.unwrap();
}

const SEEDED: [(&str, &str); 3] = [
    ("home/office/temp", "21.5 degrees"),
    ("home/kitchen/temp", "19.0 degrees"),
    ("garden/pump", "pump started"),
];

#[test]
fn help_lists_the_four_commands() {
    let root = tempfile::tempdir().unwrap();

    let output = mqtt(root.path(), &["--help"]);

    assert!(output.status.success(), "{}", stderr_of(&output));
    let help = stdout_of(&output);
    for command in ["  read ", "  export ", "  publish ", "  profile "] {
        assert!(help.contains(command), "missing {command:?} in:\n{help}");
    }
    for removed in ["reads", "post", "send"] {
        assert!(!help.contains(&format!("  {removed} ")), "{help}");
    }
}

#[test]
fn the_version_is_3_0_0() {
    let root = tempfile::tempdir().unwrap();

    let output = mqtt(root.path(), &["--version"]);

    assert!(output.status.success());
    assert_eq!(stdout_of(&output).trim(), "mqtt 3.0.0");
}

#[test]
fn bare_mqtt_shows_help_and_exits_2() {
    let root = tempfile::tempdir().unwrap();

    let output = mqtt(root.path(), &[]);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr_of(&output).contains("Usage: mqtt"),
        "{}",
        stderr_of(&output)
    );
    assert!(files_under(root.path()).is_empty());
}

#[test]
fn publish_needs_a_topic_and_a_message() {
    let root = tempfile::tempdir().unwrap();

    let output = mqtt(root.path(), &["publish"]);

    assert_eq!(output.status.code(), Some(2));
    let stderr = stderr_of(&output);
    assert!(stderr.contains("--topic <TOPIC>"), "{stderr}");
    assert!(stderr.contains("--message <TEXT>"), "{stderr}");
}

#[test]
fn save_config_needs_a_profile() {
    let root = tempfile::tempdir().unwrap();

    let output = mqtt(root.path(), &["read", "--save-config"]);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr_of(&output).contains("--profile <NAME>"),
        "{}",
        stderr_of(&output)
    );
    assert!(files_under(root.path()).is_empty());
}

#[test]
fn a_working_folder_config_json_is_never_read() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.json");
    let content =
        r#"{"tool": "mqtt", "schema_version": 1, "target": {"host": "elsewhere.invalid"}}"#;
    std::fs::write(&config, content).unwrap();

    let output = mqtt(
        root.path(),
        &[
            "--app-header",
            "publish",
            "-p",
            CLOSED_PORT,
            "-t",
            "a",
            "-m",
            "x",
        ],
    );

    assert_eq!(output.status.code(), Some(1));
    let stdout = stdout_of(&output);
    assert!(stdout.contains("  - Broker: localhost:1"), "{stdout}");
    assert!(!stdout.contains("config.json"), "{stdout}");
    assert!(
        !stderr_of(&output).contains("config.json"),
        "{}",
        stderr_of(&output)
    );
    assert_eq!(std::fs::read_to_string(&config).unwrap(), content);
}

#[test]
fn export_without_an_archive() {
    let root = tempfile::tempdir().unwrap();

    let output = mqtt(root.path(), &["export", "-b", "missing"]);

    assert_eq!(output.status.code(), Some(1));
    let stderr = stderr_of(&output);
    assert!(stderr.contains("No archive in"), "{stderr}");
    assert!(stderr.contains("run `mqtt read`"), "{stderr}");
    assert!(!root.path().join("missing").exists());
}

#[tokio::test]
async fn export_while_archive_locked() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join(".mqtt-data");
    seed_archive(&data, &SEEDED).await;
    let held = open_sink(&data);

    let output = mqtt(root.path(), &["export"]);
    held.close().await.unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr_of(&output).contains("in use by another mqtt"),
        "{}",
        stderr_of(&output)
    );
    assert!(files_under(&data.join("exports")).is_empty());
}

#[test]
fn password_never_reaches_stderr_or_the_log() {
    const FLAG_PASSWORD: &str = "flag-password-sentinel";
    const MESSAGE: &str = "message-sentinel-never-logged";
    let root = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let publish = [
        "publish",
        "-H",
        "127.0.0.1",
        "-p",
        CLOSED_PORT,
        "-u",
        "ana",
        "-t",
        "a",
        "-m",
        MESSAGE,
    ];
    let mut outputs = Vec::new();

    for log_target in ["--log-to-file", "--log-to-console"] {
        for password in [Some(FLAG_PASSWORD), None] {
            let mut args = vec!["--app-header", "--verbose", "--log-level", "trace"];
            args.push(log_target);
            args.extend(publish);
            let mut command = mqtt_command(root.path(), &args);
            command
                .env("HOME", home.path())
                .env("USERPROFILE", home.path());
            match password {
                Some(password) => command.args(["--password", password]),
                None => command.env("MQTT_PASSWORD", PASSWORD),
            };
            outputs.push(command.output().expect("failed to run mqtt"));
        }
    }

    let logs = files_under(
        &home
            .path()
            .join(".rusted-toolbox")
            .join("mqtt")
            .join("logs"),
    );
    assert!(!logs.is_empty(), "no log file under the temp home");
    let mut texts = vec![read_all(&logs)];
    for output in &outputs {
        assert_eq!(output.status.code(), Some(1), "{}", stderr_of(output));
        assert!(
            stdout_of(output).contains("  - Auth: user ana, password from "),
            "{}",
            stdout_of(output)
        );
        texts.extend([stdout_of(output), stderr_of(output)]);
    }
    assert!(texts.iter().any(|text| text.contains("Could not connect")));
    for text in &texts {
        for sentinel in [FLAG_PASSWORD, PASSWORD, MESSAGE] {
            assert!(!text.contains(sentinel), "{text}");
        }
    }
}

#[test]
fn a_password_without_a_user_name_fails_naming_where_it_came_from() {
    let root = tempfile::tempdir().unwrap();

    let output = mqtt_with_password(root.path(), &["publish", "-t", "a", "-m", "x"]);

    assert_eq!(output.status.code(), Some(1));
    let stderr = stderr_of(&output);
    assert!(
        stderr.contains("A password needs a user name: add --username NAME"),
        "{stderr}"
    );
    assert!(stderr.contains("MQTT_PASSWORD"), "{stderr}");
    assert!(!stderr.contains(PASSWORD), "{stderr}");
}

#[test]
fn a_publish_to_a_closed_port_fails_with_the_reason_and_the_counts() {
    let root = tempfile::tempdir().unwrap();

    let args = [
        "publish",
        "-H",
        "127.0.0.1",
        "-p",
        CLOSED_PORT,
        "-t",
        "a",
        "-m",
        "x",
        "-q",
        "0",
    ];

    let output = mqtt(root.path(), &args);

    assert_eq!(output.status.code(), Some(1));
    let stdout = stdout_of(&output);
    assert!(
        stdout.contains("Publish ended: failed: Could not connect to 127.0.0.1:1"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Published: 0 of 1 | Confirmed: 0 (QoS 0: written, not acknowledged)"),
        "{stdout}"
    );
    assert!(
        stderr_of(&output).contains("Publishing to a on 127.0.0.1:1 (QoS 0, retain off)"),
        "{}",
        stderr_of(&output)
    );
    assert!(!root.path().join(".mqtt-data").exists());
}

#[test]
fn dry_run_prints_renders() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("config.json"), "{ this is not json").unwrap();

    let output = mqtt(
        root.path(),
        &[
            "publish",
            "-t",
            "demo/x",
            "--template",
            "--dry-run",
            "-n",
            "3",
            "-m",
            r#"{"id": {{sequence}}}"#,
        ],
    );

    assert!(output.status.success(), "{}", stderr_of(&output));
    assert_eq!(
        stdout_of(&output).replace("\r\n", "\n"),
        "{\"id\": 0}\n\n{\"id\": 1}\n\n{\"id\": 2}\n"
    );
    assert!(
        stderr_of(&output).contains("Dry run: 3 message(s) rendered, nothing sent."),
        "{}",
        stderr_of(&output)
    );
    assert!(!root.path().join(".mqtt-data").exists());
    assert!(!root.path().join("profiles").exists());
}

#[test]
fn dry_run_closed_reader_is_success() {
    let root = tempfile::tempdir().unwrap();
    let mut child = mqtt_command(
        root.path(),
        &[
            "publish",
            "-t",
            "demo/x",
            "--template",
            "--dry-run",
            "-n",
            "1000000",
            "-m",
            "{{sequence}} {{random.guid}}",
        ],
    )
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();

    drop(child.stdout.take());
    let output = child.wait_with_output().unwrap();

    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
}

#[test]
fn a_message_on_stdin_over_the_largest_payload_is_refused_naming_the_limit() {
    let root = tempfile::tempdir().unwrap();
    let mut child = mqtt_command(root.path(), &["publish", "-t", "a", "--message-file", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || {
        // mqtt stops reading one byte past the limit, so the rest of the write can fail.
        let _ = stdin.write_all(&vec![b'x'; 16 * 1024 * 1024 + 1]);
    });

    let output = child.wait_with_output().unwrap();
    writer.join().unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr_of(&output).contains("over the 16777216-byte limit"),
        "{}",
        stderr_of(&output)
    );
    assert!(!root.path().join(".mqtt-data").exists());
}

#[test]
fn non_unicode_password_variable() {
    let root = tempfile::tempdir().unwrap();

    let output = mqtt_command(root.path(), &["read", "-u", "ana"])
        .env("MQTT_PASSWORD", not_unicode())
        .output()
        .expect("failed to run mqtt");

    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr_of(&output).contains("MQTT_PASSWORD is set but is not valid Unicode"),
        "{}",
        stderr_of(&output)
    );
}

#[cfg(windows)]
fn not_unicode() -> std::ffi::OsString {
    use std::os::windows::ffi::OsStringExt;

    std::ffi::OsString::from_wide(&[0xD800])
}

#[cfg(unix)]
fn not_unicode() -> std::ffi::OsString {
    use std::os::unix::ffi::OsStringExt;

    std::ffi::OsString::from_vec(vec![0xff])
}
