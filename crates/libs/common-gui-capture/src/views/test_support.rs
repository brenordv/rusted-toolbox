//! What the views' tests ask of a runtime, for controls and lines drawn without a key, and an
//! app with two message lists.

use super::inspector::InspectorHost;
use super::list::ListHost;
use crate::inspector::{FeedbackKind, InspectorContext, InspectorInput, InspectorState};
use crate::list::{LiveList, RowSource, Step, TailState};
use crate::test_records::{TestRecord, captured};
use chrono::Utc;
use common_capture_store::paths::DataPaths;
use common_gui_rune::Ds;
use common_gui_rune::test_harness::settle;
use rune::{ElementInfo, Runtime};
use rune_kit::Kit;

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

/// The elements directly inside the one at `path`, in drawing order.
pub(crate) fn children_of<S: 'static>(rt: &Runtime<S>, path: &str) -> Vec<ElementInfo> {
    rt.elements()
        .into_iter()
        .filter(|element| {
            element
                .path
                .rsplit_once('/')
                .is_some_and(|(parent, _)| parent == path)
        })
        .collect()
}

/// Which of a [`ListApp`]'s lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Section {
    Live,
    Archive,
}

/// One list of a [`ListApp`] with its inspector.
pub(crate) struct Side {
    pub list: LiveList<TestRecord>,
    pub inspector: InspectorState<TestRecord>,
}

/// An app with a live list and an archive list, whose rows both come from a [`LiveList`].
pub(crate) struct ListApp {
    ds: Ds,
    pub live: Side,
    pub archive: Side,
}

impl ListApp {
    /// An app whose lists each show `records`.
    pub(crate) fn showing(records: &[TestRecord]) -> Self {
        let side = || {
            let mut list = LiveList::new();
            for record in records {
                list.push(record.clone(), None);
            }
            list.flush();
            Side {
                list,
                inspector: InspectorState::default(),
            }
        };
        Self {
            ds: Ds::new(),
            live: side(),
            archive: side(),
        }
    }

    /// An app whose lists each show `count` records of source "0", numbered from 0.
    pub(crate) fn with_rows(count: i64) -> Self {
        let records: Vec<_> = (0..count)
            .map(|sequence| captured("0", sequence, &format!("body {sequence}")))
            .collect();
        Self::showing(&records)
    }

    fn side(&self, section: Section) -> &Side {
        match section {
            Section::Live => &self.live,
            Section::Archive => &self.archive,
        }
    }

    pub(crate) fn side_mut(&mut self, section: Section) -> &mut Side {
        match section {
            Section::Live => &mut self.live,
            Section::Archive => &mut self.archive,
        }
    }
}

impl ListHost<TestRecord> for ListApp {
    type Section = Section;

    fn rows(&self, section: Section) -> &dyn RowSource<TestRecord> {
        &self.side(section).list
    }

    fn inspector(&self, section: Section) -> &InspectorState<TestRecord> {
        &self.side(section).inspector
    }

    fn tail(&self, section: Section) -> Option<&TailState> {
        Some(self.side(section).list.tail())
    }

    fn kit(&self, dark: bool) -> &Kit {
        self.ds.kit(dark)
    }

    fn select(&mut self, section: Section, row_key: String) {
        let side = self.side_mut(section);
        let selected = side.list.selection(&row_key).unwrap();
        side.inspector.select(selected);
    }

    fn step(&mut self, section: Section, step: Step) {
        let side = self.side_mut(section);
        if let Some(selected) = side.list.step(step, side.inspector.selected.as_ref()) {
            side.inspector.select(selected);
        }
    }

    fn clear_selection(&mut self, section: Section) {
        self.side_mut(section).inspector.clear_selection();
    }

    fn visible_rows(&mut self, section: Section, end: usize) -> bool {
        let list = &mut self.side_mut(section).list;
        let count = list.len();
        list.visible_rows(end, count)
    }

    fn copied(&mut self, section: Section, kind: FeedbackKind) {
        self.inspector_input(
            section,
            InspectorInput::Copied {
                kind,
                now: Utc::now(),
            },
        );
    }
}

impl InspectorHost<TestRecord> for ListApp {
    fn inspector_mut(&mut self, section: Section) -> &mut InspectorState<TestRecord> {
        &mut self.side_mut(section).inspector
    }

    fn inspector_input(&mut self, section: Section, input: InspectorInput<(String, i64)>) {
        let paths = DataPaths::new("captures");
        self.inspector_mut(section).apply(
            input,
            InspectorContext {
                section,
                owner: Some(1),
                paths: &paths,
                dropped_answer: "dropped",
            },
        );
    }
}
