use super::*;
use crate::test_fixtures::{EH_WORDS, TestStorage};
use chrono::Utc;
use common_cli::broken_pipe::BrokenPipe;
use common_cli::test_writers::{ClosedPipe, FailingDisk};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Metadata, Subscriber};

fn renderer() -> Renderer<Vec<u8>, Vec<u8>> {
    Renderer::new(Vec::new(), Vec::new(), false, 200)
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap()
}

fn here() -> ConfigHome {
    ConfigHome::CurrentFolder(PathBuf::from("."))
}

#[rstest::rstest]
#[case::fits("short", 10, "short")]
#[case::exact("abcde", 5, "abcde")]
#[case::cut("abcdefgh", 6, "abc...")]
#[case::multibyte("ééééééé", 5, "éé...")]
fn truncate_keeps_whole_characters(
    #[case] line: &str,
    #[case] width: usize,
    #[case] expected: &str,
) {
    assert_eq!(truncate(line, width), expected);
}

#[test]
fn the_export_summary_says_when_it_was_cancelled() {
    let outcome = ExportOutcome {
        exported: 2,
        skipped: 5,
        failed: 0,
        first_error: None,
        cancelled: false,
    };

    let complete = export_summary_block(&outcome);
    let cancelled = export_summary_block(&ExportOutcome {
        cancelled: true,
        ..outcome
    });

    assert_eq!(
        complete,
        "Exported: 2 | Skipped (already exported): 5 | Failed: 0\n"
    );
    assert!(cancelled.ends_with("Cancelled; every written file is complete.\n"));
}

#[test]
fn the_export_line_shows_counts_and_rate() {
    let outcome = ExportOutcome {
        exported: 10,
        skipped: 1,
        failed: 2,
        first_error: None,
        cancelled: false,
    };

    let line = export_line(&outcome, Duration::from_secs(5));

    assert_eq!(
        line,
        "Exported: 10 | Skipped: 1 | Failed: 2 | Rate: 2.00 msg/s | Runtime: 00:00:05.000"
    );
}

/// What crossterm's `Clear(ClearType::CurrentLine)` writes.
const CLEAR_LINE: &str = "\u{1b}[2K";
/// What crossterm's `MoveToColumn(0)` writes.
const FIRST_COLUMN: &str = "\u{1b}[1G";

#[test]
fn a_finished_export_on_a_terminal_erases_its_line_for_the_summary() {
    let mut line = ExportProgressLine::new(Vec::new(), true);
    let first = Instant::now();

    line.draw(&ExportOutcome::default(), first);
    line.draw(
        &ExportOutcome::default(),
        first + Duration::from_millis(100),
    );
    line.finish(true);

    let out = text(line.into_inner());
    assert_eq!(out.matches("Exported: 0").count(), 1, "throttled: {out:?}");
    assert!(out.ends_with(CLEAR_LINE), "{out:?}");
    assert!(!out.contains('\n'), "{out:?}");
}

#[rstest::rstest]
#[case::failed_export_on_a_terminal(true, false)]
#[case::finished_export_into_a_file(false, true)]
#[case::failed_export_into_a_file(false, false)]
fn the_last_counts_stay_on_their_own_line(#[case] terminal: bool, #[case] summary_follows: bool) {
    let mut line = ExportProgressLine::new(Vec::new(), terminal);

    line.draw(
        &ExportOutcome {
            exported: 4,
            ..ExportOutcome::default()
        },
        Instant::now(),
    );
    line.finish(summary_follows);

    let out = text(line.into_inner());
    assert!(out.contains("Exported: 4"), "{out:?}");
    assert!(out.ends_with('\n'), "{out:?}");
}

#[rstest::rstest]
#[case::finished(true)]
#[case::failed(false)]
fn an_export_into_a_file_writes_its_latest_counts_once_and_plain(#[case] summary_follows: bool) {
    let mut line = ExportProgressLine::new(Vec::new(), false);
    let first = Instant::now();

    for (exported, after_ms) in [(0, 0), (3, 10), (7, 400), (8, 401)] {
        line.draw(
            &ExportOutcome {
                exported,
                ..ExportOutcome::default()
            },
            first + Duration::from_millis(after_ms),
        );
    }
    line.finish(summary_follows);

    let out = text(line.into_inner());
    assert!(out.starts_with("Exported: 8 | "), "{out:?}");
    assert_eq!(out.matches('\n').count(), 1, "{out:?}");
    assert!(out.ends_with('\n'), "{out:?}");
    assert!(!out.contains('\u{1b}'), "{out:?}");
}

#[rstest::rstest]
#[case::finished_on_a_terminal(true, true)]
#[case::failed_on_a_terminal(true, false)]
#[case::finished_into_a_file(false, true)]
#[case::failed_into_a_file(false, false)]
fn a_line_that_never_drew_writes_nothing_when_it_finishes(
    #[case] terminal: bool,
    #[case] summary_follows: bool,
) {
    let mut line = ExportProgressLine::new(Vec::new(), terminal);

    line.finish(summary_follows);

    assert!(line.into_inner().is_empty());
}

#[test]
fn a_failing_export_line_never_panics_and_reports_once() {
    let mut line = ExportProgressLine::new(FailingDisk, true);

    line.draw(&ExportOutcome::default(), Instant::now());
    line.finish(true);

    assert!(line.write_failed);
}

#[test]
fn filters_are_described_with_escaped_values() {
    let at = Utc::now();

    assert_eq!(describe_time_filter(None), "none");
    assert_eq!(
        describe_time_filter(Some(&TimeFilter::Between { start: at, end: at })),
        format!("from {} to {}", at.to_rfc3339(), at.to_rfc3339())
    );
    assert_eq!(
        describe_text_filter(Some(&TextFilter::Contains(vec![
            "a".to_owned(),
            "b\u{1b}".to_owned()
        ]))),
        "contains any of a, b\\u{1b}"
    );
    assert_eq!(
        describe_text_filter(Some(&TextFilter::regex("x+").unwrap())),
        "matches x+"
    );
}

#[test]
fn a_foreign_config_notice_names_the_tool() {
    assert_eq!(
        config_notice::<TestStorage>(ConfigSource::Foreign, None, None, &here(), &EH_WORDS)
            .as_deref(),
        Some("config.json here is not an eh config; ignored")
    );
}

#[rstest::rstest]
#[case::missing(ConfigSource::Missing)]
#[case::disabled(ConfigSource::Disabled)]
fn a_config_that_was_not_read_gets_no_notice(#[case] source: ConfigSource) {
    assert_eq!(
        config_notice::<TestStorage>(source, None, None, &here(), &EH_WORDS),
        None
    );
}

#[test]
fn a_loaded_config_without_its_settings_or_storage_gets_no_notice() {
    let storage = TestStorage::default();

    assert_eq!(
        config_notice::<TestStorage>(ConfigSource::Loaded, Some("x"), None, &here(), &EH_WORDS),
        None
    );
    assert_eq!(
        config_notice(
            ConfigSource::Loaded,
            None,
            Some(&storage),
            &here(),
            &EH_WORDS
        ),
        None
    );
}

#[rstest::rstest]
#[case::disabled(ConfigSource::Disabled, "not read (--no-config)")]
#[case::missing(ConfigSource::Missing, "none")]
#[case::foreign(ConfigSource::Foreign, "ignored (not an eh config)")]
#[case::loaded(ConfigSource::Loaded, "used")]
fn config_source_name_with_the_tools_words(#[case] source: ConfigSource, #[case] expected: &str) {
    assert_eq!(config_source_name(source, &EH_WORDS), expected);
}

#[test]
fn export_header_has_no_config_line() {
    let home = here();
    let job = ExportJob {
        paths: home.data_paths("data"),
        home,
        export: Default::default(),
        filters: Default::default(),
        config_source: ConfigSource::Missing,
    };

    let mut header = export_header(&job);
    let last = header.last().cloned();
    header.push(item("Topic filter", "none"));

    assert_eq!(last.as_deref(), Some("  - Text filter: none"));
    assert!(
        !header.iter().any(|line| line.contains("config.json")),
        "{header:?}"
    );
    assert_eq!(
        header.last().map(String::as_str),
        Some("  - Topic filter: none")
    );
}

#[test]
fn item_escapes_its_value() {
    assert_eq!(
        item("Data folder", "a\u{1b}b"),
        "  - Data folder: a\\u{1b}b"
    );
}

#[test]
fn renderer_line_clears_an_open_status() {
    let mut renderer = renderer();

    renderer.status("Received: 5");
    renderer.line("message one", LineStyle::Plain).unwrap();

    let out = text(renderer.into_parts().0);
    assert!(
        out.ends_with(&format!("{FIRST_COLUMN}{CLEAR_LINE}message one\n")),
        "{out:?}"
    );
    assert_eq!(out.matches('\n').count(), 1, "{out:?}");
}

#[test]
fn renderer_line_plain_has_no_style_codes() {
    let mut renderer = renderer();

    renderer.line("message one", LineStyle::Plain).unwrap();

    assert_eq!(text(renderer.into_parts().0), "message one\n");
}

#[test]
fn renderer_line_blue_styles_the_text_and_ends_the_line() {
    let mut renderer = renderer();

    renderer.line("message one", LineStyle::Blue).unwrap();

    let out = text(renderer.into_parts().0);
    assert_eq!(out, format!("{}\n", "message one".blue()));
    assert!(out.contains('\u{1b}'), "{out:?}");
}

#[test]
fn a_run_into_files_writes_its_latest_status_once_and_no_escape_byte() {
    let mut renderer = Renderer {
        out_terminal: false,
        ..renderer()
    }
    .with_err_terminal(false);

    renderer.status("Received: 1");
    renderer.notice("Partition 1 failed");
    renderer.status("Received: 2");
    renderer.line("message one", LineStyle::Blue).unwrap();
    renderer.line("message two", LineStyle::Plain).unwrap();
    renderer.finish_line();
    renderer.finish_line();
    renderer.block("Run ended\n");

    let (out, err) = renderer.into_parts();
    assert_eq!(
        text(out),
        "message one\nmessage two\nReceived: 2\nRun ended\n"
    );
    assert_eq!(text(err), "Partition 1 failed\n");
}

#[test]
fn a_block_writes_the_latest_status_before_it_into_a_file() {
    let mut renderer = Renderer {
        out_terminal: false,
        ..renderer()
    };

    renderer.status("Received: 2");
    renderer.block("Run ended\n");

    assert_eq!(text(renderer.into_parts().0), "Received: 2\nRun ended\n");
}

#[test]
fn a_status_into_a_file_is_not_cut() {
    let mut renderer = Renderer {
        out_terminal: false,
        ..Renderer::new(Vec::new(), Vec::new(), false, 10)
    };

    renderer.status("Received: 2 | Stored: 2");
    renderer.finish_line();

    assert_eq!(text(renderer.into_parts().0), "Received: 2 | Stored: 2\n");
}

#[rstest::rstest]
#[case::stderr_is_a_file(true, false)]
#[case::stdout_is_a_file(false, true)]
fn each_stream_has_colors_only_when_it_is_a_terminal(
    #[case] out_terminal: bool,
    #[case] err_terminal: bool,
) {
    let mut renderer = Renderer {
        out_terminal,
        ..renderer()
    }
    .with_err_terminal(err_terminal);

    renderer.status("Received: 1");
    renderer.notice("a notice");
    renderer.line("a preview", LineStyle::Blue).unwrap();
    renderer.finish_line();

    let (out, err) = renderer.into_parts();
    assert_eq!(out.contains(&0x1b), out_terminal, "{}", text(out));
    assert_eq!(err.contains(&0x1b), err_terminal, "{}", text(err));
}

#[test]
fn renderer_line_reports_a_closed_pipe() {
    let mut renderer = Renderer::new(ClosedPipe, Vec::new(), false, 80);

    let error = renderer.line("x", LineStyle::Plain).unwrap_err();

    assert!(error.is::<BrokenPipe>(), "{error:#}");
}

#[test]
fn renderer_line_reports_other_write_errors() {
    let mut renderer = Renderer::new(FailingDisk, Vec::new(), false, 80);

    let error = renderer.line("x", LineStyle::Plain).unwrap_err();

    assert!(!error.is::<BrokenPipe>(), "{error:#}");
    assert!(!renderer.write_failed());
}

#[test]
fn the_best_effort_writers_never_panic_and_note_the_failure() {
    let mut renderer = Renderer::new(FailingDisk, FailingDisk, true, 80);

    renderer.status("x");
    renderer.notice("one");
    renderer.finish_line();
    renderer.block("done\n");

    assert!(renderer.write_failed());
    assert!(renderer.verbose());
    assert_eq!(renderer.width(), 80);
}

/// Counts the warnings logged while it is the default subscriber.
struct CountWarnings(Arc<AtomicUsize>);

impl Subscriber for CountWarnings {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        if *event.metadata().level() == Level::WARN {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

#[test]
fn note_write_failure_warns_once() {
    let warnings = Arc::new(AtomicUsize::new(0));
    let mut renderer = renderer();

    tracing::subscriber::with_default(CountWarnings(Arc::clone(&warnings)), || {
        renderer.note_write_failure(&anyhow::anyhow!("first"));
        renderer.note_write_failure(&anyhow::anyhow!("second"));
    });

    assert_eq!(warnings.load(Ordering::Relaxed), 1);
    assert!(renderer.write_failed());
}
