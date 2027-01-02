//! The commands of the test server: `xargs` with a program that hashes files.

use super::{Operation, Request, Shared};
use russh::server::{self, Msg};
use russh::{Channel, ChannelMsg, ChannelReadHalf, ChannelWriteHalf};
use sha2::{Digest, Sha256};
use std::fmt::Write;
use std::fs;
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// The kind of the data that a command writes as an error.
const STDERR: u32 = 1;

/// A command that runs on a channel of its own.
pub struct RunningCommand {
    shared: Arc<Shared>,
    ssh: server::Handle,
    input: ChannelReadHalf,
    output: ChannelWriteHalf<Msg>,
    exit_code: u32,
}

impl RunningCommand {
    pub fn new(shared: Arc<Shared>, ssh: server::Handle, channel: Channel<Msg>) -> Self {
        let (input, output) = channel.split();
        Self {
            shared,
            ssh,
            input,
            output,
            exit_code: 0,
        }
    }

    /// Runs `command` to its end. An error means that the client is gone.
    pub async fn run(mut self, command: &str) -> Result<(), russh::Error> {
        let setup = &self.shared.setup;
        self.output.data_bytes(setup.shell_text).await?;
        if setup.hash_command == Some(command) {
            self.hash_files().await?;
        } else {
            let text = "xargs: this program: No such file or directory\n";
            self.output.extended_data_bytes(STDERR, text).await?;
            self.exit_code = 127;
        }
        // SSH allows both orders. In this one, a client that stops at the end of the output misses the code.
        self.output.eof().await?;
        self.output.exit_status(self.exit_code).await?;
        self.output.close().await
    }

    /// Hashes each path of the input as soon as it is there, and reads on after the output left.
    async fn hash_files(&mut self) -> Result<(), russh::Error> {
        let mut unread = Vec::new();
        loop {
            match self.input.wait().await {
                Some(ChannelMsg::Data { data }) => {
                    let read = &self.shared.command_input;
                    read.fetch_add(data.len(), Ordering::Relaxed);
                    unread.extend_from_slice(&data);
                }
                Some(ChannelMsg::Eof) | None => return Ok(()),
                Some(_) => {}
            }
            let Some(end) = unread.iter().rposition(|byte| *byte == 0) else {
                continue;
            };
            let paths: Vec<u8> = unread.drain(..=end).collect();
            let mut lines = String::new();
            let mut answered = 0;
            for path in paths[..end].split(|byte| *byte == 0) {
                let path = std::str::from_utf8(path).unwrap();
                answered += usize::from(path != "/dev/null");
                if self.shared.setup.closes_channel_at == Some(Operation::HashFile)
                    && path != "/dev/null"
                {
                    return Ok(());
                }
                match self.hash_file(path).await {
                    Ok(line) => lines += &line,
                    Err(problem) => {
                        self.exit_code = 123;
                        self.output.extended_data_bytes(STDERR, problem).await?;
                    }
                }
            }
            self.output.data_bytes(lines).await?;
            let written = &self.shared.answered_paths;
            written.fetch_add(answered, Ordering::Relaxed);
        }
    }

    /// The line of the output for the file `path`, or the line about its problem.
    async fn hash_file(&self, path: &str) -> Result<String, String> {
        let content = match path {
            "/dev/null" => Vec::new(),
            path => self
                .read(path)
                .await
                .map_err(|problem| format!("sha256sum: {path}: {problem}\n"))?,
        };
        let mut line = String::new();
        for byte in Sha256::digest(content) {
            write!(line, "{byte:02x}").unwrap();
        }
        line += &format!("  {path}");
        let line = (self.shared.setup.change_hash_line)(line);
        Ok(line.map(|line| line + "\n").unwrap_or_default())
    }

    /// The content of the file `path`, or the text of the program about it.
    async fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        let request = Request::HashFile(path.to_owned());
        let begun = self
            .shared
            .begin(&self.ssh, Operation::HashFile, path, request);
        begun.await.map_err(str::to_owned)?;
        fs::read(self.shared.local_path(path)).map_err(|_| "No such file or directory".to_owned())
    }
}
