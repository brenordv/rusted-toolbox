use std::net::IpAddr;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct ServerConfig {
    pub(crate) root_path: PathBuf,
    pub(crate) port: u16,
    pub(crate) host: IpAddr,
    pub(crate) serve_hidden: bool,
}

/// A directory entry: `(name, relative_url_path)`.
pub type DirEntry = (String, String);

/// A file entry: `(name, relative_url_path, size_in_bytes)`.
pub type FileEntry = (String, String, u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Video,
    Audio,
}

pub fn media_kind(file_name: &str) -> Option<MediaKind> {
    let extension = Path::new(file_name)
        .extension()?
        .to_str()?
        .to_ascii_lowercase();

    match extension.as_str() {
        "mp4" | "webm" | "ogv" => Some(MediaKind::Video),
        "mp3" | "wav" | "ogg" | "oga" | "m4a" | "flac" => Some(MediaKind::Audio),
        _ => None,
    }
}
