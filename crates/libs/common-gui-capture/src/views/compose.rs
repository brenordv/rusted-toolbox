//! The composer's fields: the count and the pacing, the Template switch with its placeholder list,
//! and the sample block. The body editor itself is `common_gui_rune::parts::body_editor`.

use crate::compose::{
    BodyComposer, BodyIssues, ComposeWords, PacingChoice, TemplateState, shown_sample,
};
use common_gui_rune::parts::{self, LabelSide};
use common_gui_rune::tokens::{
    SIDEBAR_FIELD_WIDTH, SPACE_MD, SPACE_SM, SPACE_XS, TYPE_CAPTION, TYPE_MONO,
};
use common_mock_data::template::{OPTIONS_HELP, placeholder_groups};
use common_utils::string_utils::{display_line, sentence};
use rune::{El, KeyEvent, TextEdit, Tx, col, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, Kit, Placement, Popover, ScrollBar, Select,
    SelectAppearance, TextInput, popover,
};

/// The composer in the app state `S`, named by a zero-sized type.
pub trait ComposerSlot<S: 'static>: 'static {
    fn composer(s: &S) -> &BodyComposer;

    fn composer_mut(s: &mut S) -> &mut BodyComposer;
}

/// A form's key handler: it takes the shortcuts that work while the user types, and says whether
/// the key was one of them.
pub type FieldKeys<S> = fn(&mut S, &KeyEvent, &mut Tx) -> bool;

/// The keys of the Template switch's parts.
#[derive(Clone, Copy, Debug)]
pub struct TemplateKeys {
    /// The switch.
    pub switch: &'static str,
    /// The "Show placeholders" button.
    pub placeholders: &'static str,
    /// The placeholder list's scroll viewport.
    pub list: &'static str,
    /// The sample block.
    pub sample: &'static str,
    /// The "Regenerate" button.
    pub regenerate: &'static str,
    /// The sample block with the notes under it.
    pub area: &'static str,
}

/// The keys of the count and pacing fields.
#[derive(Clone, Copy, Debug)]
pub struct PacingKeys {
    /// The Count field.
    pub count: &'static str,
    /// The Pacing select.
    pub pacing: &'static str,
    /// The Interval field with its note, which show while Paced is picked.
    pub paced: &'static str,
    /// The Interval field.
    pub interval: &'static str,
}

/// The switch with its label and, while on, the button that lists the placeholders.
pub fn template_switch<S: 'static, F: ComposerSlot<S>>(
    s: &S,
    k: &Kit,
    layer: &mut Vec<El>,
    keys: &TemplateKeys,
) -> El {
    let on = F::composer(s).template().is_on();
    let mut controls = row().gap(SPACE_SM).center_y().child(parts::labeled_switch(
        k,
        keys.switch,
        "Template",
        LabelSide::Trailing,
        on,
        |s: &mut S| {
            let composer = F::composer_mut(s);
            let on = !composer.template().is_on();
            composer.set_template(on);
        },
    ));
    if on {
        controls = controls.child(placeholders::<S, F>(s, k, layer, keys));
    }
    controls
}

fn placeholders<S: 'static, F: ComposerSlot<S>>(
    s: &S,
    k: &Kit,
    layer: &mut Vec<El>,
    keys: &TemplateKeys,
) -> El {
    let trigger = Button::new("Show placeholders")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Large)
        .on_press(|s: &mut S| {
            let composer = F::composer_mut(s);
            composer.placeholders_open = !composer.placeholders_open;
        })
        .build(k)
        .key(keys.placeholders);
    let mut list = col().gap(SPACE_MD).w_full();
    for (prefix, commands) in placeholder_groups() {
        list = list.child(
            col()
                .gap(SPACE_XS)
                .w_full()
                .child(text(prefix).font(TYPE_CAPTION).color(k.c.text_muted))
                .child(mono_lines(k, &commands.join("\n"))),
        );
    }
    list = list.child(
        col()
            .gap(SPACE_XS)
            .w_full()
            .child(text("Options").font(TYPE_CAPTION).color(k.c.text_muted))
            .child(mono_lines(k, OPTIONS_HELP)),
    );
    Popover::new("placeholders-popover")
        .trigger(trigger)
        .title("Placeholders")
        .child(
            // The kit popover's body shrinks to the window; the list viewport must be its direct
            // child to shrink with it.
            popover::fit_scroll(list).key(keys.list).scroll_bar(k),
        )
        .open(F::composer(s).placeholders_open)
        .placement(Placement::BottomEnd)
        .on_close(|s: &mut S| F::composer_mut(s).placeholders_open = false)
        .build(k, layer)
}

fn mono_lines(k: &Kit, lines: &str) -> El {
    text(lines)
        .font(TYPE_MONO)
        .color(k.c.text_base)
        .wrap()
        .selectable(true)
}

/// The sample block while the switch is on: the latest render, or why there is none.
pub fn template_sample<S: 'static, F: ComposerSlot<S>>(
    s: &S,
    k: &Kit,
    keys: &TemplateKeys,
    words: &ComposeWords,
) -> Option<El> {
    let state = F::composer(s).template();
    let mut notes = Vec::new();
    let body = match state {
        TemplateState::Off => return None,
        TemplateState::OverCap => parts::caption(k, "No sample for bodies over 1 MB"),
        TemplateState::Invalid(problem) => parts::caption(k, &display_line(problem.chars())),
        TemplateState::Ready {
            template, sample, ..
        } => {
            if template.placeholder_count() == 0 {
                notes.push(parts::caption(
                    k,
                    &format!(
                        "The template has no placeholders; every {} is the same",
                        words.one
                    ),
                ));
            }
            for note in template.inert_locale_notes() {
                notes.push(parts::caption(k, &display_line(sentence(note).chars())));
            }
            match sample {
                Ok(sample) => {
                    let (shown, cut) = shown_sample(sample);
                    let mut body = col()
                        .gap(SPACE_SM)
                        .w_full()
                        .child(parts::body_text(k, shown));
                    if cut {
                        body = body.child(parts::caption(k, "Sample cut at 16 KB"));
                    }
                    body
                }
                Err(error) => parts::caption(
                    k,
                    &format!("This sample failed: {}", display_line(error.chars())),
                ),
            }
        }
    };
    let regenerate = Button::new("Regenerate")
        .variant(ButtonVariant::Ghost)
        .disabled(state.template().is_none())
        .on_press(|s: &mut S| {
            F::composer_mut(s).regenerate();
        })
        .build(k)
        .key(keys.regenerate);
    let block = parts::sample_block(k, keys.sample, "Sample", regenerate, body);
    Some(
        col()
            .key(keys.area)
            .gap(SPACE_SM)
            .w_full()
            .child(block)
            .children(notes),
    )
}

/// The Count field, the Pacing select, and, while Paced is picked, the Interval field, in the
/// order the form's column holds them, with `issues` under the fields they concern. Each text
/// field offers a key to `on_key` first.
pub fn pacing_fields<S: 'static, F: ComposerSlot<S>>(
    s: &S,
    k: &Kit,
    layer: &mut Vec<El>,
    issues: &BodyIssues,
    keys: &PacingKeys,
    words: &ComposeWords,
    on_key: FieldKeys<S>,
) -> Vec<El> {
    let composer = F::composer(s);
    let mut fields = vec![
        keyed_field(
            k,
            (keys.count, "Count"),
            &composer.count,
            &issues.count,
            |s: &mut S| &mut F::composer_mut(s).count,
            on_key,
        ),
        parts::field_label(k, "Pacing"),
        pacing_select::<S, F>(composer, k, layer, keys.pacing),
    ];
    if composer.pacing == PacingChoice::Paced {
        fields.push(parts::reveal(
            col()
                .key(keys.paced)
                .gap(SPACE_SM)
                .w_full()
                .child(keyed_field(
                    k,
                    (keys.interval, "Interval (ms)"),
                    &composer.interval,
                    &issues.interval,
                    |s: &mut S| &mut F::composer_mut(s).interval,
                    on_key,
                ))
                .child(parts::caption(
                    k,
                    &format!("One {} per interval, start to start", words.one),
                )),
        ));
    }
    fields
}

fn pacing_select<S: 'static, F: ComposerSlot<S>>(
    composer: &BodyComposer,
    k: &Kit,
    layer: &mut Vec<El>,
    key: &str,
) -> El {
    let labels = PacingChoice::ALL.map(PacingChoice::label);
    Select::new(key, &labels)
        .label("Pacing")
        .appearance(SelectAppearance::Field)
        .width(SIDEBAR_FIELD_WIDTH)
        .current(Some(composer.pacing.label()))
        .open(composer.pacing_open)
        .on_toggle(|s: &mut S| {
            let composer = F::composer_mut(s);
            composer.pacing_open = !composer.pacing_open;
        })
        .on_close(|s: &mut S| F::composer_mut(s).pacing_open = false)
        .on_choose(|s: &mut S, label: &str, _| {
            let composer = F::composer_mut(s);
            if let Some(choice) = PacingChoice::from_label(label) {
                composer.pacing = choice;
            }
            composer.pacing_open = false;
        })
        .build(k, layer)
}

/// A single-line field keyed `key` under its `label`, with its issue under it, in a group keyed
/// `{key}-group`. A key goes to `on_key` first, so a form's shortcuts work while the field has
/// focus.
pub fn keyed_field<S: 'static>(
    k: &Kit,
    (key, label): (&str, &str),
    edit: &TextEdit,
    issue: &Option<String>,
    access: fn(&mut S) -> &mut TextEdit,
    on_key: FieldKeys<S>,
) -> El {
    let mut group = col()
        .key(format!("{key}-group"))
        .gap(SPACE_SM)
        .w_full()
        .child(parts::field_label(k, label))
        .child(
            TextInput::new(edit)
                .label(label)
                .width(None)
                .invalid(issue.is_some())
                .on_edit(access)
                .on_key(on_key)
                .build(k)
                .key(key),
        );
    if let Some(issue) = issue {
        group = group.child(parts::issue(k, issue));
    }
    group
}

#[cfg(test)]
mod tests;
