//! The bridge from the engine to the UI ([`common_gui_capture::bridge`]), for eh's engine: its
//! types with eh's command, event, and summary in them, and the engine's channels as the bridge
//! takes them.

use common_gui_capture::bridge::{self, SessionChannels};
use eh_core::engine::{EngineChannels, EngineCommand, EngineEvent, RunSummary};

/// The UI's handle on a running capture session.
pub type EngineSession = bridge::EngineSession<EngineCommand>;
/// A batch of engine events for the UI.
pub type UiDelivery = bridge::UiDelivery<EngineEvent>;
/// The end of a capture session.
pub type EngineDone = bridge::EngineDone<RunSummary>;
/// Where a capture session's output goes.
pub type SessionPort = dyn bridge::UiPort<EngineEvent, RunSummary>;

/// A run's channels, as the bridge takes them.
pub fn session_channels(channels: EngineChannels) -> SessionChannels<EngineCommand, EngineEvent> {
    let EngineChannels {
        commands,
        events,
        stats,
    } = channels;
    SessionChannels {
        commands,
        events,
        stats,
    }
}
