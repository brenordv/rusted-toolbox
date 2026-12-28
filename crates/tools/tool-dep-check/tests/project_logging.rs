//! What a run over lock and project files writes to the log: one line per file read, one for
//! the scan, and one warning per entry that could not be read, with paths relative to the
//! scanned folder and no text from a file. This is the only test in its binary, so a global
//! subscriber sees every event.

use chrono::Utc;
use dep_check::dep_check_app::{Deps, RunEnd, run};
use dep_check::models::{DepCheckArgs, ExitCode, Format, Input};
use dep_check_core::engine::{Bases, Checker};
use dep_check_core::test_support::{MockServer, Reply, closed_port, fixed_clock};
use serde_json::json;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

const MARKER: &str = "marker-48151";
const CRATES_IO_LOCK: &str = "[[package]]\nname = \"serde\"\nversion = \"1.0.215\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n";

#[derive(Clone, Default)]
struct SharedBuffer(Arc<Mutex<Vec<u8>>>);

impl Write for SharedBuffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl SharedBuffer {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

fn write(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Entries only a Unix file system can hold: a folder that cannot be listed, and a folder
/// whose name holds an escape character.
#[cfg(unix)]
fn add_unix_entries(root: &Path) {
    use std::os::unix::fs::PermissionsExt;

    write(root, "locked/Cargo.lock", CRATES_IO_LOCK);
    std::fs::set_permissions(root.join("locked"), std::fs::Permissions::from_mode(0o000)).unwrap();
    write(root, "odd\u{1b}[31mname/package-lock.json/keep", "");
}

#[cfg(unix)]
fn restore_unix_entries(root: &Path) {
    use std::os::unix::fs::PermissionsExt;

    std::fs::set_permissions(root.join("locked"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
fn assert_unix_entries(warnings: &[&str]) {
    let locked: Vec<&&str> = warnings
        .iter()
        .filter(|line| line.contains("path=\"locked\""))
        .collect();
    assert_eq!(locked.len(), 1, "{warnings:?}");
    assert!(
        locked[0].contains("error_kind=\"permission denied\""),
        "{}",
        locked[0]
    );
    assert!(
        warnings
            .iter()
            .any(|line| line.contains("path=\"odd [31mname/package-lock.json\"")),
        "{warnings:?}"
    );
}

#[tokio::test]
async fn the_log_holds_one_line_per_file_one_for_the_scan_and_no_text_from_a_file() {
    let logs = SharedBuffer::default();
    let writer = logs.clone();
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish(),
    )
    .unwrap();
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "Cargo.lock", CRATES_IO_LOCK);
    write(
        root.path(),
        "api/requirements.txt",
        &format!("--index-url https://u:{MARKER}@pypi.example.com/simple\nrequests==2.32.3\n"),
    );
    std::fs::create_dir_all(root.path().join("vendor").join("uv.lock")).unwrap();
    #[cfg(unix)]
    add_unix_entries(root.path());
    let server = MockServer::start();
    server.route(
        "POST",
        "/v1/querybatch",
        Reply::json(200, &json!({"results": [{}]})),
    );
    let state = tempfile::tempdir().unwrap();
    let checker = Checker::with_bases(
        "dep-check 1.0.0",
        "dep-check-test/1.0",
        Bases {
            osv: server.base(),
            deps_dev: closed_port(),
            github: closed_port(),
        },
        Some(state.path().join("rate-limits.json")),
        None,
    )
    .unwrap();
    let args = DepCheckArgs {
        input: Input::All {
            follow_links: false,
        },
        format: Format::Text,
    };

    let end = run(
        args,
        Deps {
            stdin_terminal: true,
            stdin: std::io::empty(),
            stdout: Vec::new(),
            checker,
            clock: fixed_clock(Utc::now()),
            root: root.path().to_owned(),
        },
    )
    .await;
    #[cfg(unix)]
    restore_unix_entries(root.path());

    assert_eq!(end.unwrap(), RunEnd::Reported(ExitCode::Incomplete));
    let log = logs.text();
    let lines: Vec<&str> = log
        .lines()
        .filter(|line| line.contains("dep_check::"))
        .collect();
    let with = |words: &str| -> Vec<&str> {
        lines
            .iter()
            .copied()
            .filter(|line| line.contains(words))
            .collect()
    };
    let reads = with("project file read");
    assert_eq!(reads.len(), 2, "{log}");
    assert!(
        reads[0].contains("INFO")
            && reads[0].contains("file=\"Cargo.lock\"")
            && reads[0].contains("kind=\"Cargo.lock\"")
            && reads[0].contains("packages=1")
            && reads[0].contains("unpinned=0")
            && reads[0].contains("skipped=0")
            && reads[0].contains("not_checked=0"),
        "{}",
        reads[0]
    );
    assert!(
        reads[1].contains("kind=\"pip requirements\"") && reads[1].contains("requirements.txt\""),
        "{}",
        reads[1]
    );
    let scans = with("project scan finished");
    assert_eq!(scans.len(), 1, "{log}");
    assert!(
        scans[0].contains("INFO")
            && scans[0].contains("files=2")
            && scans[0].contains("passed_over=0")
            && scans[0].contains("links_skipped=0")
            && scans[0].contains("folders_pruned=0")
            && scans[0].contains("follow_links=false")
            && scans[0].contains("elapsed_ms="),
        "{}",
        scans[0]
    );
    let warnings = with("project entry unreadable");
    let not_regular: Vec<&&str> = warnings
        .iter()
        .filter(|line| line.contains("error_kind=\"not_regular\""))
        .collect();
    assert!(!not_regular.is_empty(), "{log}");
    assert!(
        not_regular
            .iter()
            .any(|line| line.contains("WARN") && line.contains("uv.lock\"")),
        "{log}"
    );
    #[cfg(unix)]
    assert_unix_entries(&warnings);
    let absolute = root.path().to_string_lossy().into_owned();
    let folder_name = root
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    for line in log.lines() {
        assert!(
            !line.contains(folder_name.as_str()),
            "the folder's own name in: {line}"
        );
        assert!(!line.contains('\u{1b}'), "an escape character in: {line}");
        assert!(!line.contains(MARKER), "text from a file in: {line}");
        assert!(
            !line.contains(absolute.as_str()),
            "the folder's absolute path in: {line}"
        );
    }
}
