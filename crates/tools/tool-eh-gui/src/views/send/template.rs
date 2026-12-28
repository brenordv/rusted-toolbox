//! The element keys of the Template switch's parts of the Send section.

use common_gui_capture::views::compose::TemplateKeys;

/// The Template switch's key.
pub const SWITCH_KEY: &str = "send-template-switch";
/// The "Show placeholders" button's key.
pub const PLACEHOLDERS_KEY: &str = "send-placeholders";
/// The placeholder list's scroll viewport key.
pub const PLACEHOLDER_LIST_KEY: &str = "send-placeholder-list";
/// The sample block's key.
pub const SAMPLE_KEY: &str = "send-sample";
/// The "Regenerate" button's key.
pub const REGENERATE_KEY: &str = "send-regenerate";

pub const TEMPLATE_KEYS: TemplateKeys = TemplateKeys {
    switch: SWITCH_KEY,
    placeholders: PLACEHOLDERS_KEY,
    list: PLACEHOLDER_LIST_KEY,
    sample: SAMPLE_KEY,
    regenerate: REGENERATE_KEY,
    area: "send-sample-area",
};
