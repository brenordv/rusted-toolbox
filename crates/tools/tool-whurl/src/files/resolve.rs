use camino::{Utf8Component, Utf8Path, Utf8PathBuf};
use thiserror::Error;

pub const ENVS_DIR_NAME: &str = "_vars";

#[derive(Debug, Error)]
pub enum ResolveError {
    #[error("requests directory does not contain API '{api}'")]
    ApiNotFound { api: String, path: Utf8PathBuf },
    #[error("path escapes the requests root: {path}")]
    OutsideRequestsRoot { path: Utf8PathBuf },
    #[error("file not found: {path}")]
    FileNotFound { path: Utf8PathBuf },
    #[error("invalid path component '{component}'")]
    InvalidComponent { component: String },
}

#[derive(Debug, Clone)]
pub struct FileResolution {
    pub api: String,
    pub api_root: Utf8PathBuf,
    pub file_path: Utf8PathBuf,
}

#[derive(Debug, Clone)]
pub struct ResolvedRunContext {
    pub resolution: FileResolution,
    pub display_path: String,
}

#[derive(Debug, Clone)]
pub struct ResolvedInclude {
    pub path: Utf8PathBuf,
    pub logical: String,
}

#[derive(Debug, Clone)]
pub struct FileResolver {
    requests_root: Utf8PathBuf,
}

impl FileResolver {
    pub fn new(requests_root: Utf8PathBuf) -> Self {
        Self { requests_root }
    }

    pub fn requests_root(&self) -> &Utf8Path {
        &self.requests_root
    }

    pub fn resolve_run_context(
        &self,
        api: &str,
        file: &str,
    ) -> Result<ResolvedRunContext, ResolveError> {
        let api_root = self.resolve_api_root(api)?;
        let file_path = self.resolve_file_path(&api_root, file)?;

        let display_path = file_path
            .strip_prefix(&self.requests_root)
            .unwrap_or(&file_path)
            .to_string();

        Ok(ResolvedRunContext {
            resolution: FileResolution {
                api: api.to_string(),
                api_root,
                file_path,
            },
            display_path,
        })
    }

    pub fn resolve_include(
        &self,
        current_file: &Utf8Path,
        include_spec: &str,
    ) -> Result<ResolvedInclude, ResolveError> {
        let relative = sanitize_relative(include_spec)?;

        let mut candidate_names = Vec::with_capacity(3);

        if let Some(parent_dir) = current_file.parent() {
            candidate_names.push(parent_dir.join(relative.as_path()));
        }

        if let Some(api_root) = self.api_root_for(current_file)? {
            let candidate = api_root.join(relative.as_path());
            if !candidate_names.contains(&candidate) {
                candidate_names.push(candidate);
            }
        }

        let root_candidate = self.requests_root.join(relative.as_path());
        if !candidate_names.contains(&root_candidate) {
            candidate_names.push(root_candidate);
        }

        for mut candidate in candidate_names {
            ensure_extension(&mut candidate);
            if is_within_root(&self.requests_root, &candidate) {
                if candidate.is_file() {
                    let logical = candidate
                        .strip_prefix(&self.requests_root)
                        .unwrap_or(&candidate)
                        .to_string();

                    return Ok(ResolvedInclude {
                        path: candidate,
                        logical,
                    });
                }
            } else {
                return Err(ResolveError::OutsideRequestsRoot { path: candidate });
            }
        }

        let mut attempted = relative.clone();
        ensure_extension(&mut attempted);
        Err(ResolveError::FileNotFound {
            path: self.requests_root.join(attempted),
        })
    }

    pub fn resolve_env_file(&self, api: &str, env_name: &str) -> Result<Utf8PathBuf, ResolveError> {
        let api_root = self.resolve_api_root(api)?;
        let mut env_relative = sanitize_relative(env_name)?;
        ensure_extension_with(&mut env_relative, "hurlvars");

        let mut candidate_order = Vec::with_capacity(2);

        // Allow explicit path from env_name (no extra directory).
        candidate_order.push(api_root.join(env_relative.as_path()));

        // Also allow `_vars/<env>.hurlvars`.
        let vars_dir = api_root.join(ENVS_DIR_NAME);
        candidate_order.push(vars_dir.join(env_relative.as_path()));

        for candidate in candidate_order {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }

        Err(ResolveError::FileNotFound {
            path: api_root.join(env_relative),
        })
    }

    pub fn resolve_dynamic_vars_file(
        &self,
        api: &str,
        vars_name: &str,
    ) -> Result<Utf8PathBuf, ResolveError> {
        let api_root = self.resolve_api_root(api)?;
        let mut vars_relative = sanitize_relative(vars_name)?;
        ensure_extension_with(&mut vars_relative, "dvars");

        let mut candidate_order = Vec::with_capacity(2);
        candidate_order.push(api_root.join(vars_relative.as_path()));

        let vars_dir = api_root.join(ENVS_DIR_NAME);
        candidate_order.push(vars_dir.join(vars_relative.as_path()));

        for candidate in candidate_order {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }

        Err(ResolveError::FileNotFound {
            path: api_root.join(vars_relative),
        })
    }

    fn resolve_api_root(&self, api: &str) -> Result<Utf8PathBuf, ResolveError> {
        validate_component(api)?;
        let candidate = self.requests_root.join(api);
        if candidate.is_dir() {
            Ok(candidate)
        } else {
            Err(ResolveError::ApiNotFound {
                api: api.to_string(),
                path: candidate,
            })
        }
    }

    fn resolve_file_path(
        &self,
        api_root: &Utf8Path,
        file: &str,
    ) -> Result<Utf8PathBuf, ResolveError> {
        let mut relative = sanitize_relative(file)?;
        ensure_extension(&mut relative);

        let candidate = api_root.join(relative.as_path());
        if candidate.is_file() {
            Ok(candidate)
        } else {
            Err(ResolveError::FileNotFound { path: candidate })
        }
    }

    fn api_root_for(&self, file_path: &Utf8Path) -> Result<Option<Utf8PathBuf>, ResolveError> {
        if !is_within_root(&self.requests_root, file_path) {
            return Err(ResolveError::OutsideRequestsRoot {
                path: file_path.to_path_buf(),
            });
        }

        let relative = match file_path.strip_prefix(&self.requests_root) {
            Ok(rel) => rel,
            Err(_) => return Ok(None),
        };

        let mut components = relative.components();
        let Some(Utf8Component::Normal(api_name)) = components.next() else {
            return Ok(None);
        };

        let api_root = self.requests_root.join(api_name);
        Ok(Some(api_root))
    }
}

fn sanitize_relative(input: &str) -> Result<Utf8PathBuf, ResolveError> {
    let path = Utf8Path::new(input);

    if path.is_absolute() {
        return Err(ResolveError::InvalidComponent {
            component: input.to_string(),
        });
    }

    for component in path.components() {
        match component {
            Utf8Component::CurDir => continue,
            Utf8Component::Normal(segment) => validate_component(segment)?,
            Utf8Component::ParentDir | Utf8Component::RootDir | Utf8Component::Prefix(_) => {
                return Err(ResolveError::InvalidComponent {
                    component: input.to_string(),
                });
            }
        }
    }

    Ok(path.to_path_buf())
}

fn validate_component(component: &str) -> Result<(), ResolveError> {
    if component.is_empty() {
        return Err(ResolveError::InvalidComponent {
            component: component.to_string(),
        });
    }

    if component.contains(['\\', '\0']) {
        return Err(ResolveError::InvalidComponent {
            component: component.to_string(),
        });
    }

    if component == "." || component == ".." {
        return Err(ResolveError::InvalidComponent {
            component: component.to_string(),
        });
    }

    Ok(())
}

fn ensure_extension(path: &mut Utf8PathBuf) {
    if path.extension().is_none() {
        path.set_extension("hurl");
    }
}

fn ensure_extension_with(path: &mut Utf8PathBuf, extension: &str) {
    if path.extension().is_none() {
        path.set_extension(extension);
    }
}

fn is_within_root(root: &Utf8Path, candidate: &Utf8Path) -> bool {
    candidate.starts_with(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn setup() -> (tempfile::TempDir, FileResolver, Utf8PathBuf) {
        let temp = tempdir().expect("tempdir");
        let root = temp.path().join("requests");
        fs::create_dir_all(root.join("api")).expect("api dir");
        let root_utf8 = Utf8PathBuf::from_path_buf(root).expect("utf8 root");
        let current = root_utf8.join("api").join("a.hurl");
        fs::write(current.as_std_path(), "GET https://example.com\n").expect("write current");
        (temp, FileResolver::new(root_utf8), current)
    }

    #[test]
    fn include_specs_with_parent_dir_are_rejected() {
        let (_temp, resolver, current) = setup();
        let err = resolver
            .resolve_include(current.as_path(), "../outside")
            .expect_err("parent dir must be rejected");
        assert!(matches!(err, ResolveError::InvalidComponent { .. }));
    }

    #[test]
    fn absolute_include_specs_are_rejected() {
        let (_temp, resolver, current) = setup();
        let err = resolver
            .resolve_include(current.as_path(), "/etc/hosts")
            .expect_err("absolute path must be rejected");
        assert!(matches!(err, ResolveError::InvalidComponent { .. }));
    }

    #[test]
    fn nul_bytes_in_include_specs_are_rejected() {
        let (_temp, resolver, current) = setup();
        let err = resolver
            .resolve_include(current.as_path(), "bad\0name")
            .expect_err("NUL must be rejected");
        assert!(matches!(err, ResolveError::InvalidComponent { .. }));
    }

    #[test]
    fn backslash_include_specs_are_rejected() {
        let (_temp, resolver, current) = setup();
        let err = resolver
            .resolve_include(current.as_path(), "bad\\name")
            .expect_err("backslash must be rejected");
        // On Windows the backslash acts as a separator, so the spec splits into
        // valid components and fails lookup instead of validation.
        #[cfg(windows)]
        assert!(matches!(err, ResolveError::FileNotFound { .. }));
        #[cfg(not(windows))]
        assert!(matches!(err, ResolveError::InvalidComponent { .. }));
    }

    #[test]
    fn includes_from_files_outside_the_root_yield_outside_requests_root() {
        let (temp, resolver, _current) = setup();
        let outside =
            Utf8PathBuf::from_path_buf(temp.path().join("elsewhere.hurl")).expect("utf8 path");
        fs::write(outside.as_std_path(), "GET https://example.com\n").expect("write outside");

        let err = resolver
            .resolve_include(outside.as_path(), "a")
            .expect_err("outside file must be rejected");
        assert!(matches!(err, ResolveError::OutsideRequestsRoot { .. }));
    }

    #[test]
    fn sibling_includes_resolve_within_the_api() {
        let (_temp, resolver, current) = setup();
        let target = current.parent().expect("api dir").join("b.hurl");
        fs::write(target.as_std_path(), "GET https://example.com/b\n").expect("write include");

        let resolved = resolver
            .resolve_include(current.as_path(), "b")
            .expect("resolve include");
        assert_eq!(resolved.path, target);
    }

    #[test]
    fn a_root_relative_to_the_working_folder_resolves_runs_and_includes() {
        let temp = tempfile::Builder::new()
            .prefix(".whurl-relative-root-")
            .tempdir_in(".")
            .expect("tempdir in the working folder");
        let folder = temp
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .expect("utf8 temp folder name");
        let root = Utf8PathBuf::from(folder).join("requests");
        fs::create_dir_all(root.join("api")).expect("api dir");
        fs::write(root.join("api").join("a.hurl"), "GET https://example.com\n").expect("write a");
        fs::write(
            root.join("api").join("b.hurl"),
            "GET https://example.com/b\n",
        )
        .expect("write b");
        let resolver = FileResolver::new(root.clone());

        let context = resolver
            .resolve_run_context("api", "a")
            .expect("run context");
        let include = resolver
            .resolve_include(&context.resolution.file_path, "b")
            .expect("include");

        assert_eq!(
            context.display_path,
            Utf8Path::new("api").join("a.hurl").to_string()
        );
        assert_eq!(include.path, root.join("api").join("b.hurl"));
    }
}
