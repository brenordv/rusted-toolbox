//! Tests against a real broker. Each is ignored by default; run them with a broker that takes
//! anonymous clients at `MQTT_TEST_BROKER` (`HOST:PORT`, default `localhost:1883`):
//! `cargo test -p mqtt -- --ignored`.

use super::*;
use std::io::{BufRead, BufReader, Lines};
use std::process::{Child, ChildStdout};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const NEEDS_BROKER: &str = "needs a broker at MQTT_TEST_BROKER (default localhost:1883)";
/// How long a read may take to connect and subscribe.
const SUBSCRIBE_DEADLINE: Duration = Duration::from_secs(15);
/// How long a read may take to end once it was asked to.
const EXIT_DEADLINE: Duration = Duration::from_secs(60);

fn broker() -> (String, String) {
    let address = std::env::var("MQTT_TEST_BROKER").unwrap_or_else(|_| "localhost:1883".to_owned());
    let (host, port) = address
        .rsplit_once(':')
        .expect("MQTT_TEST_BROKER is HOST:PORT");
    (host.to_owned(), port.to_owned())
}

/// A topic prefix no other run uses.
fn unique_prefix() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("mqtt-cli-test/{}-{nanos}", std::process::id())
}

fn publish(root: &Path, args: &[&str]) -> Output {
    let (host, port) = broker();
    let mut all = vec!["publish", "-H", &host, "-p", &port];
    all.extend(args);
    mqtt(root, &all)
}

/// A running `mqtt read` whose subscription the broker has confirmed.
struct Reading {
    child: Child,
    stdout: Lines<BufReader<ChildStdout>>,
}

impl Reading {
    fn start(root: &Path, filter: &str) -> Self {
        let (host, port) = broker();
        let mut child = mqtt_command(root, &["read", "-H", &host, "-p", &port, "-t", filter])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap()).lines();
        let stderr = BufReader::new(child.stderr.take().unwrap()).lines();
        // The thread reads stderr to its end, so the child never blocks on a full pipe.
        let (lines, stderr_lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in stderr.map_while(Result::ok) {
                let _ = lines.send(line);
            }
        });
        let deadline = Instant::now() + SUBSCRIBE_DEADLINE;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match stderr_lines.recv_timeout(left) {
                Ok(line) if line.contains("Subscribed: ") => break,
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => {
                    child.kill().unwrap();
                    child.wait().unwrap();
                    panic!(
                        "mqtt read did not subscribe within {} s: {NEEDS_BROKER}",
                        SUBSCRIBE_DEADLINE.as_secs()
                    );
                }
                Err(RecvTimeoutError::Disconnected) => {
                    panic!("mqtt read ended before it subscribed: {NEEDS_BROKER}")
                }
            }
        }
        Self { child, stdout }
    }

    fn next_line(&mut self) -> String {
        self.stdout
            .next()
            .expect("mqtt read closed stdout before the next message")
            .unwrap()
    }

    fn kill(mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }
}

#[test]
#[ignore = "needs a broker at MQTT_TEST_BROKER (default localhost:1883)"]
fn read_then_publish_round_trip() {
    let root = tempfile::tempdir().unwrap();
    let prefix = unique_prefix();
    let topic = format!("{prefix}/a");
    let mut reading = Reading::start(root.path(), &format!("{prefix}/#"));

    let published = publish(root.path(), &["-t", &topic, "-m", "hello"]);
    let line = reading.next_line();
    reading.kill();

    assert!(published.status.success(), "{NEEDS_BROKER}");
    assert_eq!(line, format!("{topic}\thello"));
    assert!(
        stdout_of(&published).contains("Published: 1 of 1 | Confirmed: 1"),
        "{}",
        stdout_of(&published)
    );
}

#[test]
#[ignore = "needs a broker at MQTT_TEST_BROKER (default localhost:1883)"]
fn read_exits_0_when_stdout_closes() {
    let root = tempfile::tempdir().unwrap();
    let prefix = unique_prefix();
    let Reading { mut child, stdout } = Reading::start(root.path(), &format!("{prefix}/#"));

    drop(stdout);
    let published = publish(root.path(), &["-t", &format!("{prefix}/a"), "-m", "hello"]);
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > EXIT_DEADLINE {
            child.kill().unwrap();
            panic!("mqtt read kept running after its stdout closed");
        }
        std::thread::sleep(Duration::from_millis(50));
    };

    assert!(published.status.success(), "{NEEDS_BROKER}");
    assert_eq!(status.code(), Some(0));
}

#[test]
#[ignore = "needs a broker at MQTT_TEST_BROKER (default localhost:1883)"]
fn publish_qos_0_1_2() {
    let root = tempfile::tempdir().unwrap();
    let topic = format!("{}/a", unique_prefix());

    for qos in ["0", "1", "2"] {
        let output = publish(
            root.path(),
            &["-t", &topic, "-m", "x", "-n", "3", "-q", qos],
        );

        assert!(output.status.success(), "QoS {qos}: {}", stderr_of(&output));
        assert!(
            stdout_of(&output).contains("Published: 3 of 3 | Confirmed: 3"),
            "QoS {qos}: {}",
            stdout_of(&output)
        );
    }
}

#[test]
#[ignore = "needs a broker at MQTT_TEST_BROKER (default localhost:1883)"]
fn retained_clear() {
    let root = tempfile::tempdir().unwrap();
    let prefix = unique_prefix();
    let kept = format!("{prefix}/kept");
    let marker = format!("{prefix}/marker");
    let filter = format!("{prefix}/#");

    let retained = publish(root.path(), &["-t", &kept, "-m", "kept", "--retain"]);
    let mut first = Reading::start(root.path(), &filter);
    let delivered = first.next_line();
    first.kill();
    let cleared = publish(root.path(), &["-t", &kept, "-m", "", "--retain"]);
    let mut second = Reading::start(root.path(), &filter);
    publish(root.path(), &["-t", &marker, "-m", "marker"]);
    let after_clear = second.next_line();
    second.kill();

    assert!(retained.status.success(), "{NEEDS_BROKER}");
    assert!(cleared.status.success(), "{}", stderr_of(&cleared));
    assert_eq!(delivered, format!("{kept}\tkept"));
    assert_eq!(after_clear, format!("{marker}\tmarker"));
}
