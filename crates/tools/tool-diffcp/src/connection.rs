//! The SSH connection to the server: TCP, the server key, the login, and SFTP.

pub mod host_key;
pub mod login;

use crate::connection::host_key::KnownHosts;
use crate::connection::login::{KeyFile, Login};
use crate::remote_target::RemoteTarget;
use anyhow::{Context, Error, Result, anyhow, bail};
use common_utils::file_system::get_user_home_folder;
use common_utils::string_utils::{SecretString, escape_for_terminal_display, non_blank};
use russh::client::{self, DisconnectReason, Session};
use russh::keys::PublicKeyOrCertificate;
use russh::{Channel, ChannelMsg};
use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use std::borrow::Cow;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tracing::debug;

/// How many keepalive messages stay without an answer before the connection counts as lost.
const KEEPALIVE_TRIES: usize = 3;

/// How long to wait for the SSH session to say why it ended. The SFTP client can notice the end a
/// moment earlier.
const REASON_WAIT: Duration = Duration::from_secs(1);

/// How many writes of one SFTP session wait for their answers at the same time. OpenSSH takes 2 MiB on
/// one channel before the client must wait, and this many writes of 32 KiB fill that. With fewer, a
/// connection with a long delay stands still while the answers are on their way.
const WAITING_WRITES: usize = 64;

/// How long the tool waits for a server.
#[derive(Debug, Clone)]
pub struct Limits {
    /// For the TCP connection.
    pub tcp: Duration,
    /// From the start of the TCP connection to the end of the login, when there is no terminal. With a
    /// terminal there is no such limit, because a question can take longer.
    pub without_terminal: Duration,
    /// After this much silence, a message asks the server for an answer.
    pub keepalive: Duration,
    /// For one request, in seconds. A slow connection can need minutes for the writes of SFTP that wait.
    pub request_seconds: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            tcp: Duration::from_secs(30),
            without_terminal: Duration::from_secs(60),
            keepalive: Duration::from_secs(30),
            request_seconds: 300,
        }
    }
}

/// Whether the terminal shows an answer while the user types it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Visible,
    Hidden,
}

/// Asks the user. The texts must be safe to print.
pub trait Prompt: Send + Sync {
    /// Whether somebody can see a question and answer it.
    fn is_terminal(&self) -> bool;

    /// Shows `text` on lines of its own.
    fn show(&self, text: &str) -> io::Result<()>;

    /// Shows `question` and waits for one line.
    fn ask(&self, question: &str, answer: Answer) -> io::Result<SecretString>;
}

/// The terminal of this process. Questions go to stderr, so they never mix with the output.
struct Terminal;

impl Prompt for Terminal {
    fn is_terminal(&self) -> bool {
        io::stdin().is_terminal() && io::stderr().is_terminal()
    }

    fn show(&self, text: &str) -> io::Result<()> {
        writeln!(io::stderr(), "{text}")
    }

    fn ask(&self, question: &str, answer: Answer) -> io::Result<SecretString> {
        if answer == Answer::Hidden {
            return rpassword::prompt_password(question).map(SecretString::from);
        }
        let mut stderr = io::stderr();
        write!(stderr, "{question}")?;
        stderr.flush()?;
        let mut line = String::new();
        io::stdin().lock().read_line(&mut line)?;
        Ok(SecretString::from(
            line.trim_end_matches(['\r', '\n']).to_owned(),
        ))
    }
}

/// Asks on a thread of its own, so the connection keeps working while the user thinks.
async fn ask(prompt: &Arc<dyn Prompt>, question: String, answer: Answer) -> Result<SecretString> {
    let prompt = Arc::clone(prompt);
    tokio::task::spawn_blocking(move || prompt.ask(&question, answer))
        .await?
        .context("cannot read an answer from the terminal")
}

/// What a connection uses of the machine that it runs on.
pub struct Environment {
    pub prompt: Arc<dyn Prompt>,
    /// The folder with `known_hosts` and the default keys.
    pub ssh_folder: PathBuf,
    /// The socket or the named pipe of the SSH agent.
    pub agent: Option<PathBuf>,
    pub limits: Limits,
}

impl Environment {
    /// The terminal, the `.ssh` folder, and the SSH agent of the user.
    ///
    /// # Errors
    /// When the system does not tell the home folder of the user.
    pub fn from_system() -> Result<Self> {
        let home = get_user_home_folder().context("cannot find your home folder")?;
        Ok(Self {
            prompt: Arc::new(Terminal),
            ssh_folder: home.join(".ssh"),
            agent: agent_address(),
            limits: Limits::default(),
        })
    }
}

#[cfg(windows)]
fn agent_address() -> Option<PathBuf> {
    Some(PathBuf::from(r"\\.\pipe\openssh-ssh-agent"))
}

#[cfg(not(windows))]
fn agent_address() -> Option<PathBuf> {
    std::env::var_os("SSH_AUTH_SOCK").map(PathBuf::from)
}

/// What the SSH session learns while it runs.
#[derive(Debug, Default)]
struct SessionFacts {
    /// The software of the server, as the server names it. Safe to print.
    software: OnceLock<String>,
    /// Why the session ended. Safe to print.
    end: OnceLock<String>,
}

/// Answers the questions of the SSH library about one connection.
struct ServerWatch {
    known_hosts: KnownHosts,
    prompt: Arc<dyn Prompt>,
    facts: Arc<SessionFacts>,
}

impl client::Handler for ServerWatch {
    type Error = Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else {
            bail!("the server sent a certificate, and the tool did not ask for one");
        };
        self.known_hosts.check(key, &self.prompt).await?;
        Ok(true)
    }

    async fn kex_done(
        &mut self,
        _shared_secret: Option<&[u8]>,
        _names: &russh::Names,
        session: &mut Session,
    ) -> Result<()> {
        let software = String::from_utf8_lossy(session.remote_sshid());
        // Later key exchanges find the value set already.
        let _ = self
            .facts
            .software
            .set(escape_for_terminal_display(&software));
        Ok(())
    }

    async fn disconnected(&mut self, reason: DisconnectReason<Error>) -> Result<()> {
        let (text, result) = match reason {
            DisconnectReason::ReceivedDisconnect(info) => (
                match non_blank(&info.message) {
                    Some(message) => format!("the server said: {message}"),
                    None => format!("the server gave the reason {:?}", info.reason_code),
                },
                Ok(()),
            ),
            DisconnectReason::Error(error) => (format!("{error:#}"), Err(error)),
        };
        let _ = self.facts.end.set(escape_for_terminal_display(&text));
        result
    }
}

/// The SSH session of a connection.
type SshHandle = client::Handle<ServerWatch>;

/// A connection to a server with a trusted key, after the login.
pub struct Connection {
    handle: SshHandle,
    /// Whether `handle` gave its result. Another wait for it would panic.
    session_ended: bool,
    facts: Arc<SessionFacts>,
    request_seconds: u64,
}

impl Connection {
    /// Connects to `target`, checks the key of the server, and logs in. With an `identity`, no other key
    /// is tried.
    ///
    /// # Errors
    /// When `known_hosts` cannot be used, the server cannot be reached in time, its key is not trusted,
    /// or no login works. No password and no file has been sent to a server whose key is not trusted.
    pub async fn open(
        target: &RemoteTarget,
        port: u16,
        identity: Option<KeyFile>,
        environment: &Environment,
    ) -> Result<Self> {
        let known_hosts = KnownHosts::read(
            &environment.ssh_folder.join("known_hosts"),
            &target.host,
            port,
        )?;
        let open = async {
            let mut connection = Self::connect(target, port, known_hosts, environment).await?;
            Login::new(&mut connection, target, environment)
                .run(identity)
                .await?;
            Ok(connection)
        };
        if environment.prompt.is_terminal() {
            return open.await;
        }
        let limit = environment.limits.without_terminal;
        timeout(limit, open)
            .await
            .map_err(|_| anyhow!("no login to {} in {limit:?}", target.account()))?
    }

    async fn connect(
        target: &RemoteTarget,
        port: u16,
        known_hosts: KnownHosts,
        environment: &Environment,
    ) -> Result<Self> {
        let started = Instant::now();
        let host = escape_for_terminal_display(&target.host);
        debug!(step = "connect", host, port, "step started");

        let limits = &environment.limits;
        let server = format!("{host} port {port}");
        let connecting = TcpStream::connect((&*target.host, port));
        let stream = wait_for_tcp(connecting, limits.tcp, &server).await?;
        // Without this, the system holds back small messages, such as the end of a file.
        stream
            .set_nodelay(true)
            .context("cannot set up the connection")?;

        let mut config = client::Config::default();
        config.keepalive_interval = Some(limits.keepalive);
        config.keepalive_max = KEEPALIVE_TRIES;
        config.preferred.key = Cow::Owned(known_hosts.key_types());
        let facts = Arc::new(SessionFacts::default());
        let watch = ServerWatch {
            known_hosts,
            prompt: Arc::clone(&environment.prompt),
            facts: Arc::clone(&facts),
        };
        let handle = client::connect_stream(Arc::new(config), stream, watch)
            .await
            .map_err(|error| {
                // Some errors of russh repeat what the server sent.
                let reason = escape_for_terminal_display(&format!("{error:#}"));
                anyhow!("no SSH connection to {server}: {reason}")
            })?;

        debug!(
            step = "connect",
            server_software = facts.software.get(),
            elapsed_ms = started.elapsed().as_millis() as u64,
            "step ended"
        );
        Ok(Self {
            handle,
            session_ended: false,
            facts,
            request_seconds: limits.request_seconds,
        })
    }

    /// Whether the server gives its software a name with `Windows`, such as `OpenSSH_for_Windows_9.5`.
    pub fn is_windows_server(&self) -> bool {
        let software = self.facts.software.get();
        software.is_some_and(|name| name.contains("Windows"))
    }

    /// Like [`start_sftp`](Self::start_sftp), for the first session of a run. The error is the one that
    /// ends the run.
    pub async fn open_sftp(&mut self) -> Result<SftpSession> {
        match self.start_sftp().await {
            Ok(sftp) => Ok(sftp),
            Err(Failure::Step(error)) => Err(error),
            Err(Failure::Connection(error)) => Err(self.lost(error).await),
        }
    }

    /// Starts SFTP on a channel of its own.
    ///
    /// # Errors
    /// [`Failure::Step`] when the server refuses the channel or SFTP, or does not answer in time.
    /// [`Failure::Connection`] when the connection is gone, and also when only this SFTP session ends
    /// before it is ready.
    pub async fn start_sftp(&self) -> Result<SftpSession, Failure> {
        self.in_time("start SFTP", self.request_sftp()).await
    }

    async fn request_sftp(&self) -> Result<SftpSession, Failure> {
        let mut channel = self.open_channel("SFTP").await?;
        let request = channel.request_subsystem(true, "sftp").await;
        if !is_accepted(&mut channel, request).await? {
            return Err(Failure::Step(anyhow!("the server does not offer SFTP")));
        }
        let config = russh_sftp::client::Config {
            max_concurrent_writes: WAITING_WRITES,
            request_timeout_secs: self.request_seconds,
            ..Default::default()
        };
        SftpSession::new_with_config(channel.into_stream(), config)
            .await
            .map_err(|error| Failure::Connection(error.into()))
    }

    /// Opens a channel. The error says that it is for `purpose`.
    ///
    /// # Errors
    /// [`Failure::Step`] when the server refuses, and [`Failure::Connection`].
    pub async fn open_channel(&self, purpose: &str) -> Result<Channel<client::Msg>, Failure> {
        let opened = self.handle.channel_open_session().await;
        opened.map_err(|error| match error {
            russh::Error::ChannelOpenFailure(reason) => Failure::Step(anyhow!(
                "the server did not open a channel for {purpose}: {reason:?}"
            )),
            lost => Failure::Connection(lost.into()),
        })
    }

    /// Waits for `step`, and gives up after the limit for one request. The error then says that the server
    /// did not do `what`.
    ///
    /// # Errors
    /// Those of `step`, and [`Failure::Step`] after the limit.
    pub async fn in_time<T>(
        &self,
        what: &str,
        step: impl Future<Output = Result<T, Failure>>,
    ) -> Result<T, Failure> {
        let limit = Duration::from_secs(self.request_seconds);
        timeout(limit, step).await.unwrap_or_else(|_| {
            let error = anyhow!("the server did not {what} in {limit:?}");
            Err(Failure::Step(error))
        })
    }

    /// The error of a run that ends because the connection is gone. It has the reason of the SSH session,
    /// or `error` when there is none.
    pub async fn lost(&mut self, error: Error) -> Error {
        let reason = match self.wait_for_end().await {
            Some(reason) => reason.to_owned(),
            None => escape_for_terminal_display(&format!("{error:#}")),
        };
        anyhow!("the connection was lost: {reason}")
    }

    /// Waits a moment for the session to end, and returns the reason that it gives. Call it after a sign
    /// that the session ended.
    async fn wait_for_end(&mut self) -> Option<&str> {
        if !self.session_ended {
            // The result is the error that `end` already has as text.
            self.session_ended = timeout(REASON_WAIT, &mut self.handle).await.is_ok();
        }
        self.facts.end.get().map(String::as_str)
    }
}

/// Waits for `connecting`, the TCP connection to `server`, and gives up after `limit`. The name `server`
/// must be safe to print.
async fn wait_for_tcp(
    connecting: impl Future<Output = io::Result<TcpStream>>,
    limit: Duration,
    server: &str,
) -> Result<TcpStream> {
    timeout(limit, connecting)
        .await
        .map_err(|_| anyhow!("no answer from {server} in {limit:?}"))?
        .with_context(|| format!("cannot connect to {server}"))
}

/// Why a step of the run failed, and whether the connection still works.
#[derive(Debug)]
pub enum Failure {
    /// The step cannot be done. The connection works.
    Step(Error),
    /// The connection is gone, with what the client says about it.
    Connection(Error),
}

impl Failure {
    /// The meaning of `error`, the result of one SFTP request. When the server refused the request,
    /// `explain` turns its text into the error of the step.
    pub fn of_request(error: SftpError, explain: impl FnOnce(String) -> Error) -> Self {
        match error {
            SftpError::Status(_) => Self::Step(explain(server_text(&error))),
            lost => Self::Connection(lost.into()),
        }
    }
}

/// What `error` says, safe to print. For a refusal, that is the text of the server.
fn server_text(error: &SftpError) -> String {
    match error {
        SftpError::Status(status) => non_blank(&status.error_message)
            .map(|text| escape_for_terminal_display(&text))
            .unwrap_or_else(|| status.status_code.to_string()),
        other => escape_for_terminal_display(&other.to_string()),
    }
}

/// Waits for the answer to a request on `channel`, and returns whether the server agrees. `sent` is the
/// result of sending the request. The answer must be read here: it gets lost when the channel turns into
/// a stream.
///
/// # Errors
/// Only [`Failure::Connection`].
pub async fn is_accepted(
    channel: &mut Channel<client::Msg>,
    sent: Result<(), russh::Error>,
) -> Result<bool, Failure> {
    sent.map_err(|error| Failure::Connection(error.into()))?;
    loop {
        match channel.wait().await {
            Some(ChannelMsg::Success) => return Ok(true),
            Some(ChannelMsg::Failure | ChannelMsg::Close) => return Ok(false),
            Some(_) => {}
            // The end of the channel comes without a message only when the connection is gone.
            None => return Err(Failure::Connection(anyhow!("no answer to a request"))),
        }
    }
}

#[cfg(test)]
mod tests;
