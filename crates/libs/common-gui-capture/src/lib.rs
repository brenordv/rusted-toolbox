//! The GUI shell capture tools share: what carries a capture session's output to the window, the
//! one archive handle, the helpers that post background answers, the quit rule, the session log,
//! and the profile models and views. Nothing here knows a broker, a message type, or a tool: each
//! tool gives its own types through the traits and its own sentences through the words structs.

pub mod bridge;
pub mod new_profile;
pub mod profiles;
pub mod quit;
pub mod runtime;
pub mod session_log;
pub mod store_slot;
pub mod views;

#[cfg(test)]
pub(crate) mod test_log;
#[cfg(test)]
pub(crate) mod test_profiles;
