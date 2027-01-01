//! Copies files and folders from this machine to a remote machine over SSH.

pub mod cli_utils;
pub mod compare;
pub mod connection;
pub mod destination;
pub mod diffcp_app;
pub mod local_hash;
pub mod local_scan;
pub mod models;
pub mod progress;
pub mod remote_hash;
pub mod remote_listing;
pub mod remote_target;
pub mod report;
pub mod tree_copy;
pub mod upload;
pub mod workers;

#[cfg(any(test, feature = "demo"))]
pub mod test_server;
#[cfg(test)]
mod test_support;
