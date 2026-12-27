//! Ctrl-C during an export, sent as SIGINT.

use super::*;
use std::time::{Duration, Instant};

const MESSAGES: u64 = 20_000;

/// Waits until `folder` holds a file: the first sign of a running export, whose progress line
/// reaches a pipe only at the end.
fn wait_for_a_file(folder: &Path) {
    let started = Instant::now();
    while files_under(folder).is_empty() {
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "mqtt exported no file in 60 s"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The exported count from the summary line `Exported: N | Skipped (already exported): ...`.
fn summary_exported_count(stdout: &str) -> u64 {
    let line = stdout
        .lines()
        .find(|line| line.contains("| Skipped (already exported):"))
        .expect("the export summary line");
    line.trim_start_matches("Exported: ")
        .split(' ')
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

#[tokio::test]
async fn interrupt_export_exits_130() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join(".mqtt-data");
    let sink = open_sink(&data);
    for index in 0..MESSAGES {
        sink.store(received(&format!("load/{}", index % 200), "body"))
            .await
            .unwrap();
    }
    sink.close().await.unwrap();
    let exports = data.join("exports");
    let child = mqtt_command(root.path(), &["export"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_for_a_file(&exports);

    let signalled = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    let output = child.wait_with_output().unwrap();

    assert!(signalled.success());
    let stdout = stdout_of(&output);
    assert_eq!(output.status.code(), Some(130), "{stdout}");
    assert!(
        stdout.contains("Cancelled; every written file is complete."),
        "{stdout}"
    );
    let exported = summary_exported_count(&stdout);
    assert!(exported < MESSAGES, "the export ran to the end: {stdout}");
    let written = files_under(&exports);
    assert_eq!(written.len() as u64, exported);
}
