//! The Ctrl-C handler installs once per process, so `setup_quiet_shutdown` is checked in a
//! test binary of its own; the crate's unit tests install it through `setup_graceful_shutdown`.

use common_signal_monitor::setup_graceful_shutdown::setup_quiet_shutdown;
use std::sync::atomic::Ordering;

#[test]
fn setup_quiet_shutdown_returns_an_unset_flag() {
    let flag = setup_quiet_shutdown();

    assert!(!flag.load(Ordering::Relaxed));
}
