//! The window frame: toolbar with the section switch and the connection controls, the sidebar,
//! and the content area.

use super::areas::show_section;
use super::inspector::{EXPORT_INSPECTOR, READ_INSPECTOR};
use super::{details, export, sections, send};
use crate::app::dispatch;
use crate::read::LogKind;
use crate::state::{
    AppState, ConnectionState, Input, ListSection, PICKER_WORDS, Pane, Section, SheetPurpose,
    error_preview,
};
use common_gui_capture::profiles::home_label;
use common_gui_capture::session_log::LogLine;
use common_gui_capture::views::display_path;
use common_gui_capture::views::inspector::inspector_pane;
use common_gui_capture::views::pill::{log_file_row, session_log_section};
use common_gui_rune::notices::details_button;
use common_gui_rune::parts::choice_switch;
use common_gui_rune::tokens::{FRAME_INSET, SPACE_LG, SPACE_SM, TYPE_HEADLINE};
use common_gui_rune::{Surface, icons, parts, surface};
use common_utils::string_utils::display_line;
use rune::{Color, Cx, El, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Kit, PaneState, Placement, Popover, SplitView, Toolbar};

/// The key of the kit split view's root, the element that fills the window.
const SHELL_KEY: &str = "shell";
/// The section switch in the toolbar.
pub const SECTIONS_KEY: &str = "sections";
/// The connection pill in the toolbar.
const PILL_KEY: &str = "pill";
/// The connection popover's scroll viewport.
pub const PILL_SCROLL_KEY: &str = "pill-popover-scroll";

pub fn shell(s: &AppState, cx: &Cx<AppState>, k: &Kit, dark: bool, layer: &mut Vec<El>) -> El {
    let sections = choice_switch(
        k,
        SECTIONS_KEY,
        "Section",
        &Section::LABELS,
        s.section.index(),
        true,
        show_section,
    );
    let trailing = row()
        .gap(SPACE_SM)
        .center_y()
        .pr(cx.chrome_insets().trailing)
        .child(pill(s, k, layer))
        .child(connection_button(s, k));
    // The section switch sits in the leading slot: the kit pins a centre slot across the whole
    // band, where the connection pill would draw over it.
    let leading = row()
        .gap(SPACE_LG)
        .center_y()
        .child(text("eh").font(TYPE_HEADLINE).color(k.c.text_base))
        .child(sections);
    let toolbar = Toolbar::new().leading(leading).trailing(trailing);

    let content = match s.section {
        Section::Read => sections::read(s, cx, k, dark, layer).key("read"),
        Section::Export => export::content(s, cx, k, dark, layer).key("export"),
        Section::Send => send::content(s, k, layer).key("send"),
    };
    let section = col()
        .key("section")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(content);
    let main = col()
        .key("content")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(surface(k, Surface::Content))
        .children(sections::reason_row(s, k))
        .child(section);

    let window = cx.layout_with(SHELL_KEY, |rect| rect[2].floor());
    let fit = window.map(|window| s.pane_fit(window, s.section.list()));
    let shown = |pane: &PaneState, width: Option<f32>| {
        let mut pane = *pane;
        if let Some(width) = width {
            pane.set_width(width);
        }
        pane
    };

    let sidebar = sections::sidebar(s, cx, k, layer);
    let split = SplitView::new(main)
        .sidebar(
            &shown(&s.sidebar, fit.map(|fit| fit.sidebar)),
            |s: &mut AppState| s.held_pane(Pane::Sidebar),
            sidebar,
        )
        .toolbar(toolbar)
        .titlebar_inset(cx.titlebar_inset())
        .frame_inset(FRAME_INSET)
        .reduced_motion(cx.is_reduced_motion());
    let inspector_shown = fit.and_then(|fit| fit.inspector);
    let split = match s.section.list() {
        Some(ListSection::Read) => split.inspector(
            &shown(&s.read.inspector.pane, inspector_shown),
            |s: &mut AppState| s.held_pane(Pane::Inspector(ListSection::Read)),
            inspector_pane(s, k, ListSection::Read, &READ_INSPECTOR),
        ),
        Some(ListSection::Export) => split.inspector(
            &shown(&s.archive.inspector.pane, inspector_shown),
            |s: &mut AppState| s.held_pane(Pane::Inspector(ListSection::Export)),
            inspector_pane(s, k, ListSection::Export, &EXPORT_INSPECTOR),
        ),
        None => split,
    };
    // The panes' handlers cannot read the view's layout, so they read this copy; no view
    // reads it. The view reads the layout itself so the panes fit in the frame a resize lands
    // in; between reports the copy can be a point off that read.
    split
        .build(k)
        .on_layout_tx(|s: &mut AppState, rect: [f32; 4], tx: &mut Tx| {
            s.window_width = Some(rect[2].floor());
            tx.live_only();
        })
}

/// The pill's dot color and label for each connection state; a connected session whose feed
/// stopped says so.
fn pill_status(k: &Kit, connection: &ConnectionState, feed_stale: bool) -> (Color, String) {
    match connection {
        ConnectionState::Disconnected => (k.c.icon_faint, "Not connected".to_owned()),
        ConnectionState::Connecting { session: None, .. } => {
            (k.c.warning.fg, "Preparing".to_owned())
        }
        ConnectionState::Connecting {
            session: Some(_), ..
        } => (k.c.warning.fg, "Connecting".to_owned()),
        ConnectionState::Connected { .. } if feed_stale => {
            (k.c.warning.fg, "Not receiving updates".to_owned())
        }
        ConnectionState::Connected { partitions, .. } => (
            k.c.success.fg,
            format!("Connected · {}", sections::partitions(partitions.len())),
        ),
        ConnectionState::Stopping { .. } => (k.c.warning.fg, "Finishing session".to_owned()),
        ConnectionState::Failed(_) => (k.c.danger.fg, "Failed".to_owned()),
    }
}

/// The connection pill; pressing it shows the data folder, log file, version, and any error.
fn pill(s: &AppState, k: &Kit, layer: &mut Vec<El>) -> El {
    let (dot, label) = pill_status(k, &s.connection, s.read.live.feed_stale);
    let mut face = parts::pill_face(k, dot, &label);
    let unseen = s.read.log.unseen();
    if unseen > 0 {
        let unseen = u32::try_from(unseen).unwrap_or(u32::MAX);
        face = face.child(parts::warning_count(k, unseen));
    }
    let name = match s.home().profile_name() {
        Some(profile) => format!(
            "Connection: {label}, profile {}",
            display_line(profile.chars())
        ),
        None => format!("Connection: {label}"),
    };
    let face = face
        .key(PILL_KEY)
        .role("button")
        .label(name)
        .on_press(|s: &mut AppState| {
            s.pill_open = !s.pill_open;
            if s.pill_open {
                s.read.log.seen();
            }
        });

    let folder = display_path(s.data_paths().base());
    let mut rows = vec![
        parts::detail_row(k, "Profile", &home_label(s.home(), &PICKER_WORDS)),
        parts::detail_row(k, "Data folder", &folder),
        log_file_row(k, &s.file_logging),
        parts::detail_row(k, "Version", env!("CARGO_PKG_VERSION")),
    ];
    if let ConnectionState::Failed(failure) = &s.connection {
        let preview = error_preview(&failure.text);
        rows.push(parts::detail_row(k, "Error", &preview.shown));
        if preview.cut {
            rows.push(details_button(
                k,
                "pill-error-details",
                |s: &mut AppState, tx: &mut Tx| {
                    // The popover closes as the modal opens; focus returns to the pill.
                    if details::open_failure(s) {
                        tx.focus(PILL_KEY, false);
                    }
                },
            ));
        }
    }
    if s.read.log.lines().len() > 0 {
        rows.push(session_log_section(
            k,
            &s.read.log,
            log_label,
            |s: &AppState| &s.read.log,
            PILL_KEY,
        ));
    }

    Popover::new("pill-popover")
        .trigger(face)
        .title("Connection")
        .padding(0.0)
        .child(parts::popover_body(k, PILL_SCROLL_KEY, rows))
        .open(s.pill_open)
        .placement(Placement::Bottom)
        .on_close(|s: &mut AppState| s.pill_open = false)
        .build(k, layer)
}

/// A session-log line's label: its time, what it reports, and its partition.
fn log_label(line: &LogLine<LogKind>) -> String {
    let what = match line.kind {
        LogKind::Error => "Error",
        LogKind::PartitionEnded => "Partition ended",
    };
    let partition = line.source.as_deref().map_or(String::new(), |partition| {
        format!(", partition {partition}")
    });
    format!("{} · {what}{partition}", line.at.format("%H:%M:%S UTC"))
}

/// Connect opens the sheet, except while a send runs, which the line under the toolbar says;
/// Disconnect stops the session; nothing is pressable while finishing, which the pill beside it
/// says.
fn connection_button(s: &AppState, k: &Kit) -> El {
    match &s.connection {
        ConnectionState::Disconnected | ConnectionState::Failed(_) => {
            let refused = sections::connect_refused(s);
            let connect = Button::new("Connect")
                .variant(ButtonVariant::Neutral)
                .icon(&icons::CONNECT)
                .disabled(refused.is_some())
                .on_press(|s: &mut AppState| dispatch(s, Input::OpenSheet(SheetPurpose::Connect)))
                .build(k)
                .key("connect");
            match refused {
                Some(reason) => connect.description(reason),
                None => connect,
            }
        }
        ConnectionState::Connecting { .. } | ConnectionState::Connected { .. } => {
            Button::new("Disconnect")
                .variant(ButtonVariant::Ghost)
                .icon(&icons::DISCONNECT)
                .on_press(|s: &mut AppState| dispatch(s, Input::DisconnectPressed))
                .build(k)
                .key("disconnect")
        }
        ConnectionState::Stopping { .. } => Button::new("Finishing")
            .variant(ButtonVariant::Ghost)
            .disabled(true)
            .build(k)
            .key("finishing"),
    }
}
