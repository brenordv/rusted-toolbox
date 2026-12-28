//! The words for a broker configuration: the text `profile list` shows beside a profile, and
//! the labels the headers and the profile notice share. Every value is escaped.

use common_capture_cli::render::display;
use mqtt_core::config::{MqttConfig, TargetConfig, TlsConfig};
use mqtt_core::connection::{DEFAULT_PORT, DEFAULT_TLS_PORT};

/// What `profile list` shows for a profile that loads: `HOST:PORT, TLS on|off, auth
/// anonymous|user NAME|user NAME (password stored)`. The stored mark comes from the config;
/// the secrets file is not opened.
pub(crate) fn describe(config: &MqttConfig) -> String {
    let target = &config.target;
    let auth = match (&target.auth.username, target.auth.stored) {
        (None, _) => "anonymous".to_owned(),
        (Some(username), None) => format!("user {}", display(username)),
        (Some(username), Some(_)) => format!("user {} (password stored)", display(username)),
    };
    let tls = if tls_on(&target.tls) { "on" } else { "off" };
    format!("{}, TLS {tls}, auth {auth}", broker_label(target))
}

/// `HOST:PORT`, with the port a connection uses: the configured one, else 1883, or 8883 with
/// TLS.
pub(crate) fn broker_label(target: &TargetConfig) -> String {
    let port = target.port.unwrap_or(if tls_on(&target.tls) {
        DEFAULT_TLS_PORT
    } else {
        DEFAULT_PORT
    });
    format!("{}:{port}", display(target.host.trim()))
}

pub(crate) fn tls_on(tls: &TlsConfig) -> bool {
    match tls {
        TlsConfig::Off => false,
        TlsConfig::SystemRoots | TlsConfig::CaFile { .. } => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use common_capture_store::config_file::StoredSecret;
    use mqtt_core::config::AuthConfig;

    fn config(username: Option<&str>, stored: Option<StoredSecret>) -> MqttConfig {
        MqttConfig::new(TargetConfig {
            host: "broker.example".to_owned(),
            port: None,
            tls: TlsConfig::Off,
            auth: AuthConfig {
                username: username.map(str::to_owned),
                stored,
            },
        })
    }

    #[test]
    fn an_anonymous_profile_shows_its_broker_and_tls() {
        assert_eq!(
            describe(&config(None, None)),
            "broker.example:1883, TLS off, auth anonymous"
        );
    }

    #[test]
    fn a_user_name_alone_shows_the_user() {
        assert_eq!(
            describe(&config(Some("ana"), None)),
            "broker.example:1883, TLS off, auth user ana"
        );
    }

    #[test]
    fn a_stored_password_is_marked() {
        assert_eq!(
            describe(&config(Some("ana"), Some(StoredSecret::LocalDb))),
            "broker.example:1883, TLS off, auth user ana (password stored)"
        );
    }

    #[test]
    fn tls_moves_the_default_port_and_a_typed_port_wins() {
        let mut with_tls = config(None, None);
        with_tls.target.tls = TlsConfig::SystemRoots;
        let mut typed = with_tls.clone();
        typed.target.port = Some(9000);
        let mut with_ca = config(None, None);
        with_ca.target.tls = TlsConfig::CaFile {
            path: "ca.pem".to_owned(),
        };

        assert_eq!(
            describe(&with_tls),
            "broker.example:8883, TLS on, auth anonymous"
        );
        assert_eq!(
            describe(&typed),
            "broker.example:9000, TLS on, auth anonymous"
        );
        assert_eq!(
            describe(&with_ca),
            "broker.example:8883, TLS on, auth anonymous"
        );
    }

    #[test]
    fn the_host_and_the_user_name_are_escaped() {
        let mut escaped = config(Some("a\u{1b}[31mna"), None);
        escaped.target.host = "bro\u{7}ker".to_owned();

        let shown = describe(&escaped);

        assert_eq!(
            shown,
            "bro\\u{7}ker:1883, TLS off, auth user a\\u{1b}[31mna"
        );
    }
}
