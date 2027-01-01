//! The SSH side of the test server: the login and the channels.

use super::commands::RunningCommand;
use super::sftp::SftpSession;
use super::{Fault, Operation, PASSWORD, Request, Shared};
use russh::keys::{Algorithm, PublicKey};
use russh::server::{
    self, Auth, ChannelOpenHandle, Msg, PublicKeyOffer, Response, Session, VerifiedPublicKey,
};
use russh::{Channel, ChannelId, ChannelOpenFailure, Disconnect, MethodKind, MethodSet};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

pub struct SshSession {
    shared: Arc<Shared>,
    /// The channels that wait for the request that says what they are for.
    channels: HashMap<ChannelId, Channel<Msg>>,
    /// How many channels there were.
    opened: usize,
    /// How many commands ran.
    commands: usize,
    /// How many SFTP sessions there were.
    sftp_sessions: usize,
}

impl SshSession {
    pub fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            channels: HashMap::new(),
            opened: 0,
            commands: 0,
            sftp_sessions: 0,
        }
    }

    /// Does what the setup wants instead of `operation`, a request on the channel `id`. Returns whether
    /// there was something.
    async fn fail_request(
        &self,
        operation: Operation,
        id: ChannelId,
        session: &mut Session,
    ) -> Result<bool, russh::Error> {
        if self.shared.setup.closes_channel_at == Some(operation) {
            session.close(id)?;
            return Ok(true);
        }
        match self.shared.fault(operation) {
            None => return Ok(false),
            Some(Fault::Refuse(_)) => session.channel_failure(id)?,
            Some(Fault::Silence) => std::future::pending().await,
            Some(Fault::HangUp(text)) => {
                session.disconnect(Disconnect::ByApplication, text, "en")?;
            }
        }
        Ok(true)
    }

    fn reject(&self) -> Auth {
        Auth::Reject {
            proceed_with_methods: Some(MethodSet::from(&self.shared.setup.methods[..])),
            partial_success: false,
        }
    }

    fn accepts(&self, key: &PublicKey) -> bool {
        let user_keys = &self.shared.setup.user_keys;
        user_keys.iter().any(|own| own.key_data() == key.key_data())
    }

    /// Does what the setup wants instead of `operation`. A result is the answer to the client.
    async fn fail_on_purpose(&self, operation: Operation) -> Result<Option<Auth>, russh::Error> {
        match self.shared.fault(operation) {
            None => Ok(None),
            Some(Fault::Refuse(_)) => Ok(Some(self.reject())),
            Some(Fault::Silence) => std::future::pending().await,
            Some(Fault::HangUp(_)) => Err(russh::Error::Disconnect),
        }
    }
}

/// The answer to a right key or password that needs `method` too.
fn wants_more(method: MethodKind) -> Auth {
    Auth::Reject {
        proceed_with_methods: Some(MethodSet::from(&[method][..])),
        partial_success: true,
    }
}

impl server::Handler for SshSession {
    type Error = russh::Error;

    async fn auth_none(&mut self, _user: &str) -> Result<Auth, Self::Error> {
        Ok(self.reject())
    }

    async fn auth_password(&mut self, _user: &str, password: &str) -> Result<Auth, Self::Error> {
        self.shared.record(Request::Password);
        if let Some(answer) = self.fail_on_purpose(Operation::Password).await? {
            return Ok(answer);
        }
        if password != PASSWORD {
            Ok(self.reject())
        } else if self.shared.setup.password_needs_answers {
            Ok(wants_more(MethodKind::KeyboardInteractive))
        } else {
            Ok(Auth::Accept)
        }
    }

    async fn auth_publickey_offered(
        &mut self,
        _user: &str,
        offer: PublicKeyOffer<'_>,
    ) -> Result<Auth, Self::Error> {
        self.shared
            .record(Request::OfferKey(offer.algorithm.clone()));
        if let Some(answer) = self.fail_on_purpose(Operation::OfferKey).await? {
            return Ok(answer);
        }
        // Current servers refuse the old signature of an RSA key.
        let old_signature = *offer.algorithm == Algorithm::Rsa { hash: None };
        if !old_signature && self.accepts(offer.public_key) {
            Ok(Auth::Accept)
        } else {
            Ok(self.reject())
        }
    }

    async fn auth_publickey(
        &mut self,
        _user: &str,
        _key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        if self.shared.setup.key_needs_password {
            Ok(wants_more(MethodKind::Password))
        } else {
            Ok(Auth::Accept)
        }
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        _user: &str,
        _submethods: &str,
        response: Option<Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        let questions = &self.shared.setup.questions;
        let Some(response) = response else {
            return Ok(Auth::Partial {
                name: Cow::Borrowed("Login service"),
                instructions: Cow::Borrowed("Answer each question.\nPassphrase for id_rsa:"),
                prompts: questions
                    .iter()
                    .map(|(text, visible)| (Cow::Borrowed(*text), *visible))
                    .collect(),
            });
        };
        let answers: Vec<String> = response
            .map(|answer| String::from_utf8_lossy(&answer).into_owned())
            .collect();
        let right = answers.len() == questions.len() && answers.iter().all(|one| one == PASSWORD);
        self.shared.record(Request::Answers(answers));
        if let Some(answer) = self.fail_on_purpose(Operation::Answers).await? {
            return Ok(answer);
        }
        if right {
            Ok(Auth::Accept)
        } else {
            Ok(self.reject())
        }
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        match self.shared.fault(Operation::OpenChannel) {
            Some(Fault::Refuse(_)) => {
                reply
                    .reject(ChannelOpenFailure::AdministrativelyProhibited)
                    .await;
                return Ok(());
            }
            Some(Fault::Silence) => std::future::pending().await,
            Some(Fault::HangUp(text)) => {
                return session.disconnect(Disconnect::ByApplication, text, "en");
            }
            None => {}
        }
        if self.opened == self.shared.setup.channels {
            reply.reject(ChannelOpenFailure::ConnectFailed).await;
            return Ok(());
        }
        self.opened += 1;
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        id: ChannelId,
        command: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let command = std::str::from_utf8(command).unwrap().to_owned();
        self.shared.record(Request::RunCommand(command.clone()));
        if self
            .fail_request(Operation::RunCommand, id, session)
            .await?
        {
            return Ok(());
        }
        if self.commands == self.shared.setup.commands {
            return session.channel_failure(id);
        }
        self.commands += 1;
        let channel = self.channels.remove(&id).unwrap();
        session.channel_success(id)?;
        let running = RunningCommand::new(Arc::clone(&self.shared), session.handle(), channel);
        // The session answers other requests while the command runs.
        tokio::spawn(async move {
            let _ = running.run(&command).await;
        });
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        assert_eq!(name, "sftp");
        self.shared.record(Request::StartSftp);
        if self.fail_request(Operation::StartSftp, id, session).await? {
            return Ok(());
        }
        let channel = self.channels.remove(&id).unwrap();
        session.channel_success(id)?;
        self.sftp_sessions += 1;
        if self.sftp_sessions > 1
            && self
                .fail_request(Operation::StartMoreSftp, id, session)
                .await?
        {
            return Ok(());
        }
        let sftp = SftpSession::new(Arc::clone(&self.shared), session.handle());
        russh_sftp::server::run(channel.into_stream(), sftp).await;
        Ok(())
    }
}
