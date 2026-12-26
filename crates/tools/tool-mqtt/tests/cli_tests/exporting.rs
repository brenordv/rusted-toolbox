//! `mqtt export` over a seeded archive.

use super::*;
use chrono::{Duration, SecondsFormat};

/// Five messages on four topics: one topic starts with a multi-byte character, and one with
/// `$`.
const MESSAGES: [(&str, &str); 5] = [
    ("a/b", "one alpha"),
    ("a/c", "two beta"),
    ("温度/a", "three alpha"),
    ("$SYS/x", "four gamma"),
    ("a/b", "five beta"),
];

/// A temp folder whose `.mqtt-data` holds [`MESSAGES`].
async fn seeded() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join(".mqtt-data");
    seed_archive(&data, &MESSAGES).await;
    (root, data)
}

/// Exports with `flags` into `folder`, ignoring the export log; returns the files written.
fn exported(root: &Path, data: &Path, folder: &str, flags: &[&str]) -> Vec<PathBuf> {
    let mut args = vec!["export", "-i", "--export-folder", folder];
    args.extend(flags);

    let output = mqtt(root, &args);

    assert!(output.status.success(), "{}", stderr_of(&output));
    files_under(&data.join(folder))
}

#[tokio::test]
async fn export_end_to_end() {
    let (root, data) = seeded().await;

    let first = mqtt(root.path(), &["export", "-f", "json"]);
    let again = mqtt(root.path(), &["export", "-f", "json"]);
    let json = files_under(&data.join("exports"));
    let csv = exported(root.path(), &data, "csv", &["-f", "csv"]);
    let txt = exported(root.path(), &data, "txt", &["-f", "txt"]);

    assert!(first.status.success(), "{}", stderr_of(&first));
    assert!(again.status.success(), "{}", stderr_of(&again));
    assert!(
        stdout_of(&first).contains("Exported: 5"),
        "{}",
        stdout_of(&first)
    );
    assert!(
        stdout_of(&again).contains("Exported: 0"),
        "{}",
        stdout_of(&again)
    );
    for files in [&json, &csv, &txt] {
        assert_eq!(files.len(), 5, "{files:?}");
        let content = read_all(files);
        for (topic, body) in MESSAGES {
            assert!(content.contains(topic), "{content}");
            assert!(content.contains(body), "{content}");
        }
    }
    assert!(read_all(&json).contains("\"topic\": \"温度/a\""));
    assert!(read_all(&csv).contains(
        "sequence,topic,received_at,qos,retain,duplicate,payload_bytes,raw_payload,message_content"
    ));
    assert!(read_all(&txt).contains("topic: $SYS/x"));
}

#[tokio::test]
async fn export_takes_a_topic_filter() {
    let (root, data) = seeded().await;

    let one_level = exported(root.path(), &data, "one-level", &["-t", "a/+"]);
    let system = exported(root.path(), &data, "system", &["-t", "$SYS/#"]);
    let any_first = exported(root.path(), &data, "any-first", &["-t", "+/a"]);
    let header = mqtt(root.path(), &["--app-header", "export", "-t", "a/+"]);

    assert_eq!(one_level.len(), 3, "{one_level:?}");
    assert!(!read_all(&one_level).contains("温度"));
    assert_eq!(system.len(), 1, "{system:?}");
    assert!(read_all(&system).contains("four gamma"));
    assert_eq!(any_first.len(), 1, "{any_first:?}");
    assert!(read_all(&any_first).contains("three alpha"));
    assert!(
        stdout_of(&header).contains("  - Topic filter: a/+"),
        "{}",
        stdout_of(&header)
    );
}

#[tokio::test]
async fn export_takes_text_and_time_filters() {
    let (root, data) = seeded().await;
    let at = |offset: Duration| (Utc::now() + offset).to_rfc3339_opts(SecondsFormat::Secs, true);
    let around_now = format!("{}..{}", at(Duration::hours(-1)), at(Duration::hours(1)));
    let long_ago = format!("{}..{}", at(Duration::hours(-3)), at(Duration::hours(-2)));

    let by_regex = exported(root.path(), &data, "regex", &["--filter-regex", "alpha$"]);
    let by_keyword = exported(
        root.path(),
        &data,
        "keyword",
        &["--dump-filter", "BETA", "-t", "a/#"],
    );
    let in_window = exported(root.path(), &data, "window", &["--between", &around_now]);
    let before_window = exported(root.path(), &data, "before", &["--between", &long_ago]);

    assert_eq!(by_regex.len(), 2, "{by_regex:?}");
    assert_eq!(by_keyword.len(), 2, "{by_keyword:?}");
    assert_eq!(in_window.len(), 5, "{in_window:?}");
    assert!(before_window.is_empty(), "{before_window:?}");
}
