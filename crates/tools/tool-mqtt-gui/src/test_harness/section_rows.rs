//! The sweeps' rows for the Export and the Publish section, the sheet a publish opens, and the
//! toasts fanned out.

use super::scenes::{
    PICKER, archive_unreadable, bulk_done, bulk_running, composed, export_section,
    placeholders_open, publish_failed_long, publish_refused, publish_sheet, published, publishing,
    searched, searched_inspecting, searching, template, toasts_fanned,
};
use super::sweep_tests::Row;
use crate::views::publish::sidebar::{RETAIN_KEY, TARGET_KEY};
use crate::views::publish::{CANCEL_KEY, DETAILS_KEY, PUBLISH_KEY, TEMPLATE_KEYS};
use crate::views::{CONNECT_TOOLBAR_KEY, DONE_KEY, EXPORT_METADATA_KEY, PILL_KEY, TLS_KEY};
use common_gui_capture::views::profiles::NEW_PROFILE_KEY;

/// The three parts of the section switch.
const SWITCH: [&str; 3] = ["toolbar/segment0", "toolbar/segment1", "toolbar/segment2"];

const SEARCH: &str = "archive-search-button";
const CLEAR: &str = "archive-clear";

pub(super) const SECTIONS: &[Row] = &[
    Row {
        name: "export, not searched",
        build: export_section,
        reachable: &[
            SEARCH,
            CLEAR,
            CONNECT_TOOLBAR_KEY,
            PILL_KEY,
            SWITCH[0],
            SWITCH[1],
            SWITCH[2],
        ],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "export, searching",
        build: searching,
        reachable: &[CONNECT_TOOLBAR_KEY],
        disabled: &[SEARCH],
        covered: &[],
    },
    Row {
        name: "export, results",
        build: searched,
        reachable: &["s1", "bulk-options", "bulk-export", SEARCH],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "export, results with the inspector",
        build: searched_inspecting,
        reachable: &[
            "s1",
            "inspector-close",
            "copy-body",
            "copy-json",
            EXPORT_METADATA_KEY,
            "export-message",
            "bulk-options",
            "bulk-export",
            SEARCH,
        ],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "export, an export that runs",
        build: bulk_running,
        reachable: &["s1", "bulk-cancel"],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "export, an export that ended",
        build: bulk_done,
        reachable: &["s1", "bulk-done"],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "export, an archive that can't be searched",
        build: archive_unreadable,
        reachable: &["archive-error-details", SEARCH],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "publish, composed",
        build: composed,
        reachable: &[
            PUBLISH_KEY,
            TARGET_KEY,
            RETAIN_KEY,
            TEMPLATE_KEYS.switch,
            CONNECT_TOOLBAR_KEY,
            PILL_KEY,
            SWITCH[0],
            SWITCH[1],
            SWITCH[2],
        ],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "publish, a press that an issue refused",
        build: publish_refused,
        reachable: &[PUBLISH_KEY, TARGET_KEY],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "publish, a run",
        build: publishing,
        reachable: &[CANCEL_KEY, PILL_KEY],
        disabled: &[PUBLISH_KEY, TARGET_KEY, CONNECT_TOOLBAR_KEY],
        covered: &[],
    },
    Row {
        name: "publish, a run that ended",
        build: published,
        reachable: &[PUBLISH_KEY, TARGET_KEY, CONNECT_TOOLBAR_KEY],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "publish, a run that failed for a long reason",
        build: publish_failed_long,
        reachable: &[PUBLISH_KEY, DETAILS_KEY],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "publish, a template",
        build: template,
        reachable: &[
            PUBLISH_KEY,
            TEMPLATE_KEYS.switch,
            TEMPLATE_KEYS.placeholders,
            TEMPLATE_KEYS.regenerate,
        ],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "publish, the placeholder list",
        build: placeholders_open,
        reachable: &[],
        disabled: &[],
        covered: &[PUBLISH_KEY],
    },
    Row {
        name: "publish, the sheet of its broker",
        build: publish_sheet,
        reachable: &[PICKER, NEW_PROFILE_KEY, TLS_KEY, DONE_KEY],
        disabled: &[],
        covered: &[PUBLISH_KEY, TARGET_KEY],
    },
    Row {
        name: "three toasts, fanned out",
        build: toasts_fanned,
        reachable: &[
            "toast-1-details",
            "toast-2-details",
            "toast-3-details",
            "toast-1-close",
            CONNECT_TOOLBAR_KEY,
            PILL_KEY,
            SWITCH[0],
            SWITCH[1],
            SWITCH[2],
        ],
        disabled: &[],
        covered: &[],
    },
];
