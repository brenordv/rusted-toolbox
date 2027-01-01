//! Decides whether the key of a server is trusted, with the `known_hosts` file of `ssh`.
//!
//! The rule: nothing is sent to a server whose key is not in the file, unless the user accepts it.
//! russh reads the file more loosely than `ssh` does, and calls a host unknown where `ssh` knows it.
//! An unknown host leads to a question, where a known host with another key is refused. So this module
//! refuses to work with a line that the two would read in different ways.

use crate::connection::{Answer, Prompt, ask};
use crate::models::shown_path;
use crate::remote_target::standard_host;
use anyhow::{Context, Result, bail};
use common_file_utils::permissions::create_dir_all_owner_only;
use common_utils::string_utils::escape_for_terminal_display;
use russh::keys::known_hosts::known_host_keys_path;
use russh::keys::{Algorithm, EcdsaCurve, HashAlg, PublicKey};
use std::collections::BTreeSet;
use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tracing::{debug, warn};

/// The key types to ask a server for, best first. The old `ssh-rsa` signature uses SHA-1 and is not
/// among them.
const KEY_TYPES: [Algorithm; 6] = [
    Algorithm::Ed25519,
    Algorithm::Ecdsa {
        curve: EcdsaCurve::NistP256,
    },
    Algorithm::Ecdsa {
        curve: EcdsaCurve::NistP384,
    },
    Algorithm::Ecdsa {
        curve: EcdsaCurve::NistP521,
    },
    Algorithm::Rsa {
        hash: Some(HashAlg::Sha512),
    },
    Algorithm::Rsa {
        hash: Some(HashAlg::Sha256),
    },
];

/// The port that a host line leaves out.
const DEFAULT_PORT: u16 = 22;

/// What a `known_hosts` file says about one server.
#[derive(Debug)]
pub struct KnownHosts {
    path: PathBuf,
    host: String,
    port: u16,
    /// The keys that the file has for the server.
    keys: Vec<PublicKey>,
    /// The key texts of all `@revoked` lines, for any host.
    revoked: Vec<String>,
    /// Whether the last line of the file has no line break.
    ends_inside_a_line: bool,
}

impl KnownHosts {
    /// Reads what the file `path` says about `host`, which is in the form of [`standard_host`]. A file
    /// that does not exist says nothing.
    ///
    /// # Errors
    /// When the file exists and cannot be read, a line has its fields separated by anything other than
    /// one space, or a key of the server cannot be read or is missing.
    pub fn read(path: &Path, host: &str, port: u16) -> Result<Self> {
        let mut known = Self {
            path: path.to_owned(),
            host: host.to_owned(),
            port,
            keys: Vec::new(),
            revoked: Vec::new(),
            ends_inside_a_line: false,
        };
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(known),
            Err(error) => {
                return Err(error).with_context(|| format!("cannot read {}", shown_path(path)));
            }
        };
        known.ends_inside_a_line = !text.is_empty() && !text.ends_with('\n');

        let mut spellings = BTreeSet::new();
        for (index, line) in text.lines().enumerate() {
            let fields: Vec<&str> = line.split_whitespace().take(4).collect();
            match fields.as_slice() {
                [] => {}
                [first, ..] if first.starts_with('#') => {}
                ["@revoked", _, _, key] => known.revoked.push((*key).to_owned()),
                [first, ..] if first.starts_with('@') => {}
                [names, ..] => {
                    if !line.split(' ').take(3).eq(fields.iter().take(3).copied()) {
                        bail!(
                            "{} cannot be used: line {} must start with the host and have one space \
                             between its fields. Replace each tab with a space",
                            shown_path(path),
                            index + 1
                        );
                    }
                    spellings.extend(names.split(',').filter_map(|name| known.spelling_in(name)));
                }
            }
        }

        let is_named = !spellings.is_empty();
        // `ssh` hashes the name in this spelling.
        spellings.insert(host.to_owned());
        for spelling in spellings {
            let keys = known_host_keys_path(&spelling, port, path).with_context(|| {
                format!(
                    "{} cannot be used: a key of {} in it cannot be read",
                    shown_path(path),
                    known.label()
                )
            })?;
            known.keys.extend(keys.into_iter().map(|(_, key)| key));
        }
        // russh opens the file again, and finds no key when that fails. This check covers plain names
        // only: the loop over the lines does not recognize a hashed one.
        if is_named && known.keys.is_empty() {
            bail!(
                "{} cannot be used: it names {}, and no key of it can be read",
                shown_path(path),
                known.label()
            );
        }
        debug!(
            path = %shown_path(path),
            host = %known.label(),
            keys = known.keys.len(),
            "known_hosts read"
        );
        Ok(known)
    }

    /// The host part of `name`, a plain name in the file, when it means this server. russh compares
    /// names letter by letter, and `ssh` ignores the case.
    fn spelling_in(&self, name: &str) -> Option<String> {
        let host = if self.port == DEFAULT_PORT {
            name
        } else {
            name.strip_prefix('[')?
                .strip_suffix(&format!("]:{}", self.port))?
        };
        (standard_host(host) == self.host).then(|| host.to_owned())
    }

    /// The name of the server as the file writes it.
    fn name_in_file(&self) -> String {
        if self.port == DEFAULT_PORT {
            self.host.clone()
        } else {
            format!("[{}]:{}", self.host, self.port)
        }
    }

    /// [`name_in_file`](Self::name_in_file), safe to print.
    fn label(&self) -> String {
        escape_for_terminal_display(&self.name_in_file())
    }

    /// The key types to ask the server for: first the ones that the file has for it. A server with
    /// several keys would otherwise answer with one that the file does not have.
    pub fn key_types(&self) -> Vec<Algorithm> {
        let mut types = KEY_TYPES.to_vec();
        types.sort_by_key(|wanted| !self.keys.iter().any(|key| same_type(key, wanted)));
        types
    }

    /// Checks `key`, which the server at the other end has proved to own. Asks the user about the key of
    /// an unknown server, and adds an accepted key to the file.
    ///
    /// # Errors
    /// When the key is revoked, the file has other keys for the server, the user does not accept the key,
    /// or nobody can be asked.
    pub async fn check(&self, key: &PublicKey, prompt: &Arc<dyn Prompt>) -> Result<()> {
        let shown_key = format!("{} {}", key.algorithm(), key.fingerprint(HashAlg::Sha256));
        let line = key.to_openssh().context("cannot write the key as text")?;
        let file = shown_path(&self.path);
        let host = self.label();

        if self
            .revoked
            .iter()
            .any(|revoked| line.split(' ').nth(1) == Some(revoked))
        {
            bail!("the key of {host} ({shown_key}) is marked as revoked in {file}");
        }
        if self
            .keys
            .iter()
            .any(|known| known.key_data() == key.key_data())
        {
            debug!(host, key = shown_key, "server key is known");
            return Ok(());
        }
        if !self.keys.is_empty() {
            bail!(
                "the key of {host} is not the one in {file}. The server sent {shown_key}. Somebody can \
                 be between you and the server, or the server has a new key. When you are sure that the \
                 new key is right, remove the lines of {host} from the file and connect again"
            );
        }
        if !prompt.is_terminal() {
            bail!(
                "the server {host} is not known, and there is no terminal to ask you about its key \
                 ({shown_key}). Connect once from a terminal"
            );
        }

        let question = format!(
            "The server {host} is not known. Its key is {shown_key}.\n\
             Type yes to trust this key and add it to {file}: "
        );
        if ask(prompt, question, Answer::Visible).await?.expose() != "yes" {
            bail!("the key of {host} was not accepted");
        }
        if let Err(error) = self.add(&line) {
            warn!(
                "cannot add the key of {host} to {file}, so the next connection asks again: {error:#}"
            );
        }
        Ok(())
    }

    /// Adds the server with the key text `key` as the last line of the file.
    fn add(&self, key: &str) -> Result<()> {
        if let Some(folder) = self.path.parent() {
            create_dir_all_owner_only(folder)?;
        }
        let line_break = if self.ends_inside_a_line { "\n" } else { "" };
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?
            .write_all(format!("{line_break}{} {key}\n", self.name_in_file()).as_bytes())?;
        Ok(())
    }
}

/// Whether `key` is of the type `wanted`. The hash of an RSA type belongs to the signature, not to the
/// key.
fn same_type(key: &PublicKey, wanted: &Algorithm) -> bool {
    match wanted {
        Algorithm::Rsa { .. } => key.algorithm().is_rsa(),
        other => key.algorithm() == *other,
    }
}

#[cfg(test)]
mod tests;
