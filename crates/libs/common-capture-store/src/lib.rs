//! What a capture tool keeps on disk: the data folder, the redb archive of
//! captured records with its search and export, and the disk-write modes.

pub mod archive;
pub mod database;
pub mod export;
pub mod names;
pub mod paths;
pub mod search;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

#[cfg(test)]
pub(crate) mod test_record;
