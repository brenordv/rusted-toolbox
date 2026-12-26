//! The command-line parts capture tools share: flag groups, the choice of config home, the
//! terminal renderer, the export command, the profile list, body loading, the template dry run,
//! and the waits around a stop. Every text that names a tool or its data comes from the
//! [`tool::ToolWords`] the tool passes in.

pub mod args;
pub mod body;
pub mod dry_run;
pub mod export;
pub mod home;
pub mod outcome;
pub mod profiles;
pub mod render;
pub mod settings;
pub mod tool;
pub mod waits;

#[cfg(test)]
pub(crate) mod test_fixtures;
