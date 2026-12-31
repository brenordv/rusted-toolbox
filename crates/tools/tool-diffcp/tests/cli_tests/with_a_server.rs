//! Runs with a server and a key login.

use super::*;
use diffcp::test_server::{Setup, TestServer, USER, ed25519_key, new_key};
use russh::keys::Algorithm;
use russh::keys::ssh_key::LineEnding;
use std::process::Stdio;
use tempfile::TempDir;

/// A server, and a home folder with `a.txt`, a key that logs in, and the key of the server.
async fn start(setup: Setup) -> (TestServer, TempDir) {
    let key = new_key(Algorithm::Ed25519);
    let user_keys = vec![key.public_key().clone()];
    let server = TestServer::start(Setup { user_keys, ..setup }).await;
    let known = server.known_line(ed25519_key().public_key());

    let home = tempdir().unwrap();
    fs::create_dir(home.path().join(".ssh")).unwrap();
    fs::write(home.path().join(".ssh/known_hosts"), known).unwrap();
    let key = key.to_openssh(LineEnding::LF).unwrap();
    fs::write(home.path().join("key"), key).unwrap();
    fs::write(home.path().join("a.txt"), "hello").unwrap();
    (server, home)
}

/// Copies `a.txt` to the home folder on the server.
fn copy_command(server: &TestServer, home: &Path) -> tokio::process::Command {
    let port = server.port().to_string();
    let destination = format!("{USER}@127.0.0.1:");
    let args = ["-P", &port, "--identity", "key", "a.txt", &destination];
    let mut command = diffcp_command(home, &args);
    command.current_dir(home).stdin(Stdio::null());
    command.into()
}

#[tokio::test]
async fn a_key_login_copies_the_file_and_exits_with_0() {
    let (server, home) = start(Setup::default()).await;

    let output = copy_command(&server, home.path()).output().await.unwrap();

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        text(&output.stdout).lines().last(),
        Some("Copied 1 file (5 bytes), skipped 0, failed 0.")
    );
    let copy = fs::read_to_string(server.local_path("a.txt")).unwrap();
    assert_eq!(copy, "hello");
}

/// Ctrl+C is SIGINT here, so the test exists on Unix only.
#[cfg(unix)]
mod interrupt {
    use super::*;
    use common_cli::test_process::send_ctrl_c;
    use diffcp::test_server::{Fault, Operation, Request};
    use std::pin::pin;

    #[tokio::test]
    async fn ctrl_c_during_an_upload_names_the_incomplete_file_and_exits_with_130() {
        let (server, home) = start(Setup::with_fault(Operation::Write, Fault::Silence)).await;
        let mut command = copy_command(&server, home.path());
        command.stdout(Stdio::piped()).stderr(Stdio::piped());

        let child = command.spawn().unwrap();
        let id = child.id().unwrap();
        let mut run = pin!(child.wait_with_output());
        let writes = |requests: &[Request]| {
            let mut requests = requests.iter();
            requests.any(|request| matches!(request, Request::Write(_)))
        };
        tokio::select! {
            output = &mut run => panic!("the run ended before Ctrl+C: {output:?}"),
            () = server.wait_for(writes) => {}
        }
        send_ctrl_c(id).unwrap();
        let output = run.await.unwrap();

        assert_eq!(output.status.code(), Some(130), "{output:?}");
        assert_eq!(
            text(&output.stdout).lines().last(),
            Some("Stopped early. Copied 0 files (0 bytes), skipped 0, failed 1, not reached 0.")
        );
        let errors = text(&output.stderr);
        assert!(errors.contains("Stopping"), "{errors}");
        let names_the_file =
            |line: &str| line.contains("a.txt") && line.contains("incomplete on the server");
        assert!(errors.lines().any(names_the_file), "{errors}");
    }
}
