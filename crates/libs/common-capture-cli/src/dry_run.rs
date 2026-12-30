//! The dry run of a template send: renders the template the given number of
//! times and prints the results instead of sending them.

use crate::body::{BodySource, template_notices};
use crate::outcome::RunOutcome;
use crate::render::Renderer;
use crate::tool::ToolWords;
use anyhow::Context;
use chrono::Utc;
use common_cli::broken_pipe::{BrokenPipe, flush_out, write_out};
use common_cli::stream_run::closed_pipe_outcome;
use common_mock_data::template::Template;
use common_utils::string_utils::escape_for_terminal_display;
use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// A dry run: `count` renders of a template, printed instead of sent.
/// `Debug` never shows the template's text.
#[derive(Clone, Debug)]
pub struct DryRunJob {
    pub template: Arc<Template>,
    pub count: u64,
    pub body_source: BodySource,
    /// The template source's size in bytes.
    pub body_len: usize,
}

/// Prints `job`'s renders to stdout, one at a time, and a summary to stderr.
/// One render may produce `cap` bytes at most.
///
/// # Errors
/// Fails when a render fails (naming it by `words.unit`, its index, and the
/// placeholder) and when stdout fails for any reason but a closed reader.
pub fn run(
    job: DryRunJob,
    cap: usize,
    words: &ToolWords,
    shutdown: &AtomicBool,
) -> anyhow::Result<RunOutcome> {
    let mut renderer = Renderer::terminal(false);
    for notice in template_notices(&job.template, words) {
        renderer.notice(&notice);
    }
    let out = io::stdout().lock();
    let printed = print_renders(&job.template, job.count, cap, words, out, shutdown)?;
    let (summary, outcome) = ending(&printed, job.count, words);
    renderer.notice(&summary);
    Ok(outcome)
}

/// How printing ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Printed {
    /// Every render was printed.
    All,
    /// The shutdown flag stopped it after this many renders.
    Interrupted(u64),
    /// The reader of `out` went away after this many renders (`| head`).
    ReaderClosed(u64),
}

/// The summary line and the run's outcome for how printing ended. A reader
/// that stopped reading (`| head`) got what it wanted, so it ends completed.
pub fn ending(printed: &Printed, count: u64, words: &ToolWords) -> (String, RunOutcome) {
    let unit = words.unit;
    match printed {
        Printed::All => (
            format!("Dry run: {count} {unit}(s) rendered, nothing sent."),
            RunOutcome::Completed,
        ),
        Printed::Interrupted(done) => (
            format!("Dry run interrupted: {done} of {count} {unit}(s) rendered, nothing sent."),
            RunOutcome::Interrupted,
        ),
        Printed::ReaderClosed(done) => (
            format!("Dry run: output closed after {done} {unit}(s), nothing sent."),
            RunOutcome::Completed,
        ),
    }
}

/// Renders `template` `count` times into `out`, each line of a render escaped
/// on its own and a blank line between renders; a render's zero-based index is
/// the number its `{{sequence}}` shows. Checks `shutdown` before each render.
///
/// # Errors
/// Fails when a render fails, naming it by `words.unit` and its zero-based
/// index, and when a write fails with anything but a closed pipe.
pub fn print_renders(
    template: &Template,
    count: u64,
    cap: usize,
    words: &ToolWords,
    mut out: impl Write,
    shutdown: &AtomicBool,
) -> anyhow::Result<Printed> {
    for index in 0..count {
        if shutdown.load(Ordering::Relaxed) {
            return Ok(Printed::Interrupted(index));
        }
        let body = template
            .render(cap, Utc::now(), index)
            .with_context(|| format!("{} {index}", words.unit))?;
        match write_event(&mut out, &body, index > 0) {
            Ok(()) => {}
            Err(error) if error.is::<BrokenPipe>() => {
                return Ok(match closed_pipe_outcome(shutdown) {
                    RunOutcome::Completed => Printed::ReaderClosed(index),
                    RunOutcome::Interrupted => Printed::Interrupted(index),
                });
            }
            Err(error) => return Err(error).context("Failed to write the dry run to stdout"),
        }
    }
    Ok(Printed::All)
}

fn write_event(out: &mut impl Write, body: &str, separated: bool) -> anyhow::Result<()> {
    let mut text = String::with_capacity(body.len() + 1);
    if separated {
        text.push('\n');
    }
    for line in body.lines() {
        text.push_str(&escape_for_terminal_display(line));
        text.push('\n');
    }
    write_out(out, text.as_bytes())?;
    flush_out(out)
}

#[cfg(test)]
mod tests;
