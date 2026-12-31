//! Hashes files on this machine.

use anyhow::{Context, Result};
use common_cli::stream_run::{Interrupted, check_shutdown, read_chunk};
use common_utils::constants::SIZE_128KB;
use rayon::iter::{IntoParallelRefIterator, ParallelIterator};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use tokio::task::spawn_blocking;

/// The SHA-256 hash of a content.
pub type Hash = [u8; 32];

/// Hashes the files `paths`, several at the same time. The result has the same order.
///
/// # Errors
/// With the [`Interrupted`] marker soon after `ctrl_c` is set. A file that cannot be read has its error
/// in the list.
pub async fn hash_files(paths: Vec<PathBuf>, ctrl_c: Arc<AtomicBool>) -> Result<Vec<Result<Hash>>> {
    each_file(paths, move |path| hash_file(path, &ctrl_c)).await
}

/// Calls `hash` for each of the `paths` on the threads for such work, until one call is interrupted.
async fn each_file(
    paths: Vec<PathBuf>,
    hash: impl Fn(&Path) -> Result<Hash> + Send + Sync + 'static,
) -> Result<Vec<Result<Hash>>> {
    let hash_all = move || {
        let hashes = paths.par_iter().map(|path| match hash(path) {
            Err(error) if error.is::<Interrupted>() => Err(error),
            result => Ok(result),
        });
        hashes.collect()
    };
    spawn_blocking(hash_all)
        .await
        .context("the hashes of the local files failed")?
}

fn hash_file(path: &Path, ctrl_c: &AtomicBool) -> Result<Hash> {
    let mut file = File::open(path).context("failed to open the local file")?;
    let mut hasher = Sha256::new();
    let mut piece = vec![0; SIZE_128KB];
    loop {
        check_shutdown(ctrl_c)?;
        let count = read_chunk(&mut file, &mut piece).context("failed to read the local file")?;
        if count == 0 {
            return Ok(hasher.finalize().into());
        }
        hasher.update(&piece[..count]);
    }
}

#[cfg(test)]
mod tests;
