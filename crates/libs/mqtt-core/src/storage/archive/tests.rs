use super::*;
use crate::connection::{Qos, TopicFilter};
use crate::link::IncomingPublish;
use crate::storage::search::topic_predicate;
use chrono::{DateTime, Duration, TimeZone, Utc};
use common_capture::filters::{TextFilter, TimeFilter};
use common_capture_store::export::{DiskWriteMode, ExportFormat, ExportOptions};
use common_capture_store::search::SearchQuery;
use common_capture_store::test_support::{failing_archive, raw};
use common_cli::test_log::LogCapture;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// A second capture tool with the file names and the schema version eh uses.
static OTHER_ARCHIVE: ArchiveSpec = ArchiveSpec {
    tool: ToolNames {
        cli: "eh",
        gui: "eh-gui",
        archive_file: "archive.redb",
        secrets_file: "secrets.redb",
    },
    keys: KeyNames {
        source: "partition",
        number: "sequence",
    },
    schema_version: "1",
    create_tool_tables: |_| Ok(()),
};

fn at(seconds: i64) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 7, 2, 12, 30, 0).unwrap() + Duration::seconds(seconds)
}

fn received(topic: &str, body: &str, seconds: i64) -> ReceivedMessage {
    let publish = IncomingPublish {
        topic: topic.to_owned(),
        qos: Qos::AtMostOnce,
        retain: false,
        dup: false,
        payload: body.as_bytes().to_vec(),
    };
    ReceivedMessage::from_publish(publish, at(seconds))
}

fn contains(text: &str) -> CaptureFilters {
    CaptureFilters {
        time: None,
        text: Some(TextFilter::Contains(vec![text.to_owned()])),
    }
}

fn no_dumps() -> DiskWriteConfig {
    DiskWriteConfig {
        mode: DiskWriteMode::Off,
        inbound_dir: PathBuf::from("inbound"),
        content_only: false,
    }
}

struct Fixture {
    root: tempfile::TempDir,
    paths: DataPaths,
    sink: ArchiveSink,
}

impl Fixture {
    fn new() -> Self {
        Self::with_dumps(DiskWriteMode::Off, CaptureFilters::default())
    }

    fn with_dumps(mode: DiskWriteMode, filters: CaptureFilters) -> Self {
        let root = tempfile::tempdir().unwrap();
        let paths = DataPaths::new(root.path().join("data"));
        let disk = DiskWriteConfig {
            mode,
            inbound_dir: root.path().join("inbound"),
            content_only: true,
        };
        let sink = ArchiveSink::new(open_archive(&paths).unwrap(), disk, filters);
        Self { root, paths, sink }
    }

    fn archive(&self) -> &Archive<MqttMessage> {
        &self.sink.archive
    }

    fn last_sequence(&self) -> Option<String> {
        last_sequence(self.archive())
    }

    async fn set_last_sequence(&self, value: &'static str) {
        self.archive()
            .write(move |txn| {
                txn.set_meta(LAST_SEQUENCE_KEY, value)?;
                Ok(Applied::Done(()))
            })
            .await
            .unwrap();
    }

    fn stored_sequences(&self) -> Vec<i64> {
        self.archive()
            .search(&SearchQuery::default(), &|_| true)
            .unwrap()
            .items
            .iter()
            .map(|message| message.sequence)
            .collect()
    }
}

fn last_sequence(archive: &Archive<MqttMessage>) -> Option<String> {
    archive.read(|view| view.meta(LAST_SEQUENCE_KEY)).unwrap()
}

/// The names of the files under `folder`, at any depth, sorted.
fn file_names(folder: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let Ok(entries) = std::fs::read_dir(folder) else {
        return names;
    };
    for entry in entries {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            names.extend(file_names(&entry.path()));
        } else {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    names
}

#[tokio::test]
async fn the_first_message_of_a_new_archive_gets_sequence_1() {
    let fixture = Fixture::new();

    let stored = fixture.sink.store(received("t", "x", 1)).await.unwrap();

    assert_eq!(stored.sequence, 1);
    assert_eq!(stored.topic, "t");
    assert_eq!(fixture.archive().get(("t", 1)).unwrap(), Some(stored));
    assert_eq!(fixture.last_sequence().as_deref(), Some("1"));
}

#[tokio::test]
async fn a_reopened_archive_continues_after_its_last_sequence() {
    let fixture = Fixture::new();
    fixture.sink.store(received("a", "x", 1)).await.unwrap();
    fixture.sink.store(received("b", "x", 2)).await.unwrap();
    fixture.sink.store(received("a", "x", 3)).await.unwrap();
    let Fixture { root, paths, sink } = fixture;
    sink.close().await.unwrap();

    let reopened = ArchiveSink::new(
        open_archive(&paths).unwrap(),
        no_dumps(),
        CaptureFilters::default(),
    );
    let next = reopened.store(received("b", "x", 4)).await.unwrap();

    assert_eq!(next.sequence, 4);
    drop(root);
}

#[tokio::test]
async fn a_failed_write_stores_neither_the_message_nor_the_counter() {
    let (archive, failing) = failing_archive::<MqttMessage>(&MQTT_ARCHIVE).unwrap();
    let sink = ArchiveSink::new(archive.clone(), no_dumps(), CaptureFilters::default());
    failing.store(true, Ordering::SeqCst);

    let error = sink.store(received("t", "x", 1)).await.unwrap_err();
    failing.store(false, Ordering::SeqCst);

    assert!(
        error.to_string().contains("simulated disk failure"),
        "{error:#}"
    );
    assert_eq!(archive.get(("t", 1)).unwrap(), None);
    assert_eq!(last_sequence(&archive), None);
}

#[tokio::test]
async fn two_sinks_on_one_archive_draw_distinct_gapless_sequences() {
    let fixture = Fixture::new();
    let second = ArchiveSink::new(
        fixture.archive().clone(),
        no_dumps(),
        CaptureFilters::default(),
    );

    let mut sequences = vec![
        fixture.sink.store(received("t1", "x", 1)).await.unwrap(),
        second.store(received("t2", "x", 2)).await.unwrap(),
        fixture.sink.store(received("t1", "x", 3)).await.unwrap(),
        second.store(received("t2", "x", 4)).await.unwrap(),
    ]
    .into_iter()
    .map(|message| message.sequence)
    .collect::<Vec<_>>();
    let (fifth, sixth, seventh, eighth) = tokio::join!(
        fixture.sink.store(received("t1", "x", 5)),
        second.store(received("t2", "x", 6)),
        fixture.sink.store(received("t1", "x", 7)),
        second.store(received("t2", "x", 8)),
    );
    sequences.extend([fifth, sixth, seventh, eighth].map(|stored| stored.unwrap().sequence));
    sequences.sort_unstable();

    assert_eq!(sequences, [1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(fixture.last_sequence().as_deref(), Some("8"));
}

#[tokio::test]
async fn a_last_sequence_that_is_not_a_number_refuses_the_store_and_keeps_the_writer() {
    let fixture = Fixture::new();
    fixture.set_last_sequence("x").await;

    let error = fixture.sink.store(received("t", "x", 1)).await.unwrap_err();

    assert_eq!(
        error.to_string(),
        "The mqtt archive's last sequence is not a number; the archive is damaged"
    );
    assert!(fixture.stored_sequences().is_empty());
    assert_eq!(fixture.last_sequence().as_deref(), Some("x"));
    assert_eq!(fixture.archive().write_failure(), None);
}

#[tokio::test]
async fn a_refused_store_leaves_the_other_writes_of_its_batch_applied() {
    let fixture = Fixture::new();
    fixture.set_last_sequence("x").await;
    let refused: raw::BatchWrite<MqttMessage, ()> = Box::new(|txn| {
        Ok(match store_numbered(txn, received("t", "x", 1))? {
            Applied::Done(_) => Applied::Done(()),
            Applied::Refused(refused) => Applied::Refused(refused),
        })
    });
    let probe: raw::BatchWrite<MqttMessage, ()> = Box::new(|txn| {
        txn.set_meta("probe", "written")?;
        Ok(Applied::Done(()))
    });

    let answers = raw::write_in_one_batch(fixture.archive(), vec![refused, probe]).unwrap();

    assert!(answers[0].is_err());
    assert!(answers[1].is_ok());
    let probe = fixture.archive().read(|view| view.meta("probe")).unwrap();
    assert_eq!(probe.as_deref(), Some("written"));
}

#[tokio::test]
async fn a_last_sequence_below_zero_refuses_the_store() {
    let fixture = Fixture::new();
    fixture.set_last_sequence("-3").await;

    let error = fixture.sink.store(received("t", "x", 1)).await.unwrap_err();

    assert_eq!(
        error.to_string(),
        "The mqtt archive's last sequence is below zero; the archive is damaged"
    );
    assert!(fixture.stored_sequences().is_empty());
    assert_eq!(fixture.last_sequence().as_deref(), Some("-3"));
    assert_eq!(fixture.archive().write_failure(), None);
}

#[tokio::test]
async fn a_last_sequence_at_the_largest_number_refuses_the_store() {
    let fixture = Fixture::new();
    fixture.set_last_sequence("9223372036854775807").await;

    let error = fixture.sink.store(received("t", "x", 1)).await.unwrap_err();

    assert!(
        error.to_string().contains("the largest number it can hold"),
        "{error:#}"
    );
    assert!(fixture.stored_sequences().is_empty());
    assert_eq!(fixture.archive().write_failure(), None);
}

#[tokio::test]
async fn a_counter_set_back_refuses_the_store_that_would_reuse_a_key() {
    let fixture = Fixture::new();
    let first = fixture.sink.store(received("t", "first", 1)).await.unwrap();
    fixture.set_last_sequence("0").await;

    let error = fixture
        .sink
        .store(received("t", "second", 2))
        .await
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        "The mqtt archive already holds topic t, sequence 1; the archive is damaged"
    );
    assert_eq!(fixture.archive().get(("t", 1)).unwrap(), Some(first));
    assert_eq!(fixture.last_sequence().as_deref(), Some("0"));
    assert_eq!(fixture.archive().write_failure(), None);
}

#[tokio::test]
async fn a_stored_value_that_does_not_decode_at_the_next_key_refuses_the_store() {
    let fixture = Fixture::new();
    raw::write_raw_record(fixture.archive(), ("t", 1), b"not a message").unwrap();

    let error = fixture.sink.store(received("t", "x", 1)).await.unwrap_err();

    assert!(
        error
            .to_string()
            .contains("The archived message at topic t, sequence 1 could not be decoded"),
        "{error:#}"
    );
    assert_eq!(fixture.last_sequence(), None);
    assert_eq!(fixture.archive().write_failure(), None);
}

#[tokio::test]
async fn mqtt_and_another_tool_keep_their_own_archive_files_in_one_folder() {
    let fixture = Fixture::new();

    let other = Archive::<MqttMessage>::open(&fixture.paths, &OTHER_ARCHIVE).unwrap();

    assert!(fixture.paths.base().join("mqtt-archive.redb").is_file());
    assert!(fixture.paths.base().join("archive.redb").is_file());
    other.close().await.unwrap();
}

#[tokio::test]
async fn another_tools_archive_under_mqtts_file_name_is_refused_by_its_version() {
    let root = tempfile::tempdir().unwrap();
    let paths = DataPaths::new(root.path().join("data"));
    let other = Archive::<MqttMessage>::open(&paths, &OTHER_ARCHIVE).unwrap();
    other.close().await.unwrap();
    std::fs::copy(
        paths.archive_db(&OTHER_ARCHIVE.tool),
        paths.archive_db(&MQTT_TOOL),
    )
    .unwrap();

    let error = open_archive(&paths).err().unwrap();

    assert!(
        error
            .to_string()
            .contains("has schema version 1; this build reads version mqtt-1"),
        "{error:#}"
    );
}

#[tokio::test]
async fn a_second_open_of_the_archive_names_the_mqtt_binaries() {
    let fixture = Fixture::new();

    let error = open_archive(&fixture.paths).err().unwrap();

    assert!(
        error
            .to_string()
            .contains("is in use by another mqtt or mqtt-gui"),
        "{error:#}"
    );
}

#[tokio::test]
async fn closing_the_sink_releases_the_archive() {
    let fixture = Fixture::new();
    let Fixture { root, paths, sink } = fixture;

    sink.close().await.unwrap();

    assert!(open_archive(&paths).is_ok());
    drop(root);
}

#[tokio::test]
async fn closing_a_sink_fails_while_a_clone_is_open() {
    let fixture = Fixture::new();
    let clone = fixture.sink.clone();

    let error = clone.close().await.unwrap_err();

    assert!(
        error.to_string().contains("Other handles to the archive"),
        "{error:#}"
    );
}

#[tokio::test]
async fn immediate_mode_dumps_each_stored_message_that_passes_the_current_filters() {
    let fixture = Fixture::with_dumps(DiskWriteMode::Immediate, contains("keep"));

    fixture
        .sink
        .store(received("../../etc/x", "keep 1", 1))
        .await
        .unwrap();
    fixture
        .sink
        .store(received("t", "drop 2", 2))
        .await
        .unwrap();
    fixture.sink.set_filters(contains("drop"));
    fixture
        .sink
        .store(received("t", "keep 3", 3))
        .await
        .unwrap();
    fixture
        .sink
        .store(received("t", "drop 4", 4))
        .await
        .unwrap();

    assert_eq!(
        file_names(&fixture.root.path().join("inbound")),
        [
            "2026-07-02T12-30-01.000--1.txt",
            "2026-07-02T12-30-04.000--4.txt"
        ]
    );
    assert_eq!(fixture.stored_sequences(), [1, 2, 3, 4]);
}

#[tokio::test]
async fn at_end_mode_dumps_on_finish() {
    let fixture = Fixture::with_dumps(DiskWriteMode::AtEnd, CaptureFilters::default());
    fixture.sink.store(received("a", "x", 1)).await.unwrap();
    fixture.sink.store(received("b", "y", 2)).await.unwrap();
    let before_finish = file_names(&fixture.root.path().join("inbound"));

    let outcome = fixture.sink.finish(|_| {}).await.unwrap();

    assert!(before_finish.is_empty());
    assert_eq!(outcome.exported, 2);
    assert_eq!(
        file_names(&fixture.root.path().join("inbound")),
        [
            "2026-07-02T12-30-01.000--1.txt",
            "2026-07-02T12-30-02.000--2.txt"
        ]
    );
}

#[tokio::test]
async fn an_immediate_dump_that_cannot_be_written_fails_the_store_and_keeps_the_message() {
    let fixture = Fixture::with_dumps(DiskWriteMode::Immediate, CaptureFilters::default());
    std::fs::write(fixture.root.path().join("inbound"), "a file, not a folder").unwrap();

    let error = fixture.sink.store(received("t", "x", 1)).await.unwrap_err();

    assert!(
        format!("{error:#}").contains("Failed to write the message file"),
        "{error:#}"
    );
    assert_eq!(fixture.stored_sequences(), [1]);
}

fn batch(count: i64) -> Vec<ReceivedMessage> {
    (1..=count)
        .map(|index| received("t", &format!("body {index}"), index))
        .collect()
}

fn sequences(messages: &[MqttMessage]) -> Vec<i64> {
    messages.iter().map(|message| message.sequence).collect()
}

/// The dump of the message with this sequence in a [`batch`].
fn dump_of(fixture: &Fixture, sequence: i64) -> PathBuf {
    fixture
        .root
        .path()
        .join("inbound")
        .join("2026-07-02")
        .join(format!("2026-07-02T12-30-0{sequence}.000--{sequence}.txt"))
}

#[tokio::test]
async fn a_batch_is_one_archive_transaction_and_keeps_its_order() {
    let logs = LogCapture::start();
    let fixture = Fixture::new();

    let (stored, error) = fixture.sink.store_all(batch(5)).await;

    assert!(error.is_none(), "{error:?}");
    assert_eq!(sequences(&stored), [1, 2, 3, 4, 5]);
    let bodies: Vec<&str> = stored.iter().map(|message| message.body.as_str()).collect();
    assert_eq!(bodies, ["body 1", "body 2", "body 3", "body 4", "body 5"]);
    assert_eq!(fixture.stored_sequences(), [1, 2, 3, 4, 5]);
    assert_eq!(fixture.last_sequence().as_deref(), Some("5"));
    assert_eq!(logs.at("TRACE", "Committed an archive batch").len(), 1);
}

#[tokio::test]
async fn a_refusal_inside_a_batch_keeps_the_messages_before_it() {
    let fixture = Fixture::new();
    raw::write_raw_record(fixture.archive(), ("t", 3), b"not a message").unwrap();

    let (stored, error) = fixture.sink.store_all(batch(5)).await;

    assert_eq!(sequences(&stored), [1, 2]);
    let error = error.unwrap();
    assert!(
        error.to_string().contains("could not be decoded"),
        "{error:#}"
    );
    assert_eq!(fixture.archive().get(("t", 2)).unwrap().unwrap(), stored[1]);
    assert_eq!(fixture.last_sequence().as_deref(), Some("2"));
    assert_eq!(fixture.archive().write_failure(), None);
}

#[tokio::test]
async fn a_storage_failure_stores_nothing_of_the_batch() {
    let (archive, failing) = failing_archive::<MqttMessage>(&MQTT_ARCHIVE).unwrap();
    let sink = ArchiveSink::new(archive.clone(), no_dumps(), CaptureFilters::default());
    failing.store(true, Ordering::SeqCst);

    let (stored, error) = sink.store_all(batch(3)).await;
    failing.store(false, Ordering::SeqCst);

    assert!(stored.is_empty(), "{stored:?}");
    let error = error.unwrap();
    assert!(
        error.to_string().contains("simulated disk failure"),
        "{error:#}"
    );
    assert_eq!(archive.get(("t", 1)).unwrap(), None);
    assert_eq!(last_sequence(&archive), None);
}

#[rstest::rstest]
#[case::immediate(DiskWriteMode::Immediate)]
#[case::at_end(DiskWriteMode::AtEnd)]
#[tokio::test]
async fn every_message_of_a_batch_gets_its_dump(#[case] mode: DiskWriteMode) {
    let fixture = Fixture::with_dumps(mode, CaptureFilters::default());

    let (_, error) = fixture.sink.store_all(batch(4)).await;
    fixture.sink.finish(|_| {}).await.unwrap();

    assert!(error.is_none(), "{error:?}");
    for sequence in 1..=4 {
        let dumped = std::fs::read_to_string(dump_of(&fixture, sequence)).unwrap();
        assert_eq!(dumped, format!("body {sequence}"));
    }
}

#[tokio::test]
async fn a_dump_that_fails_inside_a_batch_is_the_error_and_the_later_ones_are_written() {
    let fixture = Fixture::with_dumps(DiskWriteMode::Immediate, CaptureFilters::default());
    std::fs::create_dir_all(dump_of(&fixture, 2)).unwrap();

    let (stored, error) = fixture.sink.store_all(batch(4)).await;

    assert_eq!(sequences(&stored), [1, 2, 3, 4]);
    let error = format!("{:#}", error.unwrap());
    assert!(
        error.contains("Failed to write the message file") && error.contains("--2.txt"),
        "{error}"
    );
    assert_eq!(fixture.stored_sequences(), [1, 2, 3, 4]);
    for sequence in [1, 3, 4] {
        assert!(dump_of(&fixture, sequence).is_file(), "{sequence}");
    }
}

#[tokio::test]
async fn a_refusal_is_the_error_of_a_batch_and_a_failed_dump_beside_it_is_logged() {
    let logs = LogCapture::start();
    let fixture = Fixture::with_dumps(DiskWriteMode::Immediate, CaptureFilters::default());
    std::fs::create_dir_all(dump_of(&fixture, 1)).unwrap();
    raw::write_raw_record(fixture.archive(), ("t", 3), b"not a message").unwrap();

    let (stored, error) = fixture.sink.store_all(batch(4)).await;

    assert_eq!(sequences(&stored), [1, 2]);
    let error = error.unwrap();
    assert!(
        error.to_string().contains("could not be decoded"),
        "{error:#}"
    );
    let failed = logs.at("WARN", "Failed to write the message file");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(failed[0].contains("--1.txt"), "{failed:?}");
}

#[rstest::rstest]
#[case::climbing("../../etc/x".to_owned())]
#[case::levels("a/b/c".to_owned())]
#[case::long("t".repeat(1000))]
#[tokio::test]
async fn an_exported_file_is_named_by_time_and_sequence_whatever_the_topic(#[case] topic: String) {
    let fixture = Fixture::new();
    fixture.sink.store(received(&topic, "x", 1)).await.unwrap();
    let export_folder = fixture.root.path().join("exports");
    let options = ExportOptions {
        format: ExportFormat::Json,
        include_metadata: true,
        condense_output: false,
        use_local_time: false,
        export_folder: export_folder.clone(),
        skip_already_exported: false,
    };

    let outcome = fixture
        .archive()
        .export(
            &SearchQuery::default(),
            &|_| true,
            &options,
            &MqttLayout,
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();

    assert_eq!(outcome.exported, 1);
    assert_eq!(
        file_names(&export_folder),
        ["2026-07-02-T-12-30-01-000000000-1.json"]
    );
    assert!(
        export_folder
            .join("2026-07")
            .join("02")
            .join("2026-07-02-T-12-30-01-000000000-1.json")
            .is_file()
    );
}

#[tokio::test]
async fn a_topic_search_with_a_time_window_and_a_keyword_pages_over_each_match_once() {
    let fixture = Fixture::new();
    for (topic, body, seconds) in [
        ("sensors/a/temp", "keep 1", 1),
        ("sensors/a/temp", "keep 2", 2),
        ("other/x", "keep 3", 3),
        ("sensors/b/temp", "drop 4", 4),
        ("sensors/b/temp", "keep 5", 5),
        ("sensors/c/temp", "keep 6", 6),
        ("sensors/c/temp", "keep 7", 9),
    ] {
        fixture
            .sink
            .store(received(topic, body, seconds))
            .await
            .unwrap();
    }
    let predicate = topic_predicate(TopicFilter::parse("sensors/+/temp").unwrap());
    let mut query = SearchQuery {
        filters: CaptureFilters {
            time: Some(TimeFilter::Between {
                start: at(2),
                end: at(6),
            }),
            text: Some(TextFilter::Contains(vec!["keep".to_owned()])),
        },
        limit: NonZeroUsize::new(2),
        after: None,
    };

    let first = fixture.archive().search(&query, &*predicate).unwrap();
    query.after = first.next.clone();
    let second = fixture.archive().search(&query, &*predicate).unwrap();

    let sequences = |items: &[MqttMessage]| -> Vec<i64> {
        items.iter().map(|message| message.sequence).collect()
    };
    assert_eq!(sequences(&first.items), [2, 5]);
    assert_eq!(sequences(&second.items), [6]);
    assert_eq!(second.next, None);
}
