//! Hashes files on the server, with a program of the server.

mod output;

use crate::connection::{Connection, Failure, is_accepted};
use crate::local_hash::Hash;
use crate::remote_hash::output::{Hashes, Lines, MARKER};
use anyhow::{Error, anyhow};
use russh::client::Msg;
use russh::{Channel, ChannelMsg};
use std::time::Instant;
use tracing::debug;

/// The commands that can hash files, in the order in which they are tried. The paths go to the input of a
/// command, so no name is ever read as a part of it, and the text means the same in every shell.
const COMMANDS: [&str; 3] = [
    "xargs -0 sha256sum",
    "xargs -0 shasum -a 256",
    "xargs -0 sha256 -r",
];

/// What the channels are for, in the text of an error.
const PURPOSE: &str = "the hash command";

/// What the command says about a list of files.
#[derive(Debug)]
pub struct Answers {
    /// The hash of each file, in the order of the list. A file that the program cannot read has none.
    /// `None` when the output does not match the list, so that no hash can be given to a file.
    pub hashes: Option<Vec<Option<Hash>>>,
    /// How the command ended, for the end of a message. Safe to print.
    pub end: String,
}

/// A hash command that works on the server of `connection`.
pub struct RemoteHasher<'a> {
    connection: &'a Connection,
    command: &'static str,
}

impl<'a> RemoteHasher<'a> {
    /// Tries the commands, and takes the first one that hashes an empty file. A server that runs Windows
    /// gets no command.
    ///
    /// # Errors
    /// [`Failure::Step`] when no command works, or when one does not end in time.
    pub async fn find(connection: &'a Connection) -> Result<Self, Failure> {
        if connection.is_windows_server() {
            return Err(Failure::Step(anyhow!(
                "--checksum and --test do not work with a server that runs Windows"
            )));
        }
        let started = Instant::now();
        debug!(step = "check the hash command", "step started");
        let mut printed = None;
        for command in COMMANDS {
            let hasher = Self {
                connection,
                command,
            };
            let what = format!("finish the command `{command}`");
            let output = connection.in_time(&what, hasher.try_command()).await?;
            if output.hashes.has_marker() {
                debug!(
                    step = "check the hash command",
                    command,
                    elapsed_ms = started.elapsed().as_millis() as u64,
                    "step ended"
                );
                return Ok(hasher);
            }
            printed = printed.or_else(|| output.first_line());
        }
        Err(Failure::Step(no_command_works(printed)))
    }

    /// Hashes one empty file.
    async fn try_command(&self) -> Result<Output, Failure> {
        let mut channel = self.connection.open_channel(PURPOSE).await?;
        self.start(&mut channel).await?;
        talk(channel, format!("{MARKER}\0").into_bytes(), Output::of(0)).await
    }

    /// Opens a channel for one call of [`hash`](Self::hash).
    ///
    /// # Errors
    /// [`Failure::Step`] when the server refuses, or does not answer in time.
    pub async fn open_channel(&self) -> Result<Channel<Msg>, Failure> {
        let what = format!("open a channel for {PURPOSE}");
        let opening = self.connection.open_channel(PURPOSE);
        self.connection.in_time(&what, opening).await
    }

    /// Hashes the files at `paths`, which are full paths on the server. The list must not be empty. There
    /// is no limit on the time, because large files need long.
    ///
    /// # Errors
    /// [`Failure::Step`] when the server refuses to run the command, or does not answer in time.
    pub async fn hash(
        &self,
        mut channel: Channel<Msg>,
        paths: &[&str],
    ) -> Result<Answers, Failure> {
        let what = format!("start the command `{}`", self.command);
        let starting = self.start(&mut channel);
        self.connection.in_time(&what, starting).await?;

        // A path with a line break can look like a marker in the output. At the end of the list, it can
        // only mix up the answers of other such paths.
        let mut order: Vec<usize> = (0..paths.len()).collect();
        order.sort_by_key(|index| paths[*index].contains('\n'));
        let list = list_of(order.iter().map(|index| paths[*index]));

        let output = talk(channel, list, Output::of(paths.len())).await?;
        debug!(
            command = self.command,
            exit_code = output.exit_code,
            error_output = output.errors.first(),
            "hash command ended"
        );
        let end = output.end();
        let hashes = output.hashes.finish().map(|answers| {
            let mut hashes = vec![None; answers.len()];
            for (index, answer) in order.into_iter().zip(answers) {
                hashes[index] = answer;
            }
            hashes
        });
        Ok(Answers { hashes, end })
    }

    async fn start(&self, channel: &mut Channel<Msg>) -> Result<(), Failure> {
        let request = channel.exec(true, self.command).await;
        if is_accepted(channel, request).await? {
            return Ok(());
        }
        Err(Failure::Step(anyhow!(
            "the server refused to run the command `{}`. With --checksum or --test, the account must be \
             allowed to run commands",
            self.command
        )))
    }
}

/// The input of a command: each path and the marker after it, all with a zero byte at the end.
fn list_of<'p>(paths: impl Iterator<Item = &'p str>) -> Vec<u8> {
    let mut list = Vec::new();
    for path in paths.flat_map(|path| [path, MARKER]) {
        list.extend_from_slice(path.as_bytes());
        list.push(0);
    }
    list
}

fn no_command_works(printed: Option<String>) -> Error {
    let printed = printed.unwrap_or_else(|| "nothing".to_owned());
    anyhow!(
        "the server cannot hash files: it needs xargs with sha256sum, shasum, or sha256. The account must \
         be allowed to run commands, and the start files of its shell must print nothing. The server \
         printed: {printed}"
    )
}

/// What a command wrote, as far as the tool keeps it.
struct Output {
    lines: Lines,
    hashes: Hashes,
    errors: Lines,
    exit_code: Option<u32>,
}

impl Output {
    /// The empty output of a command with a list of `files`.
    fn of(files: usize) -> Self {
        Self {
            lines: Lines::default(),
            hashes: Hashes::of_list(files),
            errors: Lines::default(),
            exit_code: None,
        }
    }

    /// The first line that the command or its shell wrote. An error says more than other text.
    fn first_line(&self) -> Option<String> {
        self.errors.first().or_else(|| self.lines.first())
    }

    /// The exit code, and the first line of the error output.
    fn end(&self) -> String {
        let code = match self.exit_code {
            Some(code) => format!("(exit code {code})"),
            None => "(no exit code)".to_owned(),
        };
        match self.errors.first() {
            Some(line) => format!("{code}: {line}"),
            None => code,
        }
    }
}

/// Gives `input` to the command that runs on `channel`, and adds what it writes to `output` until it
/// ends. Both happen at the same time: a command that waits for its output to be read reads no input.
///
/// # Errors
/// Only [`Failure::Connection`].
async fn talk(channel: Channel<Msg>, input: Vec<u8>, output: Output) -> Result<Output, Failure> {
    let (mut from_command, to_command) = channel.split();
    let send = async {
        to_command.data_bytes(input).await?;
        to_command.eof().await
    };
    let read = async {
        let mut output = output;
        loop {
            match from_command.wait().await {
                Some(ChannelMsg::Data { data }) => {
                    let hashes = &mut output.hashes;
                    output.lines.read(&data, |line| hashes.read(line));
                }
                Some(ChannelMsg::ExtendedData { data, .. }) => output.errors.read(&data, |_| {}),
                Some(ChannelMsg::ExitStatus { exit_status }) => {
                    output.exit_code = Some(exit_status);
                }
                Some(ChannelMsg::Close) => return Ok(output),
                Some(_) => {}
                None => {
                    let error = anyhow!("the output of the hash command has no end");
                    return Err(Failure::Connection(error));
                }
            }
        }
    };
    tokio::select! {
        // A command can end before it reads all its input. The rest of the list then never leaves.
        result = read => result,
        Err(error) = send => Err(Failure::Connection(error.into())),
    }
}

#[cfg(test)]
mod tests;
