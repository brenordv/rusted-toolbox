//! Seeded walks over the whole window: presses, keys, deliveries, ticks, closes, and the answers
//! of the services in any order, late ones included. The invariants hold after each step.

mod actions;
mod answers;
mod invariants;

use super::builders::{answered, broker_up, compose, delivery, home_open, state, with_profiles};
use super::scenes::cursor;
use super::{Harness, shared};
use crate::read::ReadInput;
use crate::state::{AppState, Input};
use answers::{Old, Open};
use common_capture_store::search::SearchCursor;
use common_gui_capture::list::ROW_CAP;
use common_gui_capture::runtime::ShellApp;
use common_gui_rune::tokens::WORKSPACE_SIZE;
use invariants::SPOKEN_OF;
use rand::rngs::Xoshiro256PlusPlus;
use rand::{Rng, SeedableRng};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::panic::resume_unwind;
use std::rc::Rc;
use std::thread;

/// Frames after each step: enough for the view to mount what the step changed.
const STEP_FRAMES: usize = 3;
const SEEDS: [u64; 12] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
const STEPS: usize = 300;
const REPLAY_STEPS: usize = 100;

struct Sequence {
    seed: u64,
    rng: Xoshiro256PlusPlus,
    h: Harness,
    step: usize,
    trace: Vec<String>,
    open: Vec<Open>,
    old: Vec<Old>,
    /// The archive searches the window asked for, in order.
    searches: Vec<u64>,
    /// The publish runs that have not ended.
    unfinished_publishes: Vec<u64>,
    next_sequence: i64,
    cursor: SearchCursor,
    /// Which of [`SPOKEN_OF`] the walk saw.
    reached: BTreeSet<&'static str>,
}

impl Drop for Sequence {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let from = self.trace.len().saturating_sub(10);
            eprintln!(
                "seed={} step={} last actions: {:#?}",
                self.seed,
                self.step,
                &self.trace[from..]
            );
        }
    }
}

fn window(mut s: AppState) -> Harness {
    compose(&mut s, "home/office", "21.4");
    Harness::new(s, WORKSPACE_SIZE)
}

impl Sequence {
    fn new(seed: u64) -> Self {
        let mut sequence = Self {
            seed,
            rng: Xoshiro256PlusPlus::seed_from_u64(seed),
            h: window(home_open()),
            step: 0,
            trace: Vec::new(),
            open: Vec::new(),
            old: Vec::new(),
            searches: Vec::new(),
            unfinished_publishes: Vec::new(),
            next_sequence: 0,
            cursor: cursor(),
            reached: BTreeSet::new(),
        };
        sequence.open_window();
        sequence
    }

    /// A fresh window, by the seed: on "No profile", on a profile, or with a session that has
    /// already filled the list.
    fn open_window(&mut self) {
        self.open.clear();
        self.old.clear();
        self.searches.clear();
        self.unfinished_publishes.clear();
        let opened = match self.below(3) {
            0 => {
                self.h = window(with_profiles(state()));
                "a window opens"
            }
            1 => {
                self.h = window(home_open());
                "a window opens on a profile"
            }
            _ => {
                self.h = window(home_open());
                let (session, _) = self.h.start_session();
                self.open.push(Open::Session(session));
                self.post(delivery(session, vec![broker_up(false, 0), answered(1, 0)]));
                self.receive(session, ROW_CAP);
                self.post(Input::Read(ReadInput::ListFlush));
                "a window opens with a session and a full list"
            }
        };
        self.trace.push(opened.to_owned());
    }

    fn below(&mut self, n: usize) -> usize {
        (self.rng.next_u64() % n as u64) as usize
    }

    fn at(&self) -> String {
        format!("seed={} step={}", self.seed, self.step)
    }

    fn session(&self) -> Option<u64> {
        self.h.state().connection.session().map(|s| s.id())
    }

    fn settle(&mut self) {
        for _ in 0..STEP_FRAMES {
            self.h.rt.frame(shared::FRAME);
        }
    }

    /// Applies `input` as a background task's post is applied, with no frame after it; returns
    /// whether the state says that it changed.
    fn apply(&mut self, input: Input) -> bool {
        let changed = Rc::new(Cell::new(false));
        let told = Rc::clone(&changed);
        self.h.rt.update_if(move |state, tx| {
            told.set(state.apply_input(tx, input));
            told.get()
        });
        changed.get()
    }

    fn post(&mut self, input: Input) {
        self.apply(input);
        self.settle();
    }

    fn run(&mut self, steps: usize) {
        for step in 0..steps {
            self.step = step;
            let locked = self.h.state().data_folder_lock().is_some();
            let finishing = self.h.state().waited().is_some();
            let action = self.act();
            self.trace.push(action);
            let quits = self.collect(locked);
            self.check();
            self.note();
            if quits > 0 {
                self.quit(quits, finishing);
            }
        }
    }
}

#[test]
fn seeded_walks_keep_every_invariant_and_meet_every_state_that_one_speaks_of() {
    let walks = SEEDS.map(|seed| {
        thread::spawn(move || {
            let mut sequence = Sequence::new(seed);
            sequence.run(STEPS);
            std::mem::take(&mut sequence.reached)
        })
    });

    let reached = walks.map(|walk| match walk.join() {
        Ok(reached) => reached,
        Err(broken) => resume_unwind(broken),
    });

    let missed: Vec<_> = SPOKEN_OF
        .into_iter()
        .filter(|state| !reached.iter().any(|seen| seen.contains(state)))
        .collect();
    assert_eq!(missed, Vec::<&str>::new(), "no walk met these states");
}

#[test]
fn a_seed_replays_the_same_actions() {
    let mut first = Sequence::new(1);
    let mut second = Sequence::new(1);

    first.run(REPLAY_STEPS);
    second.run(REPLAY_STEPS);

    assert_eq!(first.trace, second.trace);
}
