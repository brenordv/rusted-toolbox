//! The time and text fields of a rules form. Each sidebar adds its own header, buttons, and
//! notes.

use crate::rules::{RulesForm, RulesIssues, TextMode, TimeMode, stamp};
use common_gui_rune::keys::is_submit;
use common_gui_rune::parts::{self, LineFieldSpec};
use common_gui_rune::tokens::{SIDEBAR_FIELD_WIDTH, SPACE_SM};
use rune::{El, KeyEvent, TextEdit, Tx, col};
use rune_kit::{Button, ButtonVariant, Kit, Select, SelectAppearance};

/// The time field, or the start of a window.
const TIME_START_KEY: &str = "time-start";
/// The end of a time window.
const TIME_END_KEY: &str = "time-end";
/// The keywords or the pattern.
const TEXT_KEY: &str = "rules-text";

/// One rules form in the app state `S`, named by a zero-sized type per form.
pub trait RulesSlot<S: 'static>: 'static {
    fn form(s: &S) -> &RulesForm;

    fn form_mut(s: &mut S) -> &mut RulesForm;

    /// Return, as a fresh press, in one of the form's fields. Does nothing for a form that only
    /// its buttons apply.
    fn submitted(_: &mut S) {}
}

type EditAccess<S> = fn(&mut S) -> &mut TextEdit;

/// Appends the fields of the form in slot `F` to `form`, with `issues` under the fields they
/// concern. The time select and its fields show only when the form's spec has a time part.
pub fn rules_fields<S: 'static, F: RulesSlot<S>>(
    s: &S,
    k: &Kit,
    layer: &mut Vec<El>,
    issues: &RulesIssues,
    form: El,
) -> El {
    let rules = F::form(s);
    let mut form = form;
    if rules.spec().time {
        form = form
            .child(parts::field_label(k, "Time"))
            .child(time_select::<S, F>(rules, k, layer));
        form = time_fields::<S, F>(rules, k, issues, form);
    }
    let form = form
        .child(parts::field_label(k, "Text"))
        .child(text_select::<S, F>(rules, k, layer));
    match rules.text_mode {
        TextMode::None => form,
        TextMode::Contains | TextMode::Regex => form.child(field::<S, F>(
            k,
            (TEXT_KEY, "Keywords or pattern"),
            &rules.text,
            issues.text.as_deref(),
            |s| &mut F::form_mut(s).text,
        )),
    }
}

fn time_select<S: 'static, F: RulesSlot<S>>(rules: &RulesForm, k: &Kit, layer: &mut Vec<El>) -> El {
    let labels = TimeMode::ALL.map(TimeMode::label);
    Select::new("time-mode", &labels)
        .label("Time")
        .appearance(SelectAppearance::Field)
        .width(SIDEBAR_FIELD_WIDTH)
        .current(Some(rules.time_mode.label()))
        .open(rules.time_open)
        .on_toggle(|s: &mut S| {
            let rules = F::form_mut(s);
            rules.time_open = !rules.time_open;
        })
        .on_close(|s: &mut S| F::form_mut(s).time_open = false)
        .on_choose(|s: &mut S, label: &str, _| {
            let rules = F::form_mut(s);
            if let Some(mode) = TimeMode::from_label(label) {
                rules.time_mode = mode;
            }
            rules.time_open = false;
        })
        .build(k, layer)
}

fn text_select<S: 'static, F: RulesSlot<S>>(rules: &RulesForm, k: &Kit, layer: &mut Vec<El>) -> El {
    let labels = TextMode::ALL.map(TextMode::label);
    Select::new("text-mode", &labels)
        .label("Text")
        .appearance(SelectAppearance::Field)
        .width(SIDEBAR_FIELD_WIDTH)
        .current(Some(rules.text_mode.label()))
        .open(rules.text_open)
        .on_toggle(|s: &mut S| {
            let rules = F::form_mut(s);
            rules.text_open = !rules.text_open;
        })
        .on_close(|s: &mut S| F::form_mut(s).text_open = false)
        .on_choose(|s: &mut S, label: &str, _| {
            let rules = F::form_mut(s);
            if let Some(mode) = TextMode::from_label(label) {
                rules.text_mode = mode;
            }
            rules.text_open = false;
        })
        .build(k, layer)
}

fn time_fields<S: 'static, F: RulesSlot<S>>(
    rules: &RulesForm,
    k: &Kit,
    issues: &RulesIssues,
    form: El,
) -> El {
    let start_label = match rules.time_mode {
        TimeMode::None => return form,
        TimeMode::Between => "Start",
        TimeMode::OlderThan
        | TimeMode::OlderOrEqual
        | TimeMode::NewerThan
        | TimeMode::NewerOrEqual
        | TimeMode::During => "Time (UTC)",
    };
    let form = form.child(time_field::<S, F>(
        k,
        (TIME_START_KEY, start_label),
        &rules.time_start,
        issues.time_start.as_deref(),
        |s| &mut F::form_mut(s).time_start,
    ));
    match rules.time_mode {
        TimeMode::Between => form.child(time_field::<S, F>(
            k,
            (TIME_END_KEY, "End"),
            &rules.time_end,
            issues.time_end.as_deref(),
            |s| &mut F::form_mut(s).time_end,
        )),
        TimeMode::None
        | TimeMode::OlderThan
        | TimeMode::OlderOrEqual
        | TimeMode::NewerThan
        | TimeMode::NewerOrEqual
        | TimeMode::During => form,
    }
}

/// A timestamp field with a Now button that writes the current time into it.
fn time_field<S: 'static, F: RulesSlot<S>>(
    k: &Kit,
    names: (&str, &str),
    edit: &TextEdit,
    issue: Option<&str>,
    access: EditAccess<S>,
) -> El {
    let now = Button::new("Now")
        .variant(ButtonVariant::Ghost)
        .on_press(move |s: &mut S| {
            access(s).replace_text(stamp(&chrono::Utc::now()));
        })
        .build(k);
    col()
        .gap(SPACE_SM)
        .w_full()
        .child(field::<S, F>(k, names, edit, issue, access))
        .child(now)
}

/// A single-line field with its key and its label, whose Return goes to the form's slot.
fn field<S: 'static, F: RulesSlot<S>>(
    k: &Kit,
    (key, label): (&str, &str),
    edit: &TextEdit,
    issue: Option<&str>,
    access: EditAccess<S>,
) -> El {
    parts::line_field(
        k,
        LineFieldSpec {
            key,
            label,
            placeholder: "",
            issue,
        },
        edit,
        access,
        |s: &mut S, key: &KeyEvent, tx: &mut Tx| {
            let submit = is_submit(key, tx);
            if submit {
                F::submitted(s);
            }
            submit
        },
        |_: &mut S, _: &mut Tx| {},
    )
}

#[cfg(test)]
mod tests;
