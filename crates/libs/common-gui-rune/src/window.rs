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

/// The graphics backend Rune draws with on each platform, for the text of a window failure.
pub const GPU_BACKENDS: &str = "DirectX 12 on Windows, Vulkan on Linux, Metal on macOS";

/// What `tool` needs when its window could not be created, for the log line that reports it.
pub fn gpu_hint(tool: &str) -> String {
    format!("{tool} needs a GPU that supports {GPU_BACKENDS}")
}

/// Logs, once, that `tool`'s window could not be created and why, with [`gpu_hint`]. The
/// caller picks the exit.
pub fn report_failure(tool: &str, reason: &str) {
    error!(
        tool,
        reason = %reason,
        hint = %gpu_hint(tool),
        "the window could not be created"
    );
}

/// Runs `app` until it quits, watched by [`spawn_window_watch`] with `hooks`. Rune reads none of
/// the process's arguments: the tool's own parser owns the command line. Returns why the window
/// could not be created, when the watch ended the app for that.
///
/// # Errors
/// When the event loop cannot start; the error carries `context`.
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

/// Runs `app` for a demo recording until it quits. Rune reads its flags from the process's
/// arguments. The system appearance is read once and applied before the first frame, and
/// `hooks.shown` runs from `on_ready`, which a headless run reaches only with `--realtime`.
///
/// # Errors
/// When the event loop cannot start; the error carries `context`.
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
/// passed without the window having been seen on screen. Rune keeps running windowless when
/// it cannot create the window (no GPU adapter or device), so its error alone ends nothing.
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
/// [`window_failure`] gives a reason, keeps it for [`WindowWatch::failure`] and quits the app.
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

    #[test]
    fn the_gpu_hint_names_the_tool_and_the_backends() {
        let hint = gpu_hint("alert");

        assert_eq!(
            hint,
            format!("alert needs a GPU that supports {GPU_BACKENDS}")
        );
    }
}
