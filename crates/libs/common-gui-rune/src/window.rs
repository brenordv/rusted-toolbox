//! Watching a small app's one window from outside the UI thread: when it first shows, whether
//! it could be created at all, and the system appearance.

use crate::appearance::SystemAppearance;
use anyhow::Context;
use rune::{App, AppHandle, Tx};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};
use tracing::error;
#[cfg(any(test, feature = "demo"))]
use tracing::warn;

/// Logs, once, that `tool`'s window could not be created and why. The caller picks the exit.
pub fn report_failure(tool: &str, reason: &str) {
    error!(tool, reason = %reason, "the window could not be created");
}

/// Runs `app`, watched by [`spawn_window_watch`] with `hooks`. Rune reads none of the process's
/// arguments: the tool's own parser owns the command line.
///
/// A normal quit ends the process inside this call with exit code 0, drops nothing, and runs
/// nothing after the call. A process that called [`rune::orderly_exit`] first gets `Ok(None)`
/// for it instead, once Rune has dropped the app's state.
///
/// An app that keeps running without a window is ended by the watch when its window cannot be
/// created. That quit is always an orderly one: the call returns `Ok` with the reason.
///
/// Two things end the process inside this call even in an orderly exit: Quit on macOS, and a GPU
/// thread that is still stuck after ten seconds. The exit code is 0 then too.
///
/// # Errors
/// When the event loop cannot start, fails, or loses its display, or when the first window of an
/// app that does not keep running without one cannot be created. The error carries `context`,
/// with Rune's reason as its cause. A missing GPU alone is no error: the CPU draws the window.
pub fn run_watched<S: 'static>(
    app: App<S>,
    hooks: WatchHooks<S>,
    context: &'static str,
) -> anyhow::Result<Option<String>> {
    let watch = spawn_window_watch(app.handle(), hooks);
    app.args(Vec::new())
        .try_run()
        .map_err(|reason| anyhow::anyhow!(reason))
        .context(context)?;
    Ok(watch.failure())
}

/// Runs `app` for a demo recording. Rune reads its flags from the process's arguments. The
/// system appearance is read once and applied before the first frame, and `hooks.shown` runs
/// from `on_ready`, which a headless run reaches only with `--realtime` or `--inspect-socket`.
///
/// A headless run returns at its end. The quit of a real window ends the process inside this
/// call with exit code 0, and nothing after the call runs, unless the process called
/// [`rune::orderly_exit`] first.
///
/// # Errors
/// When Rune refuses a flag, the headless run fails, the event loop cannot start, fails, or
/// loses its display, or the first window of an app that does not keep running without one
/// cannot be created. The error carries `context`, with Rune's reason as its cause.
#[cfg(feature = "demo")]
pub fn run_demo<S: 'static>(
    app: App<S>,
    hooks: WatchHooks<S>,
    context: &'static str,
) -> anyhow::Result<()> {
    let WatchHooks { shown, appearance } = hooks;
    let handle = app.handle();
    if let Some(dark) = read_once(|| SystemAppearance::default().poll()) {
        handle.update_if(move |state, _| appearance(state, dark));
    }
    app.on_ready(move |_| {
        handle.update_if(shown);
    })
    .try_run()
    .map_err(|reason| anyhow::anyhow!(reason))
    .context(context)
}

/// What `read` returns, read on a thread of its own: the Windows runtime the appearance read
/// starts stays off the thread the event loop runs on. `None` when the read panicked.
#[cfg(any(test, feature = "demo"))]
fn read_once(read: impl FnOnce() -> Option<bool> + Send + 'static) -> Option<bool> {
    match thread::spawn(read).join() {
        Ok(dark) => dark,
        Err(_) => {
            // Best-effort: the window keeps Rune's own appearance.
            warn!("reading the system appearance stopped unexpectedly");
            None
        }
    }
}

/// How long a window gets to appear before an error from Rune counts as a failure to create it.
pub const WINDOW_GRACE: Duration = Duration::from_secs(2);
/// How often the watch looks at the window.
const POLL: Duration = Duration::from_millis(250);
/// The appearance is read once in this many polls: once a second.
const POLLS_PER_APPEARANCE_READ: u32 = 4;

/// Why the window counts as not created, when it does: `error` once [`WINDOW_GRACE`] has
/// passed without the window having been seen on screen. It decides only for an app that keeps
/// running without a window, where this error is all that Rune leaves; any other app ends with
/// its first window.
pub fn window_failure(waited: Duration, shown: bool, error: Option<String>) -> Option<String> {
    if shown || waited < WINDOW_GRACE {
        return None;
    }
    error
}

/// What a [`WindowWatch`] applies on the UI thread. Each returns whether the view changed.
pub struct WatchHooks<S> {
    /// Runs once, when the window is first seen on screen.
    pub shown: fn(&mut S, &mut Tx) -> bool,
    /// Runs with the system appearance (true: dark) on its first read and on each change.
    pub appearance: fn(&mut S, bool) -> bool,
}

/// A running window watch. Dropping it stops the watch at its next look.
pub struct WindowWatch {
    failure: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
}

impl WindowWatch {
    /// Why the window could not be created, when the watch ended the app for that.
    pub fn failure(&self) -> Option<String> {
        self.failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Drop for WindowWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// Starts one thread that looks at `handle`'s window four times a second. It applies
/// `hooks.shown` once when the window is first on screen, applies `hooks.appearance` when the
/// system appearance is first read and when it changes (read once a second), and, when
/// [`window_failure`] gives a reason, keeps it for [`WindowWatch::failure`], asks Rune for an
/// orderly exit, and quits the app, so the app's run returns.
pub fn spawn_window_watch<S: 'static>(handle: AppHandle<S>, hooks: WatchHooks<S>) -> WindowWatch {
    let failure = Arc::new(Mutex::new(None));
    let stop = Arc::new(AtomicBool::new(false));
    let watch = WindowWatch {
        failure: Arc::clone(&failure),
        stop: Arc::clone(&stop),
    };
    thread::spawn(move || {
        let started = Instant::now();
        let mut appearance = SystemAppearance::default();
        let mut shown = false;
        let mut polls: u32 = 0;
        loop {
            thread::sleep(POLL);
            if stop.load(Ordering::Acquire) {
                return;
            }
            if !shown && handle.is_visible() {
                shown = true;
                handle.update_if(hooks.shown);
            }
            let error = if shown { None } else { handle.window_error() };
            if let Some(reason) = window_failure(started.elapsed(), shown, error) {
                *failure.lock().unwrap_or_else(PoisonError::into_inner) = Some(reason);
                // Asked for here, not before the run, so that a user's quit never waits for the
                // app's state to drop. The state of an app that showed no window holds no work.
                rune::orderly_exit();
                handle.quit();
                return;
            }
            polls = polls.wrapping_add(1);
            if polls.is_multiple_of(POLLS_PER_APPEARANCE_READ)
                && let Some(dark) = appearance.poll()
            {
                let apply = hooks.appearance;
                handle.update_if(move |state, _| apply(state, dark));
            }
        }
    });
    watch
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;
    #[cfg(windows)]
    use rune::{AppSpec, el};

    const REASON: &str = "no adapter";

    #[rstest]
    #[case::before_the_grace(Duration::from_millis(1_999), false, Some(REASON), None)]
    #[case::at_the_grace(WINDOW_GRACE, false, Some(REASON), Some(REASON))]
    #[case::long_after(Duration::from_secs(60), false, Some(REASON), Some(REASON))]
    #[case::no_error(Duration::from_secs(60), false, None, None)]
    #[case::seen_on_screen(Duration::from_secs(60), true, Some(REASON), None)]
    #[case::seen_early(Duration::ZERO, true, Some(REASON), None)]
    fn window_failure_needs_the_grace_an_error_and_no_window(
        #[case] waited: Duration,
        #[case] shown: bool,
        #[case] error: Option<&str>,
        #[case] expected: Option<&str>,
    ) {
        let failure = window_failure(waited, shown, error.map(str::to_owned));

        assert_eq!(failure.as_deref(), expected);
    }

    #[rstest]
    #[case::dark(Some(true))]
    #[case::light(Some(false))]
    #[case::unchanged(None)]
    fn read_once_returns_what_the_read_found(#[case] found: Option<bool>) {
        let read = read_once(move || found);

        assert_eq!(read, found);
    }

    #[test]
    fn read_once_is_none_when_the_read_panics() {
        let read = read_once(|| panic!("the appearance read failed"));

        assert_eq!(read, None);
    }

    /// Windows only: Rune there builds no event loop off the main thread, so the run fails before
    /// anything opens. The app is windowless, so it opens nothing even where the loop starts.
    #[cfg(windows)]
    #[test]
    fn an_app_that_cannot_start_gives_the_context_and_the_reason_from_rune() {
        let run = || {
            let spec = AppSpec::new("test", (100.0, 100.0), || (), |_, _| el());
            let hooks = WatchHooks {
                shown: |_, _| false,
                appearance: |_, _| false,
            };
            run_watched(App::new(spec).windowless(), hooks, "Could not start").map_err(|error| {
                error
                    .chain()
                    .map(ToString::to_string)
                    .collect::<Vec<String>>()
            })
        };

        let chain = thread::spawn(run).join().unwrap().unwrap_err();

        let [context, reason] = chain.as_slice() else {
            panic!("expected the context and one cause, got {chain:?}");
        };
        assert_eq!(context, "Could not start");
        assert!(reason.starts_with("event loop: "), "{reason}");
    }
}
