use crate::remote_target::RemoteTarget;
use common_utils::string_utils::escape_for_terminal_display;
use std::fmt::{Display, Formatter};
use std::path::{Path, PathBuf};

/// The settings of one run.
#[derive(Debug, Clone)]
pub struct CopyConfig {
    pub source: PathBuf,
    pub destination: RemoteTarget,
    pub port: u16,
    /// The only private key to log in with.
    pub identity: Option<PathBuf>,
    /// Whether to print one line for each file.
    pub verbose: bool,
}

/// A file on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalFile {
    pub path: PathBuf,
    /// The last part of the path.
    pub name: String,
    pub size: u64,
    /// Whole seconds since 1970, rounded down.
    pub modified: Option<i64>,
    /// The nine permission bits. `None` on systems without them.
    pub mode: Option<u32>,
}

impl LocalFile {
    /// The path, safe to print.
    pub fn shown_path(&self) -> String {
        shown_path(&self.path)
    }
}

/// A file on the server, with what the server tells about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFile {
    pub size: Option<u64>,
    /// Whole seconds since 1970.
    pub modified: Option<u32>,
    pub mode: Option<u32>,
}

/// What a path on the server is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteEntry {
    Missing,
    /// Everything that is not a folder.
    File(RemoteFile),
    Folder,
}

/// Why a file is copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyReason {
    New,
    Overwrites,
}

impl Display for CopyReason {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            CopyReason::New => "new",
            CopyReason::Overwrites => "overwrites",
        })
    }
}

/// `path` as text that is safe to print in a terminal.
pub fn shown_path(path: &Path) -> String {
    escape_for_terminal_display(&path.to_string_lossy())
}
