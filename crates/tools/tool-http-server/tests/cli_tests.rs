//! Runs the built `https` binary: what it prints for requests, for a download
//! that the client stops, and for a port that is already in use.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

const EXE: &str = env!("CARGO_BIN_EXE_https");

/// A running server over its own root folder. Its stderr goes to a file, so a
/// test reads what a terminal would show. The process ends with the value.
struct Server {
    child: Child,
    port: u16,
    logs: TempDir,
    _root: TempDir,
}

impl Server {
    fn start(root: TempDir, rust_log: Option<&str>) -> Self {
        let logs = tempdir().unwrap();
        let port = free_port();
        let mut child = https(root.path(), port)
            .envs(rust_log.map(|filter| ("RUST_LOG", filter)))
            .stdout(Stdio::piped())
            .stderr(File::create(logs.path().join("stderr.txt")).unwrap())
            .spawn()
            .unwrap();
        let mut banner = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut banner)
            .unwrap();
        assert!(banner.contains("Server running at"), "{banner:?}");
        Self {
            child,
            port,
            logs,
            _root: root,
        }
    }

    fn stderr(&self) -> String {
        std::fs::read_to_string(self.logs.path().join("stderr.txt")).unwrap()
    }

    fn connect(&self, target: &str, method: &str, headers: &[u8]) -> TcpStream {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        let mut request =
            format!("{method} {target} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n").into_bytes();
        request.extend_from_slice(headers);
        request.extend_from_slice(b"\r\n");
        stream.write_all(&request).unwrap();
        stream
    }

    /// The status line and headers of the whole answer to one request.
    fn head_of(&self, target: &str, method: &str, headers: &[u8]) -> String {
        let mut answer = Vec::new();
        self.connect(target, method, headers)
            .read_to_end(&mut answer)
            .unwrap();
        let text = String::from_utf8_lossy(&answer);
        text.split("\r\n\r\n").next().unwrap().to_string()
    }

    /// Waits for stderr to hold `text` this many times, for work that goes on
    /// after an answer.
    fn wait_for_stderr(&self, text: &str, times: usize) -> String {
        let started = Instant::now();
        loop {
            let stderr = self.stderr();
            if stderr.matches(text).count() >= times {
                return stderr;
            }
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "{text:?} is not {times} times in {stderr:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn https(root: &Path, port: u16) -> Command {
    let mut command = Command::new(EXE);
    command
        .arg("-a")
        .arg(root)
        .args(["-p", &port.to_string()])
        .env_remove("RUST_LOG");
    command
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Bytes that deflate cannot shrink, so a zip of them is as large as they are.
fn incompressible(len: usize) -> Vec<u8> {
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    std::iter::repeat_with(|| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as u8
    })
    .take(len)
    .collect()
}

fn write(root: &Path, name: &str, content: &[u8]) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

#[test]
fn default_flags_print_one_line_for_every_kind_of_answer() {
    let root = tempdir().unwrap();
    write(root.path(), "a.txt", &[b'x'; 1500]);
    write(root.path(), "sub/index.html", b"<h1>sub</h1>");
    let server = Server::start(root, None);
    let requests: [(&str, &str, &[u8], &str); 11] = [
        ("GET", "/", b"", "200"),
        ("GET", "/a.txt?x=1", b"", "200 1.5 KB"),
        ("HEAD", "/a.txt", b"", "200 1.5 KB"),
        ("GET", "/a.txt", b"Range: bytes=0-99\r\n", "206 100 B"),
        ("GET", "/a.txt", b"If-None-Match: *\r\n", "304"),
        ("GET", "/sub", b"", "307"),
        ("GET", "/none%0Asuch", b"", "404"),
        ("GET", "/a.txt", b"Range: \xFF\r\n", "400"),
        ("POST", "/a.txt", b"", "405"),
        ("GET", "/sub?download=zip", b"", "200"),
        ("GET", "/a.txt", b"User-Agent: caf\xE9\r\n", "200 1.5 KB"),
    ];

    for (number, (method, target, headers, outcome)) in requests.into_iter().enumerate() {
        let head = server.head_of(target, method, headers);

        assert_eq!(head.split(' ').nth(1), outcome.split(' ').next(), "{head}");
        let stderr = server.stderr();
        assert_eq!(stderr.lines().count(), number + 1, "{stderr}");
        let line = stderr.lines().last().unwrap().trim_start();
        assert!(
            line.starts_with("INFO http_server::access_log: 127.0.0.1:"),
            "{line}"
        );
        assert!(
            line.contains(&format!(" {method} {target} {outcome} ")) && line.ends_with("ms"),
            "{line}"
        );
    }
}

#[test]
fn rust_log_set_to_warn_hides_the_request_lines_and_keeps_warnings() {
    let root = tempdir().unwrap();
    write(root.path(), "a.txt", b"alpha");
    let server = Server::start(root, Some("warn"));

    server.head_of("/a.txt", "GET", b"");
    server.head_of("/?download=zip&pick=none", "GET", b"");

    let stderr = server.stderr();
    assert!(!stderr.contains("access_log"), "{stderr}");
    assert!(stderr.contains("Selection rejected"), "{stderr}");
    assert!(!stderr.contains(r"\\?\"), "{stderr}");
}

#[test]
fn stopped_zip_downloads_are_logged_and_the_server_answers_the_next_requests() {
    const DOWNLOADS: usize = 4;
    let root = tempdir().unwrap();
    write(root.path(), "big.bin", &incompressible(24 * 1024 * 1024));
    write(root.path(), "small.txt", b"still here");
    let server = Server::start(root, None);

    for round in 1..=2 {
        let mut downloads: Vec<TcpStream> = (0..DOWNLOADS)
            .map(|_| server.connect("/?download=zip", "GET", b""))
            .collect();
        for download in &mut downloads {
            let mut first_bytes = [0u8; 4096];
            download.read_exact(&mut first_bytes).unwrap();
            assert!(first_bytes.starts_with(b"HTTP/1.1 200 OK"));
        }
        drop(downloads);

        let stderr = server.wait_for_stderr(
            "WARN https::zip_stream: Client disconnected",
            round * DOWNLOADS,
        );
        assert!(!stderr.contains("ZipWriter::drop"), "{stderr}");
        assert!(!stderr.contains(r"\\?\"), "{stderr}");
        let next = server.head_of("/small.txt", "GET", b"");
        assert!(next.starts_with("HTTP/1.1 200 OK"), "{next}");
    }
}

#[test]
fn a_port_in_use_exits_1_and_prints_no_banner() {
    let root = tempdir().unwrap();
    let holder = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = holder.local_addr().unwrap().port();

    let output = https(root.path(), port).output().unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(output.stdout.is_empty());
    assert!(
        stderr.contains(&format!("Cannot listen on 127.0.0.1:{port}")),
        "{stderr}"
    );
    assert!(!stderr.contains("panicked"), "{stderr}");
}
