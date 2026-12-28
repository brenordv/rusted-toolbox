//! The names the EventHub tools store their secrets under in the data
//! folder's secrets file.

/// The name the event hub connection string is stored under.
pub const CONNECTION_STRING_SECRET: &str = "connection_string";

/// The name a service principal's client secret is stored under.
pub fn client_secret_name(client_id: &str) -> String {
    format!("client_secret:{client_id}")
}
