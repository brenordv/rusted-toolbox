//! The machine that a test copies from: its folders, keys, and terminal.

use crate::connection::login::KeyFile;
use crate::connection::{Answer, Connection, Environment, Failure, Limits, Prompt};
use crate::local_scan::scan;
use crate::models::{CopyConfig, CopyReason, FileCopy, LocalFile};
use crate::report::Report;
use crate::test_server::{HOME, PASSWORD, Setup, TestServer, USER, ed25519_key, new_key};
use crate::tree_copy::TreeCopy;
use crate::workers::Workers;
use anyhow::Result;
use common_utils::string_utils::SecretString;
use indicatif::TermLike;
use russh::keys::ssh_key::LineEnding;
use russh::keys::ssh_key::certificate::{Builder, CertType};
use russh::keys::ssh_key::private::RsaKeypair;
use russh::keys::{Algorithm, Certificate, EcdsaCurve, PrivateKey, PublicKey};
use russh_sftp::client::SftpSession;
use std::collections::VecDeque;
use std::fmt::Debug;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tempfile::TempDir;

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

/// A certificate for `key` that is valid now, signed by `key` itself.
pub fn certificate(key: &PrivateKey, kind: CertType) -> Certificate {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let mut builder = Builder::new_with_random_nonce(
        &mut russh::keys::key::safe_rng(),
        key.public_key(),
        now.as_secs() - 3600,
        now.as_secs() + 3600,
    )
    .unwrap();
    builder.cert_type(kind).unwrap();
    builder.valid_principal(USER).unwrap();
    builder.sign(key).unwrap()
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

    /// Gives the user one more answer.
    pub fn answer_again(&self, answer: &'static str) {
        self.prompt.answers.lock().unwrap().push_back(answer);
    }

    /// The full path of `name` in the home folder.
    pub fn path(&self, name: &str) -> PathBuf {
        self.home.path().join(name)
    }

    /// Writes a file to the home folder, or to a folder below it that this call creates.
    pub fn write_file(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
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

/// A server, and a machine that trusts it and whose user knows the password.
pub async fn start(setup: Setup) -> (TestServer, Machine) {
    let server = TestServer::start(setup).await;
    let machine = Machine::with_terminal(&[PASSWORD]).trusting(&server, &[ed25519_key()]);
    (server, machine)
}

/// A machine with an SFTP session on a server of its own.
pub struct Session {
    pub server: TestServer,
    pub machine: Machine,
    pub connection: Connection,
    pub sftp: Arc<SftpSession>,
}

impl Session {
    pub async fn start(setup: Setup) -> Self {
        let (server, machine) = start(setup).await;
        let mut connection = machine.connect(&server).await.unwrap();
        let sftp = Arc::new(connection.open_sftp().await.unwrap());
        Self {
            server,
            machine,
            connection,
            sftp,
        }
    }

    /// The copy of a tree to the home folder on the server.
    pub fn tree_copy<'a, W: Write>(
        &'a self,
        config: &'a CopyConfig,
        report: &'a mut Report<W>,
        workers: &'a mut Workers,
    ) -> TreeCopy<'a, W> {
        let destination = HOME.to_owned();
        TreeCopy::new(
            &self.connection,
            &self.sftp,
            destination,
            config,
            report,
            workers,
        )
    }
}

/// A terminal that shows one line, the progress bar. Its clones are the same terminal.
#[derive(Debug, Clone, Default)]
pub struct Screen {
    /// The line after each change of the terminal, oldest first.
    frames: Arc<Mutex<Vec<String>>>,
    line: Arc<Mutex<String>>,
}

impl Screen {
    /// The line without the spaces at its end.
    pub fn text(&self) -> String {
        self.line.lock().unwrap().trim_end().to_owned()
    }

    /// Whether the line had `part` at some time.
    pub fn has_shown(&self, part: &str) -> bool {
        let frames = self.frames.lock().unwrap();
        frames.iter().any(|frame| frame.contains(part))
    }

    /// How many times the line went away.
    pub fn times_cleared(&self) -> usize {
        let frames = self.frames.lock().unwrap();
        frames.iter().filter(|frame| frame.is_empty()).count()
    }
}

impl TermLike for Screen {
    fn width(&self) -> u16 {
        120
    }

    fn move_cursor_up(&self, lines: usize) -> io::Result<()> {
        assert_eq!(lines, 0, "the bar has more than one line");
        Ok(())
    }

    fn move_cursor_down(&self, _: usize) -> io::Result<()> {
        unreachable!("the bar has one line")
    }

    fn move_cursor_right(&self, _: usize) -> io::Result<()> {
        unreachable!("the bar has one line")
    }

    fn move_cursor_left(&self, _: usize) -> io::Result<()> {
        unreachable!("the bar has one line")
    }

    fn write_line(&self, _: &str) -> io::Result<()> {
        unreachable!("the bar has one line")
    }

    fn write_str(&self, text: &str) -> io::Result<()> {
        self.line.lock().unwrap().push_str(text);
        Ok(())
    }

    fn clear_line(&self) -> io::Result<()> {
        self.line.lock().unwrap().clear();
        Ok(())
    }

    fn flush(&self) -> io::Result<()> {
        self.frames.lock().unwrap().push(self.text());
        Ok(())
    }
}

/// The copy of an empty file `path`, which does not have to exist, to the folder `/srv`.
pub fn file_copy(path: &str, reason: CopyReason) -> FileCopy {
    FileCopy {
        local: LocalFile {
            path: PathBuf::from(path),
            place: path.to_owned(),
            size: 0,
            modified: None,
            mode: None,
        },
        remote: format!("/srv/{path}"),
        existing: None,
        reason,
        must_be_new: false,
    }
}

/// Looks at `path`, a source that is a file.
pub fn read_source(path: &Path) -> Result<LocalFile> {
    let mut tree = scan(&[path.to_owned()], false)?;
    Ok(tree.files.remove(0))
}

/// The permission bits of `path`, with the setuid, setgid, and sticky bits.
#[cfg(unix)]
pub fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

/// The text of a [`Failure::Step`] that must have happened.
pub fn step_error<T: Debug>(result: Result<T, Failure>) -> String {
    match result {
        Err(Failure::Step(error)) => format!("{error:#}"),
        other => panic!("{other:?}"),
    }
}

/// The text of an error that must have happened.
pub fn error_text<T>(result: Result<T>) -> String {
    match result {
        Ok(_) => panic!("the call worked"),
        Err(error) => format!("{error:#}"),
    }
}
