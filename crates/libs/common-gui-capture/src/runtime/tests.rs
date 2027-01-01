use super::*;
use crate::archive::test_support::{Asked, FakeArchive, cursor, messages, page};
use crate::archive::{ArchiveContext, ArchiveEffect, ArchiveInput, ArchiveState, PROGRESS_EVERY};
use crate::inspector::{ExportPicks, export_options};
use crate::rules::RulesSpec;
use crate::search::Matcher;
use crate::test_records::{TestRecord, message};
use common_capture_store::export::ExportFormat;
use common_capture_store::search::SearchQuery;
use common_cli::test_log::LogCapture;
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
        std::future::pending::<Result<(), JoinError>>(),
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

    let finished = closed_within(std::future::ready(Ok(())), BOUND, &DataPaths::new("data")).await;

    assert!(finished);
    assert_eq!(started.elapsed(), Duration::ZERO);
}

#[tokio::test]
async fn a_close_that_dies_is_logged_and_is_no_finished_close() {
    async fn dies() {
        panic!("close bug");
    }
    let logs = LogCapture::start();
    let closing = tokio::spawn(dies());

    let finished = closed_within(closing, BOUND, &DataPaths::new("captures")).await;

    assert!(!finished);
    let failed = logs.at("ERROR", "closing the archive stopped unexpectedly");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(
        failed[0].contains("folder=captures") && failed[0].contains("close bug"),
        "{failed:?}"
    );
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

#[tokio::test]
async fn an_export_the_archive_refuses_posts_why_to_its_section() {
    type Posted = (&'static str, InspectorInput<(String, i64)>);
    static POSTED: Mutex<Vec<Posted>> = Mutex::new(Vec::new());
    fn posted(section: &'static str, input: InspectorInput<(String, i64)>) -> DateTime<Utc> {
        POSTED.lock().unwrap().push((section, input));
        Utc::now()
    }
    let paths = DataPaths::new("captures");
    let slot = Arc::new(StoreSlot::<FakeArchive>::new(paths.clone(), "tool-gui"));
    let destination = PathBuf::from("one.csv");
    let picked = ExportPicks {
        format: ExportFormat::Csv,
        metadata: false,
    };
    let request = ExportOneRequest::<TestRecord, _> {
        section: "read",
        owner: 3,
        key: ("0".to_owned(), 7),
        key_str: "p0-s7".to_owned(),
        options: export_options(picked, &destination),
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
            [("read", InspectorInput::ExportDone { owner: 3, key, key_str, picks, result: Err(text), .. })]
                if key.1 == 7
                    && key_str == "p0-s7"
                    && *picks == picked
                    && text == "No message is stored under 7"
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

/// An archive answer posted to [`Ticks`]: a page's sequences, a bulk export's counts so far, or
/// its end.
#[derive(Clone, Debug, PartialEq)]
enum Answer {
    Page {
        generation: u64,
        result: Result<Vec<i64>, String>,
    },
    Progress {
        export: u64,
        counts: ExportOutcome,
    },
    Done {
        export: u64,
        result: Result<ExportOutcome, String>,
    },
}

/// Every answer posted by any test; each test reads those of its own id.
static ANSWERS: Mutex<Vec<Answer>> = Mutex::new(Vec::new());

fn note(answer: Answer) -> DateTime<Utc> {
    ANSWERS.lock().unwrap().push(answer);
    Utc::now()
}

impl ArchiveApp<TestRecord> for Ticks {
    fn page_loaded(
        generation: u64,
        _elapsed_ms: u128,
        result: Result<SearchPage<TestRecord>, String>,
    ) -> Self::Input {
        let result = result.map(|page| page.items.iter().map(|item| item.sequence).collect());
        note(Answer::Page { generation, result })
    }

    fn bulk_progress(export: u64, counts: ExportOutcome) -> Self::Input {
        note(Answer::Progress { export, counts })
    }

    fn bulk_done(
        export: u64,
        _elapsed_ms: u128,
        result: Result<ExportOutcome, String>,
    ) -> Self::Input {
        note(Answer::Done { export, result })
    }
}

/// The answers for id `id`, once `ended` holds for one of them; panics when none arrives.
async fn answers(id: u64, ended: fn(&Answer) -> bool) -> Vec<Answer> {
    let arrived = async {
        loop {
            let own: Vec<Answer> = ANSWERS
                .lock()
                .unwrap()
                .iter()
                .filter(|answer| match answer {
                    Answer::Page { generation, .. } => *generation == id,
                    Answer::Progress { export, .. } | Answer::Done { export, .. } => *export == id,
                })
                .cloned()
                .collect();
            if own.iter().any(ended) {
                return own;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), arrived)
        .await
        .unwrap_or_else(|_| panic!("no answer for id {id}"))
}

/// A slot whose open archive holds `count` records, and that archive.
async fn holding(count: usize) -> (Arc<StoreSlot<FakeArchive>>, FakeArchive) {
    let archive = FakeArchive::of(messages(count));
    let slot = Arc::new(StoreSlot::new(DataPaths::new("captures"), "tool-gui"));
    slot.seat(archive.clone()).await;
    (slot, archive)
}

fn even() -> RecordPredicate<TestRecord> {
    Arc::new(|record| record.sequence % 2 == 0)
}

fn page_request(
    generation: u64,
    also: Option<RecordPredicate<TestRecord>>,
) -> PageRequest<TestRecord> {
    PageRequest {
        generation,
        query: SearchQuery::default(),
        also,
        paths: DataPaths::new("captures"),
    }
}

fn bulk_request(export: u64, also: Option<RecordPredicate<TestRecord>>) -> BulkRequest<TestRecord> {
    BulkRequest {
        export,
        query: SearchQuery::default(),
        also,
        options: export_options(ExportPicks::default(), Path::new("one.txt")),
        cancel: Arc::default(),
        paths: DataPaths::new("captures"),
    }
}

#[tokio::test]
async fn a_searched_page_is_posted_with_its_generation() {
    let (slot, _) = holding(4).await;

    spawn_search_archive(
        &Handle::current(),
        handle(),
        slot,
        page_request(101, Some(even())),
    );

    let posted = answers(101, |_| true).await;
    assert_eq!(
        posted,
        [Answer::Page {
            generation: 101,
            result: Ok(vec![0, 2])
        }]
    );
}

#[tokio::test]
async fn a_page_of_a_folder_that_is_no_longer_current_posts_why() {
    let (slot, archive) = holding(4).await;
    slot.set_folder(DataPaths::new("elsewhere"));

    spawn_search_archive(&Handle::current(), handle(), slot, page_request(102, None));

    let posted = answers(102, |_| true).await;
    assert!(
        matches!(posted.as_slice(), [Answer::Page { result: Err(text), .. }]
            if text.contains("data folder changed")),
        "{posted:?}"
    );
    assert_eq!(archive.asked(), []);
}

#[tokio::test]
async fn a_bulk_export_posts_its_first_counts_and_then_its_end() {
    let (slot, _) = holding(4).await;

    spawn_bulk_export(
        &Handle::current(),
        handle(),
        slot,
        bulk_request(103, Some(even())),
    );

    let exported = |exported| ExportOutcome {
        exported,
        ..ExportOutcome::default()
    };
    let posted = answers(103, |answer| matches!(answer, Answer::Done { .. })).await;
    assert_eq!(
        posted.first(),
        Some(&Answer::Progress {
            export: 103,
            counts: exported(1)
        })
    );
    assert_eq!(
        posted.last(),
        Some(&Answer::Done {
            export: 103,
            result: Ok(exported(2))
        })
    );
}

#[tokio::test]
async fn a_bulk_export_stops_once_its_cancel_flag_is_raised() {
    let (slot, _) = holding(4).await;
    let request = bulk_request(1, None);
    let cancel = Arc::clone(&request.cancel);

    let outcome = bulk_export(&slot, request, move |_| {
        cancel.store(true, Ordering::Release);
    })
    .await
    .unwrap();

    assert_eq!(
        outcome,
        ExportOutcome {
            exported: 1,
            cancelled: true,
            ..ExportOutcome::default()
        }
    );
}

/// The counts a bulk export of `records` hands over, `slowly` spending one progress interval on
/// the first, with how many intervals the run took.
async fn counts_handed_over(records: usize, slowly: bool) -> (Vec<u64>, u128) {
    let (slot, _) = holding(records).await;
    let handed = Arc::new(Mutex::new(Vec::new()));
    let notes = Arc::clone(&handed);
    let started = Instant::now();

    bulk_export(&slot, bulk_request(1, None), move |counts| {
        let mut notes = notes.lock().unwrap();
        notes.push(counts.exported);
        if slowly && notes.len() == 1 {
            std::thread::sleep(PROGRESS_EVERY);
        }
    })
    .await
    .unwrap();

    let intervals = started.elapsed().as_millis() / PROGRESS_EVERY.as_millis();
    let handed = handed.lock().unwrap().clone();
    (handed, intervals)
}

#[tokio::test]
async fn a_bulk_export_hands_over_its_counts_once_per_interval_at_most() {
    let (handed, intervals) = counts_handed_over(2_000, false).await;

    assert_eq!(handed.first(), Some(&1));
    assert!(
        handed.len() as u128 <= intervals + 1,
        "{} counts in {intervals} whole intervals",
        handed.len()
    );
}

#[tokio::test]
async fn a_bulk_export_hands_over_new_counts_once_the_interval_has_passed() {
    let (handed, _) = counts_handed_over(2, true).await;

    assert_eq!(handed, [1, 2]);
}

#[tokio::test]
async fn requests_with_no_condition_ask_the_archive_for_every_record() {
    let (slot, archive) = holding(3).await;

    search_page(&slot, page_request(1, None)).await.unwrap();
    bulk_export(&slot, bulk_request(1, None), |_| {})
        .await
        .unwrap();

    let query = SearchQuery::default();
    assert_eq!(
        archive.asked(),
        [
            Asked::Search {
                query: query.clone(),
                passed: vec![0, 1, 2]
            },
            Asked::Export {
                query,
                passed: vec![0, 1, 2]
            },
        ]
    );
}

#[tokio::test]
async fn every_page_and_the_bulk_export_of_a_search_reach_the_archive_with_its_condition() {
    let (slot, store) = holding(5).await;
    let paths = slot.current();
    let mut model = ArchiveState::<TestRecord>::new(RulesSpec { time: true });
    let mut apply = |input, also| {
        let cx = ArchiveContext {
            section: "export",
            paths: &paths,
            also,
        };
        model.apply(input, cx).effects.pop()
    };
    let more = tokio::task::spawn_blocking(cursor).await.unwrap();

    let Some(ArchiveEffect::Search(first)) = apply(ArchiveInput::SearchPressed, Some(even()))
    else {
        panic!("no first page was asked for");
    };
    let landed = ArchiveInput::PageLoaded {
        generation: first.generation,
        elapsed_ms: 1,
        result: Ok(page(messages(1), Some(more.clone()))),
    };
    let Some(ArchiveEffect::Search(second)) = apply(landed, None) else {
        panic!("no second page was asked for");
    };
    let Some(ArchiveEffect::BulkExport(bulk)) = apply(ArchiveInput::BulkExportPressed, None) else {
        panic!("no bulk export was asked for");
    };
    search_page(&slot, first).await.unwrap();
    search_page(&slot, second).await.unwrap();
    bulk_export(&slot, bulk, |_| {}).await.unwrap();

    let asked: Vec<_> = store
        .asked()
        .into_iter()
        .map(|asked| match asked {
            Asked::Search { query, passed } => ("search", query.after, passed),
            Asked::Export { query, passed } => ("export", query.after, passed),
        })
        .collect();
    assert_eq!(
        asked,
        [
            ("search", None, vec![0, 2, 4]),
            ("search", Some(more), vec![0, 2, 4]),
            ("export", None, vec![0, 2, 4]),
        ]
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
