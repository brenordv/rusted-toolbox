use super::*;
use crate::test_log::LogCapture;
use rune::{App, AppSpec, Cx, El, col};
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
