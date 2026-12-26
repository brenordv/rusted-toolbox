use super::*;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use tempfile::TempDir;

const APP: &str = "tool-gui";
/// The file a [`FakeStore`] keeps locked while a handle to it lives.
const ARCHIVE: &str = "archive.lock";
/// One line per open and per close of the folder's archive.
const HISTORY: &str = "history.txt";
/// A folder that holds this file refuses to open.
const STRAY: &str = "notes.txt";

/// An archive that is one locked file: a second open of its folder fails while a handle lives,
/// as a real one does.
#[derive(Clone)]
struct FakeStore(Arc<Opened>);

struct Opened {
    _locked: File,
    folder: PathBuf,
    failure: Option<String>,
}

fn record(folder: &std::path::Path, what: &str) {
    let mut history = OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(HISTORY))
        .unwrap();
    writeln!(history, "{what}").unwrap();
}

fn history(paths: &DataPaths) -> Vec<String> {
    std::fs::read_to_string(paths.base().join(HISTORY))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

impl FakeStore {
    fn open_with(paths: &DataPaths, failure: Option<&str>) -> anyhow::Result<Self> {
        let folder = paths.base().to_path_buf();
        if folder.join(STRAY).exists() {
            anyhow::bail!("'{}' is not a tool data folder", folder.display());
        }
        std::fs::create_dir_all(&folder)?;
        let locked = File::create(folder.join(ARCHIVE))?;
        locked.try_lock().context("the archive is already open")?;
        record(&folder, "open");
        Ok(Self(Arc::new(Opened {
            _locked: locked,
            folder,
            failure: failure.map(str::to_owned),
        })))
    }
}

impl SlotStore for FakeStore {
    fn open(paths: &DataPaths) -> anyhow::Result<Self> {
        Self::open_with(paths, None)
    }

    fn write_failure(&self) -> Option<String> {
        self.0.failure.clone()
    }

    fn is_last_handle(&self) -> bool {
        Arc::strong_count(&self.0) == 1
    }

    async fn close(self) -> anyhow::Result<()> {
        let opened = Arc::try_unwrap(self.0)
            .map_err(|_| anyhow::anyhow!("other handles to the archive are open"))?;
        record(&opened.folder, "close");
        match opened.failure {
            Some(cause) => Err(anyhow::anyhow!("the writer had failed: {cause}")),
            None => Ok(()),
        }
    }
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

fn slot_on(folder: &DataPaths) -> StoreSlot<FakeStore> {
    StoreSlot::new(folder.clone(), APP)
}

fn is_unopened(slot: &StoreSlot<FakeStore>) -> bool {
    matches!(*slot.state.try_lock().unwrap(), SlotState::Unopened)
}

fn is_closed(slot: &StoreSlot<FakeStore>) -> bool {
    matches!(*slot.state.try_lock().unwrap(), SlotState::Closed)
}

#[tokio::test]
async fn concurrent_acquires_of_one_folder_open_it_once() {
    let f = folders();
    let slot = slot_on(&f.a);

    let (first, second) = tokio::join!(slot.acquire(&f.a), slot.acquire(&f.a));

    assert!(first.is_ok(), "{:?}", first.err());
    assert!(second.is_ok(), "{:?}", second.err());
    assert_eq!(history(&f.a), ["open"]);
}

#[tokio::test]
async fn a_swap_closes_the_old_archive_once_and_opens_the_new_one_once() {
    let f = folders();
    let slot = slot_on(&f.a);
    drop(slot.acquire(&f.a).await.unwrap());

    slot.set_folder(f.b.clone());
    let opened = slot.acquire(&f.b).await;

    assert!(opened.is_ok(), "{:?}", opened.err());
    assert_eq!(history(&f.a), ["open", "close"]);
    assert_eq!(history(&f.b), ["open"]);
}

#[tokio::test]
async fn release_stale_after_a_folder_change_closes_the_old_archive() {
    let f = folders();
    let slot = slot_on(&f.a);
    drop(slot.acquire(&f.a).await.unwrap());

    slot.set_folder(f.b.clone());
    slot.release_stale().await;

    assert!(FakeStore::open(&f.a).is_ok());
    assert!(is_unopened(&slot));
    assert!(slot.acquire(&f.b).await.is_ok());
}

#[tokio::test]
async fn release_stale_on_the_current_folder_keeps_the_archive_open() {
    let f = folders();
    let slot = slot_on(&f.a);
    drop(slot.acquire(&f.a).await.unwrap());

    slot.release_stale().await;

    assert_eq!(history(&f.a), ["open"]);
    assert!(!is_unopened(&slot));
}

#[tokio::test]
async fn a_request_for_a_previous_folder_is_refused_and_changes_nothing() {
    let f = folders();
    let slot = slot_on(&f.a);
    slot.set_folder(f.b.clone());

    let error = slot.acquire(&f.a).await.err().unwrap();

    assert!(
        error.to_string().contains("The data folder changed"),
        "{error:#}"
    );
    assert!(is_unopened(&slot));
    assert!(!f.a.base().exists());
}

#[tokio::test]
async fn an_open_failure_leaves_the_slot_unopened_with_the_store_text() {
    let f = folders();
    std::fs::create_dir_all(f.a.base()).unwrap();
    std::fs::write(f.a.base().join(STRAY), "someone else's file").unwrap();
    let slot = slot_on(&f.a);

    let error = slot.acquire(&f.a).await.err().unwrap();

    assert!(
        format!("{error:#}").contains("is not a tool data folder"),
        "{error:#}"
    );
    assert!(is_unopened(&slot));
}

#[tokio::test]
async fn acquire_after_close_for_quit_is_refused_with_the_app_name() {
    let f = folders();
    let slot = slot_on(&f.a);
    drop(slot.acquire(&f.a).await.unwrap());

    slot.close_for_quit().await;
    let error = slot.acquire(&f.a).await.err().unwrap();

    assert_eq!(error.to_string(), "tool-gui is quitting");
    assert_eq!(history(&f.a), ["open", "close"]);
}

#[tokio::test]
async fn close_for_quit_with_a_live_clone_still_closes_the_slot() {
    let f = folders();
    let slot = slot_on(&f.a);
    let kept = slot.acquire(&f.a).await.unwrap();

    slot.close_for_quit().await;

    assert!(is_closed(&slot));
    assert!(
        FakeStore::open(&f.a).is_err(),
        "the live clone still holds a"
    );
    drop(kept);
    assert!(FakeStore::open(&f.a).is_ok());
}

#[tokio::test]
async fn close_for_quit_on_an_unopened_slot_closes_it() {
    let f = folders();
    let slot = slot_on(&f.a);

    slot.close_for_quit().await;

    assert!(is_closed(&slot));
}

#[tokio::test]
async fn release_stale_after_close_for_quit_does_nothing() {
    let f = folders();
    let slot = slot_on(&f.a);
    slot.close_for_quit().await;
    slot.set_folder(f.b.clone());

    slot.release_stale().await;

    assert!(is_closed(&slot));
}

#[tokio::test]
async fn a_request_queued_before_a_folder_change_is_refused() {
    let f = folders();
    let slot = Arc::new(slot_on(&f.a));
    let held = slot.state.lock().await;
    let queued = tokio::spawn({
        let slot = Arc::clone(&slot);
        let a = f.a.clone();
        async move { slot.acquire(&a).await.map(drop) }
    });
    tokio::task::yield_now().await;

    slot.set_folder(f.b.clone());
    drop(held);
    let result = queued.await.unwrap();

    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("The data folder changed")
    );
    assert!(!f.a.base().exists());
}

#[tokio::test]
async fn a_failed_writer_is_reopened_for_a_session_that_holds_the_last_handle() {
    let f = folders();
    let slot = slot_on(&f.a);
    slot.seat(FakeStore::open_with(&f.a, Some("disk full")).unwrap())
        .await;

    let store = slot.acquire_for_session(&f.a).await.unwrap();

    assert_eq!(store.write_failure(), None);
    assert_eq!(history(&f.a), ["open", "close", "open"]);
}

#[tokio::test]
async fn a_failed_writer_with_another_handle_refuses_the_session_and_stays_open() {
    let f = folders();
    let slot = slot_on(&f.a);
    slot.seat(FakeStore::open_with(&f.a, Some("disk full")).unwrap())
        .await;
    let kept = slot.acquire(&f.a).await.unwrap();

    let error = slot.acquire_for_session(&f.a).await.err().unwrap();

    assert_eq!(
        error.to_string(),
        "Writing to the archive failed earlier (disk full). It reopens once the running session, \
         export, or search ends; then Connect again."
    );
    assert_eq!(history(&f.a), ["open"]);
    drop(kept);
    assert!(slot.acquire_for_session(&f.a).await.is_ok());
}

#[tokio::test]
async fn a_session_after_close_for_quit_is_refused_and_the_slot_stays_closed() {
    let f = folders();
    let slot = slot_on(&f.a);
    slot.close_for_quit().await;

    let error = slot.acquire_for_session(&f.a).await.err().unwrap();

    assert_eq!(error.to_string(), "tool-gui is quitting");
    assert!(is_closed(&slot));
}

#[tokio::test]
async fn a_session_for_a_previous_folder_is_refused() {
    let f = folders();
    let slot = slot_on(&f.a);
    slot.set_folder(f.b.clone());

    let error = slot.acquire_for_session(&f.a).await.err().unwrap();

    assert!(
        error.to_string().contains("The data folder changed"),
        "{error:#}"
    );
    assert!(is_unopened(&slot));
}
