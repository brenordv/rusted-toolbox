//! An SSH and SFTP server inside the process. A temporary folder is its file system.

use crate::remote_target::RemoteTarget;
use crate::test_support::{PASSWORD, USER, ed25519_key};
use russh::keys::{Algorithm, PrivateKey, PublicKey};
use russh::server::{
    self, Auth, ChannelOpenHandle, Msg, PublicKeyOffer, Response, Session, VerifiedPublicKey,
};
use russh::{Channel, ChannelId, ChannelOpenFailure, Disconnect, MethodKind, MethodSet, SshId};
use russh_sftp::protocol::{
    Attrs, File as SftpFile, FileAttributes, Handle, Name, OpenFlags, SftpHandle, SftpString,
    Status, StatusCode, Version,
};
use russh_sftp::server::StatusReply;
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{self, ErrorKind, Seek, SeekFrom, Write};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio::task::{JoinHandle, JoinSet};

/// The folder where a login starts.
pub const HOME: &str = "/home/tester";

/// The name that the server of a Windows machine gives to its software.
pub const WINDOWS_SOFTWARE: &str = "SSH-2.0-OpenSSH_for_Windows_9.5";

/// A request that a [`Fault`] can hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Operation {
    OfferKey,
    Password,
    /// The answers to the questions of the server.
    Answers,
    OpenChannel,
    StartSftp,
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
}

/// What the server does instead of its work.
#[derive(Debug, Clone, Copy)]
pub enum Fault {
    /// It says no. The text reaches the client only in an answer of SFTP.
    Refuse(&'static str),
    /// It never answers. Before the start of SFTP, it answers nothing else on the connection either.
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
        /// The bits of the [`OpenFlags`].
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

    /// The local place of `path` on the server.
    fn local_path(&self, path: &str) -> PathBuf {
        self.root
            .path()
            .join(full_path(path).trim_start_matches('/'))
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
    pub async fn start(setup: Setup) -> Self {
        let shared = Arc::new(Shared {
            setup,
            root: tempfile::tempdir().unwrap(),
            requests: Mutex::default(),
            recorded: Notify::new(),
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

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn({
            let shared = Arc::clone(&shared);
            async move {
                // Aborting this task drops the set, and with it the socket of every session.
                let mut sessions = JoinSet::new();
                while let Ok((stream, _)) = listener.accept().await {
                    let session = SshSession {
                        shared: Arc::clone(&shared),
                        channels: HashMap::new(),
                    };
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

struct SshSession {
    shared: Arc<Shared>,
    channels: HashMap<ChannelId, Channel<Msg>>,
}

impl SshSession {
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
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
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
        match self.shared.fault(Operation::StartSftp) {
            Some(Fault::Refuse(_)) => return session.channel_failure(id),
            Some(Fault::Silence) => std::future::pending().await,
            Some(Fault::HangUp(text)) => {
                return session.disconnect(Disconnect::ByApplication, text, "en");
            }
            None => {}
        }
        let channel = self.channels.remove(&id).unwrap();
        session.channel_success(id)?;
        let sftp = SftpSession {
            shared: Arc::clone(&self.shared),
            ssh: session.handle(),
            handles: 0,
            files: HashMap::new(),
            listings: HashMap::new(),
        };
        russh_sftp::server::run(channel.into_stream(), sftp).await;
        Ok(())
    }
}

struct SftpSession {
    shared: Arc<Shared>,
    ssh: server::Handle,
    /// How many handles there were.
    handles: u64,
    /// The open files and their full paths, by handle.
    files: HashMap<Vec<u8>, (File, String)>,
    /// The open listings, by handle. An answer takes all their names at once.
    listings: HashMap<Vec<u8>, Vec<SftpFile>>,
}

impl SftpSession {
    fn new_handle(&mut self) -> Vec<u8> {
        self.handles += 1;
        self.handles.to_string().into_bytes()
    }

    /// Records `request`, and does what the setup wants instead of `operation` with `path`.
    async fn begin(
        &self,
        operation: Operation,
        path: &str,
        request: Request,
    ) -> Result<(), StatusReply> {
        self.shared.record(request);
        let fault = self.shared.fault(operation);
        let fault = fault.or_else(|| self.shared.fault_at(operation, &full_path(path)));
        self.fail_on_purpose(fault).await
    }

    async fn fail_on_purpose(&self, fault: Option<Fault>) -> Result<(), StatusReply> {
        match fault {
            None => Ok(()),
            Some(Fault::Refuse(text)) => Err(StatusCode::Failure.with_message(text)),
            Some(Fault::Silence) => std::future::pending().await,
            Some(Fault::HangUp(text)) => {
                self.ssh
                    .disconnect(Disconnect::ByApplication, text.to_owned(), "en".to_owned())
                    .await
                    .unwrap();
                std::future::pending().await
            }
        }
    }
}

/// How to open a file with `flags`. A new file gets `mode`.
#[cfg(unix)]
fn open_options(flags: OpenFlags, mode: Option<u32>) -> OpenOptions {
    use std::os::unix::fs::OpenOptionsExt;
    let mut options = OpenOptions::from(flags);
    if let Some(mode) = mode {
        options.mode(mode);
    }
    options
}

#[cfg(not(unix))]
fn open_options(flags: OpenFlags, _mode: Option<u32>) -> OpenOptions {
    OpenOptions::from(flags)
}

fn done(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: "Ok".into(),
        language_tag: "en".into(),
    }
}

/// The answer of OpenSSH to `error`.
fn refusal(error: io::Error) -> StatusReply {
    match error.kind() {
        ErrorKind::NotFound | ErrorKind::NotADirectory => {
            StatusCode::NoSuchFile.with_message("No such file")
        }
        ErrorKind::PermissionDenied => {
            StatusCode::PermissionDenied.with_message("Permission denied")
        }
        _ => StatusCode::Failure.with_message("Failure"),
    }
}

impl russh_sftp::server::Handler for SftpSession {
    type Error = StatusReply;

    fn unimplemented(&self) -> StatusReply {
        StatusCode::OpUnsupported.into()
    }

    async fn init(
        &mut self,
        _version: u32,
        _extensions: HashMap<String, String>,
    ) -> Result<Version, StatusReply> {
        let fault = self.shared.fault(Operation::AgreeOnVersion);
        self.fail_on_purpose(fault).await?;
        Ok(Version::new())
    }

    async fn realpath(&mut self, id: u32, path: SftpString) -> Result<Name, StatusReply> {
        let path = path.to_string();
        let request = Request::RealPath(path.clone());
        self.begin(Operation::RealPath, &path, request).await?;
        Ok(Name {
            id,
            files: vec![SftpFile::dummy(full_path(&path))],
        })
    }

    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusReply> {
        let path = path.to_string();
        let request = Request::Stat(path.clone());
        self.begin(Operation::Stat, &path, request).await?;
        let metadata = fs::metadata(self.shared.local_path(&path)).map_err(refusal)?;
        Ok(Attrs {
            id,
            attrs: FileAttributes::from(&metadata),
        })
    }

    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, StatusReply> {
        let path = path.to_string();
        let request = Request::OpenFolder(path.clone());
        self.begin(Operation::OpenFolder, &path, request).await?;
        let mut names = vec![SftpFile::dummy("."), SftpFile::dummy("..")];
        for entry in fs::read_dir(self.shared.local_path(&path)).map_err(refusal)? {
            let path = entry.map_err(refusal)?.path();
            // Like OpenSSH, it says about a link that it is one.
            let metadata = fs::symlink_metadata(&path).map_err(refusal)?;
            let name = path.file_name().unwrap().to_str().unwrap();
            names.push(SftpFile::new(name, FileAttributes::from(&metadata)));
        }
        (self.shared.setup.change_listing)(&mut names);
        let handle = self.new_handle();
        self.listings.insert(handle.clone(), names);
        Ok(Handle {
            id,
            handle: handle.into(),
        })
    }

    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, StatusReply> {
        let files = std::mem::take(self.listings.get_mut(handle.as_ref()).unwrap());
        if files.is_empty() {
            return Err(StatusCode::Eof.into());
        }
        Ok(Name { id, files })
    }

    async fn mkdir(
        &mut self,
        id: u32,
        path: SftpString,
        _attributes: FileAttributes,
    ) -> Result<Status, StatusReply> {
        let path = path.to_string();
        let request = Request::MakeFolder(path.clone());
        self.begin(Operation::MakeFolder, &path, request).await?;
        fs::create_dir(self.shared.local_path(&path)).map_err(refusal)?;
        Ok(done(id))
    }

    async fn setstat(
        &mut self,
        id: u32,
        path: SftpString,
        attributes: FileAttributes,
    ) -> Result<Status, StatusReply> {
        let path = path.to_string();
        let request = Request::SetTimes {
            path: path.clone(),
            accessed: attributes.atime,
            modified: attributes.mtime,
        };
        self.begin(Operation::SetTimes, &path, request).await?;
        let time = |seconds: Option<u32>| UNIX_EPOCH + Duration::from_secs(seconds.unwrap().into());
        let times = FileTimes::new()
            .set_accessed(time(attributes.atime))
            .set_modified(time(attributes.mtime));
        fs::set_times(self.shared.local_path(&path), times).map_err(refusal)?;
        Ok(done(id))
    }

    async fn open(
        &mut self,
        id: u32,
        path: SftpString,
        flags: OpenFlags,
        attributes: FileAttributes,
    ) -> Result<Handle, StatusReply> {
        let path = path.to_string();
        let request = Request::Open {
            path: path.clone(),
            flags: flags.bits(),
            mode: attributes.permissions,
        };
        self.begin(Operation::Open, &path, request).await?;
        let file = open_options(flags, attributes.permissions)
            .open(self.shared.local_path(&path))
            .map_err(refusal)?;
        let handle = self.new_handle();
        self.files.insert(handle.clone(), (file, path));
        Ok(Handle {
            id,
            handle: handle.into(),
        })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, StatusReply> {
        let path = &self.files[handle.as_ref()].1;
        let request = Request::Write(data.len());
        self.begin(Operation::Write, path, request).await?;
        let (file, _) = self.files.get_mut(handle.as_ref()).unwrap();
        file.seek(SeekFrom::Start(offset)).map_err(refusal)?;
        file.write_all(&data).map_err(refusal)?;
        Ok(done(id))
    }

    async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, StatusReply> {
        if self.listings.remove(handle.as_ref()).is_some() {
            self.begin(Operation::Close, "", Request::Close).await?;
            return Ok(done(id));
        }
        let path = &self.files[handle.as_ref()].1;
        self.begin(Operation::Close, path, Request::Close).await?;
        self.files.remove(handle.as_ref()).unwrap();
        Ok(done(id))
    }
}
