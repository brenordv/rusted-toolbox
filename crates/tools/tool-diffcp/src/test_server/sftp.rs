//! The SFTP side of the test server: the files and the folders.

use super::{Fault, Operation, Request, Shared, full_path};
use russh::Disconnect;
use russh::server;
use russh_sftp::protocol::{
    Attrs, File as SftpFile, FileAttributes, Handle, Name, OpenFlags, SftpHandle, SftpString,
    Status, StatusCode, Version,
};
use russh_sftp::server::StatusReply;
use std::collections::HashMap;
use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{self, ErrorKind, Seek, SeekFrom, Write};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

pub struct SftpSession {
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
    pub fn new(shared: Arc<Shared>, ssh: server::Handle) -> Self {
        Self {
            shared,
            ssh,
            handles: 0,
            files: HashMap::new(),
            listings: HashMap::new(),
        }
    }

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
