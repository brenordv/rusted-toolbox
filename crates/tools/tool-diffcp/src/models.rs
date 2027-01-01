use crate::remote_target::RemoteTarget;
use common_utils::string_utils::escape_for_terminal_display;
use std::fmt::{Display, Formatter};
use std::path::{Path, PathBuf};

/// The settings of one run.
#[derive(Debug, Clone)]
pub struct CopyConfig {
    pub sources: Vec<PathBuf>,
    pub destination: RemoteTarget,
    pub port: u16,
    /// The only private key to log in with.
    pub identity: Option<PathBuf>,
    /// Whether a folder can be a source.
    pub recursive: bool,
    /// Which files are copied.
    pub compare: CompareMode,
    /// Whether the hash of each copied file is checked on the server.
    pub verify: bool,
    /// Whether each copied file gets the modification time of the local file.
    pub preserve_timestamp: bool,
    /// Whether the run only says what it would do.
    pub dry_run: bool,
    /// How many files are uploaded at the same time.
    pub workers: usize,
    /// Whether to show a progress bar.
    pub progress: bool,
    /// Whether to print one line for each file and folder.
    pub verbose: bool,
}

/// Which files are copied, after a look at what the server has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareMode {
    /// Every file.
    All,
    /// The files that the server does not have.
    Missing,
    /// The files that the server does not have, or has with another size or modification time.
    Times,
    /// The files that the server does not have, or has with another size or content.
    Hashes,
}

impl Display for CompareMode {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            CompareMode::All => "all",
            CompareMode::Missing => "missing on the server",
            CompareMode::Times => "missing on the server, or with another size or time",
            CompareMode::Hashes => "missing on the server, or with another size or content",
        })
    }
}

/// A file on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalFile {
    pub path: PathBuf,
    /// Where the file goes: its path below the destination folder, with `/` between the names.
    pub place: String,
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

/// A folder that the server must have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalFolder {
    /// The folder on this machine. When several have the same place, it is the first one. `None` for
    /// a destination folder with more than one source.
    pub path: Option<PathBuf>,
    /// Like [`LocalFile::place`]. Empty for the destination folder itself.
    pub place: String,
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
    SizeDiffers,
    TimeDiffers,
    ContentDiffers,
    /// The server gave no hash of its file, so the content can differ.
    NoHash,
}

impl Display for CopyReason {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            CopyReason::New => "new",
            CopyReason::Overwrites => "overwrites",
            CopyReason::SizeDiffers => "size differs",
            CopyReason::TimeDiffers => "time differs",
            CopyReason::ContentDiffers => "content differs",
            CopyReason::NoHash => "no hash",
        })
    }
}

/// A file to copy, and its path on the server.
#[derive(Debug, Clone)]
pub struct FileCopy {
    pub local: LocalFile,
    /// The full path on the server.
    pub remote: String,
    /// The file that the server has there.
    pub existing: Option<RemoteFile>,
    pub reason: CopyReason,
    /// Whether the server must refuse the copy when it has a file at that path after all.
    pub must_be_new: bool,
}

impl FileCopy {
    /// Both paths, safe to print.
    pub fn paths(&self) -> String {
        from_to(&self.local.shown_path(), &self.remote)
    }
}

/// `path` as text that is safe to print in a terminal.
pub fn shown_path(path: &Path) -> String {
    escape_for_terminal_display(&path.to_string_lossy())
}

/// The two ends of a copy, for an error. `from` must be safe to print.
pub fn from_to(from: &str, remote: &str) -> String {
    format!(
        "{from} to {} on the server",
        escape_for_terminal_display(remote)
    )
}
