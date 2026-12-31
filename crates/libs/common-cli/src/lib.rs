//! Shared command-line machinery for the toolbox: the common CLI flags every tool
//! flattens in, the logging bootstrap, the process exit helpers, and the run loop of the tools
//! that read files and stdin.

pub mod app_logger;
pub mod broken_pipe;
pub mod common_tool_args;
pub mod gui_boot;
pub mod header_format;
pub mod status_output;
pub mod stream_run;
pub mod test_log;
pub mod test_process;
pub mod test_readers;
pub mod test_writers;
pub mod tool_exit_helpers;
pub mod tool_log_level;
pub mod tool_path_helpers;
