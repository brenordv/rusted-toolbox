//! Parts every Rune window shares: the styled pieces the kit lacks. Views compose these and
//! kit components. A tool's own parts live in that tool.

mod form_pane;
mod workspace;

pub use form_pane::{FORM_ACTIONS_KEY, FORM_EDGE_KEY, FormPaneKeys, form_pane};
pub use workspace::{
    LabelSide, Metric, SheetFrame, body_editor, body_text, column_label, empty_state,
    empty_state_with_note, floating_bar, floating_pill, footer_status, form_popover,
    labeled_switch, list_frame, list_icon, list_row, list_text, live_numbers, metadata_card,
    pill_face, popover_body, sample_block, sheet, sheet_footer, small_icon, stat_tile, status_dot,
    toolbar_reason, warning_badge, warning_count,
};

use crate::motion::CONTROL_PAIR;
use crate::tokens::{
    CONTROL_HEIGHT, HAIRLINE, RADIUS_BADGE, RADIUS_CONTROL, REVEAL_OFFSET, SPACE_LG, SPACE_MD,
    SPACE_SM, SPACE_XS, TYPE_BODY, TYPE_CAPTION, TYPE_HEADLINE, TYPE_LABEL, TYPE_MONO,
};
use crate::{Surface, surface};
use common_utils::string_utils::{display_line, error_preview};
use rune::{
    Color, El, KeyEvent, LiveRegion, OverscrollBehavior, ScrollSpec, TextEdit, TextStyle,
    Transition, Tx, col, el, row, spacer, text, text_input,
};
use rune_kit::{Kit, ScrollBar, SegmentedControl, State, TextInput};

/// A caption label over a selectable monospace value, for paths and ids.
pub fn detail_row(k: &Kit, label: &str, value: &str) -> El {
    col()
        .gap(SPACE_XS)
        .w_full()
        .child(text(label).font(TYPE_CAPTION).color(k.c.text_muted))
        .child(
            text(value)
                .font(TYPE_MONO)
                .color(k.c.text_base)
                .wrap_anywhere()
                .selectable(true),
        )
}

/// A form label over a control that draws none of its own, such as a mode picker.
pub fn field_label(k: &Kit, label: &str) -> El {
    text(label).font(TYPE_LABEL).color(k.c.text_base)
}

/// A muted caption line, for form notes.
pub fn caption(k: &Kit, line: &str) -> El {
    text(line).font(TYPE_CAPTION).color(k.c.text_muted).wrap()
}

/// A field's issue under it, in the danger color.
pub fn issue(k: &Kit, line: &str) -> El {
    text(line).font(TYPE_CAPTION).color(k.c.danger.fg).wrap()
}

/// A caption asking the user to look before going on, in the warning color.
pub fn warning(k: &Kit, line: &str) -> El {
    text(line).font(TYPE_CAPTION).color(k.c.warning.fg).wrap()
}

/// A full-width hairline, as under a header or over a footer.
pub fn hairline(k: &Kit) -> El {
    el().w_full().h(HAIRLINE).fill(k.c.border_weak)
}

/// A section header in a form or a sidebar.
pub fn section_header(k: &Kit, title: &str) -> El {
    text(title)
        .font(TYPE_HEADLINE)
        .color(k.c.text_base)
        .mt(SPACE_LG)
}

/// `content` entering and leaving with the field-reveal treatment: a fade and a
/// [`REVEAL_OFFSET`] rise on the control spring.
pub fn reveal(content: El) -> El {
    content.transition(
        Transition::opacity()
            .combined(Transition::offset(0.0, REVEAL_OFFSET))
            .springs(CONTROL_PAIR),
    )
}

/// The fixed row under an area: a full-width hairline over a row keyed `key`, at least a
/// control tall plus [`SPACE_MD`] above and below whatever the status says, with
/// [`SPACE_LG`] side insets. `status` leads and takes the width `buttons` leave; with none,
/// nothing is mounted in its place. The status wraps or cuts as the caller built it.
pub fn action_row(k: &Kit, key: &str, status: Option<El>, buttons: Vec<El>) -> El {
    col()
        .w_full()
        .child(hairline(k))
        .child(status_and_buttons(key, status, buttons))
}

/// [`action_row`] under a centred form column at most `form_width` wide, in an area with
/// [`SPACE_LG`] side insets: the hairline still spans the area, and the status and the buttons end
/// at the column's edges.
pub fn form_action_row(
    k: &Kit,
    key: &str,
    form_width: f32,
    status: Option<El>,
    buttons: Vec<El>,
) -> El {
    col()
        .w_full()
        .items_center()
        .child(hairline(k))
        .child(status_and_buttons(key, status, buttons).max_w(form_width + 2.0 * SPACE_LG))
}

/// The row of an action row, keyed `key`, with its insets.
fn status_and_buttons(key: &str, status: Option<El>, buttons: Vec<El>) -> El {
    // A row, so a status that grows takes the width; in a column it would grow in height and
    // leave the wrapper with none of its own.
    let status = match status {
        Some(status) => row().grow(1.0).min_w(0.0).center_y().child(status),
        None => spacer(),
    };
    row()
        .key(key)
        .w_full()
        .min_h(CONTROL_HEIGHT + 2.0 * SPACE_MD)
        .gap(SPACE_MD)
        .center_y()
        .px(SPACE_LG)
        .py(SPACE_MD)
        .child(status)
        .child(row().gap(SPACE_SM).center_y().children(buttons))
}

/// A button that can keep the keyboard focus when its own press makes it unavailable: while the
/// work or the dialog the press started goes on, or because the press left it nothing to do.
pub trait KeepsFocus {
    /// Lets this built button, which the kit draws as disabled or `Loading`, hold the focus while
    /// `unavailable`. It still ignores every press and reads as disabled. Without this, the focus
    /// of a button that becomes disabled moves to the control next to it, where the next key goes.
    #[must_use]
    fn keep_focus_while(self, unavailable: bool) -> Self;
}

impl KeepsFocus for El {
    fn keep_focus_while(self, unavailable: bool) -> Self {
        if unavailable {
            self.disabled(false).focusable(true).aria_disabled(true)
        } else {
            self
        }
    }
}

/// A segmented choice keyed `key` over `labels`, named `label` for assistive technology, with
/// `selected` showing. A press on a segment calls `on_pick` with its index. When `enabled` is
/// false every segment reads as disabled, takes no focus, and a press calls nothing.
pub fn choice_switch<S: 'static>(
    k: &Kit,
    key: &str,
    label: &str,
    labels: &[&str],
    selected: usize,
    enabled: bool,
    on_pick: impl Fn(&mut S, usize, &mut Tx) + Clone + 'static,
) -> El {
    let mut control = SegmentedControl::new(labels, Some(selected)).label(label);
    if enabled {
        control = control.on_pick(on_pick);
    } else {
        for index in 0..labels.len() {
            control = control.segment_state(index, State::Disabled);
        }
    }
    control.build(k).key(key)
}

/// What a [`status_line`] says with its color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Progress and outcomes that need no action.
    Muted,
    /// A failure.
    Danger,
    /// Something to look at that stopped nothing.
    Warning,
}

/// How a [`status_line`] fits its width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusLines {
    /// Wraps onto as many lines as the text needs.
    Wrap,
    /// One line, cut with an ellipsis at the width.
    One,
}

/// A caption keyed `key` that reports a status: `message` on one line in the tone's color, with
/// control and bidirectional characters as spaces, cut at 140 characters with "…". Assistive
/// technology gets it as a `status` in a polite live region named by what shows; when the
/// message was cut, the whole of it (cleaned the same way) is its description.
pub fn status_line(k: &Kit, key: &str, tone: Tone, lines: StatusLines, message: &str) -> El {
    let preview = error_preview(message);
    let color = match tone {
        Tone::Muted => k.c.text_muted,
        Tone::Danger => k.c.danger.fg,
        Tone::Warning => k.c.warning.fg,
    };
    let line = text(preview.shown.as_str()).font(TYPE_CAPTION).color(color);
    let line = match lines {
        StatusLines::Wrap => line.wrap(),
        StatusLines::One => line.truncate(),
    };
    let mut status = col()
        .key(key)
        .role("status")
        .label(preview.shown.as_str())
        .live_region(LiveRegion::Polite)
        .w_full()
        .min_w(0.0)
        .child(line.a11y_hidden());
    if preview.cut {
        status = status.description(display_line(message.chars()));
    }
    status
}

/// What a [`line_field`] shows beyond its text.
#[derive(Clone, Copy, Debug)]
pub struct LineFieldSpec<'a> {
    /// The field's key; focus moves there. Its issue line is keyed `{key}-issue`.
    pub key: &'a str,
    /// The visible label and the accessible name.
    pub label: &'a str,
    /// The faint text an empty field shows; empty for none.
    pub placeholder: &'a str,
    /// What is wrong with the field's value; it shows under the field as a danger status.
    pub issue: Option<&'a str>,
}

/// A label over a single-line field. `on_key` sees every key before the field does, so a
/// window's shortcuts work while the field has focus; `on_change` runs after every edit the
/// field makes. The field carries the name, so the visible label stays out of the
/// accessibility tree.
///
/// The kit's `TextField` has no key hook: a focused one takes a shortcut such as `mod+enter`
/// for itself and passes nothing on.
pub fn line_field<S: 'static>(
    k: &Kit,
    spec: LineFieldSpec<'_>,
    edit: &TextEdit,
    access: fn(&mut S) -> &mut TextEdit,
    on_key: impl Fn(&mut S, &KeyEvent, &mut Tx) -> bool + 'static,
    on_change: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let mut input = TextInput::new(edit)
        .label(spec.label)
        .width(None)
        .invalid(spec.issue.is_some())
        .on_edit(access)
        .on_key(on_key)
        .on_change(on_change);
    if !spec.placeholder.is_empty() {
        input = input.placeholder(spec.placeholder);
    }
    let mut field = col()
        .w_full()
        .gap(SPACE_XS)
        .child(field_label(k, spec.label).a11y_hidden())
        .child(input.build(k).key(spec.key));
    if let Some(issue) = spec.issue {
        field = field.child(status_line(
            k,
            &format!("{}-issue", spec.key),
            Tone::Danger,
            StatusLines::Wrap,
            issue,
        ));
    }
    field
}

/// How tall a text editor is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EditorHeight {
    /// At least `min_lines` lines of the editor's type role tall, growing to the space it is
    /// given.
    Fill { min_lines: f32 },
    /// Exactly `lines` lines of the editor's type role tall, never growing.
    Fixed { lines: f32 },
}

/// What a text editor shows beyond its text.
#[derive(Clone, Copy, Debug)]
pub struct EditorSpec<'a> {
    /// The shell's key; focus moves there.
    pub key: &'a str,
    /// The accessible name.
    pub label: &'a str,
    /// The faint text an empty editor shows.
    pub placeholder: &'a str,
    /// The accessible description, when there is one.
    pub description: Option<&'a str>,
    pub invalid: bool,
    pub height: EditorHeight,
    /// The type role of the text; a line of it is the unit of `height`.
    pub font: TextStyle,
}

/// A multi-line editor for short lines such as `key=value`: the look of [`text_editor`], a
/// fixed `spec.height` that never grows, long lines broken anywhere (values such as ids and
/// URLs have no spaces), and a viewport that scrolls only once there is text, so an empty box
/// never takes the wheel from a scrolling pane around it; such a pane also needs
/// [`show_focused_editor`]. `on_key` sees every key first, as in [`text_editor`].
pub fn lines_editor<S: 'static>(
    k: &Kit,
    spec: EditorSpec<'_>,
    edit: &TextEdit,
    access: fn(&mut S) -> &mut TextEdit,
    on_key: impl Fn(&mut S, &KeyEvent, &mut Tx) -> bool + 'static,
) -> El {
    text_editor(k, spec, edit, access, on_key, |_: &mut S, _: &mut Tx| {})
}

/// A multi-line editor in `spec.font` with the kit field's look, scrolling inside its box. A
/// `Fill` editor grows to the space it is given; a `Fixed` one breaks long lines anywhere and
/// scrolls only once it holds text. The box never springs as lines are typed. There is no
/// `on_submit`, and `on_key` sees every key first: a plain Return reaches it untyped, so
/// `on_key` inserts the newline. `on_change` runs after every edit the field itself makes
/// (typing, paste, undo), not after `on_key`'s.
///
/// The kit's `TextArea` sets its own UI type with no way to change it and springs its height
/// on every new line.
pub fn text_editor<S: 'static>(
    k: &Kit,
    spec: EditorSpec<'_>,
    edit: &TextEdit,
    access: fn(&mut S) -> &mut TextEdit,
    on_key: impl Fn(&mut S, &KeyEvent, &mut Tx) -> bool + 'static,
    on_change: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let c = &k.c;
    let mut field = text_input(edit, spec.font)
        .key("input")
        .w_full()
        .color(c.text_base)
        .placeholder(spec.placeholder, c.text_faint)
        .caret(c.text_base, k.selection())
        .label(spec.label)
        .invalid(spec.invalid)
        .on_edit(access)
        .on_input_key(on_key)
        .on_input_change(on_change);
    if let Some(description) = spec.description {
        field = field.description(description);
    }
    let line = spec.font.line_px();
    // (viewport, whether it scrolls, whether the shell grows to the space it is given)
    let (viewport, scrolls, fills) = match spec.height {
        EditorHeight::Fill { min_lines } => (
            col().grow(1.0).min_h(min_lines * line).child(field),
            true,
            true,
        ),
        EditorHeight::Fixed { lines } => (
            col().h(lines * line).child(field.wrap_anywhere()),
            !edit.text.is_empty(),
            false,
        ),
    };
    let mut viewport = viewport.key("scroll").w_full();
    if scrolls {
        viewport = viewport
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .overscroll_behavior_y(OverscrollBehavior::Contain)
            .scroll_bar(k);
    }
    let mut shell = col()
        .key(spec.key)
        .role("textbox")
        .w_full()
        .padding(SPACE_SM)
        .radius(RADIUS_CONTROL)
        .fill(c.bg_base)
        .child(viewport);
    if fills {
        shell = shell.grow(1.0).min_h(0.0);
    }
    if spec.invalid {
        shell = shell.outline(HAIRLINE, -HAIRLINE, c.danger.fg);
    } else if edit.focused {
        shell = shell.outline(HAIRLINE, -HAIRLINE, c.border_focus);
    } else {
        for shadow in k.shadow_layers(k.elevation.input()) {
            shell = shell.box_shadow(shadow);
        }
    }
    shell
}

/// Scrolls the pane around the editor keyed `key` until the editor shows, once each time the
/// keyboard brings the focus to it. Rune scrolls only the nearest viewport around a focused
/// input, and that one is the editor's own.
///
/// `layer` must sit outside the pane: the element this pushes reports its place when it mounts
/// and each time it moves, and inside the pane it would move with every scroll.
pub fn show_focused_editor<S: 'static>(key: &'static str, edit: &TextEdit, layer: &mut Vec<El>) {
    if !edit.focused {
        return;
    }
    layer.push(
        el().key(format!("{key}-focused"))
            .absolute(0.0, 0.0)
            .on_layout_tx(move |_: &mut S, _: [f32; 4], tx: &mut Tx| {
                if tx.focus_visible() {
                    tx.scroll_into_view(key);
                }
            }),
    );
}

/// The height of a list box that shows `rows` rows.
pub fn list_height(rows: f32) -> f32 {
    rows * CONTROL_HEIGHT + (rows - 1.0) * SPACE_XS + 2.0 * SPACE_SM
}

/// How tall a [`list_box`] is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ListHeight {
    /// Exactly this many rows.
    Rows(f32),
    /// The space its column gives it, and never fewer than `min_rows` rows.
    Fill { min_rows: f32 },
}

/// The rows a [`list_box`] holds.
pub enum ListRows {
    /// Every row, built.
    Built(Vec<El>),
    /// `count` rows in `column`, a column that builds only the rows in view
    /// (`El::virtual_rows`).
    Virtual { count: usize, column: El },
}

/// A list box keyed `key`: a group named `label` holding `rows`, as tall as `height` says and
/// scrolling past it; with no rows, `empty` centred in the box, which keeps its height.
pub fn list_box(
    k: &Kit,
    (key, label): (&str, &str),
    rows: ListRows,
    empty: &str,
    height: ListHeight,
) -> El {
    let column = match rows {
        ListRows::Built(rows) if rows.is_empty() => None,
        ListRows::Built(rows) => Some(col().w_full().gap(SPACE_XS).children(rows)),
        ListRows::Virtual { count: 0, .. } => None,
        ListRows::Virtual { column, .. } => Some(column),
    };
    let body = match column {
        None => col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .center()
            .child(text(empty).font(TYPE_BODY).color(k.c.text_muted).wrap()),
        Some(column) => col()
            .key(format!("{key}-scroll"))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .overscroll_behavior_y(OverscrollBehavior::Contain)
            .child(column)
            .scroll_bar(k),
    };
    let list = col()
        .key(key)
        .role("group")
        .label(label)
        .w_full()
        .padding(SPACE_SM)
        .radius(RADIUS_CONTROL)
        .fill(surface(k, Surface::Content))
        .border(HAIRLINE, k.c.border_weak)
        .child(body);
    match height {
        ListHeight::Rows(rows) => list.h(list_height(rows)),
        ListHeight::Fill { min_rows } => list.grow(1.0).min_h(list_height(min_rows)),
    }
}

/// What a badge says with its colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeTone {
    /// Waiting its turn.
    Waiting,
    /// In progress.
    Running,
    /// Finished.
    Finished,
    /// Skipped, or cannot run.
    Attention,
    /// Failed.
    Failed,
}

impl BadgeTone {
    pub const ALL: [Self; 5] = [
        Self::Waiting,
        Self::Running,
        Self::Finished,
        Self::Attention,
        Self::Failed,
    ];

    /// The tone's name in a contrast report.
    pub fn name(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Running => "running",
            Self::Finished => "finished",
            Self::Attention => "attention",
            Self::Failed => "failed",
        }
    }

    /// The badge's fill and label colors: the kit's neutral and accent badges, and its state
    /// colors for the outcomes.
    pub fn colors(self, k: &Kit) -> (Color, Color) {
        match self {
            Self::Waiting => (k.c.layer_02, k.c.text_muted),
            Self::Running => (k.c.bg_accent, k.c.text_contrast),
            Self::Finished => (k.c.success.bg, k.c.success.fg),
            Self::Attention => (k.c.warning.bg, k.c.warning.fg),
            Self::Failed => (k.c.danger.bg, k.c.danger.fg),
        }
    }
}

/// A status badge: `label` in `TYPE_CAPTION` on the tone's fill, `width` wide so the text
/// beside a column of badges aligns. It is hidden from assistive technology; the status it
/// shows belongs in the accessible name of what holds it.
pub fn badge(k: &Kit, label: &str, tone: BadgeTone, width: f32) -> El {
    let (fill, ink) = tone.colors(k);
    row()
        .w(width)
        .child(
            row()
                .px(SPACE_XS)
                .radius(RADIUS_BADGE)
                .fill(fill)
                .center_y()
                .child(text(label).font(TYPE_CAPTION).color(ink)),
        )
        .a11y_hidden()
}

#[cfg(test)]
mod focus_tests;
#[cfg(test)]
mod list_tests;
#[cfg(test)]
mod pane_tests;
#[cfg(test)]
mod row_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod workspace_tests;
