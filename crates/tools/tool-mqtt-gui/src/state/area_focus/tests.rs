use super::*;
use crate::state::Input;
use crate::test_harness::builders::state;

/// `s` after a switch to `section` with `focused` holding the focus, and the key the switch asks
/// for.
fn switch(s: &mut AppState, section: Section, focused: Focused) -> Option<String> {
    s.leave_area(focused);
    s.apply(Input::SectionPicked(section));
    s.enter_area()
}

fn control(key: &str) -> Focused {
    Focused::Control(key.to_owned())
}

#[test]
fn a_section_nothing_was_focused_in_gives_the_focus_to_its_first_field() {
    let mut s = state();

    let asked = switch(&mut s, Section::Export, Focused::Outside);

    assert_eq!(asked, None);
    assert!(s.area_laid_out(false), "nothing landed");
    assert!(!s.area_laid_out(false), "only once after a switch");
}

#[test]
fn a_control_gets_the_focus_back_by_its_key() {
    let mut s = state();
    switch(&mut s, Section::Export, control("rules-mode"));

    let asked = switch(&mut s, Section::Read, control("archive-clear"));
    let landed = s.area_laid_out(true);

    assert_eq!(asked.as_deref(), Some("rules-mode"));
    assert!(!landed);
    assert_eq!(
        switch(&mut s, Section::Export, Focused::Outside).as_deref(),
        Some("archive-clear")
    );
}

#[test]
fn a_text_field_gets_the_focus_back_through_its_model() {
    let mut s = state();
    switch(&mut s, Section::Export, Focused::Outside);
    s.topic_search.focused = true;

    switch(&mut s, Section::Publish, Focused::Field);
    let away = s.topic_search.focused;
    let asked = switch(&mut s, Section::Export, Focused::Outside);

    assert!(!away, "a field that is not mounted holds no focus");
    assert!(s.topic_search.focused);
    assert_eq!(asked, None);
}

/// Every text field of `s`, by section.
fn focused_fields(s: &mut AppState) -> Vec<(Section, usize)> {
    Section::ALL
        .into_iter()
        .flat_map(|section| {
            s.area_edits(section)
                .into_iter()
                .enumerate()
                .filter(|(_, edit)| edit.focused)
                .map(|(index, _)| (section, index))
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn each_text_field_of_each_section_comes_back_as_itself() {
    for section in Section::ALL {
        let elsewhere = match section {
            Section::Read => Section::Export,
            Section::Export | Section::Publish => Section::Read,
        };
        let fields = state().area_edits(section).len();
        for field in 0..fields {
            let mut s = state();
            s.apply(Input::SectionPicked(section));
            s.area_edits(section)[field].focused = true;

            switch(&mut s, elsewhere, Focused::Field);
            let away = focused_fields(&mut s);
            switch(&mut s, section, Focused::Outside);

            assert_eq!(away, []);
            assert_eq!(focused_fields(&mut s), [(section, field)]);
        }
    }
}

type Field = fn(&mut AppState) -> &mut TextEdit;

#[test]
fn no_text_field_keeps_the_focus_while_its_section_is_out_of_view() {
    let fields: [(&str, Section, Field); 10] = [
        ("search", Section::Read, |s| &mut s.read.list.search_edit),
        ("rules", Section::Read, |s| &mut s.read.rules.text),
        ("start", Section::Export, |s| &mut s.archive.form.time_start),
        ("end", Section::Export, |s| &mut s.archive.form.time_end),
        ("text", Section::Export, |s| &mut s.archive.form.text),
        ("filter", Section::Export, |s| &mut s.topic_search),
        ("topic", Section::Publish, |s| &mut s.publish.composer.topic),
        ("count", Section::Publish, |s| {
            &mut s.publish.composer.common.count
        }),
        ("interval", Section::Publish, |s| {
            &mut s.publish.composer.common.interval
        }),
        ("body", Section::Publish, |s| {
            &mut s.publish.composer.common.body
        }),
    ];

    for (name, section, field) in fields {
        let elsewhere = match section {
            Section::Read => Section::Export,
            Section::Export | Section::Publish => Section::Read,
        };
        let mut s = state();
        s.apply(Input::SectionPicked(section));
        field(&mut s).focused = true;

        switch(&mut s, elsewhere, Focused::Field);
        let away = field(&mut s).focused;
        switch(&mut s, section, Focused::Outside);

        assert!(!away && field(&mut s).focused, "{name}");
    }
}

#[test]
fn a_switch_with_the_focus_outside_the_section_keeps_what_it_remembered() {
    let mut s = state();
    switch(&mut s, Section::Export, control("rules-mode"));
    switch(&mut s, Section::Read, Focused::Outside);

    switch(&mut s, Section::Export, Focused::Outside);

    assert_eq!(
        switch(&mut s, Section::Read, Focused::Outside).as_deref(),
        Some("rules-mode")
    );
}

#[test]
fn a_field_that_did_not_take_the_focus_lets_go_of_it() {
    let mut s = state();
    switch(&mut s, Section::Publish, Focused::Outside);
    s.publish.composer.common.interval.focused = true;
    switch(&mut s, Section::Read, Focused::Field);
    switch(&mut s, Section::Publish, Focused::Outside);
    let asked_for = focused_fields(&mut s);

    let first = s.area_laid_out(false);

    assert_eq!(asked_for, [(Section::Publish, 2)]);
    assert!(first);
    assert_eq!(focused_fields(&mut s), []);
}
