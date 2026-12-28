use super::*;
use crate::read::test_support::captured;
use common_capture_store::export::ExportFormat;
use eh_core::connection::EventHubIdentity;
use eh_core::engine::{Checkpoint, MessageSink};
use eh_persistence::store::test_support::{failing_store, store_with_dead_writer};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tempfile::TempDir;

const REFUSAL_TAIL: &str =
    "It reopens once the running session, export, or search ends; then Connect again.";

async fn store_one(store: &MessageStore, sequence: i64) -> anyhow::Result<()> {
    let message = captured("0", sequence, "body");
    let checkpoint = Checkpoint {
        partition_id: message.key.partition_id.clone(),
        sequence_number: sequence,
        offset: message.offset.clone(),
        enqueued_time: message.enqueued_time,
        updated_at: message.processed_at,
    };
    store.store(&message, &checkpoint, true).await.map(drop)
}

async fn bind_and_store_one(store: &MessageStore) -> anyhow::Result<()> {
    store
        .bind(&EventHubIdentity {
            fully_qualified_namespace: "orders.servicebus.windows.net".to_owned(),
            event_hub_name: "orders".to_owned(),
            created_on: None,
        })
        .await?;
    store_one(store, 2).await
}

/// A slot on `folder` holding an archive whose first batch failed.
async fn slot_after_a_failed_batch(folder: &DataPaths) -> StoreSlot {
    let (failed, failing) = failing_store().await.unwrap();
    failing.store(true, Ordering::SeqCst);
    store_one(&failed, 1).await.unwrap_err();
    let slot = new_slot(folder.clone());
    slot.seat(EhArchive(failed)).await;
    slot
}

struct Folders {
    _root: TempDir,
    a: DataPaths,
    b: DataPaths,
}

fn folders() -> Folders {
    let root = tempfile::tempdir().unwrap();
    let a = DataPaths::new(root.path().join("a"));
    let b = DataPaths::new(root.path().join("b"));
    Folders { _root: root, a, b }
}

#[tokio::test]
async fn two_concurrent_acquires_of_one_folder_share_one_open() {
    let f = folders();
    let slot = Arc::new(new_slot(f.a.clone()));

    let (first, second) = tokio::join!(slot.acquire(&f.a), slot.acquire(&f.a));

    assert!(first.is_ok(), "{:?}", first.err());
    assert!(second.is_ok(), "{:?}", second.err());
}

#[tokio::test]
async fn acquire_after_a_folder_change_swaps_to_the_new_folder() {
    let f = folders();
    let slot = new_slot(f.a.clone());
    drop(slot.acquire(&f.a).await.unwrap());

    slot.set_folder(f.b.clone());
    let opened = slot.acquire(&f.b).await;

    assert!(opened.is_ok(), "{:?}", opened.err());
    assert!(MessageStore::open(&f.a).is_ok());
}

#[tokio::test]
async fn a_swap_with_a_live_clone_still_opens_the_new_folder() {
    let f = folders();
    let slot = new_slot(f.a.clone());
    let kept = slot.acquire(&f.a).await.unwrap();

    slot.set_folder(f.b.clone());
    let opened = slot.acquire(&f.b).await;

    assert!(opened.is_ok(), "{:?}", opened.err());
    assert!(
        MessageStore::open(&f.a).is_err(),
        "the live clone still holds a"
    );
    drop(kept);
}

#[tokio::test]
async fn an_open_failure_leaves_the_slot_unopened_with_the_store_text() {
    let f = folders();
    std::fs::create_dir_all(f.a.base()).unwrap();
    let stray = f.a.base().join("notes.txt");
    std::fs::write(&stray, "someone else's file").unwrap();
    let slot = new_slot(f.a.clone());

    let error = slot.acquire(&f.a).await.err().unwrap();
    std::fs::remove_file(&stray).unwrap();
    let opened = slot.acquire(&f.a).await;

    assert!(
        format!("{error:#}").contains("is not an eh data folder"),
        "{error:#}"
    );
    assert!(opened.is_ok(), "{:?}", opened.err());
}

#[tokio::test]
async fn acquire_after_close_for_quit_is_refused() {
    let f = folders();
    let slot = new_slot(f.a.clone());
    drop(slot.acquire(&f.a).await.unwrap());

    slot.close_for_quit().await;
    let error = slot.acquire(&f.a).await.err().unwrap();

    assert_eq!(error.to_string(), "eh-gui is quitting");
    assert!(MessageStore::open(&f.a).is_ok());
}

#[tokio::test]
async fn a_session_after_a_failed_batch_gets_an_archive_that_takes_writes() {
    let f = folders();
    let slot = slot_after_a_failed_batch(&f.a).await;

    let store = slot.acquire_for_session(&f.a).await.unwrap().0;

    assert_eq!(store.write_failure(), None);
    bind_and_store_one(&store).await.unwrap();
}

#[tokio::test]
async fn a_session_after_a_writer_panic_gets_an_archive_that_takes_writes() {
    let f = folders();
    let dead = store_with_dead_writer(&f.a).unwrap();
    store_one(&dead, 1).await.unwrap_err();
    let slot = new_slot(f.a.clone());
    slot.seat(EhArchive(dead)).await;

    let store = slot.acquire_for_session(&f.a).await.unwrap().0;

    assert_eq!(store.write_failure(), None);
    bind_and_store_one(&store).await.unwrap();
}

#[tokio::test]
async fn a_session_is_refused_while_another_handle_to_the_failed_archive_is_alive() {
    let f = folders();
    let slot = slot_after_a_failed_batch(&f.a).await;
    let kept = slot.acquire(&f.a).await.unwrap();

    let error = slot.acquire_for_session(&f.a).await.err().unwrap();
    let still_seated = slot.acquire(&f.a).await.unwrap();

    let text = error.to_string();
    assert!(
        text.starts_with("Writing to the archive failed earlier ("),
        "{text}"
    );
    assert!(text.contains("simulated disk failure"), "{text}");
    assert!(text.ends_with(REFUSAL_TAIL), "{text}");
    assert!(still_seated.write_failure().is_some());
    drop(kept);
}

#[tokio::test]
async fn a_refused_session_gets_a_working_archive_once_the_other_handle_drops() {
    let f = folders();
    let slot = slot_after_a_failed_batch(&f.a).await;
    let kept = slot.acquire(&f.a).await.unwrap();
    slot.acquire_for_session(&f.a).await.err().unwrap();
    drop(kept);

    let store = slot.acquire_for_session(&f.a).await.unwrap().0;

    bind_and_store_one(&store).await.unwrap();
}

#[tokio::test]
async fn a_reader_still_gets_the_archive_whose_writer_failed() {
    let f = folders();
    let slot = slot_after_a_failed_batch(&f.a).await;

    let store = slot.acquire(&f.a).await.unwrap();

    assert!(
        store
            .write_failure()
            .unwrap()
            .contains("simulated disk failure")
    );
    assert!(!f.a.base().exists());
}

/// eh's archive under `folder` holding messages 1 to 3.
async fn archive_of_three(folder: &DataPaths) -> EhArchive {
    let store = MessageStore::open(folder).unwrap();
    bind_and_store_one(&store).await.unwrap();
    store_one(&store, 1).await.unwrap();
    store_one(&store, 3).await.unwrap();
    EhArchive(store)
}

fn is_odd(message: &CapturedMessage) -> bool {
    message.key.sequence_number % 2 == 1
}

#[tokio::test]
async fn a_search_returns_the_messages_that_pass_the_apps_condition() {
    let f = folders();
    let archive = archive_of_three(&f.a).await;

    let page = archive.search(&SearchQuery::default(), &is_odd).unwrap();

    let mut found: Vec<i64> = page
        .items
        .iter()
        .map(|message| message.key.sequence_number)
        .collect();
    found.sort_unstable();
    assert_eq!(found, [1, 3]);
}

/// Options that write one text file per message into `folder`.
fn into_folder(folder: &DataPaths) -> ExportOptions {
    ExportOptions {
        format: ExportFormat::Txt,
        include_metadata: true,
        condense_output: false,
        use_local_time: false,
        export_folder: folder.base().to_owned(),
        skip_already_exported: false,
    }
}

#[tokio::test]
async fn an_export_stops_once_its_cancel_flag_is_raised() {
    let f = folders();
    let archive = archive_of_three(&f.a).await;
    let cancel = AtomicBool::new(false);

    let outcome = archive
        .export(
            &SearchQuery::default(),
            &|_| true,
            &into_folder(&f.b),
            &mut |_| cancel.store(true, Ordering::Release),
            &cancel,
        )
        .unwrap();

    assert_eq!((outcome.exported, outcome.cancelled), (1, true));
}

#[tokio::test]
async fn an_export_writes_the_messages_that_pass_the_apps_condition() {
    let f = folders();
    let archive = archive_of_three(&f.a).await;
    let mut last_counts = None;

    let outcome = archive
        .export(
            &SearchQuery::default(),
            &is_odd,
            &into_folder(&f.b),
            &mut |counts| last_counts = Some(counts.clone()),
            &AtomicBool::new(false),
        )
        .unwrap();

    assert_eq!(outcome.exported, 2);
    assert_eq!(last_counts, Some(outcome));
}

#[tokio::test]
async fn a_session_on_a_healthy_archive_shares_the_open_handle() {
    let f = folders();
    let slot = new_slot(f.a.clone());
    let reader = slot.acquire(&f.a).await.unwrap();

    let store = slot.acquire_for_session(&f.a).await.unwrap().0;

    bind_and_store_one(&store).await.unwrap();
    assert!(!reader.is_last_handle());
}
