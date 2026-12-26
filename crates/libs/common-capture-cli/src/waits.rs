//! The waits around a stop: opening a connection that Ctrl-C can interrupt,
//! and awaiting work that is slow to stop.

use crate::render::Renderer;
use common_capture::cancel::{CANCEL_POLL, flag_set};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::time::MissedTickBehavior;

/// Awaits `open` unless Ctrl-C comes first, which drops it. An open that
/// finished wins a tie, so everything that was opened is returned (and can
/// be closed).
///
/// # Errors
/// Fails when `open` fails.
pub async fn open_or_interrupt<T>(
    open: impl Future<Output = anyhow::Result<T>>,
    shutdown: &AtomicBool,
) -> anyhow::Result<Option<T>> {
    tokio::select! {
        biased;
        opened = open => opened.map(Some),
        () = flag_set(shutdown) => Ok(None),
    }
}

/// Awaits `work`, waking every [`CANCEL_POLL`]. On the second tick that sees
/// the flag set, the work has had longer than its own cancel poll to stop,
/// so it is waiting on something still in flight: print the `stopping`
/// notice once.
pub async fn wait_noting_stop<T, O: Write, E: Write>(
    work: impl Future<Output = T>,
    shutdown: &AtomicBool,
    renderer: &mut Renderer<O, E>,
    stopping: &str,
) -> T {
    let mut work = std::pin::pin!(work);
    // A tick rather than `flag_set`: the wait goes on after the flag flips,
    // and `flag_set` would then resolve on every iteration.
    let mut tick = tokio::time::interval(CANCEL_POLL);
    // Delay, not the default burst: two ticks must stay a poll apart for the
    // second one to mean the work had time to stop.
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut ticks_since_stop = 0_u32;
    loop {
        tokio::select! {
            biased;
            output = &mut work => return output,
            _ = tick.tick() => {
                if shutdown.load(Ordering::Relaxed) {
                    ticks_since_stop += 1;
                    if ticks_since_stop == 2 {
                        renderer.notice(stopping);
                    }
                }
            }
        }
    }
}

/// `sent` per second over `elapsed`; zero when no time passed.
pub fn rate(sent: u64, elapsed: Duration) -> f64 {
    let seconds = elapsed.as_secs_f64();
    if seconds > 0.0 {
        sent as f64 / seconds
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests;
