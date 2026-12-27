//! The GUI shell capture tools share: what carries a capture session's output to the window, the
//! one archive handle, the helpers that post background answers, the quit rule, the session log,
//! the profile models and views, the message list with its quick search, its inspector, its
//! rules form, and the live statistics, the archive search with its bulk export, and the body,
//! count, pacing, and template parts of a send form. Nothing here knows a broker, a message type,
//! or a tool: each tool gives its own types through the traits and its own sentences through the
//! words and spec structs.

pub mod archive;
mod body;
pub mod bridge;
pub mod compose;
pub mod inspector;
pub mod list;
pub mod live;
pub mod new_profile;
pub mod profiles;
pub mod quit;
pub mod rules;
pub mod runtime;
pub mod search;
pub mod session_log;
pub mod store_slot;
pub mod views;

#[cfg(any(test, feature = "test-harness"))]
pub mod test_log;
#[cfg(test)]
pub(crate) mod test_profiles;
#[cfg(test)]
pub(crate) mod test_records;
