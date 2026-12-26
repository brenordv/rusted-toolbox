//! What the views' tests ask of a runtime, for controls and lines drawn without a key.

use common_gui_rune::test_harness::settle;
use rune::{ElementInfo, Runtime};

/// The top of the first element whose text holds `needle`.
pub(crate) fn top_of_text<S: 'static>(rt: &Runtime<S>, needle: &str) -> f32 {
    rt.elements()
        .iter()
        .find(|element| {
            element
                .text
                .as_deref()
                .is_some_and(|text| text.contains(needle))
        })
        .map(|element| element.rect[1])
        .unwrap_or_else(|| panic!("no text holds {needle}"))
}

/// The elements with `role` that are not on their way out.
pub(crate) fn with_role<S: 'static>(rt: &Runtime<S>, role: &str) -> Vec<ElementInfo> {
    rt.elements()
        .into_iter()
        .filter(|element| element.role == role && !element.exiting)
        .collect()
}

/// A pointer press on the element with `role` labeled `name`, then a settle.
pub(crate) fn press_labeled<S: 'static>(rt: &mut Runtime<S>, role: &str, name: &str) {
    let target = with_role(rt, role)
        .into_iter()
        .find(|element| element.label.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no {role} labeled {name}"));
    let [x, y, width, height] = target.rect;
    let (x, y) = (x + width / 2.0, y + height / 2.0);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}
