use super::*;
use crate::inspector::export_options;
use crate::search::Matcher;
use crate::store_slot::SlotStore;
use crate::test_log::LogCapture;
use crate::test_records::{TestRecord, message};
use common_capture_store::export::ExportFormat;
use rune::{App, AppSpec, Cx, El, col};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::mpsc;
use tokio::time::Instant;

const BOUND: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Ticks;

impl ShellApp for Ticks {
    type Input = DateTime<Utc>;

    fn apply_input(&mut self, _tx: &mut Tx, _input: Self::Input) -> bool {
        false
    }

    fn tick_input(now: DateTime<Utc>) -> Self::Input {
        now
    }
}

fn view(_state: &Ticks, _cx: &mut Cx<Ticks>) -> El {
    col()
}

/// The handle of an app that never runs: what is posted to it stays queued.
fn handle() -> AppHandle<Ticks> {
    App::new(AppSpec::new("ticks", (10.0, 10.0), Ticks::default, view)).handle()
}

#[tokio::test]
async fn a_blocking_tasks_own_result_passes_through() {
    let done = tokio::task::spawn_blocking(|| anyhow::Ok(7)).await;
    let failed =
        tokio::task::spawn_blocking(|| -> anyhow::Result<()> { anyhow::bail!("disk full") }).await;

    let done = blocking_result(done, "Reading stopped unexpectedly");
    let failed = blocking_result(failed, "Reading stopped unexpectedly");

    assert_eq!(done.unwrap(), 7);
    assert_eq!(failed.unwrap_err().to_string(), "disk full");
}

#[tokio::test]
async fn a_blocking_task_that_dies_is_reported_with_what_stopped() {
    let joined = tokio::task::spawn_blocking(|| -> anyhow::Result<()> { panic!("bug") }).await;

    let error = blocking_result(joined, "Reading stopped unexpectedly").unwrap_err();

    assert_eq!(error.to_string(), "Reading stopped unexpectedly");
}

#[tokio::test(start_paused = true)]
async fn a_close_that_never_ends_is_given_up_on_at_the_bound() {
    let logs = LogCapture::start();
    let started = Instant::now();

    let finished = closed_within(
        std::future::pending::<()>(),
        BOUND,
        &DataPaths::new("captures"),
    )
    .await;

    assert!(!finished);
    assert_eq!(started.elapsed(), BOUND);
    let warned = logs.at("WARN", "the archive did not close in time; quitting anyway");
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].contains("folder=captures"), "{warned:?}");
}

#[tokio::test(start_paused = true)]
async fn a_close_that_ends_is_not_waited_for_any_longer() {
    let started = Instant::now();

    let finished = closed_within(std::future::ready(()), BOUND, &DataPaths::new("data")).await;

    assert!(finished);
    assert_eq!(started.elapsed(), Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn the_ticker_runs_its_hook_once_a_second_until_it_breaks() {
    let (seen, mut ticks) = mpsc::unbounded_channel();
    let started = Instant::now();

    spawn_ticker(
        &Handle::current(),
        handle(),
        Box::new(move |_, tick| {
            seen.send((tick, started.elapsed().as_secs())).unwrap();
            if tick == 3 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        }),
    );
    let mut all = Vec::new();
    while let Some(tick) = ticks.recv().await {
        all.push(tick);
    }

    assert_eq!(all, [(1, 0), (2, 1), (3, 2)]);
}

/// A rebuild of generation 1 over one message, under the generation `now` holds.
fn rebuild(now: u64) -> RebuildRequest<TestRecord> {
    RebuildRequest {
        generation: Arc::new(AtomicU64::new(now)),
        current: 1,
        matcher: Matcher::Contains(vec!["bacon".to_owned()]),
        rows: vec![(4, message("0", 4, "bacon"))],
        upto: Some(4),
        follow_up: false,
    }
}

#[tokio::test(start_paused = true)]
async fn a_rebuild_waits_out_the_typing_pause_and_posts_its_matches() {
    static POSTED: Mutex<Vec<Rebuilt>> = Mutex::new(Vec::new());
    fn posted(rebuilt: Rebuilt) -> DateTime<Utc> {
        POSTED.lock().unwrap().push(rebuilt);
        Utc::now()
    }

    spawn_rebuild(&Handle::current(), handle(), rebuild(1), posted);
    tokio::time::sleep(REBUILD_DEBOUNCE / 2).await;
    let early = POSTED.lock().unwrap().len();
    while POSTED.lock().unwrap().is_empty() {
        tokio::time::sleep(REBUILD_DEBOUNCE).await;
    }

    let posted = POSTED.lock().unwrap();
    assert_eq!(early, 0);
    assert_eq!(posted.len(), 1);
    assert_eq!(posted[0].result, Ok(vec![4]));
    assert_eq!((posted[0].generation, posted[0].upto), (1, Some(4)));
}

#[tokio::test(start_paused = true)]
async fn a_rebuild_whose_search_moved_on_posts_nothing() {
    static POSTS: AtomicU64 = AtomicU64::new(0);
    fn posted(_: Rebuilt) -> DateTime<Utc> {
        POSTS.fetch_add(1, Ordering::Relaxed);
        Utc::now()
    }

    spawn_rebuild(&Handle::current(), handle(), rebuild(2), posted);
    tokio::time::sleep(REBUILD_DEBOUNCE * 4).await;

    assert_eq!(POSTS.load(Ordering::Relaxed), 0);
}

/// An archive that lacks every message.
#[derive(Clone)]
struct EmptyArchive;

impl SlotStore for EmptyArchive {
    fn open(_: &DataPaths) -> anyhow::Result<Self> {
        Ok(Self)
    }

    fn write_failure(&self) -> Option<String> {
        None
    }

    fn is_last_handle(&self) -> bool {
        true
    }

    async fn close(self) -> anyhow::Result<()> {
        Ok(())
    }
}

impl ArchiveAccess<TestRecord> for EmptyArchive {
    fn export_one(&self, key: &(String, i64), _: &ExportOptions, _: &Path) -> anyhow::Result<()> {
        anyhow::bail!("No message is stored under {}", key.1)
    }
}

#[tokio::test]
async fn an_export_the_archive_refuses_posts_why_to_its_section() {
    type Posted = (&'static str, InspectorInput<(String, i64)>);
    static POSTED: Mutex<Vec<Posted>> = Mutex::new(Vec::new());
    fn posted(section: &'static str, input: InspectorInput<(String, i64)>) -> DateTime<Utc> {
        POSTED.lock().unwrap().push((section, input));
        Utc::now()
    }
    let paths = DataPaths::new("captures");
    let slot = Arc::new(StoreSlot::<EmptyArchive>::new(paths.clone(), "tool-gui"));
    let destination = PathBuf::from("one.txt");
    let request = ExportOneRequest::<TestRecord, _> {
        section: "read",
        owner: 3,
        key: ("0".to_owned(), 7),
        key_str: "p0-s7".to_owned(),
        options: export_options(ExportFormat::Txt, true, &destination),
        destination,
        paths,
    };

    spawn_export_one(&Handle::current(), handle(), slot, request, posted);
    while POSTED.lock().unwrap().is_empty() {
        tokio::task::yield_now().await;
    }

    let posted = POSTED.lock().unwrap();
    assert!(
        matches!(
            posted.as_slice(),
            [("read", InspectorInput::ExportDone { owner: 3, key, key_str, result: Err(text), .. })]
                if key.1 == 7 && key_str == "p0-s7" && text == "No message is stored under 7"
        ),
        "{posted:?}"
    );
}

#[tokio::test]
async fn an_export_task_that_dies_is_reported_as_a_failure() {
    let joined =
        tokio::task::spawn_blocking(|| -> anyhow::Result<()> { panic!("export bug") }).await;

    let error = export_result(joined).unwrap_err();

    assert!(
        format!("{error:#}").contains("stopped unexpectedly"),
        "{error:#}"
    );
}

#[tokio::test]
async fn a_gate_opens_on_the_start_signal() {
    let (start, started) = oneshot::channel();
    let gate = tokio::spawn(gate(started));
    tokio::task::yield_now().await;
    let early = gate.is_finished();

    start.send(()).unwrap();

    assert!(!early, "the gate opened before the signal");
    gate.await.unwrap();
}

#[tokio::test]
async fn a_gate_whose_signal_never_comes_opens_and_says_so() {
    let logs = LogCapture::start();
    let (start, started) = oneshot::channel::<()>();
    drop(start);

    gate(started).await;

    assert_eq!(
        logs.at("DEBUG", "a session started without its start signal")
            .len(),
        1
    );
}

#[test]
fn reporting_a_session_ready_lets_it_start() {
    let (start, mut started) = oneshot::channel();

    report_ready(&handle(), 4, Utc::now(), start);

    assert_eq!(started.try_recv(), Ok(()));
}

#[test]
fn a_ready_report_with_no_session_waiting_names_the_attempt() {
    let logs = LogCapture::start();
    let (start, started) = oneshot::channel();
    drop(started);

    report_ready(&handle(), 4, Utc::now(), start);

    let noted = logs.at("DEBUG", "no session waited for its start signal");
    assert_eq!(noted.len(), 1, "{noted:?}");
    assert!(noted[0].contains("attempt=4"), "{noted:?}");
}
