use std::{env, fs, io, path::PathBuf};

use crate::files::{FileResolver, ResolveError, ResolvedRunContext};
use crate::models::ToolResult;
use crate::vars::{
    DynamicEvalContext, VariableMap, parse_dynamic_variables_file, parse_variables_file,
};
use camino::{Utf8Path, Utf8PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DiscoverError {
    #[error("WHURL_REQUEST_HOME must be a valid UTF-8 path")]
    InvalidUtf8Env,
    #[error("encountered non UTF-8 path")]
    NonUtf8Path(PathBuf),
    #[error("failed to determine current executable path: {0}")]
    CurrentExe(io::Error),
    #[error("unable to derive parent directory from current executable")]
    ExecutableWithoutParent,
    #[error("requests directory not found at {0}")]
    RequestsDirMissing(Utf8PathBuf),
    #[error(
        "no `requests` folder in the working folder or at {beside_binary}; set WHURL_REQUEST_HOME to use another folder"
    )]
    RequestsRootNotFound { beside_binary: Utf8PathBuf },
    #[error(
        "both {beside_binary} (next to the whurl binary) and {current} (current folder) hold {request}; set WHURL_REQUEST_HOME to the one to use"
    )]
    BothCollectionsHold {
        request: String,
        beside_binary: Utf8PathBuf,
        current: Utf8PathBuf,
    },
    #[error("no collection chosen; nothing ran")]
    ChoiceCancelled,
    #[error("couldn't ask which collection to use: {0}")]
    Prompt(#[source] io::Error),
    #[error("API '{api}' not found under {root}")]
    ApiNotFound { api: String, root: Utf8PathBuf },
    #[error("failed to read directory {path}: {source}")]
    Io {
        path: Utf8PathBuf,
        #[source]
        source: io::Error,
    },
}

/// Name of the collection folder whurl looks for in the working folder and next to its binary.
pub(super) const REQUESTS_DIR_NAME: &str = "requests";

/// Finds the requests root, whatever it holds: the folder `WHURL_REQUEST_HOME` names when it is
/// set, otherwise `requests` in the working folder, otherwise `requests` next to the whurl
/// binary.
///
/// # Errors
///
/// `RequestsDirMissing` when `WHURL_REQUEST_HOME` names no folder; `RequestsRootNotFound`
/// when neither default place holds a `requests` folder; `CurrentExe`,
/// `ExecutableWithoutParent`, or `InvalidUtf8Env` when the working folder has none and the
/// binary's folder can't be determined.
pub fn locate_requests_root() -> Result<Utf8PathBuf, DiscoverError> {
    if let Some(root) = requests_home()? {
        return Ok(root);
    }

    pick_requests_root(Utf8Path::new(REQUESTS_DIR_NAME), binary_folder)
}

/// The folder `WHURL_REQUEST_HOME` names, when it is set.
pub(super) fn requests_home() -> Result<Option<Utf8PathBuf>, DiscoverError> {
    if let Ok(env_path) = env::var("WHURL_REQUEST_HOME") {
        let root = Utf8PathBuf::from(env_path);
        if !root.is_dir() {
            return Err(DiscoverError::RequestsDirMissing(root));
        }

        return Ok(Some(root));
    }

    Ok(None)
}

/// Returns `current` when it is a folder, otherwise `requests` inside the folder
/// `binary_folder` returns. `binary_folder` runs only when `current` is not a folder.
pub(super) fn pick_requests_root(
    current: &Utf8Path,
    binary_folder: impl FnOnce() -> Result<Utf8PathBuf, DiscoverError>,
) -> Result<Utf8PathBuf, DiscoverError> {
    if current.is_dir() {
        return Ok(current.to_path_buf());
    }

    let beside_binary = binary_folder()?.join(REQUESTS_DIR_NAME);
    if beside_binary.is_dir() {
        return Ok(beside_binary);
    }

    Err(DiscoverError::RequestsRootNotFound { beside_binary })
}

/// The folder holding the running whurl binary.
pub(super) fn binary_folder() -> Result<Utf8PathBuf, DiscoverError> {
    let exe_path = env::current_exe().map_err(DiscoverError::CurrentExe)?;
    let Some(exe_dir) = exe_path.parent() else {
        return Err(DiscoverError::ExecutableWithoutParent);
    };

    Utf8PathBuf::from_path_buf(exe_dir.to_path_buf()).map_err(|_| DiscoverError::InvalidUtf8Env)
}

pub fn list_apis(requests_root: &Utf8Path) -> Result<Vec<String>, DiscoverError> {
    let mut apis = Vec::new();

    let entries = fs::read_dir(requests_root).map_err(|source| DiscoverError::Io {
        path: requests_root.to_path_buf(),
        source,
    })?;

    for entry in entries {
        let entry = entry.map_err(|source| DiscoverError::Io {
            path: requests_root.to_path_buf(),
            source,
        })?;
        let raw_path = entry.path();
        let utf8_path =
            Utf8PathBuf::from_path_buf(raw_path.clone()).map_err(DiscoverError::NonUtf8Path)?;

        let metadata = entry.metadata().map_err(|source| DiscoverError::Io {
            path: utf8_path.clone(),
            source,
        })?;

        if metadata.is_dir()
            && let Some(name) = utf8_path.file_name()
        {
            apis.push(name.to_string());
        }
    }

    apis.sort_unstable();
    Ok(apis)
}

pub fn list_requests(requests_root: &Utf8Path, api: &str) -> Result<Vec<String>, DiscoverError> {
    let api_root = requests_root.join(api);
    if !api_root.is_dir() {
        return Err(DiscoverError::ApiNotFound {
            api: api.to_string(),
            root: requests_root.to_path_buf(),
        });
    }

    let mut requests = Vec::new();

    let entries = fs::read_dir(&api_root).map_err(|source| DiscoverError::Io {
        path: api_root.clone(),
        source,
    })?;

    for entry in entries {
        let entry = entry.map_err(|source| DiscoverError::Io {
            path: api_root.clone(),
            source,
        })?;
        let path = Utf8PathBuf::from_path_buf(entry.path()).map_err(DiscoverError::NonUtf8Path)?;

        if path.is_file()
            && path.extension() == Some("hurl")
            && let Some(name) = path.file_stem()
        {
            requests.push(name.to_string());
        }
    }

    requests.sort_unstable();
    Ok(requests)
}

pub fn resolve_vars_file_path(api_root: &Utf8Path, vars_file: &Utf8PathBuf) -> Utf8PathBuf {
    if vars_file.is_absolute() || vars_file.as_path().is_file() {
        vars_file.clone()
    } else {
        let candidate = api_root.join(vars_file);
        if candidate.as_path().is_file() {
            candidate
        } else {
            vars_file.clone()
        }
    }
}

pub fn resolve_file_root(
    context: &ResolvedRunContext,
    file_root: Option<&Utf8PathBuf>,
) -> Option<Utf8PathBuf> {
    let file_root = file_root?;

    if file_root.is_absolute() {
        Some(file_root.clone())
    } else {
        Some(context.resolution.api_root.join(file_root))
    }
}

pub fn load_env_file(
    resolver: &FileResolver,
    api: &str,
    env_name: &str,
    required: bool,
) -> ToolResult<Option<(Utf8PathBuf, VariableMap)>> {
    match resolver.resolve_env_file(api, env_name) {
        Ok(path) => {
            let vars = parse_variables_file(path.as_path())?;
            Ok(Some((path, vars)))
        }
        Err(ResolveError::FileNotFound { .. }) if !required => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub fn load_dynamic_vars_file(
    resolver: &FileResolver,
    api: &str,
    vars_name: &str,
    required: bool,
    ctx: &mut DynamicEvalContext,
) -> ToolResult<Option<(Utf8PathBuf, VariableMap)>> {
    match resolver.resolve_dynamic_vars_file(api, vars_name) {
        Ok(path) => {
            let vars = parse_dynamic_variables_file(path.as_path(), ctx)?;
            Ok(Some((path, vars)))
        }
        Err(ResolveError::FileNotFound { .. }) if !required => Ok(None),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use tempfile::tempdir;

    fn utf8(path: &Path) -> Utf8PathBuf {
        Utf8PathBuf::from_path_buf(path.to_path_buf()).expect("utf8 path")
    }

    #[test]
    fn pick_requests_root_uses_the_working_folder_without_looking_up_the_binary() {
        let temp = tempdir().expect("tempdir");
        let current = utf8(&temp.path().join("work").join(REQUESTS_DIR_NAME));
        fs::create_dir_all(&current).expect("working-folder requests");

        let root = pick_requests_root(&current, || panic!("binary folder looked up"))
            .expect("requests root");

        assert_eq!(root, current);
    }

    #[test]
    fn pick_requests_root_falls_back_to_the_binary_folder() {
        let temp = tempdir().expect("tempdir");
        let current = utf8(&temp.path().join("work").join(REQUESTS_DIR_NAME));
        let binary = utf8(&temp.path().join("bin"));
        fs::create_dir_all(binary.join(REQUESTS_DIR_NAME)).expect("binary-folder requests");

        let root = pick_requests_root(&current, || Ok(binary.clone())).expect("requests root");

        assert_eq!(root, binary.join(REQUESTS_DIR_NAME));
    }

    #[test]
    fn pick_requests_root_without_either_folder_names_the_binary_candidate() {
        let temp = tempdir().expect("tempdir");
        let current = utf8(&temp.path().join("work").join(REQUESTS_DIR_NAME));
        let binary = utf8(&temp.path().join("bin"));

        let error = pick_requests_root(&current, || Ok(binary.clone())).expect_err("no root");

        match error {
            DiscoverError::RequestsRootNotFound { beside_binary } => {
                assert_eq!(beside_binary, binary.join(REQUESTS_DIR_NAME));
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn pick_requests_root_returns_the_binary_lookup_error() {
        let temp = tempdir().expect("tempdir");
        let current = utf8(&temp.path().join("work").join(REQUESTS_DIR_NAME));

        let error = pick_requests_root(&current, || Err(DiscoverError::ExecutableWithoutParent))
            .expect_err("binary lookup error");

        assert!(matches!(error, DiscoverError::ExecutableWithoutParent));
    }
}
