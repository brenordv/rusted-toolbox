use super::*;
use crate::list::RowSummary;
use crate::test_records::{TestRecord, captured, message};
use chrono::TimeDelta;
use common_capture::record::CaptureRecord;
use common_cli::test_log::LogCapture;
use rstest::rstest;
use serde::{Deserialize, Serialize, Serializer};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Section;

type Key = (String, i64);

fn cx(owner: Option<u64>, paths: &DataPaths) -> InspectorContext<'_, Section> {
    InspectorContext {
        section: Section,
        owner,
        paths,
        dropped_answer: "The session ended before you picked a file",
    }
}

struct Fixture {
    paths: DataPaths,
    inspector: InspectorState<TestRecord>,
}

impl Fixture {
    fn apply(&mut self, input: InspectorInput<Key>) -> InspectorOutcome<TestRecord, Section> {
        self.inspector.apply(input, cx(Some(1), &self.paths))
    }
}

/// An inspector on the message `p0-s0` of owner 1.
fn selected() -> Fixture {
    let mut inspector = InspectorState::default();
    let row = RowSummary::new(0, message("0", 0, "body"));
    inspector.select(Selected::of(&row));
    Fixture {
        paths: DataPaths::new("captures"),
        inspector,
    }
}

fn key() -> Key {
    ("0".to_owned(), 0)
}

fn answered(answer: Result<Option<PathBuf>, String>) -> InspectorInput<Key> {
    InspectorInput::ExportAnswered {
        owner: 1,
        key: key(),
        answer,
    }
}

fn done(owner: u64, result: Result<(), String>) -> InspectorInput<Key> {
    InspectorInput::ExportDone {
        owner,
        key: key(),
        key_str: "p0-s0".to_owned(),
        picks: ExportPicks::default(),
        result,
        now: Utc::now(),
    }
}

/// [`selected`] with its export writing.
fn running() -> Fixture {
    let mut f = selected();
    f.apply(InspectorInput::ExportPressed);
    f.apply(answered(Ok(Some(PathBuf::from("x.txt")))));
    assert!(f.inspector.export.is_running());
    f
}

#[test]
fn a_record_is_written_as_pretty_json_with_its_own_field_names() {
    let record = captured("3", 42, "{\"a\":1}");

    let json = record_json(&record).unwrap();

    assert!(json.contains("\n  \"sequence\": 42"), "{json}");
    assert_eq!(serde_json::from_str::<TestRecord>(&json).unwrap(), record);
}

/// A record no serializer can write.
#[derive(Clone, Deserialize)]
struct Unwritable;

impl Serialize for Unwritable {
    fn serialize<S: Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("no such field"))
    }
}

impl CaptureRecord for Unwritable {
    fn key_parts(&self) -> (&str, i64) {
        ("", 0)
    }

    fn filter_time(&self) -> Option<DateTime<Utc>> {
        None
    }

    fn captured_at(&self) -> DateTime<Utc> {
        DateTime::UNIX_EPOCH
    }

    fn body(&self) -> &str {
        ""
    }
}

impl ListRecord for Unwritable {
    type Key = ();

    fn key(&self) {}

    fn row_key(&self) -> String {
        String::new()
    }

    fn search_fields(&self) -> impl Iterator<Item = &str> {
        std::iter::empty()
    }
}

#[test]
fn a_record_that_cannot_be_written_as_json_says_why() {
    assert_eq!(
        record_json(&Unwritable).unwrap_err(),
        "Could not write the message as JSON: no such field"
    );
}

#[test]
fn the_export_file_is_named_after_the_key_and_format() {
    assert_eq!(export_file_name("p3-s42", ExportFormat::Csv), "p3-s42.csv");
}

#[test]
fn export_options_write_one_file_without_touching_the_export_log() {
    let destination = Path::new("exports").join("one.json");

    let picks = ExportPicks {
        format: ExportFormat::Json,
        metadata: true,
    };
    let options = export_options(picks, &destination);

    assert_eq!(
        options,
        ExportOptions {
            format: ExportFormat::Json,
            include_metadata: true,
            condense_output: false,
            use_local_time: false,
            export_folder: PathBuf::from("exports"),
            skip_already_exported: false,
        }
    );
}

#[test]
fn feedback_shows_only_for_its_key_and_kind() {
    let key = message("0", 1, "").key();
    let other = message("0", 2, "").key();
    let feedback = Feedback::new(key.clone(), FeedbackKind::CopiedBody, Utc::now());

    assert!(feedback.shows(&key, FeedbackKind::CopiedBody));
    assert!(!feedback.shows(&other, FeedbackKind::CopiedBody));
    assert!(!feedback.shows(&key, FeedbackKind::CopiedJson));
}

#[test]
fn feedback_ends_when_its_time_is_up() {
    let mut f = selected();
    let now = Utc::now();
    f.apply(InspectorInput::Copied {
        kind: FeedbackKind::CopiedBody,
        now,
    });

    let early = f
        .inspector
        .tick(now + FEEDBACK_FOR - TimeDelta::milliseconds(1));
    let kept = f.inspector.feedback.is_some();
    let ended = f.inspector.tick(now + FEEDBACK_FOR);

    assert!(!early && kept);
    assert!(ended);
    assert!(f.inspector.feedback.is_none());
}

#[test]
fn an_export_press_with_no_owner_opens_nothing() {
    let mut f = selected();

    let out = f
        .inspector
        .apply(InspectorInput::ExportPressed, cx(None, &f.paths));

    assert!(!out.changed);
    assert!(f.inspector.export.is_idle());
}

#[test]
fn the_export_request_names_the_section_the_message_and_its_folder() {
    let mut f = selected();
    f.apply(InspectorInput::ExportPressed);

    let out = f.apply(answered(Ok(Some(PathBuf::from("x.txt")))));

    let request = out.export.unwrap();
    assert_eq!(request.section, Section);
    assert_eq!(request.owner, 1);
    assert_eq!(request.key, key());
    assert_eq!(request.key_str, "p0-s0");
    assert_eq!(request.destination, PathBuf::from("x.txt"));
    assert_eq!(request.paths, f.paths);
}

/// Changes both export picks, as their controls in the inspector do.
fn pick_json_without_metadata(f: &mut Fixture) {
    f.inspector.format = ExportFormat::Json;
    f.inspector.metadata = false;
}

#[test]
fn an_export_writes_what_was_picked_when_its_dialog_opened() {
    let mut f = selected();
    f.apply(InspectorInput::ExportPressed);
    pick_json_without_metadata(&mut f);

    let out = f.apply(answered(Ok(Some(PathBuf::from("x.txt")))));

    let options = out.export.unwrap().options;
    assert_eq!(
        (options.format, options.include_metadata),
        (ExportFormat::Txt, true)
    );
}

#[rstest]
#[case::written(Ok(()), "INFO", "exported one message")]
#[case::failed(Err("disk full".to_owned()), "WARN", "exporting one message failed")]
fn the_log_names_what_an_export_wrote_and_not_what_is_picked_when_it_ends(
    #[case] result: Result<(), String>,
    #[case] level: &str,
    #[case] event: &str,
) {
    let logs = LogCapture::start();
    let mut f = running();
    pick_json_without_metadata(&mut f);

    f.apply(done(1, result));

    let logged = logs.at(level, event);
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert!(logged[0].contains("format=Txt"), "{logged:?}");
    assert!(logged[0].contains("metadata=true"), "{logged:?}");
}

#[test]
fn a_file_picked_after_the_rows_were_gone_says_what_the_app_says() {
    let mut f = selected();
    f.apply(InspectorInput::ExportPressed);
    f.inspector.reset();

    let picked = f.apply(answered(Ok(Some(PathBuf::from("x.txt")))));
    let cancelled = f.apply(answered(Ok(None)));

    assert!(picked.export.is_none());
    assert_eq!(
        picked.toasts,
        [(
            ToastKind::Info,
            "The session ended before you picked a file".to_owned()
        )]
    );
    assert!(cancelled.toasts.is_empty() && !cancelled.changed);
}

#[test]
fn a_reset_keeps_a_running_export_and_the_picks() {
    let mut f = running();
    f.inspector.format = ExportFormat::Json;
    f.inspector.metadata = false;

    f.inspector.reset();

    assert!(f.inspector.export.is_running());
    assert!(f.inspector.selected.is_none());
    assert!(!f.inspector.pane.is_open());
    assert_eq!(f.inspector.format, ExportFormat::Json);
    assert!(!f.inspector.metadata);
}

#[test]
fn a_finished_export_is_logged_with_the_row_key() {
    let logs = LogCapture::start();
    let mut f = running();

    f.apply(done(1, Ok(())));

    let logged = logs.at("INFO", "exported one message");
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert!(logged[0].contains("key=p0-s0"), "{logged:?}");
    assert!(logged[0].contains("section=Section"), "{logged:?}");
}

#[test]
fn a_failure_for_another_owner_toasts_and_leaves_the_running_export() {
    let logs = LogCapture::start();
    let mut f = running();

    let out = f.apply(done(7, Err("disk full".to_owned())));

    assert_eq!(
        out.toasts,
        [(
            ToastKind::Danger,
            "Could not export the message: disk full".to_owned()
        )]
    );
    assert!(f.inspector.export.is_running());
    let logged = logs.at("WARN", "exporting one message failed");
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert!(logged[0].contains("key=p0-s0"), "{logged:?}");
}

#[test]
fn a_selection_shares_the_rows_message() {
    let row = RowSummary::new(4, message("2", 9, "body"));

    let selected = Selected::of(&row);

    assert_eq!(selected.key, ("2".to_owned(), 9));
    assert_eq!(selected.key_str, "p2-s9");
    assert!(Arc::ptr_eq(&selected.message, &row.message));
}
