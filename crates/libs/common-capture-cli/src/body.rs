//! The body of a send: the flags' text, loading it from a flag, a file, or
//! stdin, and the template helpers.

use crate::render::display;
use crate::tool::ToolWords;
use anyhow::Context;
use common_mock_data::template::{OPTIONS_HELP, Template, placeholder_groups};
use std::convert::Infallible;
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Where the body of a send came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BodySource {
    /// The flag that takes the body as text.
    Inline,
    /// The flag that names a file, with its path.
    File(PathBuf),
    /// The flag that names a file, given `-`.
    Stdin,
}

/// The names of a tool's two body flags, as messages show them.
#[derive(Clone, Copy, Debug)]
pub struct BodyFlags {
    /// The flag that takes the body as text, as in `--body`.
    pub inline: &'static str,
    /// The flag that names a file or `-` for stdin, as in `--body-file`.
    pub file: &'static str,
}

/// A flag's text that `Debug` shows by length only (the body, a property, a
/// correlation id), so a parsed command line never prints it.
#[derive(Clone, PartialEq, Eq)]
pub struct ArgText(pub String);

impl fmt::Debug for ArgText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "ArgText({} bytes)", self.0.len())
    }
}

/// The clap value parser of an [`ArgText`] flag. It cannot fail: clap's own
/// validation error would print the raw value unescaped.
///
/// # Errors
/// Never fails.
pub fn parse_arg_text(value: &str) -> Result<ArgText, Infallible> {
    Ok(ArgText(value.to_owned()))
}

/// Reads the body the flags name: the `inline` text as UTF-8 bytes, or `file`
/// from the file or (for `-`) stdin, refused past `cap` bytes.
///
/// # Errors
/// Fails when no body source is given, when the file cannot be read, or when
/// the file or stdin is over the cap; the error names the path and the cap.
pub fn load_body(
    inline: Option<&ArgText>,
    file: Option<&Path>,
    cap: u64,
    flags: &BodyFlags,
) -> anyhow::Result<(Vec<u8>, BodySource)> {
    match (inline, file) {
        // A command-line argument cannot come near the cap (the OS limits
        // one to a few hundred KB at most), so only files and stdin are
        // checked.
        (Some(body), _) => Ok((body.0.as_bytes().to_vec(), BodySource::Inline)),
        (None, Some(path)) if path.as_os_str() == "-" => {
            let body = read_capped(std::io::stdin().lock(), cap, "stdin")?;
            Ok((body, BodySource::Stdin))
        }
        (None, Some(path)) => Ok((read_file(path, cap)?, BodySource::File(path.to_owned()))),
        (None, None) => anyhow::bail!("Give the body with {} or {}", flags.inline, flags.file),
    }
}

fn read_file(path: &Path, cap: u64) -> anyhow::Result<Vec<u8>> {
    let what = format!("the body file '{}'", display(path.display().to_string()));
    let metadata = std::fs::metadata(path).with_context(|| format!("Failed to read {what}"))?;
    if metadata.len() > cap {
        anyhow::bail!("Refusing {what}: it is over the {cap}-byte limit");
    }
    let file = std::fs::File::open(path).with_context(|| format!("Failed to read {what}"))?;
    read_capped(file, cap, &what)
}

/// Reads `reader` to its end, failing once it yields more than `cap` bytes
/// (a growing file or a pipe passes any size check made before reading).
/// `what` names the source in errors.
///
/// # Errors
/// Fails when the reader fails, and when it yields more than `cap` bytes.
pub fn read_capped(reader: impl Read, cap: u64, what: &str) -> anyhow::Result<Vec<u8>> {
    let mut body = Vec::new();
    reader
        .take(cap + 1)
        .read_to_end(&mut body)
        .with_context(|| format!("Failed to read {what}"))?;
    if body.len() as u64 > cap {
        anyhow::bail!("Refusing {what}: it is over the {cap}-byte limit");
    }
    Ok(body)
}

/// The header's "Body" value: the source and the size, never the content.
pub fn body_line(source: &BodySource, bytes: usize, flags: &BodyFlags) -> String {
    let source = match source {
        BodySource::Inline => flags.inline.to_owned(),
        BodySource::File(path) => format!("file {}", display(path.display().to_string())),
        BodySource::Stdin => "stdin".to_owned(),
    };
    format!("{source}, {bytes} bytes")
}

/// The `after_long_help` text of a send command: the placeholder names by
/// group and the option words.
pub fn template_help() -> String {
    let mut help =
        String::from("Template placeholders (with --template; \\{{ writes a literal {{):\n");
    for (prefix, commands) in placeholder_groups() {
        help.push_str(&format!("  {prefix}: {}\n", commands.join(", ")));
    }
    help.push_str("\nPlaceholder options:\n");
    for line in OPTIONS_HELP.lines() {
        help.push_str(&format!("  {line}\n"));
    }
    help
}

/// Compiles `body` as a template.
///
/// # Errors
/// Fails when `body` is not UTF-8, naming the offset of the first bad byte,
/// and when the template does not compile, naming the line and column.
pub fn compile_template(body: &[u8]) -> anyhow::Result<Template> {
    let source = std::str::from_utf8(body).map_err(|error| {
        anyhow::anyhow!(
            "The --template body is not UTF-8: the byte at offset {} is not valid",
            error.valid_up_to()
        )
    })?;
    Template::compile(source).context("The --template body does not compile")
}

/// The stderr notices a template run starts with, escaped: a template with
/// no placeholders, and each locale that has no effect.
pub fn template_notices(template: &Template, words: &ToolWords) -> Vec<String> {
    let mut notices = Vec::new();
    if template.placeholder_count() == 0 {
        notices.push(format!(
            "The template has no placeholders; every {} is the same.",
            words.unit
        ));
    }
    notices.extend(template.inert_locale_notes().iter().map(display));
    notices
}

/// The header's "Template" value.
pub fn template_line(template: Option<&Template>) -> String {
    match template {
        Some(template) => match template.placeholder_count() {
            1 => "yes, 1 placeholder".to_owned(),
            count => format!("yes, {count} placeholders"),
        },
        None => "no".to_owned(),
    }
}

#[cfg(test)]
mod tests;
