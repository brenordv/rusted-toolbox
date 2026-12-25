//! What a step of a walk does: the user's presses and keys, the broker's events, and the clock.

use super::Sequence;
use super::invariants::{CLOSED_OVER_DETAILS, DETAILS_FROM_THE_PILL};
use crate::read::{InspectorInput, ReadInput};
use crate::state::{ConnectionState, Input, ListSection, SheetPurpose};
use crate::test_harness::builders::{
    FACTORY_FLOOR, HOME_BROKER, answered, broker_lost, broker_up, delivery, launch_folder, message,
    profile_home,
};
use crate::test_harness::scenes::long_error;
use crate::test_harness::shared;
use crate::views::publish::CANCEL_KEY;
use crate::views::{CONNECT_KEY, PILL_KEY};
use chrono::TimeDelta;
use common_capture_store::workspace::ConfigHome;
use common_gui_capture::quit::STILL_FINISHING_AFTER;
use common_gui_capture::views::profiles::{
    NEW_PROFILE_KEY, NEW_PROFILE_NAME_KEY, NEW_PROFILE_SAVE_KEY,
};
use rune::{Key, KeyEvent, Mods};
use std::path::PathBuf;

/// The path every dialog answer picks; relative, so that the walk reads the same on each machine.
const PICKED: &str = "picked";
const PASTED: [&str; 4] = ["home/", "21.4", "{\"id\": 7}", "kitchen"];

impl Sequence {
    /// One step that did something, and what.
    pub(super) fn act(&mut self) -> String {
        loop {
            if let Some(action) = self.try_to_act() {
                return action;
            }
        }
    }

    /// One action, by weight, or `None` when the window has nothing for it; the user acts only
    /// while the window is open.
    fn try_to_act(&mut self) -> Option<String> {
        let closed = self.h.state().window_is_closed();
        if closed && self.below(8) == 0 {
            return Some(self.wait_past_the_notice());
        }
        if self.h.state().waited().is_some() && self.below(4) == 0 {
            return self.press("force-quit");
        }
        if self.h.state().notices().details().is_some() && self.below(20) == 0 {
            return Some(self.close_the_window());
        }
        if self.shows_a_failure() && self.below(8) == 0 {
            return self.details_from_the_pill();
        }
        if !closed && self.h.state().data_folder_lock().is_none() && self.below(10) == 0 {
            return Some(self.pick_profile());
        }
        match self.below(100) {
            0..13 if !closed => self.press_any(),
            13..18 if !closed => Some(self.key()),
            18..20 if !closed => self.paste(),
            20..22 if !closed => Some(self.wheel()),
            22..26 if !closed => self.answer_dialog(),
            26..56 if !closed => self.task(),
            56..59 if !closed => Some(self.pick_profile()),
            59..62 if !closed => Some(self.give_up_an_attempt()),
            62..68 => self.session_events(),
            68..71 => {
                self.post(Input::Read(ReadInput::ListFlush));
                Some("flush".to_owned())
            }
            71..74 => Some(self.tick()),
            74..76 => Some(self.close_the_window()),
            76..80 => {
                let nth = self.below(9);
                let failed = InspectorInput::CopyFailed(format!("{nth}: {}", long_error()));
                self.post(Input::inspector(ListSection::Read, failed));
                Some(format!("long failure {nth} toasts"))
            }
            80..88 => self.old_answer(),
            _ => self.answer(),
        }
    }

    fn close_the_window(&mut self) -> String {
        let covered = self.h.state().notices().details().is_some();
        let now = self.h.now();
        self.post(Input::WindowClosed(now));
        if covered {
            self.reached.insert(CLOSED_OVER_DETAILS);
        }
        "the window closes".to_owned()
    }

    /// Connects, disconnects while the attempt prepares, and mostly connects again.
    fn give_up_an_attempt(&mut self) -> String {
        self.apply(Input::ConnectPressed);
        self.post(Input::DisconnectPressed);
        if self.below(4) == 0 {
            return "connect, disconnect".to_owned();
        }
        self.post(Input::ConnectPressed);
        "connect, disconnect, connect".to_owned()
    }

    /// Whether the connection failed and nothing covers the window that says so.
    fn shows_a_failure(&self) -> bool {
        let s = self.h.state();
        let failed = matches!(s.connection, ConnectionState::Failed(_));
        failed && s.sheet.is_none() && s.notices().details().is_none() && !s.window_is_closed()
    }

    /// Opens the pill popover and from it the details of its error.
    fn details_from_the_pill(&mut self) -> Option<String> {
        if !self.h.state().pill_open {
            self.press(PILL_KEY)?;
            self.come_to_rest();
        }
        self.press("pill-error-details")?;
        if self.h.state().notices().details().is_some() {
            self.reached.insert(DETAILS_FROM_THE_PILL);
        }
        Some("the pill popover opens the details".to_owned())
    }

    /// The press or the chord that starts or stops one of the window's jobs, half the time after
    /// an Escape that closes what covers it.
    fn task(&mut self) -> Option<String> {
        if self.below(2) == 0 {
            self.stroke(Key::Escape, Mods::default());
        }
        match self.below(12) {
            0 | 1 => {
                self.post(Input::ConnectPressed);
                Some("connect".to_owned())
            }
            2 | 3 => {
                self.command(Key::Command('3'));
                self.command(Key::Enter);
                Some("publish".to_owned())
            }
            4 | 5 => {
                self.command(Key::Command('2'));
                self.come_to_rest();
                let exports = self.below(2) == 0 && self.h.rt.find("bulk-export").is_some();
                self.press(if exports {
                    "bulk-export"
                } else {
                    "archive-search-button"
                })
            }
            6 | 7 => self.export_a_message(),
            8 => {
                self.post(Input::SavePressed);
                Some("save the profile".to_owned())
            }
            9 => self.save_as_profile(),
            10 => {
                self.command(Key::Command('1'));
                self.come_to_rest();
                self.command(Key::Command('f'));
                let (first, then) = (self.paste()?, self.paste()?);
                Some(format!("{first}, {then}"))
            }
            _ => {
                let at = self.below(3);
                self.press([CANCEL_KEY, "bulk-cancel", CONNECT_KEY][at])
            }
        }
    }

    /// Saves the form under a new name from the Connect sheet, while nothing holds the data folder.
    fn save_as_profile(&mut self) -> Option<String> {
        if self.h.state().data_folder_lock().is_some() {
            return None;
        }
        self.post(Input::OpenSheet(SheetPurpose::Connect));
        self.come_to_rest();
        self.press(NEW_PROFILE_KEY)?;
        self.come_to_rest();
        self.press(NEW_PROFILE_NAME_KEY)?;
        self.h.rt.paste("walked");
        self.settle();
        self.press(NEW_PROFILE_SAVE_KEY)?;
        Some("save as a new profile".to_owned())
    }

    /// Selects a row of a list and asks for its export; the section and the inspector come to
    /// rest before the presses that aim at them.
    fn export_a_message(&mut self) -> Option<String> {
        let captured = !self.h.state().read.list.is_empty();
        let section = if captured && self.below(3) != 0 {
            '1'
        } else {
            '2'
        };
        self.command(Key::Command(section));
        self.come_to_rest();
        let rows: Vec<String> = self
            .h
            .rt
            .elements()
            .into_iter()
            .filter(|e| e.role == "listitem" && !e.exiting && e.visible[3] > 0.0)
            .filter_map(|e| e.key)
            .collect();
        if rows.is_empty() {
            return None;
        }
        let row = &rows[self.below(rows.len())];
        self.press(row)?;
        self.come_to_rest();
        self.press("export-message")?;
        let dialog = self.answer_dialog()?;
        Some(format!("export {row}, {dialog}"))
    }

    /// Frames until a section or the inspector that just opened stands where a press aims.
    fn come_to_rest(&mut self) {
        for _ in 0..3 {
            self.settle();
        }
    }

    fn stroke(&mut self, key: Key, mods: Mods) {
        self.h.rt.key(KeyEvent { key, mods });
        self.settle();
    }

    /// Presses `key` with the command modifier.
    fn command(&mut self, key: Key) {
        self.stroke(key, shared::command_mods());
    }

    fn press(&mut self, key: &str) -> Option<String> {
        let (x, y) = self.h.rt.find(key)?;
        self.press_at(x, y);
        Some(format!("press {key}"))
    }

    fn press_at(&mut self, x: f32, y: f32) {
        self.h.rt.pointer_down(x, y);
        self.h.rt.pointer_up(x, y);
        self.settle();
    }

    fn press_any(&mut self) -> Option<String> {
        let mut targets: Vec<_> = self
            .h
            .rt
            .elements()
            .into_iter()
            .filter(|e| e.key.is_some() && !e.exiting && !e.inert)
            .filter(|e| e.focusable || e.role == "listitem" || e.role == "button")
            .filter(|e| e.visible[2] > 0.0 && e.visible[3] > 0.0)
            .collect();
        if targets.is_empty() {
            return None;
        }
        targets.sort_by(|a, b| a.path.cmp(&b.path));
        let target = targets.swap_remove(self.below(targets.len()));
        let [x, y, w, h] = target.visible;
        self.press_at(x + w / 2.0, y + h / 2.0);
        Some(format!("press {}", target.path))
    }

    fn key(&mut self) -> String {
        let plain = Mods::default();
        let command = shared::command_mods();
        let alt = Mods {
            alt: true,
            ..Mods::default()
        };
        let keys = [
            (Key::Escape, plain),
            (Key::Tab, plain),
            (Key::Down, plain),
            (Key::Up, plain),
            (Key::Enter, plain),
            (Key::Text("t".into()), alt),
            (Key::Command('f'), command),
            (Key::Command('1'), command),
            (Key::Command('2'), command),
            (Key::Command('3'), command),
        ];
        let (key, mods) = keys[self.below(keys.len())].clone();
        let name = format!("key {key:?}");
        self.stroke(key, mods);
        name
    }

    fn paste(&mut self) -> Option<String> {
        if !self.h.rt.has_focus() {
            return None;
        }
        let text = PASTED[self.below(PASTED.len())];
        self.h.rt.paste(text);
        self.settle();
        Some(format!("paste {text:?}"))
    }

    fn wheel(&mut self) -> String {
        let (name, dy) = [("down", -1_500.0), ("up", 1_500.0)][self.below(2)];
        self.h.rt.wheel(640.0, 500.0, dy);
        self.settle();
        format!("wheel {name}")
    }

    fn answer_dialog(&mut self) -> Option<String> {
        self.h.rt.file_dialog()?;
        let path = (self.below(4) != 0).then(|| PathBuf::from(PICKED));
        let picked = path.is_some();
        if let Err(error) = self.h.rt.resolve_file_dialog(path) {
            panic!("{}: answering the dialog failed: {error}", self.at());
        }
        self.settle();
        Some(format!("dialog picked={picked}"))
    }

    /// Picks a profile, half the time and another one before the first is read.
    fn pick_profile(&mut self) -> String {
        let homes = [
            ConfigHome::CurrentFolder(launch_folder()),
            profile_home(HOME_BROKER),
            profile_home(FACTORY_FLOOR),
        ];
        let first = self.below(homes.len());
        let picks = if self.below(2) == 0 {
            vec![first]
        } else {
            vec![first, (first + 1) % homes.len()]
        };
        for at in &picks {
            self.post(Input::ProfilePicked(homes[*at].clone()));
        }
        format!("pick profiles {picks:?}")
    }

    fn tick(&mut self) -> String {
        let now = self.h.now();
        self.h.clock = now + TimeDelta::seconds(1);
        self.post(Input::Tick(now));
        "tick".to_owned()
    }

    /// The tick after which a closed window that still waits for a job opens again.
    fn wait_past_the_notice(&mut self) -> String {
        self.h.clock += STILL_FINISHING_AFTER + TimeDelta::seconds(1);
        self.tick();
        "a long wait".to_owned()
    }

    fn session_events(&mut self) -> Option<String> {
        let session = self.session()?;
        Some(match self.below(6) {
            0 => {
                self.post(delivery(session, vec![broker_lost(&long_error())]));
                "the connection is lost".to_owned()
            }
            1 => {
                self.post(delivery(session, vec![broker_up(true, 2), answered(2, 1)]));
                "the broker accepts the session".to_owned()
            }
            _ => {
                let burst = if self.below(3) == 0 { 1_500 } else { 1 };
                let count = burst + self.below(200);
                self.receive(session, count);
                format!("{count} messages")
            }
        })
    }

    /// A delivery of `count` messages for `session`.
    pub(super) fn receive(&mut self, session: u64, count: usize) {
        let events = (0..count)
            .map(|n| {
                self.next_sequence += 1;
                message(["home/kitchen", "home/hall"][n % 2], self.next_sequence)
            })
            .collect();
        self.post(delivery(session, events));
    }
}
