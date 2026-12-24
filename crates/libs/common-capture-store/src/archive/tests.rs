use super::*;
use crate::test_record::{OTHER_SPEC, TEST_SPEC, TestRecord, new_archive, record};
use crate::test_support::raw::{self, BatchWrite};
use crate::test_support::{archive_with_dead_writer, failing_archive};
use common_capture::record::StoreOutcome;
use redb::ReadableTable;
use std::sync::atomic::Ordering;
use std::time::Duration;

const COUNTER_KEY: &str = "counter";

async fn insert(
    archive: &Archive<TestRecord>,
    record: &TestRecord,
    dedup: bool,
) -> anyhow::Result<StoreOutcome> {
    let record = record.clone();
    archive.write(move |txn| txn.insert(&record, dedup)).await
}

fn time_index(archive: &Archive<TestRecord>) -> Vec<(i64, String, i64)> {
    let read = raw::begin_read(archive).unwrap();
    let by_time = read.open_table(raw::BY_TIME).unwrap();
    by_time
        .iter()
        .unwrap()
        .map(|entry| {
            let (key, _) = entry.unwrap();
            let (time, source, number) = key.value();
            (time, source.to_owned(), number)
        })
        .collect()
}

fn stored_bytes(archive: &Archive<TestRecord>, key: (&str, i64)) -> Option<Vec<u8>> {
    let read = raw::begin_read(archive).unwrap();
    let messages = read.open_table(raw::MESSAGES).unwrap();
    messages
        .get(key)
        .unwrap()
        .map(|guard| guard.value().to_vec())
}

/// Inserts a record under the next number of the counter kept in `meta`, and
/// answers that number. A counter that does not parse is a refusal.
fn insert_under_the_next_number(
    txn: &mut ArchiveTxn<'_, TestRecord>,
) -> anyhow::Result<Applied<i64>> {
    let stored = txn.meta(COUNTER_KEY)?;
    let current = match stored.as_deref().map(str::parse::<i64>) {
        None => 0,
        Some(Ok(current)) => current,
        Some(Err(_)) => {
            return Ok(Applied::Refused(anyhow::anyhow!(
                "The stored counter is not a number"
            )));
        }
    };
    let next = current + 1;
    txn.put(&record("s", next, "counted"), None)?;
    txn.set_meta(COUNTER_KEY, &next.to_string())?;
    Ok(Applied::Done(next))
}

#[tokio::test]
async fn a_written_record_reads_back_and_survives_a_reopen() {
    let (_root, paths, archive) = new_archive();
    let written = record("s", 1, "body");

    insert(&archive, &written, true).await.unwrap();
    let read_back = archive.get(("s", 1)).unwrap();
    archive.close().await.unwrap();
    let reopened: Archive<TestRecord> = Archive::open(&paths, &TEST_SPEC).unwrap();

    assert_eq!(read_back, Some(written.clone()));
    assert_eq!(reopened.get(("s", 1)).unwrap(), Some(written));
}

#[tokio::test]
async fn insert_with_dedup_keeps_the_first_record() {
    let (_root, _paths, archive) = new_archive();
    let first = record("s", 1, "first");
    insert(&archive, &first, true).await.unwrap();

    let outcome = insert(&archive, &record("s", 1, "second"), true)
        .await
        .unwrap();

    assert!(!outcome.newly_stored);
    assert_eq!(archive.get(("s", 1)).unwrap(), Some(first));
}

#[tokio::test]
async fn put_over_a_record_with_another_time_moves_its_index_entry() {
    let (_root, _paths, archive) = new_archive();
    let first = record("s", 1, "x");
    let mut later = first.clone();
    later.time = Some(crate::test_record::instant(13, 0, 0));
    insert(&archive, &first, false).await.unwrap();

    insert(&archive, &later, false).await.unwrap();

    assert_eq!(
        time_index(&archive),
        vec![(raw::time_key(&later), "s".to_owned(), 1)]
    );
}

#[tokio::test]
async fn a_value_that_does_not_decode_is_refused_and_kept() {
    let (_root, _paths, archive) = new_archive();
    raw::write_raw_record(&archive, ("s", 1), b"not json").unwrap();

    let error = insert(&archive, &record("s", 1, "x"), false)
        .await
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        "The archived message at source s, number 1 could not be decoded"
    );
    assert_eq!(stored_bytes(&archive, ("s", 1)), Some(b"not json".to_vec()));
    assert_eq!(archive.write_failure(), None);
}

#[tokio::test]
async fn a_refused_write_does_not_fail_its_batch() {
    let (_root, _paths, archive) = new_archive();
    let first = record("s", 1, "x");
    let last = record("s", 3, "x");

    let (before, refused, after) = tokio::join!(
        insert(&archive, &first, true),
        archive.write(|_| Ok(Applied::<()>::Refused(anyhow::anyhow!("not this one")))),
        insert(&archive, &last, true),
    );

    assert!(before.unwrap().newly_stored);
    assert_eq!(refused.unwrap_err().to_string(), "not this one");
    assert!(after.unwrap().newly_stored);
    assert_eq!(archive.get(("s", 3)).unwrap(), Some(last));
    assert_eq!(archive.write_failure(), None);
}

#[tokio::test]
async fn a_storage_failure_fails_the_batch_and_every_later_one() {
    let (archive, failing) = failing_archive::<TestRecord>(&TEST_SPEC).unwrap();
    failing.store(true, Ordering::SeqCst);

    let first = insert(&archive, &record("s", 1, "x"), true)
        .await
        .unwrap_err()
        .to_string();
    let later = insert(&archive, &record("s", 2, "x"), true)
        .await
        .unwrap_err()
        .to_string();

    let cause = archive.write_failure().unwrap();
    assert!(
        first.starts_with("Writing to the archive 'memory-archive' failed: "),
        "{first}"
    );
    assert!(first.ends_with(&cause), "{first} / {cause}");
    assert_eq!(
        later,
        format!("Writing to the archive 'memory-archive' failed earlier: {cause}")
    );
}

#[tokio::test]
async fn a_panicking_closure_answers_its_batch_and_stops_the_writer() {
    let (_root, _paths, archive) = new_archive();

    let answer = archive
        .write(|_| -> anyhow::Result<Applied<()>> { panic!("bug") })
        .await
        .unwrap_err()
        .to_string();
    let later = insert(&archive, &record("s", 1, "x"), true)
        .await
        .unwrap_err()
        .to_string();

    assert!(answer.ends_with("stopped: bug"), "{answer}");
    assert_eq!(archive.write_failure().as_deref(), Some("bug"));
    assert!(later.ends_with("stopped: bug"), "{later}");
}

#[tokio::test]
async fn every_queued_write_is_answered_when_the_writer_is_dead() {
    let root = tempfile::tempdir().unwrap();
    let paths = DataPaths::new(root.path().join("data"));
    let archive: Archive<TestRecord> = archive_with_dead_writer(&paths, &TEST_SPEC).unwrap();
    let (one, two, three) = (
        record("s", 1, "x"),
        record("s", 2, "x"),
        record("s", 3, "x"),
    );

    let answers = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(
            insert(&archive, &one, true),
            insert(&archive, &two, true),
            insert(&archive, &three, true),
        )
    })
    .await
    .unwrap();

    for answer in [answers.0, answers.1, answers.2] {
        let error = answer.unwrap_err().to_string();
        assert!(error.contains("simulated writer bug"), "{error}");
    }
}

#[tokio::test]
async fn a_tool_table_with_a_reserved_name_fails_loudly() {
    let (_root, _paths, archive) = new_archive();

    let error = archive
        .write(|txn| {
            txn.transaction().open_table(raw::MESSAGES)?;
            Ok(Applied::Done(()))
        })
        .await
        .unwrap_err()
        .to_string();

    assert!(
        error.contains("Table 'messages' already opened at"),
        "{error}"
    );
    assert!(archive.write_failure().is_some());
}

#[tokio::test]
async fn meta_written_in_a_batch_is_seen_by_the_next_write_in_it() {
    let (_root, _paths, archive) = new_archive();
    let writes: Vec<BatchWrite<TestRecord, Option<String>>> = vec![
        Box::new(|txn| {
            txn.set_meta("note", "from the first write")?;
            Ok(Applied::Done(None))
        }),
        Box::new(|txn| Ok(Applied::Done(txn.meta("note")?))),
    ];

    let answers = raw::write_in_one_batch(&archive, writes).unwrap();

    let seen: Vec<Option<String>> = answers.into_iter().map(Result::unwrap).collect();
    assert_eq!(seen, vec![None, Some("from the first write".to_owned())]);
}

#[tokio::test]
async fn a_counter_kept_in_meta_never_repeats_across_one_batch() {
    let (_root, _paths, archive) = new_archive();

    let writes: Vec<_> = (0..10)
        .map(|_| {
            let archive = archive.clone();
            tokio::spawn(async move { archive.write(insert_under_the_next_number).await })
        })
        .collect();
    let mut numbers = Vec::new();
    for write in writes {
        numbers.push(write.await.unwrap().unwrap());
    }

    numbers.sort_unstable();
    assert_eq!(numbers, (1..=10).collect::<Vec<i64>>());
    assert_eq!(
        archive.read(|view| view.meta(COUNTER_KEY)).unwrap(),
        Some("10".to_owned())
    );
}

#[tokio::test]
async fn a_closure_that_refuses_on_bad_data_leaves_the_writer_writing() {
    let (_root, _paths, archive) = new_archive();
    archive
        .write(|txn| {
            txn.set_meta(COUNTER_KEY, "ten")?;
            Ok(Applied::Done(()))
        })
        .await
        .unwrap();

    let refused = archive
        .write(insert_under_the_next_number)
        .await
        .unwrap_err();
    let next = insert(&archive, &record("s", 1, "x"), true).await.unwrap();

    assert_eq!(refused.to_string(), "The stored counter is not a number");
    assert_eq!(archive.write_failure(), None);
    assert!(next.newly_stored);
}

#[tokio::test]
async fn two_tools_in_one_data_folder_keep_their_own_files() {
    let root = tempfile::tempdir().unwrap();
    let paths = DataPaths::new(root.path().join("data"));
    let ours: Archive<TestRecord> = Archive::open(&paths, &TEST_SPEC).unwrap();
    let theirs: Archive<TestRecord> = Archive::open(&paths, &OTHER_SPEC).unwrap();

    insert(&ours, &record("s", 1, "ours"), true).await.unwrap();

    assert_eq!(ours.path(), paths.base().join("t-archive.redb"));
    assert_eq!(theirs.path(), paths.base().join("u-archive.redb"));
    assert!(ours.path().is_file());
    assert!(theirs.path().is_file());
    assert_eq!(theirs.get(("s", 1)).unwrap(), None);
    assert_eq!(
        paths.secrets_db(&TEST_SPEC.tool),
        paths.base().join("t-secrets.redb")
    );
    assert_eq!(
        paths.secrets_db(&OTHER_SPEC.tool),
        paths.base().join("u-secrets.redb")
    );
}

#[tokio::test]
async fn the_in_use_message_names_the_tools_binaries() {
    let (_root, paths, _archive) = new_archive();

    let error = Archive::<TestRecord>::open(&paths, &TEST_SPEC)
        .err()
        .unwrap()
        .to_string();

    assert!(
        error.contains("in use by another t or t-gui (an t-gui may"),
        "{error}"
    );
}
