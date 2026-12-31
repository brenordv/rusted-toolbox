//! The machine that a test copies from: its folders, keys, terminal, and log.

use crate::connection::login::KeyFile;
use crate::connection::{Answer, Connection, Environment, Limits, Prompt};
use crate::test_server::TestServer;
use anyhow::Result;
use common_utils::string_utils::SecretString;
use russh::keys::ssh_key::LineEnding;
use russh::keys::ssh_key::private::RsaKeypair;
use russh::keys::{Algorithm, EcdsaCurve, PrivateKey, PublicKey};
use std::collections::VecDeque;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::Duration;
use tempfile::{NamedTempFile, TempDir};
use tracing::subscriber::{DefaultGuard, NoSubscriber};

pub const USER: &str = "tester";

/// The password of [`USER`] on every test server.
pub const PASSWORD: &str = "correct horse";

/// A key that the whole test process shares, so that no test waits for a new one.
pub fn ed25519_key() -> &'static PrivateKey {
    static KEY: LazyLock<PrivateKey> = LazyLock::new(|| new_key(Algorithm::Ed25519));
    &KEY
}

/// Like [`ed25519_key`].
pub fn ecdsa_key() -> &'static PrivateKey {
    static KEY: LazyLock<PrivateKey> = LazyLock::new(|| {
        new_key(Algorithm::Ecdsa {
            curve: EcdsaCurve::NistP256,
        })
    });
    &KEY
}

/// Like [`ed25519_key`].
pub fn rsa_key() -> &'static PrivateKey {
    static KEY: LazyLock<PrivateKey> = LazyLock::new(|| {
        let mut random = russh::keys::key::safe_rng();
        PrivateKey::from(RsaKeypair::random(&mut random, 2048).unwrap())
    });
    &KEY
}

pub fn new_key(algorithm: Algorithm) -> PrivateKey {
    PrivateKey::random(&mut russh::keys::key::safe_rng(), algorithm).unwrap()
}

/// `key` as a line of `known_hosts` for `name`.
pub fn known_line(name: &str, key: &PublicKey) -> String {
    format!("{name} {}\n", key.to_openssh().unwrap())
}

/// A terminal with a user who has the answers ready. A question without an answer is an error.
pub struct ScriptedPrompt {
    terminal: bool,
    answers: Mutex<VecDeque<&'static str>>,
    /// Every text that was shown, and how its answer was read.
    texts: Mutex<Vec<(String, Option<Answer>)>>,
}

impl ScriptedPrompt {
    /// The texts that the user saw, oldest first.
    pub fn texts(&self) -> Vec<String> {
        let texts = self.texts.lock().unwrap();
        texts.iter().map(|(text, _)| text.clone()).collect()
    }

    /// The questions with an answer that the terminal shows.
    pub fn visible_questions(&self) -> Vec<String> {
        let texts = self.texts.lock().unwrap();
        texts
            .iter()
            .filter(|(_, answer)| *answer == Some(Answer::Visible))
            .map(|(text, _)| text.clone())
            .collect()
    }
}

impl Prompt for ScriptedPrompt {
    fn is_terminal(&self) -> bool {
        self.terminal
    }

    fn show(&self, text: &str) -> io::Result<()> {
        self.texts.lock().unwrap().push((text.to_owned(), None));
        Ok(())
    }

    fn ask(&self, question: &str, answer: Answer) -> io::Result<SecretString> {
        assert!(self.terminal, "asked without a terminal: {question}");
        self.texts
            .lock()
            .unwrap()
            .push((question.to_owned(), Some(answer)));
        match self.answers.lock().unwrap().pop_front() {
            Some(text) => Ok(SecretString::from(text.to_owned())),
            None => Err(io::Error::other("the user has no answer left")),
        }
    }
}

/// A machine with an empty home folder and no SSH agent.
pub struct Machine {
    home: TempDir,
    pub prompt: Arc<ScriptedPrompt>,
    pub environment: Environment,
}

impl Machine {
    pub fn without_terminal() -> Self {
        Self::new(false, &[])
    }

    /// A machine whose user gives `answers`, in this order.
    pub fn with_terminal(answers: &[&'static str]) -> Self {
        Self::new(true, answers)
    }

    fn new(terminal: bool, answers: &[&'static str]) -> Self {
        let home = tempfile::tempdir().unwrap();
        let prompt = Arc::new(ScriptedPrompt {
            terminal,
            answers: Mutex::new(answers.iter().copied().collect()),
            texts: Mutex::default(),
        });
        let environment = Environment {
            prompt: Arc::clone(&prompt) as Arc<dyn Prompt>,
            ssh_folder: home.path().join(".ssh"),
            agent: None,
            limits: Limits {
                // Long enough for a busy machine. A test of a limit sets a short one.
                tcp: Duration::from_secs(30),
                without_terminal: Duration::from_secs(30),
                keepalive: Duration::from_secs(30),
                request_seconds: 30,
            },
        };
        Self {
            home,
            prompt,
            environment,
        }
    }

    /// Knows the keys of `server` already.
    pub fn trusting(self, server: &TestServer, keys: &[&PrivateKey]) -> Self {
        let name = format!("[127.0.0.1]:{}", server.port());
        let lines: String = keys
            .iter()
            .map(|key| known_line(&name, key.public_key()))
            .collect();
        self.write_ssh_file("known_hosts", &lines);
        self
    }

    /// Writes a file to the home folder.
    pub fn write_file(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.home.path().join(name);
        fs::write(&path, content).unwrap();
        path
    }

    /// Writes a file to the `.ssh` folder.
    pub fn write_ssh_file(&self, name: &str, content: &str) -> PathBuf {
        let folder = &self.environment.ssh_folder;
        fs::create_dir_all(folder).unwrap();
        let path = folder.join(name);
        fs::write(&path, content).unwrap();
        path
    }

    /// Writes `key` to the `.ssh` folder.
    pub fn write_key(&self, name: &str, key: &PrivateKey) -> PathBuf {
        self.write_ssh_file(name, &key.to_openssh(LineEnding::LF).unwrap())
    }

    pub fn known_hosts(&self) -> String {
        fs::read_to_string(self.environment.ssh_folder.join("known_hosts")).unwrap()
    }

    /// Connects to `server` and logs in.
    pub async fn connect(&self, server: &TestServer) -> Result<Connection> {
        self.connect_with(server, None).await
    }

    /// Like [`connect`](Self::connect), with the key file `identity` only.
    pub async fn connect_with(
        &self,
        server: &TestServer,
        identity: Option<&Path>,
    ) -> Result<Connection> {
        let identity = identity.map(KeyFile::read).transpose()?;
        Connection::open(
            &server.target("/"),
            server.port(),
            identity,
            &self.environment,
        )
        .await
    }
}

/// The text of an error that must have happened.
pub fn error_text<T>(result: Result<T>) -> String {
    match result {
        Ok(_) => panic!("the call worked"),
        Err(error) => format!("{error:#}"),
    }
}

/// The log lines of this thread, at every level, while it lives.
pub struct LogCapture {
    file: NamedTempFile,
    _guard: DefaultGuard,
}

impl LogCapture {
    pub fn start() -> Self {
        // While only one dispatcher exists, a thread without a capture can turn a log line off for
        // every thread. A second one that lives forever prevents that.
        static KEEPER: OnceLock<tracing::Dispatch> = OnceLock::new();
        KEEPER.get_or_init(|| tracing::Dispatch::new(NoSubscriber::new()));

        let file = NamedTempFile::new().unwrap();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(Arc::new(file.reopen().unwrap()))
            .with_ansi(false)
            .without_time()
            .with_max_level(tracing::Level::TRACE)
            .finish();
        Self {
            file,
            _guard: tracing::subscriber::set_default(subscriber),
        }
    }

    pub fn text(&self) -> String {
        fs::read_to_string(self.file.path()).unwrap()
    }

    /// The lines at `level` (`ERROR`, `WARN`, ...).
    pub fn at(&self, level: &str) -> Vec<String> {
        self.text()
            .lines()
            .filter(|line| line.trim_start().starts_with(level))
            .map(str::to_owned)
            .collect()
    }
}
