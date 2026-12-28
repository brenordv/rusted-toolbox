//! What a capture tool keeps on disk: the data folder, the redb archive of
//! captured records with its search and export, the disk-write modes, the
//! local secrets store, `config.json`, and the workspace of saved connection
//! profiles.

pub mod archive;
pub mod config_file;
pub mod database;
pub mod export;
pub mod names;
pub mod paths;
pub mod search;
pub mod secret_store;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod workspace;

#[cfg(test)]
pub(crate) mod test_config;
#[cfg(test)]
pub(crate) mod test_record;
