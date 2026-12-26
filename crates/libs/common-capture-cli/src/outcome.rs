//! How a run ended, what happened to its `config.json`, the error line a tool reports, and
//! secrets taken from the environment.

use common_utils::string_utils::{SecretString, escape_for_terminal_display};
use std::env::VarError;

/// How a run ended when it did not fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunOutcome {
    Completed,
    Interrupted,
}

/// What happened to `config.json` for this run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigSource {
    /// The run reads no `config.json`.
    Disabled,
    Missing,
    /// A `config.json` that belongs to another tool; it was ignored.
    Foreign,
    Loaded,
}

/// The full error chain on one line, escaped: its text can carry message data
/// or `config.json` values.
pub fn rendered_error(error: &anyhow::Error) -> String {
    escape_for_terminal_display(&format!("{error:#}"))
}

/// A secret from the environment variable `name`. A variable that is unset,
/// empty, or only whitespace counts as absent.
///
/// # Errors
/// Fails when the variable is set to a value that is not valid Unicode; the
/// error names the variable, never its value.
pub fn env_secret(name: &str) -> anyhow::Result<Option<SecretString>> {
    secret_from(name, std::env::var(name))
}

fn secret_from(
    name: &str,
    value: Result<String, VarError>,
) -> anyhow::Result<Option<SecretString>> {
    match value {
        Ok(value) if value.trim().is_empty() => Ok(None),
        Ok(value) => Ok(Some(value.into())),
        Err(VarError::NotPresent) => Ok(None),
        Err(VarError::NotUnicode(_)) => anyhow::bail!("{name} is set but is not valid Unicode"),
    }
}

#[cfg(test)]
mod tests;
