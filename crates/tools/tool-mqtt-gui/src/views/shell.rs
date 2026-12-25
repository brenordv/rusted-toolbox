//! The window frame: the toolbar with the section switch and the connection controls, the sidebar,
//! and the content area.

use super::inspector::{EXPORT_INSPECTOR, READ_INSPECTOR};
use super::{areas, details, form_broker, sections};
use crate::app::dispatch;
use crate::state::{
    AppState, ConnectionState, Input, ListSection, LogKind, SheetPurpose, Subscription, broker_line,
};
use common_gui_capture::session_log::LogLine;
use common_gui_capture::views::display_path;
use common_gui_capture::views::inspector::inspector_pane;
use common_gui_capture::views::pill::{log_file_row, session_log_section};
use common_gui_rune::notices::details_button;
use common_gui_rune::tokens::{FRAME_INSET, SPACE_LG, SPACE_SM, TYPE_HEADLINE};
use common_gui_rune::{Surface, icons, parts, surface};
use common_utils::string_utils::{display_line, error_preview};
use rune::{Color, Cx, El, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Kit, PaneState, Placement, Popover, SplitView, Toolbar};

/// The key of the kit split view's root, the element that fills the window.
const SHELL_KEY: &str = "shell";
/// The connection pill in the toolbar.
pub const PILL_KEY: &str = "pill";
/// The connection popover's scroll viewport.
pub const PILL_SCROLL_KEY: &str = "pill-popover-scroll";
/// The toolbar's Connect.
pub const CONNECT_TOOLBAR_KEY: &str = "connect";
/// The toolbar's Disconnect.
pub const DISCONNECT_KEY: &str = "disconnect";
/// The toolbar's controls that can take the focus, the section switch aside.
pub(super) const TOOLBAR_KEYS: [&str; 3] = [PILL_KEY, CONNECT_TOOLBAR_KEY, DISCONNECT_KEY];

pub fn shell(s: &AppState, cx: &Cx<AppState>, k: &Kit, dark: bool, layer: &mut Vec<El>) -> El {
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
        .child(
            text(super::OS_TITLE)
                .font(TYPE_HEADLINE)
                .color(k.c.text_base),
        )
        .child(areas::section_switch(s, k));
    let toolbar = Toolbar::new().leading(leading).trailing(trailing);
    let main = col()
        .key("content")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(surface(k, Surface::Content))
        .on_key(areas::area_keys)
        .child(sections::content(s, cx, k, dark, layer));

    let fit = cx
        .layout_with(SHELL_KEY, |rect| rect[2].floor())
        .map(|window| s.pane_fit(window));
    let shown = |pane: &PaneState, width: Option<f32>| {
        let mut pane = *pane;
        if let Some(width) = width {
            pane.set_width(width);
        }
        pane
    };
    let sidebar = sections::sidebar(s, cx, k, layer).on_key(areas::area_keys);
    let split = SplitView::new(main)
        .sidebar(
            &shown(&s.sidebar, fit.map(|fit| fit.sidebar)),
            AppState::held_pane,
            sidebar,
        )
        .toolbar(toolbar)
        .titlebar_inset(cx.titlebar_inset())
        .frame_inset(FRAME_INSET)
        .reduced_motion(cx.is_reduced_motion());
    let inspector = fit.and_then(|fit| fit.inspector);
    let split = match s.section.list() {
        Some(ListSection::Read) => split.inspector(
            &shown(&s.read.inspector.pane, inspector),
            AppState::held_inspector,
            inspector_pane(s, k, ListSection::Read, &READ_INSPECTOR).on_key(areas::area_keys),
        ),
        Some(ListSection::Export) => split.inspector(
            &shown(&s.archive.inspector.pane, inspector),
            AppState::held_export_inspector,
            inspector_pane(s, k, ListSection::Export, &EXPORT_INSPECTOR).on_key(areas::area_keys),
        ),
        None => split,
    };
    // The panes' handlers cannot read the view's layout, so they read the copy the layout report
    // leaves in the state; the view reads the layout itself, so the panes fit in the frame a
    // resize lands in.
    split
        .build(k)
        .on_layout_tx(|s: &mut AppState, rect: [f32; 4], tx: &mut Tx| {
            s.window_width = Some(rect[2].floor());
            tx.live_only();
        })
}

/// The pill's dot color and label for each connection state. A connected session whose feed
/// stopped says so, also while it reconnects: a session that works reports then too.
fn pill_status(k: &Kit, connection: &ConnectionState, feed_stale: bool) -> (Color, String) {
    match connection {
        ConnectionState::Disconnected => (k.c.icon_faint, "Not connected".to_owned()),
        ConnectionState::Connecting { session: None, .. } => {
            (k.c.warning.fg, "Preparing".to_owned())
        }
        ConnectionState::Connecting {
            session: Some(_),
            retry_error: None,
            ..
        } => (k.c.warning.fg, "Connecting".to_owned()),
        ConnectionState::Connecting {
            session: Some(_),
            retry_error: Some(_),
            ..
        } => (k.c.warning.fg, "Retrying".to_owned()),
        ConnectionState::Connected { .. } if feed_stale => {
            (k.c.warning.fg, "Not receiving updates".to_owned())
        }
        ConnectionState::Connected {
            reconnecting: Some(_),
            ..
        } => (k.c.warning.fg, "Reconnecting".to_owned()),
        ConnectionState::Connected {
            reconnecting: None,
            subscription,
            ..
        } => {
            let what = match subscription {
                Subscription::Pending { .. } => "subscribing".to_owned(),
                Subscription::Answered { granted, .. } => sections::topic_filters(*granted),
            };
            (k.c.success.fg, format!("Connected · {what}"))
        }
        ConnectionState::Stopping { .. } => (k.c.warning.fg, "Finishing session".to_owned()),
        ConnectionState::Failed(_) => (k.c.danger.fg, "Failed".to_owned()),
    }
}

/// The connection pill; pressing it shows the connection's details and its session log.
fn pill(s: &AppState, k: &Kit, layer: &mut Vec<El>) -> El {
    let (dot, label) = pill_status(k, &s.connection, s.read.live.feed_stale);
    let mut face = parts::pill_face(k, dot, &label);
    let unseen = s.session_log.unseen();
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
                s.session_log.seen();
            }
        });

    let broker = match s.connection.target() {
        Some(config) => broker_line(&config.target),
        None => form_broker(s),
    };
    let mut rows = vec![
        parts::detail_row(k, "Broker", &broker),
        parts::detail_row(k, "Profile", &s.profile_label()),
        parts::detail_row(k, "Data folder", &display_path(s.data_paths().base())),
        log_file_row(k, &s.file_logging),
        parts::detail_row(k, "Version", env!("CARGO_PKG_VERSION")),
    ];
    if let Some((_, error)) = details::shown_error(&s.connection) {
        let preview = error_preview(error);
        rows.push(parts::detail_row(k, "Error", &preview.shown));
        if preview.cut {
            rows.push(details_button(
                k,
                "pill-error-details",
                |s: &mut AppState, tx: &mut Tx| {
                    // The popover closes as the details open; focus returns to the pill.
                    if details::open_error(s) {
                        tx.focus(PILL_KEY, false);
                    }
                },
            ));
        }
    }
    if s.session_log.lines().len() > 0 {
        rows.push(session_log_section(
            k,
            &s.session_log,
            log_label,
            |s: &AppState| &s.session_log,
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

/// A session-log line's label: its time and what it reports.
fn log_label(line: &LogLine<LogKind>) -> String {
    let what = match line.kind {
        LogKind::Error => "Error",
        LogKind::Connection => "Connection",
    };
    format!("{} · {what}", line.at.format("%H:%M:%S UTC"))
}

/// Connect opens the sheet, except while a publish runs, which the line under the toolbar says;
/// Disconnect stops the session; nothing is pressable while finishing, which the pill beside it
/// says.
fn connection_button(s: &AppState, k: &Kit) -> El {
    match &s.connection {
        ConnectionState::Disconnected | ConnectionState::Failed(_) => {
            let publishing = s.publish.run.is_running();
            let connect = Button::new("Connect")
                .variant(ButtonVariant::Neutral)
                .icon(&icons::CONNECT)
                .disabled(publishing)
                .on_press(|s: &mut AppState| dispatch(s, Input::OpenSheet(SheetPurpose::Connect)))
                .build(k)
                .key(CONNECT_TOOLBAR_KEY);
            if publishing {
                connect.description(sections::PUBLISH_RUNNING)
            } else {
                connect
            }
        }
        ConnectionState::Connecting { .. } | ConnectionState::Connected { .. } => {
            Button::new("Disconnect")
                .variant(ButtonVariant::Ghost)
                .icon(&icons::DISCONNECT)
                .on_press(|s: &mut AppState| dispatch(s, Input::DisconnectPressed))
                .build(k)
                .key(DISCONNECT_KEY)
        }
        ConnectionState::Stopping { .. } => Button::new("Finishing")
            .variant(ButtonVariant::Ghost)
            .disabled(true)
            .build(k)
            .key("finishing"),
    }
}
