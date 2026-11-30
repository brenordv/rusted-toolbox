//! Installs a Ctrl-C (SIGINT) handler for graceful shutdown.
//!
//! [`setup_graceful_shutdown`](setup_graceful_shutdown::setup_graceful_shutdown)
//! either exits the process immediately on interrupt or flips a shared
//! `AtomicBool` that the application polls to wind down its own work, logging the
//! interrupt at warn level.
//! [`setup_quiet_shutdown`](setup_graceful_shutdown::setup_quiet_shutdown) flips the
//! same kind of flag and logs the interrupt at debug level, so the default logging
//! prints nothing:
//!
//! ```no_run
//! use std::sync::atomic::Ordering;
//! use common_signal_monitor::setup_graceful_shutdown::setup_graceful_shutdown;
//!
//! let shutdown = setup_graceful_shutdown(false);
//! while !shutdown.load(Ordering::Relaxed) {
//!     // do a unit of work, then re-check the flag
//! }
//! ```

pub mod setup_graceful_shutdown;
