use super::*;
use anyhow::anyhow;
use std::sync::Arc;

const STOPPING: &str =
    "Stopping after the batch in flight (the SDK can retry a batch for about a minute)...";

/// How the awaited work of these tests ended.
#[derive(Debug, PartialEq, Eq)]
enum SendEnd {
    Completed,
    Cancelled,
}

struct SendSummary {
    end: SendEnd,
}

fn renderer() -> Renderer<Vec<u8>, Vec<u8>> {
    Renderer::new(Vec::new(), Vec::new(), false, 200)
}

fn summary(end: SendEnd) -> SendSummary {
    SendSummary { end }
}

#[tokio::test(start_paused = true)]
async fn ctrl_c_while_connecting_drops_the_open_and_reports_no_producer() {
    let shutdown = AtomicBool::new(true);
    let (alive, dropped) = tokio::sync::oneshot::channel::<()>();
    let open = async move {
        let _alive = alive;
        std::future::pending::<anyhow::Result<u32>>().await
    };

    let opened = open_or_interrupt(open, &shutdown).await.unwrap();

    assert_eq!(opened, None);
    assert!(dropped.await.is_err(), "the open future must be dropped");
}

#[tokio::test(start_paused = true)]
async fn an_open_that_finished_wins_over_a_ctrl_c_in_the_same_poll() {
    let shutdown = AtomicBool::new(true);

    let opened = open_or_interrupt(async { Ok(7) }, &shutdown).await.unwrap();

    assert_eq!(opened, Some(7));
}

#[tokio::test(start_paused = true)]
async fn a_failed_open_is_returned_as_the_error() {
    let shutdown = AtomicBool::new(false);

    let error = open_or_interrupt(
        async { Err::<u32, _>(anyhow!("namespace not allowed")) },
        &shutdown,
    )
    .await
    .unwrap_err();

    assert_eq!(error.to_string(), "namespace not allowed");
}

#[tokio::test(start_paused = true)]
async fn a_stop_still_waiting_on_a_batch_says_so_once() {
    let shutdown = AtomicBool::new(true);
    let mut renderer = renderer();
    let send = async {
        tokio::time::sleep(Duration::from_secs(30)).await;
        summary(SendEnd::Cancelled)
    };

    wait_noting_stop(send, &shutdown, &mut renderer, STOPPING).await;

    let stderr = String::from_utf8(renderer.into_parts().1).unwrap();
    assert_eq!(stderr.matches(STOPPING).count(), 1, "{stderr}");
}

#[tokio::test(start_paused = true)]
async fn a_stop_that_ends_within_one_poll_prints_no_notice() {
    let shutdown = Arc::new(AtomicBool::new(false));
    let mut renderer = renderer();
    let flag = Arc::clone(&shutdown);
    let send = async move {
        tokio::time::sleep(Duration::from_millis(250)).await;
        flag.store(true, Ordering::Relaxed);
        tokio::time::sleep(CANCEL_POLL).await;
        summary(SendEnd::Cancelled)
    };

    wait_noting_stop(send, &shutdown, &mut renderer, STOPPING).await;

    let stderr = String::from_utf8(renderer.into_parts().1).unwrap();
    assert!(!stderr.contains(STOPPING), "{stderr}");
}

#[tokio::test(start_paused = true)]
async fn a_run_without_a_stop_prints_no_notice() {
    let shutdown = AtomicBool::new(false);
    let mut renderer = renderer();
    let send = async {
        tokio::time::sleep(Duration::from_secs(5)).await;
        summary(SendEnd::Completed)
    };

    let ended = wait_noting_stop(send, &shutdown, &mut renderer, STOPPING).await;

    assert_eq!(ended.end, SendEnd::Completed);
    assert!(renderer.into_parts().1.is_empty());
}

#[rstest::rstest]
#[case::no_time(10, Duration::ZERO, 0.0)]
#[case::four_seconds(10, Duration::from_secs(4), 2.5)]
fn rate_is_sent_per_second_and_zero_without_time(
    #[case] sent: u64,
    #[case] elapsed: Duration,
    #[case] expected: f64,
) {
    assert_eq!(rate(sent, elapsed), expected);
}
