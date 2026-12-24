//! UI-agnostic Event Hubs capture and sending: the captured-message model,
//! the connection to an event hub, the capture engine, the producer, and the
//! process's TLS crypto provider.

pub mod connection;
pub mod engine;
pub mod models;
pub mod producer;
pub mod tls;
