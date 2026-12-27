//! The parts of a workspace window: its empty state, pill, sheets, popovers, stat tiles,
//! floating overlays, message list, and inspector.

use super::{EditorHeight, EditorSpec, caption, field_label, hairline, text_editor};
use crate::tokens::{
    CONTROL_HEIGHT, COUNT_BADGE_HEIGHT, EMPTY_GLYPH_SIZE, EMPTY_STATE_WIDTH, FLOATING_BLUR,
    FLOATING_HEIGHT, FOCUS_RING_WIDTH, FORM_POPOVER_WIDTH, HAIRLINE, ICON_SIZE, LIST_ROW_HEIGHT,
    LIVE_DOT_SIZE, POPOVER_WIDTH, PRESS_SCALE, RADIUS_BADGE, RADIUS_SELECTION, RADIUS_SHEET,
    RADIUS_TILE, SAMPLE_LINES, SELECTION_INSET, SHEET_TOP, SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XL,
    SPACE_XS, SPACE_XXL, TILE_FADE, TILE_MIN_WIDTH, TILE_STAGGER, TYPE_BODY, TYPE_BODY_NUM,
    TYPE_CAPTION, TYPE_DISPLAY, TYPE_HEADLINE, TYPE_LABEL, TYPE_METRIC, TYPE_MONO, TYPE_TITLE,
};
use crate::{Surface, floating_tint, motion, selected_secondary_text, selection_fill, surface};
use rune::{
    Align, Color, Cx, El, Icon, KeyEvent, OverscrollBehavior, ScrollSpec, TextEdit, Transition, Tx,
    col, el, icon, row, spacer, text,
};
use rune_kit::{IconButton, IconButtonVariant, Kit, RollingText, ScrollBar, Switch, popover};

/// The centered empty state that replaces a content area: glyph, title, one muted line, and at
/// most one action button. Enters once with a fade and a small rise.
pub fn empty_state(
    k: &Kit,
    key: &str,
    glyph: &'static Icon,
    title: &str,
    body: &str,
    action: Option<El>,
) -> El {
    empty_state_with_note(k, key, glyph, title, body, None, action)
}

/// [`empty_state`] with `note` under the body line: a [`live_numbers`] line, or the Ghost
/// "View details" of a body line cut short.
pub fn empty_state_with_note(
    k: &Kit,
    key: &str,
    glyph: &'static Icon,
    title: &str,
    body: &str,
    note: Option<El>,
    action: Option<El>,
) -> El {
    let mut stack = col()
        .key(key)
        .gap(SPACE_MD)
        .center()
        .max_w(EMPTY_STATE_WIDTH)
        .transition(
            Transition::opacity()
                .combined(Transition::offset(0.0, 8.0))
                .springs(motion::SURFACE_PAIR),
        )
        .child(
            icon(glyph, EMPTY_GLYPH_SIZE)
                .color(k.c.icon_muted)
                .mb(SPACE_XS),
        )
        .child(text(title).font(TYPE_DISPLAY).color(k.c.text_base))
        .child(text(body).font(TYPE_BODY).color(k.c.text_muted).wrap());
    if let Some(note) = note {
        stack = stack.child(note);
    }
    if let Some(action) = action {
        stack = stack.child(action.mt(SPACE_SM));
    }
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .padding(SPACE_XXL)
        .center()
        .child(stack)
}

/// A muted line of numbers that change in place, such as live counts; tabular figures keep it
/// from shifting as digits change.
pub fn live_numbers(k: &Kit, line: &str) -> El {
    text(line).font(TYPE_BODY_NUM).color(k.c.text_muted)
}

/// A status dot: 8 pt, in a state color.
pub fn status_dot(color: Color) -> El {
    el().w(LIVE_DOT_SIZE)
        .h(LIVE_DOT_SIZE)
        .radius(LIVE_DOT_SIZE / 2.0)
        .fill(color)
}

/// The connection pill's face: a status dot and a short label, focusable with the kit's ring.
pub fn pill_face(k: &Kit, dot: Color, label: &str) -> El {
    row()
        .gap(SPACE_SM)
        .center_y()
        .px(SPACE_MD)
        .h(CONTROL_HEIGHT)
        .focusable(true)
        .focus_ring(FOCUS_RING_WIDTH, 0.0, k.c.border_focus)
        .child(status_dot(dot))
        .child(text(label).font(TYPE_LABEL).color(k.c.text_base))
}

/// A muted icon at the standard size.
pub fn small_icon(k: &Kit, glyph: &'static Icon) -> El {
    icon(glyph, ICON_SIZE).color(k.c.icon_muted)
}

/// The key of a [`toolbar_reason`] line.
const TOOLBAR_REASON_KEY: &str = "toolbar-reason";

/// A muted line under the toolbar saying why a toolbar control is disabled, cut with an ellipsis
/// at the window's width; with no `reason`, an element with no size. The control takes the same
/// text as its accessible description, so focus or a screen reader on it finds the reason too.
pub fn toolbar_reason(k: &Kit, reason: Option<&str>) -> El {
    let Some(reason) = reason else {
        return el();
    };
    row()
        .key(TOOLBAR_REASON_KEY)
        .w_full()
        .px(SPACE_LG)
        .pb(SPACE_XS)
        .child(
            text(reason)
                .font(TYPE_CAPTION)
                .color(k.c.text_muted)
                .truncate(),
        )
}

/// Which side of a [`labeled_switch`] its label is drawn on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelSide {
    /// The label, then the switch.
    Leading,
    /// The switch, then the label.
    Trailing,
}

/// A kit switch keyed `key` with `label` drawn in the field-label style beside it, at least the
/// control height tall. The whole row, label and gap included, toggles; the switch alone takes
/// focus and Space, and is the one accessibility node, named by `label`.
///
/// The kit draws a switch's own label in its faint text color, under the 4.5:1 text floor, so
/// the kit label stays hidden and is only the accessible name. Rune runs a press on the
/// topmost element with a handler and never passes it to a parent, so the switch keeps its own
/// toggle for its track and Space, and the row's toggle catches the label and the gap.
pub fn labeled_switch<S: 'static>(
    k: &Kit,
    key: &str,
    label: &str,
    side: LabelSide,
    on: bool,
    toggle: impl Fn(&mut S) + Clone + 'static,
) -> El {
    let control = Switch::new(on)
        .label(label)
        .hide_label()
        .on_toggle(toggle.clone())
        .build(k)
        .key(key);
    let label_text = field_label(k, label)
        .key(format!("{key}-label"))
        .a11y_hidden();
    let (first, second) = match side {
        LabelSide::Leading => (label_text, control),
        LabelSide::Trailing => (control, label_text),
    };
    row()
        .key(format!("{key}-row"))
        .role("none")
        .gap(SPACE_SM)
        .center_y()
        .min_h(CONTROL_HEIGHT)
        .on_press(toggle)
        .child(first)
        .child(second)
}

/// The body of a kit popover built with `padding(0.0)`: `rows`, [`POPOVER_WIDTH`] wide and
/// inset 12 pt on every side, in a scroll viewport keyed `key` that shrinks with the surface
/// to the window, so a long body scrolls instead of running past it.
///
/// The kit popover caps its surface at 320 pt, and its scroll bar draws over the viewport's
/// right edge; the rows' own inset, rather than the popover's, keeps the thumb clear of text
/// that wraps to the full width. The viewport must be the kit body's direct child to shrink.
pub fn popover_body(k: &Kit, key: &str, rows: Vec<El>) -> El {
    let rows = col()
        .gap(SPACE_MD)
        .w(POPOVER_WIDTH + 2.0 * SPACE_MD)
        .padding(SPACE_MD)
        .children(rows);
    popover::fit_scroll(rows).key(key).scroll_bar(k)
}

/// What a sheet is called and how wide it gets.
pub struct SheetFrame<'a> {
    /// The prefix of its keys: `{key}-dialog`, `{key}-scrim`, `{key}-layer`.
    pub key: &'a str,
    /// The title row's text and the dialog's accessible name.
    pub title: &'a str,
    /// The panel's widest width; a narrower window narrows it.
    pub width: f32,
}

/// A modal sheet below the toolbar: a fixed title row, `body` (a scroll view, which takes the
/// height left over), and a fixed `footer` under a hairline. The panel is as tall as its
/// content and never taller than the window, so a long form scrolls while the footer's actions
/// stay on screen. Escape, the close button, and a click outside call `close`; focus stays in
/// the panel while it is open. Pushes the scrim and the sheet onto `layer`.
///
/// The kit's `Dialog` is a fixed 368 pt panel centred in the window whose body cannot shrink,
/// so a form longer than that cannot scroll in it.
pub fn sheet<S: 'static>(
    k: &Kit,
    frame: SheetFrame<'_>,
    close: impl Fn(&mut S, &mut Tx) + Clone + 'static,
    body: El,
    footer: El,
    layer: &mut Vec<El>,
) {
    let SheetFrame { key, title, width } = frame;
    let dismiss = IconButton::new(k.glyph.close)
        .variant(IconButtonVariant::Ghost)
        .label("Close")
        .build(k)
        .key("close")
        .on_press(close.clone());
    let header = row()
        .key("header")
        .w_full()
        .gap(SPACE_SM)
        .center_y()
        .px(SPACE_XL)
        .pt(SPACE_LG)
        .pb(SPACE_SM)
        .child(text(title).font(TYPE_TITLE).color(k.c.text_base).grow(1.0))
        .child(dismiss);
    let footer = col()
        .key("footer")
        .w_full()
        .child(hairline(k))
        .child(footer.px(SPACE_XL).py(SPACE_LG));

    let mut panel = col()
        .key(format!("{key}-dialog"))
        .role("dialog")
        .label(title)
        .w_full()
        .max_w(width)
        .shrink()
        .min_h(0.0)
        .radius(RADIUS_SHEET)
        .fill(k.c.layer_01)
        .motion(motion::LAYOUT)
        .transition(
            Transition::opacity()
                .combined(Transition::offset(0.0, SPACE_SM))
                .springs(motion::SURFACE_PAIR),
        )
        .child(header)
        .child(body)
        .child(footer);
    for shadow in k.shadow_layers(&k.elevation.overlay) {
        panel = panel.box_shadow(shadow);
    }
    let panel = panel.modal_tx(true, close).modal_click_outside(true);

    layer.push(
        el().key(format!("{key}-scrim"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(k.c.scrim)
            .transition(Transition::opacity().springs(motion::SURFACE_PAIR))
            .a11y_hidden(),
    );
    layer.push(
        col()
            .key(format!("{key}-layer"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .pt(SHEET_TOP)
            .pb(SPACE_XL)
            .px(SPACE_LG)
            .items_center()
            .child(panel),
    );
}

/// Where the footer of the open [`sheet`] keyed `key` is: `[x, y, width, height]`, or `None` when
/// no such sheet is laid out.
pub fn sheet_footer<S: 'static>(cx: &Cx<S>, key: &str) -> Option<[f32; 4]> {
    cx.layout_in(&format!("{key}-dialog"), "footer")
}

/// A sheet footer's status keyed `key`: `line` as a caption as wide as the space the footer's
/// buttons leave, its lines ending at the buttons after it, wrapped onto at most `lines` lines.
pub fn footer_status(k: &Kit, key: &str, line: &str, lines: usize) -> El {
    caption(k, line)
        .key(key)
        .align(Align::End)
        .max_lines(lines)
        .grow(1.0)
        .min_w(0.0)
}

/// A stat tile: a caption over a metric whose digits roll on change. A number wider than the
/// tile fades out in the tile's padding. A value shown short gives its whole number as the
/// tile's tooltip and as the number's accessible name. `order` staggers the tiles' entrance,
/// which plays when the strip first appears.
pub fn stat_tile(k: &Kit, key: &str, label: &str, value: Metric, order: usize) -> El {
    let color = if value.warning {
        k.c.warning.fg
    } else {
        k.c.text_base
    };
    let mut number = RollingText::new(format!("{key}-value"), value.text)
        .value(value.number)
        .font(TYPE_METRIC)
        .color(color)
        .spring(motion::CONTROL)
        .build(k)
        // The fade lies in padding that the margins take back, so it never dims a number that
        // fits.
        .px(TILE_FADE)
        .ml(-TILE_FADE)
        .mr(-TILE_FADE)
        .clip_fade_x(TILE_FADE);
    if let Some(full) = &value.full {
        number = number.label(full.clone());
    }
    let tile = col()
        .key(key)
        .gap(SPACE_XS)
        .px(SPACE_MD)
        .py(SPACE_SM)
        .min_w(TILE_MIN_WIDTH)
        .radius(RADIUS_TILE)
        .fill(surface(k, Surface::Raised))
        .border(HAIRLINE, k.c.border_weak)
        .transition(
            Transition::opacity()
                .combined(Transition::offset(0.0, SPACE_SM))
                .springs(motion::SURFACE_PAIR),
        )
        .enter_delay(order as f32 * TILE_STAGGER)
        .child(text(label).font(TYPE_CAPTION).color(k.c.text_muted))
        .child(number);
    match value.full {
        Some(full) => tile.help(full),
        None => tile,
    }
}

/// A stat tile's value.
pub struct Metric {
    /// What the tile shows.
    pub text: String,
    /// The whole value in words, when `text` is a short form of it.
    pub full: Option<String>,
    /// The number `text` rolls by.
    pub number: f64,
    /// Whether the tile shows the value in the warning color.
    pub warning: bool,
}

impl Metric {
    /// `about` as the tooltip of this value's tile, after the whole value when the tile shows it
    /// short.
    pub fn help(&self, about: &str) -> String {
        match &self.full {
            Some(full) => format!("{full}. {about}"),
            None => about.to_owned(),
        }
    }
}

/// A frosted capsule floating over content, for the new-messages pill.
pub fn floating_pill(k: &Kit, key: &str, label: &str) -> El {
    let mut pill = row()
        .key(key)
        .gap(SPACE_SM)
        .center_y()
        .px(SPACE_LG)
        .h(FLOATING_HEIGHT)
        .radius(FLOATING_HEIGHT / 2.0)
        .backdrop_blur(FLOATING_BLUR)
        .fill(floating_tint(k))
        .border(HAIRLINE, k.c.border_weak)
        .press_scale(PRESS_SCALE)
        .transition(
            Transition::opacity()
                .combined(Transition::scale(0.96))
                .springs(motion::CONTROL_PAIR),
        )
        .child(text(label).font(TYPE_LABEL).color(k.c.text_base));
    for shadow in k.shadow_layers(&k.elevation.overlay) {
        pill = pill.box_shadow(shadow);
    }
    pill
}

/// A frosted bar floating over content in the pill's material, holding `children` in a row:
/// controls and live numbers for work that runs over the content, such as a bulk export.
pub fn floating_bar(k: &Kit, key: &str, children: Vec<El>) -> El {
    let mut bar = row()
        .key(key)
        .gap(SPACE_MD)
        .center_y()
        .px(SPACE_LG)
        .py(SPACE_SM)
        .radius(RADIUS_SHEET)
        .backdrop_blur(FLOATING_BLUR)
        .fill(floating_tint(k))
        .border(HAIRLINE, k.c.border_weak)
        .transition(
            Transition::opacity()
                .combined(Transition::offset(0.0, 8.0))
                .springs(motion::SURFACE_PAIR),
        );
    for child in children {
        bar = bar.child(child);
    }
    for shadow in k.shadow_layers(&k.elevation.overlay) {
        bar = bar.box_shadow(shadow);
    }
    bar
}

/// A titled popover surface [`FORM_POPOVER_WIDTH`] wide for a form, with a close button that
/// calls `close`, keyed `{anchor_key}-content`; focus returns to the element keyed
/// `anchor_key` when it closes. The kit's `Popover` caps its surface at 320 pt, too narrow for
/// a row of pickers and a folder path. Mount it with `rune_kit::popover::anchored`.
pub fn form_popover<S: 'static>(
    k: &Kit,
    anchor_key: &str,
    title: &str,
    body: El,
    close: impl Fn(&mut S) + 'static,
) -> El {
    let header = row()
        .key("header")
        .w_full()
        .gap(SPACE_SM)
        .center_y()
        .padding(SPACE_MD)
        .pb(0.0)
        .child(
            text(title)
                .key("title")
                .font(TYPE_HEADLINE)
                .color(k.c.text_base)
                .grow(1.0),
        )
        .child(
            IconButton::new(k.glyph.close)
                .variant(IconButtonVariant::Ghost)
                .label("Close")
                .on_press(close)
                .build(k)
                .key("close"),
        );
    let content = col()
        .key(format!("{anchor_key}-content"))
        .role("dialog")
        .label(title)
        .focus_return(anchor_key)
        .w(FORM_POPOVER_WIDTH)
        .child(header)
        .child(
            col()
                .key("body")
                .w_full()
                .padding(SPACE_MD)
                .shrink()
                .min_h(0.0)
                .child(body),
        );
    popover::raised(k, content, RADIUS_TILE)
}

/// A small warning-colored count, as on the connection pill when the session log has news.
pub fn warning_count(k: &Kit, count: u32) -> El {
    row()
        .center()
        .h(COUNT_BADGE_HEIGHT)
        .min_w(COUNT_BADGE_HEIGHT)
        .px(SPACE_XS)
        .radius(COUNT_BADGE_HEIGHT / 2.0)
        .fill(k.c.warning.fg)
        .child(
            text(count.to_string())
                .font(TYPE_CAPTION)
                .color(k.c.bg_base),
        )
}

/// A warning badge with a short text, for a message whose body is not plain UTF-8.
pub fn warning_badge(k: &Kit, label: &str) -> El {
    row()
        .px(SPACE_SM)
        .py(SPACE_XS)
        .radius(RADIUS_BADGE)
        .border(HAIRLINE, k.c.warning.fg)
        .child(text(label).font(TYPE_CAPTION).color(k.c.warning.fg))
}

/// A list column's name, for a header cell the caller frames.
pub fn column_label(k: &Kit, label: &str) -> El {
    text(label).font(TYPE_CAPTION).color(k.c.text_muted)
}

/// A copyable value as a list row shows it, in the color the selection fill asks for when its
/// row is `selected`. The caller says how a value that does not fit is cut.
pub fn list_text(k: &Kit, value: &str, selected: bool) -> El {
    text(value).font(TYPE_MONO).color(list_color(k, selected))
}

/// A 16 pt icon in a list row, in the color [`list_text`] has there.
pub fn list_icon(k: &Kit, glyph: &'static Icon, selected: bool) -> El {
    small_icon(k, glyph).color(list_color(k, selected))
}

fn list_color(k: &Kit, selected: bool) -> Color {
    if selected {
        selected_secondary_text(k)
    } else {
        k.c.text_base
    }
}

/// The frame every cell of a list has, headers included, with `content` inside its padding:
/// `width` wide or taking the rest.
pub fn list_frame(content: El, width: Option<f32>) -> El {
    let cell = row().center_y().min_w(0.0).px(SPACE_SM).child(content);
    match width {
        Some(width) => cell.w(width),
        None => cell.grow(1.0),
    }
}

/// A list row frame: 28 pt, the selection fill inset from the pane edges when selected.
pub fn list_row(k: &Kit, cells: Vec<El>, selected: bool) -> El {
    let mut inner = row()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .center_y()
        .radius(RADIUS_SELECTION)
        .children(cells);
    if selected {
        inner = inner.fill(selection_fill(k));
    }
    row()
        .w_full()
        .h(LIST_ROW_HEIGHT)
        .px(SELECTION_INSET)
        .child(inner)
}

/// A label over a selectable monospace value inside a card, for the inspector's metadata.
pub fn metadata_card(k: &Kit, rows: Vec<El>) -> El {
    col()
        .w_full()
        .gap(SPACE_MD)
        .padding(SPACE_MD)
        .radius(RADIUS_TILE)
        .fill(surface(k, Surface::Raised))
        .border(HAIRLINE, k.c.border_weak)
        .children(rows)
}

/// The fewest lines the body editor shows.
const BODY_EDITOR_MIN_LINES: f32 = 8.0;

/// A multi-line monospace editor for a message body: [`text_editor`] in `mono`, at least
/// [`BODY_EDITOR_MIN_LINES`] tall, growing to the space it is given and scrolling past it.
/// `label` is its accessible name and the faint text it shows while empty. `on_key` and
/// `on_change` are [`text_editor`]'s.
pub fn body_editor<S: 'static>(
    k: &Kit,
    (key, label): (&str, &str),
    edit: &TextEdit,
    invalid: bool,
    access: fn(&mut S) -> &mut TextEdit,
    on_key: impl Fn(&mut S, &KeyEvent, &mut Tx) -> bool + 'static,
    on_change: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let spec = EditorSpec {
        key,
        label,
        placeholder: label,
        description: None,
        invalid,
        height: EditorHeight::Fill {
            min_lines: BODY_EDITOR_MIN_LINES,
        },
        font: TYPE_MONO,
    };
    text_editor(k, spec, edit, access, on_key, on_change)
}

/// A card holding a sample: a header row (`title` in `caption` and `action` at its end) over a
/// viewport a fixed [`SAMPLE_LINES`] of `mono` tall that scrolls, so the card's height never
/// follows its content.
pub fn sample_block(k: &Kit, key: &str, title: &str, action: El, body: El) -> El {
    let header = row()
        .w_full()
        .center_y()
        .child(text(title).font(TYPE_CAPTION).color(k.c.text_muted))
        .child(spacer())
        .child(action);
    let viewport = col()
        .key("sample-scroll")
        .w_full()
        .h(SAMPLE_LINES * TYPE_MONO.line_px())
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .overscroll_behavior_y(OverscrollBehavior::Contain)
        .child(body)
        .scroll_bar(k);
    col()
        .key(key)
        .role("group")
        .label(title)
        .w_full()
        .gap(SPACE_SM)
        .padding(SPACE_MD)
        .radius(RADIUS_TILE)
        .fill(surface(k, Surface::Raised))
        .border(HAIRLINE, k.c.border_weak)
        .child(header)
        .child(viewport)
}

/// A block of selectable monospace text, for a message body.
pub fn body_text(k: &Kit, body: &str) -> El {
    text(body)
        .font(TYPE_MONO)
        .color(k.c.text_base)
        .wrap_anywhere()
        .selectable(true)
}
