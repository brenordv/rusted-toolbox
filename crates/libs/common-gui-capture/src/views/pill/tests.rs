use super::*;
use crate::views::test_support::top_of_text;
use chrono::Utc;
use common_gui_rune::Ds;
use common_gui_rune::notices::{Notices, details_sheet};
use common_gui_rune::test_harness::{
    deliver, focused_key, has_key, has_text, label_of, press, press_key, rect, runtime_at, settle,
};
use rune::{Cx, Key, Runtime};
use rune_kit::{Placement, Popover};

const SIZE: (f32, f32) = (960.0, 600.0);
const PILL: &str = "pill";

/// An app that is a pill whose popover shows the session log and the log file.
struct Host {
    ds: Ds,
    notices: Notices,
    log: SessionLog<&'static str>,
    logging: FileLogging,
    pill_open: bool,
}

impl NoticeHost for Host {
    fn notices(&self) -> &Notices {
        &self.notices
    }

    fn notice(&mut self, input: NoticeInput) {
        match input {
            NoticeInput::ShowDetails { title, text, toast } => {
                self.pill_open = false;
                self.notices.show_details(title, &text, toast);
            }
            NoticeInput::CloseDetails => {
                self.notices.close_details();
            }
            other @ (NoticeInput::Toast(_) | NoticeInput::DetailsCopied(_)) => {
                panic!("the pill asks for no {other:?}")
            }
        }
    }
}

fn label(line: &LogLine<&'static str>) -> String {
    let source = line.source.as_deref().unwrap_or("no source");
    format!("{}, {source}", line.kind)
}

fn view(host: &Host, _: &mut Cx<Host>) -> El {
    let k = host.ds.kit(true);
    let mut layer = Vec::new();
    let face = parts::pill_face(k, k.c.success.fg, "Connected")
        .key(PILL)
        .role("button")
        .label("Connection")
        .on_press(|host: &mut Host| host.pill_open = !host.pill_open);
    let rows = vec![
        log_file_row(k, &host.logging),
        session_log_section(k, &host.log, label, |host: &Host| &host.log, PILL),
    ];
    let pill = Popover::new("pill-popover")
        .trigger(face)
        .title("Connection")
        .child(parts::popover_body(k, "pill-popover-scroll", rows))
        .open(host.pill_open)
        .placement(Placement::Bottom)
        .on_close(|host: &mut Host| host.pill_open = false)
        .build(k, &mut layer);
    details_sheet(host, k, &mut layer);
    rune_kit::root(col().w_full().h_full().child(pill), layer)
}

fn long(name: &str) -> String {
    format!("{name}: {}", "word ".repeat(60))
}

/// The popover open over a log holding `texts`, oldest first, each line's source its number.
fn open_over(texts: &[String], logging: FileLogging) -> Runtime<Host> {
    let mut log = SessionLog::default();
    for (index, text) in texts.iter().enumerate() {
        log.log(
            Utc::now(),
            "Error",
            Some(index.to_string()),
            text.clone(),
            true,
        );
    }
    let host = Host {
        ds: Ds::new(),
        notices: Notices::default(),
        log,
        logging,
        pill_open: false,
    };
    let mut rt = runtime_at(host, view, SIZE);
    press(&mut rt, PILL);
    assert!(rt.state.pill_open);
    rt
}

#[test]
fn the_newest_line_comes_first_and_a_short_one_offers_no_details() {
    let rt = open_over(
        &["older line".to_owned(), "newer line".to_owned()],
        FileLogging::Off,
    );

    assert!(has_text(&rt, "Session log"));
    assert!(top_of_text(&rt, "newer line") < top_of_text(&rt, "older line"));
    assert!(!has_key(&rt, "log-details-0"));
    assert!(!has_key(&rt, "log-details-1"));
}

#[test]
fn a_cut_lines_view_details_opens_the_whole_line_and_focus_returns_to_the_pill() {
    let mut rt = open_over(&[long("older"), long("newer")], FileLogging::Off);
    let name = label_of(&rt, "log-details-0");
    let shown_whole = has_text(&rt, &long("older"));

    press(&mut rt, "log-details-0");
    let opened = rt.state.notices.details().cloned().unwrap();
    let popover_closed = !rt.state.pill_open;
    press_key(&mut rt, Key::Escape);

    assert_eq!(name.as_deref(), Some("View details: Error, 0"));
    assert!(!shown_whole);
    assert_eq!(opened.title, "Error, 0");
    assert_eq!(opened.text, long("older"));
    assert!(popover_closed);
    assert!(rt.state.notices.details().is_none());
    assert_eq!(focused_key(&rt).as_deref(), Some(PILL));
}

#[test]
fn a_log_line_that_left_the_log_opens_nothing_and_moves_no_focus() {
    let mut rt = open_over(&[long("only")], FileLogging::Off);
    assert!(rt.accessibility_action("log-details-0", rune::accesskit::Action::Focus, None));
    settle(&mut rt);
    let focus_before = focused_key(&rt);

    deliver(&mut rt, |host, tx| {
        open_log_line(host, tx, u64::MAX, label, |host: &Host| &host.log, PILL);
        true
    });

    assert_eq!(focus_before.as_deref(), Some("log-details-0"));
    assert!(rt.state.notices.details().is_none());
    assert!(rt.state.pill_open);
    assert_eq!(focused_key(&rt), focus_before);
}

#[rstest::rstest]
#[case::off(FileLogging::Off, &["Log file", "Logging disabled"])]
#[case::writing(FileLogging::Writing("logs/app.log".into()), &["Log file", "logs/app.log"])]
#[case::failed(
    FileLogging::Failed {
        path: "logs/app.log".into(),
        error: "access denied".to_owned(),
    },
    &["Log file (unavailable)", "logs/app.log", "access denied"]
)]
fn the_log_file_row_names_the_file_and_what_went_wrong(
    #[case] logging: FileLogging,
    #[case] shown: &[&str],
) {
    let rt = open_over(&[], logging);

    for line in shown {
        assert!(has_text(&rt, line), "{line}");
    }
    assert!(rect(&rt, "pill-popover-scroll")[3] > 0.0);
}
