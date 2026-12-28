use super::*;
use crate::Ds;
use crate::test_harness::{
    a11y_node, a11y_nodes, has_key, inside, is_disabled, label_of, number_color, rect, runtime_at,
    texts_past_the_right_edge, tooltip_of, wheel_past_the_end,
};
use crate::tokens::{TILE_MIN_WIDTH, TYPE_CAPTION};
use rune::{Cx, ElementInfo, Runtime};
use rune_kit::Button;

const SIZE: (f32, f32) = (480.0, 360.0);
const REASON: &str = "A publish is running";
const STATUS: &str = "Not saved: the folder is read-only, and this line goes on for a while longer";

/// A toolbar control with the line that says why it is disabled, a body editor, and a footer.
struct Parts {
    ds: Ds,
    reason: Option<&'static str>,
    edit: TextEdit,
    footer_lines: usize,
}

fn view(parts: &Parts, _: &mut Cx<Parts>) -> El {
    let k = parts.ds.kit(true);
    let control = Button::new("Connect")
        .disabled(parts.reason.is_some())
        .on_press(|_: &mut Parts| {})
        .build(k)
        .key("connect")
        .description(parts.reason.unwrap_or_default());
    let editor = body_editor(
        k,
        ("body", "Message body"),
        &parts.edit,
        false,
        |parts: &mut Parts| &mut parts.edit,
        |_: &mut Parts, _: &KeyEvent, _: &mut Tx| false,
        |_: &mut Parts, _: &mut Tx| {},
    );
    let footer = row()
        .w(240.0)
        .child(footer_status(k, "status", STATUS, parts.footer_lines));
    col()
        .w_full()
        .h_full()
        .child(control)
        .child(toolbar_reason(k, parts.reason))
        .child(editor)
        .child(footer)
}

fn runtime(reason: Option<&'static str>, footer_lines: usize) -> Runtime<Parts> {
    let parts = Parts {
        ds: Ds::new(),
        reason,
        edit: TextEdit::new(""),
        footer_lines,
    };
    runtime_at(parts, view, SIZE)
}

#[test]
fn a_toolbar_reason_is_one_line_that_the_disabled_control_names_too() {
    let rt = runtime(Some(REASON), 1);

    let lines = rt
        .elements()
        .iter()
        .filter(|element| element.text.as_deref() == Some(REASON))
        .count();
    let height = rect(&rt, "toolbar-reason")[3];
    let tree = crate::test_harness::a11y_json(&rt);
    let control = a11y_node(&tree, "connect").unwrap();

    assert_eq!(lines, 1);
    assert_eq!(height, TYPE_CAPTION.line_px() + SPACE_XS);
    assert!(is_disabled(&rt, "connect"));
    assert_eq!(control["description"], REASON);
}

#[test]
fn no_toolbar_reason_takes_no_room() {
    let rt = runtime(None, 1);

    assert!(!has_key(&rt, "toolbar-reason"));
    let control = rect(&rt, "connect");
    assert_eq!(rect(&rt, "body")[1], control[1] + control[3]);
}

#[test]
fn a_body_editor_takes_its_name_and_placeholder_from_its_label() {
    let rt = runtime(None, 1);

    let tree = crate::test_harness::a11y_json(&rt);
    let input = a11y_nodes(&tree)
        .into_iter()
        .find(|node| node["name"] == "Message body")
        .unwrap();

    assert_eq!(input["placeholder"], "Message body");
}

#[rstest::rstest]
#[case::one_line(1)]
#[case::two_lines(2)]
fn a_footer_status_wraps_up_to_its_line_count(#[case] lines: usize) {
    let rt = runtime(None, lines);

    let shown = rect(&rt, "status")[3] / TYPE_CAPTION.line_px();
    assert_eq!(shown.round() as usize, lines);
}

/// A page taller than the window that scrolls, with a sample longer than its card at its top.
fn sample_page(ds: &Ds, _: &mut Cx<Ds>) -> El {
    let k = ds.kit(true);
    let body = body_text(k, &"line\n".repeat(40)).key("sample-text");
    col()
        .key("page")
        .w_full()
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(sample_block(k, "sample", "Sample", el(), body))
        .child(el().key("rest").w_full().h(1_000.0))
}

#[test]
fn the_wheel_at_the_end_of_a_sample_leaves_the_page_where_it_is() {
    let mut rt = runtime_at(Ds::new(), sample_page, SIZE);
    let sample_top = rect(&rt, "sample")[1];
    let text_top = rect(&rt, "sample-text")[1];

    wheel_past_the_end(&mut rt, "sample-scroll");

    assert!(
        rect(&rt, "sample-text")[1] < text_top,
        "the sample did not scroll"
    );
    assert_eq!(rect(&rt, "sample")[1], sample_top, "the page scrolled");
}

const TILE_KEY: &str = "stored";

/// A stat tile showing `text` at the smallest width a strip gives it.
struct Tile {
    ds: Ds,
    text: &'static str,
}

fn tile_view(tile: &Tile, _: &mut Cx<Tile>) -> El {
    let value = Metric {
        text: tile.text.to_owned(),
        full: None,
        number: tile.text.replace(',', "").parse().unwrap(),
        warning: false,
    };
    let metric = stat_tile(tile.ds.kit(true), TILE_KEY, "Stored", value, 0);
    row().child(row().w(TILE_MIN_WIDTH).child(metric.grow(1.0)))
}

fn tile_runtime(text: &'static str) -> Runtime<Tile> {
    let ds = Ds::new();
    runtime_at(Tile { ds, text }, tile_view, SIZE)
}

/// The parts that draw the tile's number.
fn number_parts(rt: &Runtime<Tile>) -> Vec<ElementInfo> {
    let within = format!("/{TILE_KEY}-value/");
    let parts: Vec<ElementInfo> = rt
        .elements()
        .into_iter()
        .filter(|element| element.path.contains(&within))
        .collect();
    assert!(!parts.is_empty(), "the tile shows no number");
    parts
}

#[test]
fn a_number_wider_than_its_stat_tile_shows_only_inside_the_tile() {
    let rt = tile_runtime("395,061,692");
    let tile = rect(&rt, TILE_KEY);
    let parts = number_parts(&rt);

    let outside: Vec<_> = parts
        .iter()
        .filter(|part| part.visible[2] > 0.0 && !inside(part.visible, tile))
        .map(|part| (&part.path, part.visible))
        .collect();

    assert_eq!(tile[2], TILE_MIN_WIDTH);
    assert!(
        parts.iter().any(|part| part.rect[0] > tile[0] + tile[2]),
        "the number fits: {tile:?}"
    );
    assert!(outside.is_empty(), "{tile:?}: {outside:?}");
}

#[rstest::rstest]
#[case::with_room_left("1,234")]
#[case::the_longest_whole_count("999,999")]
fn a_number_that_fits_its_stat_tile_is_cut_on_no_side(#[case] text: &'static str) {
    let rt = tile_runtime(text);
    let tile = rect(&rt, TILE_KEY);
    let key = format!("{TILE_KEY}-value");
    let number = rt
        .elements()
        .iter()
        .position(|element| element.key.as_deref() == Some(key.as_str()));

    let characters: Vec<ElementInfo> = number_parts(&rt)
        .into_iter()
        .filter(|part| part.parent == number)
        .collect();

    assert_eq!(characters.len(), text.len());
    assert!(characters[0].rect[0] < tile[0] + SPACE_MD);
    for character in characters {
        assert_eq!(character.visible, character.rect, "{}", character.path);
    }
}

/// Two stat tiles, of which only the one keyed `"warns"` holds a value that warns.
fn warning_view(ds: &Ds, _: &mut Cx<Ds>) -> El {
    let k = ds.kit(true);
    let tile = |key: &str, warning: bool| {
        let value = Metric {
            warning,
            ..crate::metrics::count(12)
        };
        stat_tile(k, key, "Skipped", value, 0)
    };
    row().child(tile("calm", false)).child(tile("warns", true))
}

#[test]
fn a_stat_tile_draws_a_value_that_warns_in_the_warning_color() {
    let rt = runtime_at(Ds::new(), warning_view, SIZE);

    let colors = ["calm-value", "warns-value"].map(|key| number_color(&rt, key));

    let c = &rt.state.kit(true).c;
    assert_eq!(colors, [c.text_base, c.warning.fg]);
}

/// A stat tile that counts messages, at the smallest width a strip gives it.
struct Counted {
    ds: Ds,
    messages: u64,
}

fn counted_view(counted: &Counted, _: &mut Cx<Counted>) -> El {
    let value = crate::metrics::count(counted.messages);
    let tile = stat_tile(counted.ds.kit(true), TILE_KEY, "Stored", value, 0);
    row().child(row().w(TILE_MIN_WIDTH).child(tile.grow(1.0)))
}

#[rstest::rstest]
#[case::short(395_061_692, Some("395,061,692"), "395,061,692")]
#[case::whole(999_999, None, "999,999")]
fn a_tile_fits_its_count_and_gives_the_whole_one_of_a_short_one(
    #[case] messages: u64,
    #[case] tooltip: Option<&str>,
    #[case] name: &str,
) {
    let ds = Ds::new();
    let mut rt = runtime_at(Counted { ds, messages }, counted_view, SIZE);

    let past = texts_past_the_right_edge(&rt, TILE_KEY);
    let number = label_of(&rt, &format!("{TILE_KEY}-value"));
    let shown = tooltip_of(&mut rt, TILE_KEY).map(|(text, _)| text);

    assert_eq!(past, Vec::<String>::new());
    assert_eq!(number.as_deref(), Some(name));
    assert_eq!(shown.as_deref(), tooltip);
}
