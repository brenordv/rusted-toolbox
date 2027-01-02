//! An SSH and SFTP server inside the process. A temporary folder is its file system.

mod commands;
mod sftp;
mod ssh;

use crate::remote_target::RemoteTarget;
use russh::keys::{Algorithm, PrivateKey, PublicKey};
use russh::server;
use russh::{Disconnect, MethodKind, SshId};
use russh_sftp::protocol::File as SftpFile;
use ssh::SshSession;
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio::task::{JoinHandle, JoinSet};

pub const USER: &str = "tester";

/// The password of [`USER`] on every test server.
pub const PASSWORD: &str = "correct horse";

/// The folder where a login starts.
pub const HOME: &str = "/home/tester";

/// The name that the server of a Windows machine gives to its software.
pub const WINDOWS_SOFTWARE: &str = "SSH-2.0-OpenSSH_for_Windows_9.5";

/// A key that the whole test process shares, so that no test waits for a new one.
pub fn ed25519_key() -> &'static PrivateKey {
    static KEY: LazyLock<PrivateKey> = LazyLock::new(|| new_key(Algorithm::Ed25519));
    &KEY
}

pub fn new_key(algorithm: Algorithm) -> PrivateKey {
    PrivateKey::random(&mut russh::keys::key::safe_rng(), algorithm).unwrap()
}

/// `key` as a line of `known_hosts` for `name`.
pub fn known_line(name: &str, key: &PublicKey) -> String {
    format!("{name} {}\n", key.to_openssh().unwrap())
}

/// A request that a [`Fault`] can hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Operation {
    OfferKey,
    Password,
    /// The answers to the questions of the server.
    Answers,
    OpenChannel,
    StartSftp,
    /// The start of an SFTP session after the first one. The server has agreed to it already.
    StartMoreSftp,
    /// The first message of SFTP.
    AgreeOnVersion,
    RealPath,
    Stat,
    OpenFolder,
    MakeFolder,
    Open,
    Write,
    /// The end of a file or of a listing.
    Close,
    SetTimes,
    RunCommand,
    /// The work of a hash command on one file.
    HashFile,
}

/// What the server does instead of its work.
#[derive(Debug, Clone, Copy)]
pub enum Fault {
    /// It says no. The text reaches the client only in an answer of SFTP and in the output of a command.
    Refuse(&'static str),
    /// It never answers. When the operation is a part of SSH itself, it answers nothing else on the
    /// connection either.
    Silence,
    /// It ends the connection. The text reaches the client only after the login.
    HangUp(&'static str),
}

/// A request that the server got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// A public key that the client offers, and the algorithm that it wants to sign with.
    OfferKey(Algorithm),
    Password,
    /// The answers to the questions of the server.
    Answers(Vec<String>),
    StartSftp,
    RealPath(String),
    Stat(String),
    OpenFolder(String),
    MakeFolder(String),
    Open {
        path: String,
        /// The bits of the `OpenFlags`.
        flags: u32,
        mode: Option<u32>,
    },
    Write(usize),
    Close,
    /// Both times are in seconds since 1970.
    SetTimes {
        path: String,
        accessed: Option<u32>,
        modified: Option<u32>,
    },
    RunCommand(String),
    /// A path that a hash command reads.
    HashFile(String),
}

/// How a server behaves. The default takes [`PASSWORD`] and no key.
pub struct Setup {
    pub host_keys: Vec<PrivateKey>,
    pub methods: Vec<MethodKind>,
    /// The keys that log in.
    pub user_keys: Vec<PublicKey>,
    /// The signature algorithms that the server names, or `None` for all of them.
    pub signature_algorithms: Option<Vec<Algorithm>>,
    /// Whether a right key also needs the password.
    pub key_needs_password: bool,
    /// Whether a right password also needs the answers to the questions.
    pub password_needs_answers: bool,
    /// The text of each question, and whether the answer can be seen. The right answer to each is
    /// [`PASSWORD`].
    pub questions: Vec<(&'static str, bool)>,
    /// What each fault hits: one operation, and only one full path when there is one.
    pub faults: HashMap<(Operation, Option<&'static str>), Fault>,
    /// The name that the server gives to its software.
    pub software: &'static str,
    /// Changes the content of each listed folder.
    pub change_listing: fn(&mut Vec<SftpFile>),
    /// How many channels one connection can open. The server refuses the ones after that.
    pub channels: usize,
    /// How many commands one connection can run. The server refuses the ones after that.
    pub commands: usize,
    /// The request at which the server closes the channel instead of an answer. A hash command ends at
    /// its first file.
    pub closes_channel_at: Option<Operation>,
    /// The only command that the server knows.
    pub hash_command: Option<&'static str>,
    /// What the shell writes before the output of each command.
    pub shell_text: &'static str,
    /// Changes each line of the output of the hash command, or drops it.
    pub change_hash_line: fn(String) -> Option<String>,
    /// How long the server waits before it writes a part of a file.
    pub write_delay: Option<Duration>,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            host_keys: vec![ed25519_key().clone()],
            methods: vec![MethodKind::PublicKey, MethodKind::Password],
            user_keys: Vec::new(),
            signature_algorithms: None,
            key_needs_password: false,
            password_needs_answers: false,
            questions: vec![("Password: ", false)],
            faults: HashMap::new(),
            software: "SSH-2.0-OpenSSH_9.6p1 Ubuntu-3ubuntu13",
            change_listing: |_| {},
            channels: usize::MAX,
            commands: usize::MAX,
            closes_channel_at: None,
            hash_command: Some("xargs -0 sha256sum"),
            shell_text: "",
            change_hash_line: Some,
            write_delay: None,
        }
    }
}

impl Setup {
    pub fn with_fault(operation: Operation, fault: Fault) -> Self {
        Self {
            faults: HashMap::from([((operation, None), fault)]),
            ..Self::default()
        }
    }

    /// Adds a fault for `operation` with the file or folder `path` only, a full path.
    pub fn and_fault_at(mut self, operation: Operation, path: &'static str, fault: Fault) -> Self {
        self.faults.insert((operation, Some(path)), fault);
        self
    }

    pub fn with_user_key(key: &PrivateKey) -> Self {
        Self {
            user_keys: vec![key.public_key().clone()],
            ..Self::default()
        }
    }
}

/// What the sessions of a server share.
struct Shared {
    setup: Setup,
    root: TempDir,
    requests: Mutex<Vec<Request>>,
    /// Wakes the tests that wait for a request.
    recorded: Notify,
    /// The bytes that the hash commands read from their input so far.
    command_input: AtomicUsize,
    /// The paths other than `/dev/null` whose lines the hash commands wrote to their output so far.
    answered_paths: AtomicUsize,
}

impl Shared {
    fn record(&self, request: Request) {
        self.requests.lock().unwrap().push(request);
        self.recorded.notify_waiters();
    }

    fn fault(&self, operation: Operation) -> Option<Fault> {
        self.setup.faults.get(&(operation, None)).copied()
    }

    fn fault_at(&self, operation: Operation, path: &str) -> Option<Fault> {
        let faults = self.setup.faults.iter();
        let mut here = faults.filter(|((hit, only), _)| *hit == operation && *only == Some(path));
        here.next().map(|(_, fault)| *fault)
    }

    /// Records `request`, and does what the setup wants instead of `operation` with the full path `path`.
    /// `ssh` is the connection of the request.
    ///
    /// # Errors
    /// The text of [`Fault::Refuse`].
    async fn begin(
        &self,
        ssh: &server::Handle,
        operation: Operation,
        path: &str,
        request: Request,
    ) -> Result<(), &'static str> {
        self.record(request);
        let fault = self.fault(operation);
        fail_on_purpose(ssh, fault.or_else(|| self.fault_at(operation, path))).await
    }

    /// The local place of `path` on the server.
    fn local_path(&self, path: &str) -> PathBuf {
        self.root
            .path()
            .join(full_path(path).trim_start_matches('/'))
    }
}

/// Does what `fault` says to a request of a channel on the connection `ssh`.
///
/// # Errors
/// The text of [`Fault::Refuse`].
async fn fail_on_purpose(ssh: &server::Handle, fault: Option<Fault>) -> Result<(), &'static str> {
    match fault {
        None => Ok(()),
        Some(Fault::Refuse(text)) => Err(text),
        Some(Fault::Silence) => std::future::pending().await,
        Some(Fault::HangUp(text)) => {
            ssh.disconnect(Disconnect::ByApplication, text.to_owned(), "en".to_owned())
                .await
                .unwrap();
            std::future::pending().await
        }
    }
}

fn full_path(path: &str) -> String {
    match path {
        "." => HOME.to_owned(),
        path if path.starts_with('/') => path.to_owned(),
        path => format!("{HOME}/{path}"),
    }
}

/// A running server. Dropping it ends its connections.
pub struct TestServer {
    address: SocketAddr,
    shared: Arc<Shared>,
    task: JoinHandle<()>,
}

impl TestServer {
    /// Starts a server on a free port of this machine.
    pub async fn start(setup: Setup) -> Self {
        Self::start_on(TcpListener::bind("127.0.0.1:0").await.unwrap(), setup)
    }

    /// Starts a server that takes its connections from `listener`.
    pub fn start_on(listener: TcpListener, setup: Setup) -> Self {
        let shared = Arc::new(Shared {
            setup,
            root: tempfile::tempdir().unwrap(),
            requests: Mutex::default(),
            recorded: Notify::new(),
            command_input: AtomicUsize::new(0),
            answered_paths: AtomicUsize::new(0),
        });
        fs::create_dir_all(shared.local_path(HOME)).unwrap();

        let mut config = server::Config::default();
        config.server_id = SshId::Standard(shared.setup.software.into());
        config.keys = shared.setup.host_keys.clone();
        config.auth_rejection_time = Duration::ZERO;
        config.auth_rejection_time_initial = Some(Duration::ZERO);
        if let Some(algorithms) = &shared.setup.signature_algorithms {
            config.preferred.key = Cow::Owned(algorithms.clone());
        }
        let config = Arc::new(config);

        let address = listener.local_addr().unwrap();
        let task = tokio::spawn({
            let shared = Arc::clone(&shared);
            async move {
                // Aborting this task drops the set, and with it the socket of every session.
                let mut sessions = JoinSet::new();
                while let Ok((stream, _)) = listener.accept().await {
                    let session = SshSession::new(Arc::clone(&shared));
                    let config = Arc::clone(&config);
                    sessions.spawn(async move {
                        if let Ok((_, session)) =
                            server::start_stream(config, stream, session).await
                        {
                            // The client side of the test sees how the session ends.
                            let _ = session.await;
                        }
                    });
                }
            }
        });
        Self {
            address,
            shared,
            task,
        }
    }

    pub fn port(&self) -> u16 {
        self.address.port()
    }

    /// `key` as a line of `known_hosts` for this server.
    pub fn known_line(&self, key: &PublicKey) -> String {
        let name = format!("[{}]:{}", self.address.ip(), self.address.port());
        known_line(&name, key)
    }

    /// `path` on this server, for [`USER`].
    pub fn target(&self, path: &str) -> RemoteTarget {
        RemoteTarget::parse(&format!("{USER}@{}:{path}", self.address.ip()), None).unwrap()
    }

    /// The local place of `path` on the server.
    pub fn local_path(&self, path: &str) -> PathBuf {
        self.shared.local_path(path)
    }

    /// The requests so far, oldest first.
    pub fn requests(&self) -> Vec<Request> {
        self.shared.requests.lock().unwrap().clone()
    }

    /// The commands so far, oldest first.
    pub fn commands(&self) -> Vec<String> {
        let requests = self.requests().into_iter();
        requests
            .filter_map(|request| match request {
                Request::RunCommand(command) => Some(command),
                _ => None,
            })
            .collect()
    }

    /// The paths that the hash commands read so far, oldest first.
    pub fn hashed_files(&self) -> Vec<String> {
        let requests = self.requests().into_iter();
        requests
            .filter_map(|request| match request {
                Request::HashFile(path) => Some(path),
                _ => None,
            })
            .collect()
    }

    /// The bytes that the hash commands read from their input so far.
    pub fn command_input_bytes(&self) -> usize {
        self.shared.command_input.load(Ordering::Relaxed)
    }

    /// How many paths other than `/dev/null` have their lines in what the hash commands wrote to their
    /// output so far.
    pub fn answered_paths(&self) -> usize {
        self.shared.answered_paths.load(Ordering::Relaxed)
    }

    /// Waits until the requests so far have what `enough` looks for.
    pub async fn wait_for(&self, enough: impl Fn(&[Request]) -> bool) {
        loop {
            // It counts the requests that arrive after this line.
            let next = self.shared.recorded.notified();
            if enough(&self.requests()) {
                return;
            }
            next.await;
        }
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}
