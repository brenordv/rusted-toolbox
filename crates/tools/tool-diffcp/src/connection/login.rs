//! Logs in: the keys first, then a password.

use crate::connection::{Answer, Connection, Environment, ask};
use crate::models::shown_path;
use crate::remote_target::RemoteTarget;
use anyhow::{Context, Error, Result, anyhow, bail};
use common_utils::string_utils::{SecretString, display_lines};
use russh::client::{AuthResult, KeyboardInteractiveAuthResponse, Prompt as ServerQuestion};
use russh::keys::agent::AgentIdentity;
use russh::keys::agent::client::AgentClient;
use russh::keys::{HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKey, decode_secret_key};
use russh::{AgentAuthError, MethodKind, MethodSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use tracing::debug;

/// The key files in the `.ssh` folder that are tried without being named.
const DEFAULT_KEY_FILES: [&str; 3] = ["id_ed25519", "id_ecdsa", "id_rsa"];

/// How many times a password or a passphrase can be wrong.
const TRIES: usize = 3;

const AGENT: &str = "SSH agent";

const NO_TERMINAL: &str = "skipped, because there is no terminal to ask in";

/// A private key file that was read.
#[derive(Debug)]
pub struct KeyFile {
    path: PathBuf,
    key: KeyState,
}

#[derive(Debug)]
enum KeyState {
    Ready(Arc<PrivateKey>),
    /// The text of a key that needs its passphrase.
    Locked(SecretString),
}

impl KeyFile {
    /// Reads the private key file `path`. A key with a passphrase stays locked.
    ///
    /// # Errors
    /// When the file cannot be read, or holds no private key.
    pub fn read(path: &Path) -> Result<Self> {
        let failure = || format!("cannot read the private key {}", shown_path(path));
        let text = std::fs::read_to_string(path).with_context(failure)?;
        let key = match decode_secret_key(&text, None) {
            Ok(key) => KeyState::Ready(Arc::new(key)),
            Err(russh::keys::Error::KeyIsEncrypted) => KeyState::Locked(text.into()),
            // russh has no error of its own for this format without a passphrase.
            Err(_) if text.contains("-----BEGIN ENCRYPTED PRIVATE KEY-----") => {
                KeyState::Locked(text.into())
            }
            Err(error) => return Err(error).with_context(failure),
        };
        Ok(Self {
            path: path.to_owned(),
            key,
        })
    }
}

/// What the server made of one try.
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    LoggedIn,
    /// The try was right, and the server wants another method on top.
    WantsMore,
    Refused,
}

/// The login on one connection.
pub struct Login<'a> {
    connection: &'a mut Connection,
    target: &'a RemoteTarget,
    environment: &'a Environment,
    /// The methods that the server accepts now.
    methods: MethodSet,
    /// Each try and its result, for the error when none works. Safe to print.
    tried: Vec<String>,
    /// Whether the keys that nobody named are being tried. A server can have enough of them before the
    /// right one comes.
    guessing_keys: bool,
}

impl<'a> Login<'a> {
    pub fn new(
        connection: &'a mut Connection,
        target: &'a RemoteTarget,
        environment: &'a Environment,
    ) -> Self {
        Self {
            connection,
            target,
            environment,
            methods: MethodSet::empty(),
            tried: Vec::new(),
            guessing_keys: false,
        }
    }

    /// Tries one method after the other until one works. With an `identity`, no other key is tried.
    ///
    /// # Errors
    /// When none works, or the server ends the connection. The error lists what was tried.
    pub async fn run(mut self, identity: Option<KeyFile>) -> Result<()> {
        let started = Instant::now();
        debug!(step = "login", user = %self.target.account(), "step started");

        if !self.log_in(identity).await? {
            let methods: Vec<&str> = self.methods.iter().map(<&str>::from).collect();
            bail!(
                "cannot log in as {}. Tried {}. The server accepts {}",
                self.target.account(),
                self.tried.join("; "),
                methods.join(", ")
            );
        }
        debug!(
            step = "login",
            elapsed_ms = started.elapsed().as_millis() as u64,
            "step ended"
        );
        Ok(())
    }

    async fn log_in(&mut self, identity: Option<KeyFile>) -> Result<bool> {
        // The answer to this request names the methods that the server accepts.
        let answer = self
            .connection
            .handle
            .authenticate_none(&*self.target.user)
            .await;
        if self.settle("no password", answer).await? == Verdict::LoggedIn {
            return Ok(true);
        }

        if self.accepts(MethodKind::PublicKey) {
            let logged_in = match identity {
                Some(file) => self.try_key_file(file).await?,
                None => self.guess_key().await?,
            };
            if logged_in {
                return Ok(true);
            }
        } else {
            self.note("keys", "skipped, because the server accepts none");
        }
        self.try_password().await
    }

    /// Whether the server accepts `method` now.
    fn accepts(&self, method: MethodKind) -> bool {
        self.methods.contains(&method)
    }

    /// Adds a result to the list of tries. A result that repeats the last one is listed once.
    fn note(&mut self, what: &str, result: &str) {
        debug!(what, result, server_accepts = ?self.methods, "login try");
        let entry = format!("{what}: {result}");
        if self.tried.last() != Some(&entry) {
            self.tried.push(entry);
        }
    }

    /// Reads the answer of the server to the try `what`.
    ///
    /// # Errors
    /// When the connection ended. russh reports that as a refusal without any method left.
    async fn settle(
        &mut self,
        what: &str,
        answer: Result<AuthResult, russh::Error>,
    ) -> Result<Verdict> {
        let (verdict, result) = match answer {
            Ok(AuthResult::Success) => (Verdict::LoggedIn, "accepted"),
            Ok(AuthResult::Failure {
                remaining_methods,
                partial_success,
            }) if !remaining_methods.is_empty() => {
                self.methods = remaining_methods;
                if partial_success {
                    (Verdict::WantsMore, "accepted, and the server wants more")
                } else {
                    (Verdict::Refused, "refused")
                }
            }
            Ok(AuthResult::Failure { .. }) | Err(_) => return Err(self.hang_up(what).await),
        };
        self.note(what, result);
        Ok(verdict)
    }

    /// The error for a connection that ended during the try `what`.
    async fn hang_up(&mut self, what: &str) -> Error {
        self.note(what, "the server ended the login");
        let reason = self
            .connection
            .wait_for_end()
            .await
            .unwrap_or("no reason given")
            .to_owned();
        let advice = if self.guessing_keys {
            ". Many servers accept only a few tries. Use --identity to name the right key"
        } else {
            ""
        };
        anyhow!(
            "the server ended the login as {} ({reason}). Tried {}{advice}",
            self.target.account(),
            self.tried.join("; ")
        )
    }

    /// Tries the keys of the SSH agent and the default key files. A missing agent or file is normal, so
    /// only the log tells about it.
    async fn guess_key(&mut self) -> Result<bool> {
        let tries_before = self.tried.len();
        self.guessing_keys = true;
        if self.try_agent().await? {
            return Ok(true);
        }
        for name in DEFAULT_KEY_FILES {
            if !self.accepts(MethodKind::PublicKey) {
                break;
            }
            let path = self.environment.ssh_folder.join(name);
            match KeyFile::read(&path) {
                Ok(file) => {
                    if self.try_key_file(file).await? {
                        return Ok(true);
                    }
                }
                Err(error) if is_missing(&error) => {
                    debug!(what = %shown_path(&path), result = "file missing", "login try");
                }
                Err(error) => self.note(&shown_path(&path), &format!("{error:#}")),
            }
        }
        self.guessing_keys = false;
        if self.tried.len() == tries_before {
            self.note("keys", "none found");
        }
        Ok(false)
    }

    async fn try_agent(&mut self) -> Result<bool> {
        let Some(address) = &self.environment.agent else {
            debug!(what = AGENT, result = "agent not set up", "login try");
            return Ok(false);
        };
        let mut agent = match connect_agent(address).await {
            Ok(agent) => agent,
            Err(error) => {
                debug!(what = AGENT, result = "agent not reachable", %error, "login try");
                return Ok(false);
            }
        };
        let identities = match agent.request_identities().await {
            Ok(identities) => identities,
            Err(error) => {
                self.note(AGENT, &format!("does not list its keys ({error})"));
                return Ok(false);
            }
        };
        debug!(keys = identities.len(), "SSH agent answered");
        for identity in identities {
            if !self.accepts(MethodKind::PublicKey) {
                break;
            }
            let AgentIdentity::PublicKey { key, .. } = identity else {
                self.note("agent certificate", "skipped, because it is not supported");
                continue;
            };
            let what = format!("agent key {}", shown_key(&key));
            let hash = self.signature_hash(&key).await;
            let answer = self
                .connection
                .handle
                .authenticate_publickey_with(&*self.target.user, key, hash, &mut agent)
                .await;
            let answer = match answer {
                Ok(answer) => Ok(answer),
                Err(AgentAuthError::Send(_)) => Err(russh::Error::SendError),
                Err(AgentAuthError::Key(error)) => {
                    self.note(&what, &format!("the agent did not sign ({error})"));
                    continue;
                }
            };
            if self.settle(&what, answer).await? == Verdict::LoggedIn {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn try_key_file(&mut self, file: KeyFile) -> Result<bool> {
        let path = shown_path(&file.path);
        let key = match file.key {
            KeyState::Ready(key) => key,
            KeyState::Locked(text) => match self.unlock(&path, &text).await? {
                Some(key) => key,
                None => return Ok(false),
            },
        };
        let what = format!("{path} {}", shown_key(key.public_key()));
        let hash = self.signature_hash(key.public_key()).await;
        let answer = self
            .connection
            .handle
            .authenticate_publickey(&*self.target.user, PrivateKeyWithHashAlg::new(key, hash))
            .await;
        Ok(self.settle(&what, answer).await? == Verdict::LoggedIn)
    }

    /// Asks for the passphrase of the key file `path`, which holds `text`. An empty answer gives up.
    async fn unlock(&mut self, path: &str, text: &SecretString) -> Result<Option<Arc<PrivateKey>>> {
        if !self.environment.prompt.is_terminal() {
            self.note(path, &format!("passphrase {NO_TERMINAL}"));
            return Ok(None);
        }
        for _ in 0..TRIES {
            let question = format!("Passphrase for {path}: ");
            let passphrase = ask(&self.environment.prompt, question, Answer::Hidden).await?;
            if passphrase.expose().is_empty() {
                self.note(path, "passphrase skipped");
                return Ok(None);
            }
            match decode_secret_key(text.expose(), Some(passphrase.expose())) {
                Ok(key) => return Ok(Some(Arc::new(key))),
                Err(_) => self.note(path, "wrong passphrase"),
            }
        }
        Ok(None)
    }

    /// The hash to sign with. An RSA key without one signs with SHA-1, which servers refuse. Other keys
    /// have a fixed hash.
    async fn signature_hash(&self, key: &PublicKey) -> Option<HashAlg> {
        if !key.algorithm().is_rsa() {
            return None;
        }
        // The call fails only when the connection is gone, and the login that follows reports that.
        let supported = self.connection.handle.best_supported_rsa_hash().await;
        supported.ok().flatten().unwrap_or(Some(HashAlg::Sha512))
    }

    /// Asks for the password, or lets the server ask its own questions when it takes nothing else.
    async fn try_password(&mut self) -> Result<bool> {
        let mut wrong = 0;
        while wrong < TRIES {
            let with_password = self.accepts(MethodKind::Password);
            if !with_password && !self.accepts(MethodKind::KeyboardInteractive) {
                break;
            }
            if !self.environment.prompt.is_terminal() {
                self.note("password", NO_TERMINAL);
                break;
            }
            let verdict = if with_password {
                self.send_password().await?
            } else {
                self.answer_questions().await?
            };
            match verdict {
                Verdict::LoggedIn => return Ok(true),
                Verdict::WantsMore => {}
                Verdict::Refused => wrong += 1,
            }
        }
        Ok(false)
    }

    async fn send_password(&mut self) -> Result<Verdict> {
        let question = format!("Password for {}: ", self.target.account());
        let password = ask(&self.environment.prompt, question, Answer::Hidden).await?;
        let answer = self
            .connection
            .handle
            .authenticate_password(&*self.target.user, password.expose())
            .await;
        self.settle("password", answer).await
    }

    async fn answer_questions(&mut self) -> Result<Verdict> {
        const WHAT: &str = "questions of the server";
        let mut response = self
            .connection
            .handle
            .authenticate_keyboard_interactive_start(&*self.target.user, None)
            .await;
        loop {
            let answer = match response {
                Ok(KeyboardInteractiveAuthResponse::InfoRequest {
                    name,
                    instructions,
                    prompts,
                }) => {
                    let answers = self.ask_for_server(&name, &instructions, &prompts).await?;
                    response = self
                        .connection
                        .handle
                        .authenticate_keyboard_interactive_respond(answers)
                        .await;
                    continue;
                }
                Ok(KeyboardInteractiveAuthResponse::Success) => Ok(AuthResult::Success),
                Ok(KeyboardInteractiveAuthResponse::Failure {
                    remaining_methods,
                    partial_success,
                }) => Ok(AuthResult::Failure {
                    remaining_methods,
                    partial_success,
                }),
                Err(error) => Err(error),
            };
            return self.settle(WHAT, answer).await;
        }
    }

    /// Shows the texts of the server and collects one answer for each of its `questions`.
    async fn ask_for_server(
        &self,
        name: &str,
        instructions: &str,
        questions: &[ServerQuestion],
    ) -> Result<Vec<String>> {
        let account = self.target.account();
        for text in [name, instructions] {
            if !text.is_empty() {
                self.environment
                    .prompt
                    .show(&from_server(&account, text))
                    .context("cannot show the text of the server")?;
            }
        }
        let mut answers = Vec::with_capacity(questions.len());
        for question in questions {
            let visible = if question.echo {
                Answer::Visible
            } else {
                Answer::Hidden
            };
            let text = from_server(&account, &question.prompt);
            let answer = ask(&self.environment.prompt, text, visible).await?;
            answers.push(answer.expose().to_owned());
        }
        Ok(answers)
    }
}

/// `text` of the server with `(account)` at the start of each line, so that no line looks like a
/// question of this tool.
fn from_server(account: &str, text: &str) -> String {
    let lines: Vec<String> = display_lines(text)
        .lines()
        .map(|line| format!("({account}) {line}"))
        .collect();
    if lines.is_empty() {
        format!("({account}) ")
    } else {
        lines.join("\n")
    }
}

fn shown_key(key: &PublicKey) -> String {
    format!("({} {})", key.algorithm(), key.fingerprint(HashAlg::Sha256))
}

fn is_missing(error: &Error) -> bool {
    error
        .downcast_ref::<std::io::Error>()
        .is_some_and(|error| error.kind() == ErrorKind::NotFound)
}

#[cfg(unix)]
async fn connect_agent(
    address: &Path,
) -> Result<AgentClient<tokio::net::UnixStream>, russh::keys::Error> {
    AgentClient::connect_uds(address).await
}

#[cfg(windows)]
async fn connect_agent(
    address: &Path,
) -> Result<AgentClient<tokio::net::windows::named_pipe::NamedPipeClient>, russh::keys::Error> {
    AgentClient::connect_named_pipe(address).await
}

#[cfg(test)]
mod tests;
