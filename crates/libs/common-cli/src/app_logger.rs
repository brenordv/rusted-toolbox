use crate::tool_log_level::ToolLogLevel;
use common_utils::file_system::{get_app_sub_folder, get_filename_with_current_date};
use std::ffi::OsStr;
use std::io::IsTerminal;
use std::path::PathBuf;
use tracing::Level;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer, Registry};

/// A boxed tracing [` Layer `] over the global [` Registry `], suitable for handing
/// to an externally owned subscriber (such as the OpenTelemetry one).
pub type BoxedLayer = Box<dyn Layer<Registry> + Send + Sync + 'static>;

/// Which terminal stream the always-present terminal layer writes to.
#[derive(Debug, PartialEq)]
enum TerminalTarget {
    /// stdout, selected by `--log-to-console`; keeps the timestamped format.
    Stdout,
    /// stderr, the default, so a tool that only calls `error!` still shows its
    /// fatal output while stdout stays a clean data channel.
    Stderr,
}

/// What the file sink is doing after [`AppLogger::init`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileLogging {
    /// No file layer: file logging was not asked for, or logging is off.
    Off,
    /// The file layer writes to this path (the one actually opened).
    Writing(PathBuf),
    /// File logging was asked for, but the log file at `path` could not be
    /// opened (or its folder created); `error` is the cause.
    Failed { path: PathBuf, error: String },
}

/// The file layer together with what it reports, so [`AppLogger::init`] and
/// [`AppLogger::file_layer`] share one open path.
enum FileLayer {
    Off,
    Writing { layer: BoxedLayer, path: PathBuf },
    Failed { path: PathBuf, error: String },
}

/// The layers to install, derived purely from the [` AppLogger `] state.
///
/// A `Some` plan always has a terminal layer; `file` adds the file layer on top.
/// [` AppLogger::plan `] returns `None` to mean "install no subscriber at all".
#[derive(Debug, PartialEq)]
struct LayerPlan {
    terminal: TerminalTarget,
    file: bool,
    level: String,
}

/// Owns a tool's logging configuration and builds the tracing layers from it.
///
/// Constructed from the parsed CLI flags via [` AppLogger::new `]. [` init `](Self::init)
/// installs the global subscriber, while [` file_layer `](Self::file_layer) and
/// [` seed_rust_log `](Self::seed_rust_log) let an externally owned subscriber reuse
/// this configuration.
pub struct AppLogger {
    app_name: String,
    enabled: bool,
    to_console: bool,
    to_file: bool,
    rotate_log_file_by_day: bool,
    log_level: String,
    /// The extra filter directive of [`show_target_at_warn`](Self::show_target_at_warn).
    warn_level_directive: Option<String>,
    log_file_folder: PathBuf,
}

impl AppLogger {
    /// Builds a logger for `app_name` from the given level and output flags.
    ///
    /// The log file folder is the `logs` subfolder of the tool's folder in the
    /// toolbox home (`~/.rusted-toolbox/<app_name>/logs`). `app_name` must be a
    /// plain name with no path separators; every caller passes its own
    /// `env!("CARGO_PKG_NAME")`.
    pub fn new(
        app_name: &str,
        log_level: ToolLogLevel,
        to_console: bool,
        to_file: bool,
        rotate_log_file_by_day: bool,
    ) -> Self {
        Self {
            app_name: app_name.to_string(),
            enabled: log_level != ToolLogLevel::Disabled,
            to_console,
            to_file,
            rotate_log_file_by_day,
            log_level: log_level.to_tracing_level(),
            warn_level_directive: None,
            log_file_folder: get_app_sub_folder(app_name, "logs"),
        }
    }

    /// Shows the events of `target` down to `level` when the configured level is
    /// warn. Every other configured level applies to `target` as it does to the
    /// rest of the log, and `RUST_LOG` wins over both when it is set.
    pub fn show_target_at_warn(mut self, target: &str, level: Level) -> Self {
        let level = level.as_str().to_ascii_lowercase();
        self.warn_level_directive = Some(format!("{target}={level}"));
        self
    }

    /// Seeds `RUST_LOG` from this logger's configured level unless the user
    /// already set it, so a subscriber that reads its filter from the
    /// environment (e.g. the OTel one) honors the configured level.
    pub fn seed_rust_log(&self) {
        if std::env::var("RUST_LOG").is_err() {
            // FIXME: Audit that the environment access only happens in single-threaded code.
            unsafe { std::env::set_var("RUST_LOG", self.tracing_level()) };
        }
    }

    /// Builds the EnvFilter for this logger's own subscriber: `RUST_LOG` if set,
    /// else the configured `level`, else error.
    fn env_filter(level: &str) -> EnvFilter {
        EnvFilter::try_from_default_env()
            .or_else(|_| EnvFilter::try_new(level))
            .unwrap_or_else(|_| EnvFilter::new(ToolLogLevel::Error.to_tracing_level()))
    }

    /// Decides which layers to install from this logger's configuration.
    ///
    /// Returns `None` when logging is off (the caller force-disabled it, or the
    /// level is [`ToolLogLevel::Disabled`]), so [`init`](Self::init) installs no
    /// subscriber. The `level` carried here is the configured level only;
    /// `RUST_LOG` precedence is applied later in [`env_filter`](Self::env_filter),
    /// which keeps this decision free of environment reads and therefore testable.
    fn plan(&self, force_disable: bool) -> Option<LayerPlan> {
        if force_disable || !self.enabled {
            return None;
        }

        let terminal = if self.to_console {
            TerminalTarget::Stdout
        } else {
            TerminalTarget::Stderr
        };

        let level = match &self.warn_level_directive {
            Some(directive) if self.log_level == ToolLogLevel::Warn.to_tracing_level() => {
                format!("{},{directive}", self.log_level)
            }
            Some(_) | None => self.log_level.clone(),
        };

        Some(LayerPlan {
            terminal,
            file: self.to_file,
            level,
        })
    }

    /// Builds the terminal layer for the chosen stream. stdout keeps the default
    /// timestamped format; stderr drops the timestamp. Both carry color only as
    /// [`use_color`] says, so redirected output holds no escape codes.
    fn terminal_layer(target: &TerminalTarget) -> BoxedLayer {
        let no_color = std::env::var_os("NO_COLOR");

        match target {
            TerminalTarget::Stdout => tracing_subscriber::fmt::layer()
                .with_ansi(use_color(
                    std::io::stdout().is_terminal(),
                    no_color.as_deref(),
                ))
                .boxed(),
            TerminalTarget::Stderr => tracing_subscriber::fmt::layer()
                .with_writer(std::io::stderr)
                .without_time()
                .with_ansi(use_color(
                    std::io::stderr().is_terminal(),
                    no_color.as_deref(),
                ))
                .boxed(),
        }
    }

    /// Installs the global tracing subscriber for this logger and reports what
    /// the file sink ended up doing.
    ///
    /// Does nothing and returns [`FileLogging::Off`] when logging is off
    /// (`force_disable_log`, or a [`ToolLogLevel::Disabled`] level). The terminal
    /// layer is always present; the file layer is added when `--log-to-file` is
    /// set and the file can be opened, and [`FileLogging::Failed`] carries the
    /// path and cause when it cannot.
    pub fn init(&self, force_disable_log: bool) -> FileLogging {
        let Some(plan) = self.plan(force_disable_log) else {
            return FileLogging::Off;
        };

        let mut layers: Vec<BoxedLayer> = vec![Self::terminal_layer(&plan.terminal)];

        let file_logging = if plan.file {
            match self.open_file_layer() {
                FileLayer::Off => FileLogging::Off,
                FileLayer::Writing { layer, path } => {
                    layers.push(layer);
                    FileLogging::Writing(path)
                }
                FileLayer::Failed { path, error } => FileLogging::Failed { path, error },
            }
        } else {
            FileLogging::Off
        };

        let subscriber = tracing_subscriber::registry()
            .with(layers)
            .with(Self::env_filter(&plan.level));

        subscriber.init();
        file_logging
    }

    /// The tracing level string this logger was configured with (e.g. `"info"`).
    ///
    /// Useful for seeding `RUST_LOG` before handing control to a subscriber that
    /// reads its filter from the environment.
    pub fn tracing_level(&self) -> &str {
        &self.log_level
    }

    /// Builds the file-writing layer when this logger is configured to log to a
    /// file, creating the log directory, resolving the (optionally date-rotated)
    /// path, and opening it for appending. Returns `None` when file logging is
    /// disabled, when the log directory cannot be created, or when the file cannot
    /// be opened (which on Unix includes a file whose permissions could not be
    /// restricted). Each failure writes a single warning naming the path and the
    /// error to stderr, since the logging system cannot use `tracing` to report
    /// its own bootstrap failure.
    ///
    /// The layer is typed over the global [`Registry`] so it can be added to a
    /// subscriber owned elsewhere (for example, the OpenTelemetry one) rather
    /// than only the one built by [`AppLogger::init`].
    pub fn file_layer(&self) -> Option<BoxedLayer> {
        match self.open_file_layer() {
            FileLayer::Writing { layer, .. } => Some(layer),
            FileLayer::Off | FileLayer::Failed { .. } => None,
        }
    }

    /// Opens the log file and builds the layer over it, reporting the path it
    /// opened (resolved once, so a date-rotated name is the one in use) or the
    /// path it tried and the cause. A failure also writes one warning to stderr.
    fn open_file_layer(&self) -> FileLayer {
        if !self.to_file {
            return FileLayer::Off;
        }

        let log_file = self.resolve_log_filename();

        if let Err(error) = create_log_dir(&self.log_file_folder) {
            let error = format!(
                "could not create log directory {}: {error}",
                self.log_file_folder.display()
            );
            eprintln!("Warning: {error}");
            return FileLayer::Failed {
                path: log_file,
                error,
            };
        }

        match open_log_file(&log_file) {
            Ok(file) => FileLayer::Writing {
                layer: tracing_subscriber::fmt::layer()
                    .with_writer(file)
                    .with_ansi(false)
                    .boxed(),
                path: log_file,
            },
            Err(error) => {
                let error = format!("could not open log file {}: {error}", log_file.display());
                eprintln!("Warning: {error}");
                FileLayer::Failed {
                    path: log_file,
                    error,
                }
            }
        }
    }

    fn resolve_log_filename(&self) -> PathBuf {
        let filename = if self.rotate_log_file_by_day {
            get_filename_with_current_date(&self.app_name, "log", false, true)
        } else {
            format!("{}.log", self.app_name)
        };

        self.log_file_folder.join(filename)
    }
}

/// Whether a stream gets colored log lines: it is a terminal, and `no_color` (the
/// value of the `NO_COLOR` variable) is unset or empty.
fn use_color(is_terminal: bool, no_color: Option<&OsStr>) -> bool {
    is_terminal && no_color.is_none_or(OsStr::is_empty)
}

/// Creates the log directory and any missing parents, owner-only (0o700) on
/// Unix because log files can carry sensitive content (whurl execution logs
/// include response bodies); a directory that already exists keeps its
/// permissions. On Windows the directories inherit the parent's ACL (the user
/// profile).
fn create_log_dir(path: &std::path::Path) -> std::io::Result<()> {
    common_file_utils::permissions::create_dir_all_owner_only(path)
}

/// Opens the log file for append, creating it owner-read/write (0o600) on
/// Unix. A file that already exists is tightened to the same mode through the
/// open handle, so a log created wide by an older version is healed on the
/// next run, and a failed tighten fails the open: logging sensitive content
/// into a file whose permissions could not be restricted is the outcome this
/// function exists to prevent. On Windows the file inherits the parent
/// directory's ACL (the user profile).
fn open_log_file(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);

    common_file_utils::permissions::open_owner_only(&mut options, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn logger(level: ToolLogLevel, to_console: bool, to_file: bool) -> AppLogger {
        AppLogger::new(env!("CARGO_PKG_NAME"), level, to_console, to_file, false)
    }

    #[test]
    fn plan_defaults_to_stderr_at_warn() {
        let plan = logger(ToolLogLevel::Warn, false, false).plan(false);
        assert_eq!(
            plan,
            Some(LayerPlan {
                terminal: TerminalTarget::Stderr,
                file: false,
                level: "warn".to_string(),
            })
        );
    }

    #[test]
    fn plan_log_to_console_selects_stdout() {
        let plan = logger(ToolLogLevel::Warn, true, false).plan(false).unwrap();
        assert_eq!(plan.terminal, TerminalTarget::Stdout);
        assert!(!plan.file);
    }

    #[test]
    fn plan_log_to_file_keeps_stderr_and_adds_file() {
        let plan = logger(ToolLogLevel::Warn, false, true).plan(false).unwrap();
        assert_eq!(plan.terminal, TerminalTarget::Stderr);
        assert!(plan.file);
    }

    #[test]
    fn plan_both_channels_select_stdout_and_file() {
        let plan = logger(ToolLogLevel::Warn, true, true).plan(false).unwrap();
        assert_eq!(plan.terminal, TerminalTarget::Stdout);
        assert!(plan.file);
    }

    #[test]
    fn plan_disabled_level_installs_nothing() {
        assert_eq!(
            logger(ToolLogLevel::Disabled, false, false).plan(false),
            None
        );
    }

    #[test]
    fn plan_disabled_level_beats_console_flag() {
        assert_eq!(
            logger(ToolLogLevel::Disabled, true, false).plan(false),
            None
        );
    }

    #[test]
    fn plan_disabled_level_beats_file_flag() {
        assert_eq!(
            logger(ToolLogLevel::Disabled, false, true).plan(false),
            None
        );
    }

    #[test]
    fn plan_force_disable_overrides_enabled_logger() {
        assert_eq!(logger(ToolLogLevel::Info, true, true).plan(true), None);
    }

    #[test]
    fn plan_carries_configured_level() {
        assert_eq!(
            logger(ToolLogLevel::Debug, false, false)
                .plan(false)
                .unwrap()
                .level,
            "debug"
        );
        assert_eq!(
            logger(ToolLogLevel::Error, false, false)
                .plan(false)
                .unwrap()
                .level,
            "error"
        );
    }

    #[test]
    fn show_target_at_warn_adds_the_target_only_at_the_warn_level() {
        let level_of = |level: ToolLogLevel| {
            logger(level, false, false)
                .show_target_at_warn("some::target", Level::INFO)
                .plan(false)
                .map(|plan| plan.level)
        };

        for (level, expected) in [
            (ToolLogLevel::Trace, Some("trace")),
            (ToolLogLevel::Debug, Some("debug")),
            (ToolLogLevel::Info, Some("info")),
            (ToolLogLevel::Warn, Some("warn,some::target=info")),
            (ToolLogLevel::Warning, Some("warn,some::target=info")),
            (ToolLogLevel::Error, Some("error")),
            (ToolLogLevel::Disabled, None),
        ] {
            assert_eq!(level_of(level.clone()).as_deref(), expected, "{level:?}");
        }
    }

    #[test]
    fn show_target_at_warn_leaves_the_configured_level_alone() {
        let logger = logger(ToolLogLevel::Warn, false, false).show_target_at_warn("t", Level::INFO);

        assert_eq!(logger.tracing_level(), "warn");
    }

    #[test]
    fn use_color_needs_a_terminal_and_no_no_color() {
        for (is_terminal, no_color, expected) in [
            (true, None, true),
            (true, Some(""), true),
            (true, Some("1"), false),
            (true, Some("0"), false),
            (false, None, false),
            (false, Some(""), false),
            (false, Some("1"), false),
        ] {
            assert_eq!(
                use_color(is_terminal, no_color.map(OsStr::new)),
                expected,
                "terminal: {is_terminal}, NO_COLOR: {no_color:?}"
            );
        }
    }

    // Deliberately untested: an enabled `init` and `app_boot_up` install the global
    // tracing subscriber, which can be set only once per process; the exit helpers
    // terminate the process. The file-open path is tested through
    // `open_file_layer` with the log folder pointed at a temp directory.

    fn file_logger_in(folder: &std::path::Path) -> AppLogger {
        let mut app_logger = AppLogger::new("t", ToolLogLevel::Info, false, true, false);
        app_logger.log_file_folder = folder.to_path_buf();
        app_logger
    }

    #[test]
    fn open_file_layer_reports_the_opened_path() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("logs");

        let outcome = file_logger_in(&folder).open_file_layer();

        let FileLayer::Writing { path, .. } = outcome else {
            panic!("expected a writing file layer");
        };
        assert_eq!(path, folder.join("t.log"));
        assert!(path.is_file());
    }

    #[test]
    fn open_file_layer_reports_failure_when_the_log_file_cannot_be_opened() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("logs");
        std::fs::create_dir_all(folder.join("t.log")).unwrap();

        let outcome = file_logger_in(&folder).open_file_layer();

        let FileLayer::Failed { path, error } = outcome else {
            panic!("expected a failed file layer");
        };
        assert_eq!(path, folder.join("t.log"));
        assert!(error.contains("could not open log file"), "{error}");
    }

    #[test]
    fn open_file_layer_reports_failure_when_the_log_folder_is_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("logs");
        std::fs::write(&folder, b"not a folder").unwrap();

        let outcome = file_logger_in(&folder).open_file_layer();

        let FileLayer::Failed { path, error } = outcome else {
            panic!("expected a failed file layer");
        };
        assert_eq!(path, folder.join("t.log"));
        assert!(error.contains("could not create log directory"), "{error}");
    }

    #[test]
    fn open_file_layer_is_off_when_not_logging_to_file() {
        let app_logger = AppLogger::new("t", ToolLogLevel::Info, false, false, false);

        assert!(matches!(app_logger.open_file_layer(), FileLayer::Off));
    }

    #[test]
    fn init_with_logging_disabled_reports_file_logging_off() {
        let app_logger = AppLogger::new("t", ToolLogLevel::Disabled, false, true, false);

        assert_eq!(app_logger.init(false), FileLogging::Off);
    }

    #[test]
    fn resolve_log_filename_non_rotating_uses_plain_name() {
        let app_logger = AppLogger::new("b64", ToolLogLevel::Warn, false, true, false);

        let path = app_logger.resolve_log_filename();

        assert_eq!(path.file_name().unwrap().to_str().unwrap(), "b64.log");
    }

    #[test]
    fn resolve_log_filename_rotating_wraps_name_and_extension() {
        let app_logger = AppLogger::new("b64", ToolLogLevel::Warn, false, true, true);

        let path = app_logger.resolve_log_filename();

        let name = path.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("b64-"));
        assert!(name.ends_with(".log"));
    }

    #[test]
    fn resolve_log_filename_parent_is_app_logs_folder() {
        let app_logger = AppLogger::new("b64", ToolLogLevel::Warn, false, true, false);

        let path = app_logger.resolve_log_filename();

        assert!(path.parent().unwrap().ends_with(".rusted-toolbox/b64/logs"));
    }

    #[test]
    fn resolve_log_filename_is_per_app() {
        let b64 = AppLogger::new("b64", ToolLogLevel::Warn, false, true, false);
        let cat = AppLogger::new("cat", ToolLogLevel::Warn, false, true, false);

        let b64_path = b64.resolve_log_filename();
        let cat_path = cat.resolve_log_filename();

        assert_ne!(b64_path, cat_path);
        assert_eq!(b64_path.file_name().unwrap().to_str().unwrap(), "b64.log");
        assert_eq!(cat_path.file_name().unwrap().to_str().unwrap(), "cat.log");
    }

    #[test]
    fn tracing_level_matches_configured_level() {
        assert_eq!(
            AppLogger::new("t", ToolLogLevel::Trace, false, false, false).tracing_level(),
            "trace"
        );
        assert_eq!(
            AppLogger::new("t", ToolLogLevel::Debug, false, false, false).tracing_level(),
            "debug"
        );
        assert_eq!(
            AppLogger::new("t", ToolLogLevel::Info, false, false, false).tracing_level(),
            "info"
        );
        assert_eq!(
            AppLogger::new("t", ToolLogLevel::Warn, false, false, false).tracing_level(),
            "warn"
        );
        assert_eq!(
            AppLogger::new("t", ToolLogLevel::Error, false, false, false).tracing_level(),
            "error"
        );
    }

    #[test]
    fn file_layer_returns_none_when_not_logging_to_file() {
        let app_logger = AppLogger::new("t", ToolLogLevel::Warn, false, false, false);

        assert!(app_logger.file_layer().is_none());
    }

    #[test]
    fn seed_rust_log_sets_when_unset_and_preserves_when_present() {
        // RUST_LOG is process-global and tests run in parallel; this is the only
        // test that touches it, and it restores the original value at the end.
        let original = std::env::var("RUST_LOG").ok();

        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::remove_var("RUST_LOG") };
        AppLogger::new("t", ToolLogLevel::Info, false, false, false).seed_rust_log();
        assert_eq!(std::env::var("RUST_LOG").unwrap(), "info");

        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::set_var("RUST_LOG", "debug") };
        AppLogger::new("t", ToolLogLevel::Info, false, false, false).seed_rust_log();
        assert_eq!(std::env::var("RUST_LOG").unwrap(), "debug");

        match original {
            // FIXME: Audit that the environment access only happens in single-threaded code.
            Some(value) => unsafe { std::env::set_var("RUST_LOG", value) },
            // FIXME: Audit that the environment access only happens in single-threaded code.
            None => unsafe { std::env::remove_var("RUST_LOG") },
        }
    }
}
