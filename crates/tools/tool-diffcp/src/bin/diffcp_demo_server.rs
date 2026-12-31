//! A slow SSH server for the recording of diffcp. A temporary folder is its file system.
//!
//! The user is `tester`, and the password is `correct horse`. Ctrl+C ends the server and deletes the
//! folder.

use anyhow::{Context, Result};
use diffcp::test_server::{Setup, TestServer};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::signal::ctrl_c;

const ADDRESS: &str = "127.0.0.1:2222";

/// One upload gets about 2 MB per second, so the progress bar can be seen.
const WRITE_DELAY: Duration = Duration::from_millis(14);

#[tokio::main]
async fn main() -> Result<()> {
    let listener = TcpListener::bind(ADDRESS)
        .await
        .with_context(|| format!("cannot listen on {ADDRESS}"))?;
    let setup = Setup {
        write_delay: Some(WRITE_DELAY),
        ..Setup::default()
    };
    let _server = TestServer::start_on(listener, setup);
    println!("The demo server listens on {ADDRESS}");
    ctrl_c().await.context("cannot wait for Ctrl+C")
}
