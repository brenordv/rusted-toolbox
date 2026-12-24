//! The per-tool strings of the shared command-line code.

/// The strings a capture CLI's shared code says that name the tool or its data.
#[derive(Clone, Copy, Debug)]
pub struct ToolWords {
    /// The tool's command, as in "not an eh config" and "`eh profile list`".
    pub name: &'static str,
    /// The command that fills an archive, as in "eh read".
    pub read_command: &'static str,
    /// The flags a first profile is saved with, shown after
    /// "--profile NAME --save-config".
    pub save_flags: &'static str,
    /// What one message is called, as in "event" or "message".
    pub unit: &'static str,
    /// The time the time filters compare, for help text, as in "enqueued" or "received".
    pub time_verb: &'static str,
    /// What messages are called in the time filters' help, as in "events" or "messages".
    pub units: &'static str,
    /// The default data folder named in the help of `-b`.
    pub data_folder: &'static str,
    /// The whole help of `--profile`.
    pub profile_help: &'static str,
}

#[cfg(test)]
mod tests;
