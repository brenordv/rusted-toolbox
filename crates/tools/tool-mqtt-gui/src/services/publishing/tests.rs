use super::*;
use crate::test_harness::builders::{
    compose, home_config, publish_progress, publish_summary, start_publish, state,
};
use common_capture_store::paths::DataPaths;
use mqtt_core::config::SensitiveValues;
use mqtt_core::publisher::publish_with;
use rstest::rstest;
use std::sync::atomic::AtomicUsize;
use tokio::sync::oneshot;

/// The request of run 1: three messages to `home/office` on `localhost`.
fn request() -> PublishRequest {
    let mut s = state();
    compose(&mut s, "home/office", "21.4");
    s.publish.composer.common.count.replace_text("3");
    start_publish(&mut s)
}

/// What a run posted, in order.
#[derive(Clone, Default)]
struct Posts(Arc<Mutex<Vec<PublishInput>>>);

impl Posts {
    fn post(&self) -> impl Fn(PublishInput) + Clone + Send + 'static {
        let posts = self.clone();
        move |input| posts.0.lock().unwrap().push(input)
    }

    /// How many messages each posted progress says were sent.
    fn progress(&self) -> Vec<u64> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|input| match input {
                PublishInput::Progress {
                    run: 1, progress, ..
                } => Some(progress.sent),
                _ => None,
            })
            .collect()
    }

    /// The sent count and the end of every finish posted.
    fn finishes(&self) -> Vec<(u64, PublishEnd)> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|input| match input {
                PublishInput::Finished { run: 1, summary } => {
                    Some((summary.sent, summary.end.clone()))
                }
                _ => None,
            })
            .collect()
    }
}

/// Lets every task that is ready run, `span` after now.
async fn after(span: Duration) {
    tokio::time::sleep(span).await;
}

#[tokio::test(start_paused = true)]
async fn a_run_reports_its_newest_progress_and_one_end() {
    let posts = Posts::default();

    spawn_run(
        &Handle::current(),
        request(),
        posts.post(),
        |work| async move {
            for sent in 1..=3 {
                work.latest.set(&publish_progress(sent, sent));
                after(Duration::from_millis(100)).await;
            }
            after(Duration::from_millis(300)).await;
            Ok(publish_summary(3, 3, PublishEnd::Completed))
        },
    );
    after(Duration::from_secs(5)).await;

    assert_eq!(posts.progress(), [1, 3]);
    assert_eq!(posts.finishes(), [(3, PublishEnd::Completed)]);
}

#[tokio::test(start_paused = true)]
async fn progress_goes_out_at_most_every_quarter_of_a_second() {
    let posts = Posts::default();

    spawn_run(
        &Handle::current(),
        request(),
        posts.post(),
        |work| async move {
            for sent in 1..=1_000 {
                work.latest.set(&publish_progress(sent, sent));
                after(Duration::from_millis(1)).await;
            }
            Ok(publish_summary(1_000, 1_000, PublishEnd::Completed))
        },
    );
    after(Duration::from_secs(5)).await;

    let posted = posts.progress();
    assert!((4..=5).contains(&posted.len()), "{posted:?}");
}

#[tokio::test(start_paused = true)]
async fn the_work_gets_the_broker_the_plan_and_the_cancel_of_the_request() {
    let request = request();
    let cancel = Arc::clone(&request.cancel);
    let posts = Posts::default();
    let (seen, was) = oneshot::channel();

    spawn_run(
        &Handle::current(),
        request,
        posts.post(),
        |work| async move {
            let same = Arc::ptr_eq(&work.cancel, &cancel);
            let host = work.target.config.target.host.clone();
            seen.send((same, host, format!("{:?}", work.plan))).unwrap();
            Ok(publish_summary(0, 0, PublishEnd::Cancelled))
        },
    );

    let (same, host, plan) = was.await.unwrap();
    assert!(same && plan.contains("count: 3"), "{plan}");
    assert_eq!(host, "localhost");
}

#[tokio::test(start_paused = true)]
async fn a_run_that_could_not_start_ends_failed_with_the_reason() {
    let posts = Posts::default();

    spawn_run(&Handle::current(), request(), posts.post(), |_| async {
        Err(anyhow!("no such file").context("The CA file can't be read"))
    });
    after(Duration::from_secs(1)).await;

    assert_eq!(
        posts.finishes(),
        [(
            0,
            PublishEnd::Failed("The CA file can't be read: no such file".to_owned())
        )]
    );
}

#[tokio::test(start_paused = true)]
async fn a_worker_that_dies_still_ends_its_run() {
    let posts = Posts::default();

    spawn_run(&Handle::current(), request(), posts.post(), |_| async {
        panic!("the worker died")
    });
    after(Duration::from_secs(1)).await;

    assert_eq!(
        posts.finishes(),
        [(0, PublishEnd::Failed(STOPPED_UNEXPECTEDLY.to_owned()))]
    );
}

/// Counts the workers that were dropped.
struct Dropped(Arc<AtomicUsize>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[tokio::test(start_paused = true)]
async fn a_run_that_does_not_stop_after_a_cancel_is_dropped_at_the_bound() {
    let request = request();
    let cancel = Arc::clone(&request.cancel);
    let posts = Posts::default();
    let dropped = Arc::new(AtomicUsize::new(0));
    let guard = Dropped(Arc::clone(&dropped));
    spawn_run(&Handle::current(), request, posts.post(), |_| async move {
        let _guard = guard;
        std::future::pending().await
    });
    after(PUBLISH_STOP_BOUND * 3).await;
    let uncancelled = posts.finishes();
    cancel.store(true, Ordering::Release);

    after(PUBLISH_STOP_BOUND - Duration::from_secs(1)).await;
    let before = (posts.finishes(), dropped.load(Ordering::SeqCst));
    after(Duration::from_secs(2)).await;

    assert_eq!(uncancelled, []);
    assert_eq!(before, (vec![], 0));
    assert_eq!(
        posts.finishes(),
        [(0, PublishEnd::Failed(DID_NOT_STOP.to_owned()))]
    );
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn a_run_that_stops_after_a_cancel_ends_as_it_says() {
    let request = request();
    request.cancel.store(true, Ordering::Release);
    let posts = Posts::default();

    spawn_run(&Handle::current(), request, posts.post(), |_| async {
        after(PUBLISH_STOP_BOUND - Duration::from_secs(1)).await;
        Ok(publish_summary(2, 1, PublishEnd::Cancelled))
    });
    after(PUBLISH_STOP_BOUND * 2).await;

    assert_eq!(posts.finishes(), [(2, PublishEnd::Cancelled)]);
}

#[rstest]
#[case::at_most_once(mqtt_core::connection::Qos::AtMostOnce)]
#[case::at_least_once(mqtt_core::connection::Qos::AtLeastOnce)]
#[tokio::test(start_paused = true)]
async fn a_run_over_a_broker_that_confirms_completes(#[case] qos: mqtt_core::connection::Qos) {
    use mqtt_core::link::LinkEvent;
    use mqtt_core::link::scripted::{ScriptedLink, Step};
    let mut s = state();
    compose(&mut s, "home/office", "21.4");
    s.publish.composer.qos = qos;
    let request = start_publish(&mut s);
    let link = ScriptedLink::new([
        Step::Event(LinkEvent::ConnAck {
            session_present: false,
        }),
        Step::Event(LinkEvent::PublishWritten),
        Step::Event(LinkEvent::PubAck),
        Step::Pending,
    ]);
    let posts = Posts::default();

    spawn_run(
        &Handle::current(),
        request,
        posts.post(),
        |work| async move {
            Ok(publish_with(link, &work.plan, &work.cancel, |progress| {
                work.latest.set(progress);
            })
            .await)
        },
    );
    after(Duration::from_secs(60)).await;

    assert_eq!(posts.finishes(), [(1, PublishEnd::Completed)]);
}

#[tokio::test]
async fn a_publish_whose_password_is_not_stored_connects_to_nothing() {
    let root = tempfile::tempdir().unwrap();
    let mut request = request();
    request.target = ConnectRequest {
        config: Arc::new(home_config()),
        given: SensitiveValues::default(),
        paths: DataPaths::new(root.path().join("data")),
    };
    let PublishRequest {
        target,
        plan,
        cancel,
        ..
    } = request;

    let result = publish_to_broker(PublishWork {
        target,
        plan,
        cancel,
        latest: LatestProgress::default(),
    })
    .await;

    let error = result.expect_err("no password is stored");
    assert!(
        format!("{error:#}").contains("No password is stored for this broker"),
        "{error:#}"
    );
}
