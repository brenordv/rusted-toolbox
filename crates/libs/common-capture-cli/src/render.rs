//! Terminal rendering: the status line, message lines, notices, the export
//! progress line and its end-of-run block, plus the one-line descriptions and
//! the header lines tools share. Every value that came from outside the
//! program (message data, `config.json`, error text) is escaped before it
//! reaches the terminal.

use crate::export::ExportJob;
use crate::outcome::ConfigSource;
use crate::tool::ToolWords;
use chrono::{DateTime, Utc};
use common_capture::filters::{TextFilter, TimeFilter};
use common_capture_store::config_file::StorageSettings;
use common_capture_store::export::{DiskWriteMode, ExportFormat, ExportOutcome};
use common_capture_store::workspace::ConfigHome;
use common_cli::broken_pipe::{flush_out, write_out};
use common_cli::header_format::format_config_item;
use common_utils::string_utils::{escape_for_terminal_display, format_duration_to_string};
use crossterm::cursor::MoveToColumn;
use crossterm::queue;
use crossterm::style::{Print, Stylize};
use crossterm::terminal::{Clear, ClearType};
use std::fmt::Display;
use std::io::{self, IsTerminal, Stderr, Stdout, Write};
use std::time::{Duration, Instant};
use tracing::warn;

/// Width used when the output is not a terminal.
const DEFAULT_WIDTH: usize = 120;
/// Shortest pause between two redraws of the export progress line.
const EXPORT_REDRAW_INTERVAL: Duration = Duration::from_millis(250);

/// Escapes `value` for the terminal.
pub fn display(value: impl AsRef<str>) -> String {
    escape_for_terminal_display(value.as_ref())
}

/// The time filter in words, or "none".
pub fn describe_time_filter(filter: Option<&TimeFilter>) -> String {
    let at = |time: &DateTime<Utc>| time.to_rfc3339();
    match filter {
        None => "none".to_owned(),
        Some(TimeFilter::OlderThan(time)) => format!("older than {}", at(time)),
        Some(TimeFilter::OlderOrEqual(time)) => format!("at or before {}", at(time)),
        Some(TimeFilter::NewerThan(time)) => format!("newer than {}", at(time)),
        Some(TimeFilter::NewerOrEqual(time)) => format!("at or after {}", at(time)),
        Some(TimeFilter::During(time)) => format!("during {}", at(time)),
        Some(TimeFilter::Between { start, end }) => {
            format!("from {} to {}", at(start), at(end))
        }
    }
}

/// The text filter in words, or "none".
pub fn describe_text_filter(filter: Option<&TextFilter>) -> String {
    match filter {
        None => "none".to_owned(),
        Some(TextFilter::Contains(keywords)) => {
            format!("contains any of {}", display(keywords.join(", ")))
        }
        Some(TextFilter::Regex(regex)) => format!("matches {}", display(regex.as_str())),
    }
}

/// The export (and at-end message file) progress line.
pub fn export_line(outcome: &ExportOutcome, elapsed: Duration) -> String {
    let seconds = elapsed.as_secs_f64();
    let rate = if seconds > 0.0 {
        outcome.exported as f64 / seconds
    } else {
        0.0
    };
    format!(
        "Exported: {} | Skipped: {} | Failed: {} | Rate: {rate:.2} msg/s | Runtime: {}",
        outcome.exported,
        outcome.skipped,
        outcome.failed,
        format_elapsed(elapsed)
    )
}

/// `HH:MM:SS.mmm`.
pub fn format_elapsed(elapsed: Duration) -> String {
    // A run would need to last about 292 million years to overflow chrono's
    // millisecond range; saturate rather than fail a display string.
    let elapsed = chrono::Duration::from_std(elapsed).unwrap_or(chrono::Duration::MAX);
    format_duration_to_string(elapsed)
}

/// Cuts `line` to `width` characters, ending in "..." when it was longer.
pub fn truncate(line: &str, width: usize) -> String {
    if line.chars().count() <= width {
        return line.to_owned();
    }
    let kept: String = line.chars().take(width.saturating_sub(3)).collect();
    format!("{kept}...")
}

/// The block printed when an export ends.
pub fn export_summary_block(outcome: &ExportOutcome) -> String {
    let mut block = format!(
        "Exported: {} | Skipped (already exported): {} | Failed: {}\n",
        outcome.exported, outcome.skipped, outcome.failed
    );
    if let Some(first_error) = &outcome.first_error {
        block.push_str(&format!("First failure: {}\n", display(first_error)));
    }
    if outcome.cancelled {
        block.push_str("Cancelled; every written file is complete.\n");
    }
    block
}

/// The terminal's width in columns, or 120 when the output is not a terminal.
pub fn terminal_width() -> usize {
    // No terminal size (output redirected to a file or a pipe) is normal:
    // the lines are still written, cut at a fixed width.
    crossterm::terminal::size().map_or(DEFAULT_WIDTH, |(columns, _)| usize::from(columns))
}

/// How [`Renderer::line`] colours its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineStyle {
    /// No styling, for lines that are meant to be piped.
    Plain,
    /// Blue on a terminal, plain elsewhere.
    Blue,
}

/// Writes a run's terminal output: the status line, message lines, and blocks
/// to `out`, notices to `err`. Every writer but [`line`](Self::line) is
/// best-effort: a failed write never stops a capture (the archive is the
/// record), so the first failure is logged once and later ones are dropped.
///
/// Colors and cursor moves go to a terminal only. Into a file or a pipe,
/// `out` gets the last status line once, when the line is finished.
pub struct Renderer<O: Write, E: Write> {
    out: O,
    out_terminal: bool,
    err: E,
    err_terminal: bool,
    verbose: bool,
    width: usize,
    /// Whether a status line is on the terminal `out`.
    line_open: bool,
    /// The last status line, when `out` is not a terminal.
    pending: Option<String>,
    write_failed: bool,
}

impl Renderer<Stdout, Stderr> {
    /// A renderer on this process's stdout and stderr. It asks each of them
    /// whether it is a terminal.
    pub fn terminal(verbose: bool) -> Self {
        let (out, err) = (io::stdout(), io::stderr());
        let (out_terminal, err_terminal) = (out.is_terminal(), err.is_terminal());
        Self {
            out_terminal,
            ..Self::new(out, err, verbose, terminal_width())
        }
        .with_err_terminal(err_terminal)
    }
}

impl<O: Write, E: Write> Renderer<O, E> {
    /// A renderer that treats `out` and `err` as terminals.
    pub fn new(out: O, err: E, verbose: bool, width: usize) -> Self {
        Self {
            out,
            out_terminal: true,
            err,
            err_terminal: true,
            verbose,
            width,
            line_open: false,
            pending: None,
            write_failed: false,
        }
    }

    /// Says whether `err` is a terminal. Notices have a color only there.
    #[must_use]
    pub fn with_err_terminal(mut self, terminal: bool) -> Self {
        self.err_terminal = terminal;
        self
    }

    /// Prints `text` (already escaped) on its own stderr line, above the
    /// status line.
    pub fn notice(&mut self, text: &str) {
        self.close_line();
        let result = if self.err_terminal {
            writeln!(self.err, "{}", text.yellow())
        } else {
            writeln!(self.err, "{text}")
        }
        .and_then(|()| self.err.flush());
        self.record(result);
    }

    /// Redraws the status line with `line`, cut to the width. When `out` is
    /// not a terminal, `line` is kept whole for [`finish_line`](Self::finish_line).
    pub fn status(&mut self, line: &str) {
        if !self.out_terminal {
            self.pending = Some(line.to_owned());
            return;
        }
        let line = truncate(line, self.width.saturating_sub(1));
        let result = queue!(
            self.out,
            MoveToColumn(0),
            Clear(ClearType::CurrentLine),
            Print(line.green())
        )
        .and_then(|()| self.out.flush());
        self.line_open = true;
        self.record(result);
    }

    /// Writes `text` (already escaped) in `style` on its own line of `out`,
    /// in place of an open status line.
    ///
    /// # Errors
    /// Fails with the [`BrokenPipe`](common_cli::broken_pipe::BrokenPipe)
    /// marker when the reader of `out` closed it, and with the write error
    /// for any other failure.
    pub fn line(&mut self, text: &str, style: LineStyle) -> anyhow::Result<()> {
        self.close_line();
        let line = match style {
            LineStyle::Blue if self.out_terminal => format!("{}\n", text.blue()),
            LineStyle::Plain | LineStyle::Blue => format!("{text}\n"),
        };
        write_out(&mut self.out, line.as_bytes())?;
        flush_out(&mut self.out)
    }

    /// Logs `error` as the first terminal failure of this renderer; a later
    /// failure is dropped. For a caller that goes on after a failed
    /// [`line`](Self::line).
    pub fn note_write_failure(&mut self, error: &anyhow::Error) {
        self.warn_once(&format!("{error:#}"));
    }

    /// Ends an open status line so the next output starts on a new line. When
    /// `out` is not a terminal, this writes the last status line.
    pub fn finish_line(&mut self) {
        let result = if self.line_open {
            writeln!(self.out)
        } else if let Some(line) = &self.pending {
            writeln!(self.out, "{line}")
        } else {
            return;
        }
        .and_then(|()| self.out.flush());
        self.line_open = false;
        self.pending = None;
        self.record(result);
    }

    /// Prints a multi-line block (already escaped) to `out`.
    pub fn block(&mut self, text: &str) {
        self.finish_line();
        let result = write!(self.out, "{text}").and_then(|()| self.out.flush());
        self.record(result);
    }

    pub fn verbose(&self) -> bool {
        self.verbose
    }

    /// The width lines are cut to, in columns.
    pub fn width(&self) -> usize {
        self.width
    }

    /// Clears an open status line so other output takes its place.
    fn close_line(&mut self) {
        if self.line_open {
            self.line_open = false;
            let result = queue!(self.out, MoveToColumn(0), Clear(ClearType::CurrentLine))
                .and_then(|()| self.out.flush());
            self.record(result);
        }
    }

    fn record(&mut self, result: io::Result<()>) {
        if let Err(error) = result {
            self.warn_once(&error);
        }
    }

    fn warn_once(&mut self, error: &dyn Display) {
        if !self.write_failed {
            self.write_failed = true;
            warn!(error = %error, "Terminal output failed; later output errors are not reported");
        }
    }

    /// Whether a write to the terminal failed.
    #[cfg(any(test, feature = "test-support"))]
    pub fn write_failed(&self) -> bool {
        self.write_failed
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn into_parts(self) -> (O, E) {
        (self.out, self.err)
    }
}

/// A single progress line (export, at-end message files, send). A terminal
/// shows it redrawn at most every 250 ms; a file or a pipe gets the last text
/// once, when the line is finished. Writing is best-effort, as for
/// [`Renderer`].
pub struct ExportProgressLine<W: Write> {
    out: W,
    terminal: bool,
    /// The last text, when `out` is not a terminal.
    pending: Option<String>,
    started: Instant,
    last_draw: Option<Instant>,
    drawn: bool,
    write_failed: bool,
}

impl ExportProgressLine<Stdout> {
    pub fn stdout() -> Self {
        let out = io::stdout();
        let terminal = out.is_terminal();
        Self::new(out, terminal)
    }
}

impl<W: Write> ExportProgressLine<W> {
    pub fn new(out: W, terminal: bool) -> Self {
        Self {
            out,
            terminal,
            pending: None,
            started: Instant::now(),
            last_draw: None,
            drawn: false,
            write_failed: false,
        }
    }

    /// Shows the export counts at `now`, as [`draw_with`](Self::draw_with)
    /// does.
    pub fn draw(&mut self, outcome: &ExportOutcome, now: Instant) {
        self.draw_with(now, |elapsed| export_line(outcome, elapsed));
    }

    /// Redraws the line at `now` with the text `line` builds from the time
    /// since the line was created, unless it was drawn less than 250 ms
    /// before. When the output is not a terminal, every text is kept for
    /// [`finish`](Self::finish), in place of the one before it.
    pub fn draw_with(&mut self, now: Instant, line: impl FnOnce(Duration) -> String) {
        let elapsed = now.saturating_duration_since(self.started);
        if !self.terminal {
            self.pending = Some(line(elapsed));
            return;
        }
        if self
            .last_draw
            .is_some_and(|last| now.saturating_duration_since(last) < EXPORT_REDRAW_INTERVAL)
        {
            return;
        }
        self.last_draw = Some(now);
        self.render(&line(elapsed));
    }

    /// Ends the line. On a terminal, when a summary with the final counts is
    /// printed next (`summary_follows`), the line is erased so the counts show
    /// once; otherwise the last counts drawn stay on their own line. A file or
    /// a pipe gets the last counts on their own line in both cases.
    pub fn finish(&mut self, summary_follows: bool) {
        let result = if let Some(line) = self.pending.take() {
            writeln!(self.out, "{line}")
        } else if !self.drawn {
            return;
        } else if summary_follows {
            queue!(self.out, MoveToColumn(0), Clear(ClearType::CurrentLine))
        } else {
            writeln!(self.out)
        }
        .and_then(|()| self.out.flush());
        self.record(result);
    }

    fn render(&mut self, line: &str) {
        let line = truncate(line, terminal_width().saturating_sub(1));
        let result = queue!(
            self.out,
            MoveToColumn(0),
            Clear(ClearType::CurrentLine),
            Print(line.cyan())
        )
        .and_then(|()| self.out.flush());
        self.drawn = true;
        self.record(result);
    }

    fn record(&mut self, result: io::Result<()>) {
        if let Err(error) = result
            && !self.write_failed
        {
            self.write_failed = true;
            warn!(error = %error, "Terminal output failed; later output errors are not reported");
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn into_inner(self) -> W {
        self.out
    }
}

/// One header line, `label: value`, with the value escaped.
pub fn item(label: &str, value: impl Display) -> String {
    format_config_item(label, escape_for_terminal_display(&value.to_string()))
}

/// The header's "Command" line, followed by a "Profile" line when the run
/// uses one.
pub fn command_lines(command: &str, home: &ConfigHome) -> Vec<String> {
    let mut lines = vec![item("Command", command)];
    lines.extend(home.profile_name().map(|name| item("Profile", name)));
    lines
}

/// The `--app-header` lines of an export, from the command to the text
/// filter. A tool appends its own lines.
pub fn export_header(job: &ExportJob) -> Vec<String> {
    let export = &job.export;
    let mut lines = command_lines("export", &job.home);
    lines.extend([
        item("Data folder", job.paths.base().display()),
        item(
            "Export folder",
            job.paths.export_dir(&export.export_folder).display(),
        ),
        item("Format", format_name(export.format)),
        item("Include metadata", export.include_metadata),
        item("Condense output", export.condense_output),
        item("Use local time", export.use_local_time),
        item("Skip already exported", export.skip_already_exported),
        format_config_item(
            "Time filter",
            describe_time_filter(job.filters.time.as_ref()),
        ),
        format_config_item(
            "Text filter",
            describe_text_filter(job.filters.text.as_ref()),
        ),
    ]);
    lines
}

/// The stderr line saying what `config.json` contributed. A recalled config
/// is shown in full (the tool's `settings` sentence and the folders of
/// `storage`) because a cloned repository can ship one. A profile's line
/// names the profile and its folders as resolved inside the profile folder.
/// `None` when nothing was recalled.
pub fn config_notice<S: StorageSettings>(
    source: ConfigSource,
    settings: Option<&str>,
    storage: Option<&S>,
    home: &ConfigHome,
    words: &ToolWords,
) -> Option<String> {
    let (settings, storage) = match (source, settings, storage) {
        (ConfigSource::Foreign, _, _) => {
            return Some(format!(
                "config.json here is not an {} config; ignored",
                words.name
            ));
        }
        (ConfigSource::Loaded, Some(settings), Some(storage)) => (settings, storage),
        (ConfigSource::Loaded, None, _)
        | (ConfigSource::Loaded, Some(_), None)
        | (ConfigSource::Disabled | ConfigSource::Missing, _, _) => return None,
    };
    let received_msg_path = &storage.disk_write().received_msg_path;
    Some(match home.profile_name() {
        None => format!(
            "Using config.json: {settings}, data folder {}, dump folder {} (flags override \
             these)",
            display(storage.base_data_folder()),
            display(received_msg_path),
        ),
        Some(name) => {
            let paths = home.data_paths(storage.base_data_folder());
            format!(
                "Using profile {}: {settings}, data folder '{}', dump folder '{}' (flags \
                 override these)",
                display(name),
                display(paths.base().display().to_string()),
                display(paths.inbound_dir(received_msg_path).display().to_string()),
            )
        }
    })
}

/// The header's word for a disk-write mode.
pub fn disk_mode_name(mode: DiskWriteMode) -> &'static str {
    match mode {
        DiskWriteMode::Off => "off",
        DiskWriteMode::Immediate => "immediate",
        DiskWriteMode::AtEnd => "at-end",
    }
}

/// The header's word for an export format.
pub fn format_name(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Txt => "txt",
        ExportFormat::Csv => "csv",
        ExportFormat::Json => "json",
    }
}

/// The header's word for what happened to `config.json`.
pub fn config_source_name(source: ConfigSource, words: &ToolWords) -> String {
    match source {
        ConfigSource::Disabled => "not read (--no-config)".to_owned(),
        ConfigSource::Missing => "none".to_owned(),
        ConfigSource::Foreign => format!("ignored (not an {} config)", words.name),
        ConfigSource::Loaded => "used".to_owned(),
    }
}

#[cfg(test)]
mod tests;
