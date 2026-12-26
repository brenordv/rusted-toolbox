//! Ctrl-C during an export, sent as SIGINT.

use super::*;
use std::io::Read;
use std::process::ChildStdout;

const MESSAGES: u64 = 20_000;

/// Reads `stdout` until `needle` has appeared, returning everything read.
fn read_until(stdout: &mut ChildStdout, needle: &str) -> Vec<u8> {
    let mut seen = Vec::new();
    let mut buffer = [0_u8; 4096];
    while !String::from_utf8_lossy(&seen).contains(needle) {
        let read = stdout.read(&mut buffer).unwrap();
        assert_ne!(read, 0, "mqtt closed stdout before printing {needle:?}");
        seen.extend_from_slice(&buffer[..read]);
    }
    seen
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
    let mut child = mqtt_command(root.path(), &["export"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut seen = read_until(&mut stdout, "Exported: ");

    let signalled = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    stdout.read_to_end(&mut seen).unwrap();
    let status = child.wait().unwrap();

    assert!(signalled.success());
    let stdout = String::from_utf8_lossy(&seen).into_owned();
    assert_eq!(status.code(), Some(130), "{stdout}");
    assert!(
        stdout.contains("Cancelled; every written file is complete."),
        "{stdout}"
    );
    let exported = summary_exported_count(&stdout);
    assert!(exported < MESSAGES, "the export ran to the end: {stdout}");
    let written = files_under(&data.join("exports"));
    assert_eq!(written.len() as u64, exported);
}
