use std::process::{Command, Output};

const EXE: &str = env!("CARGO_BIN_EXE_mqtt-gui");

fn mqtt_gui(args: &[&str]) -> Output {
    Command::new(EXE)
        .args(args)
        .env_remove("RUST_LOG")
        .output()
        .expect("failed to run mqtt-gui")
}

#[test]
fn help_exits_zero_and_names_the_logging_flags() {
    let output = mqtt_gui(&["--help"]);

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    for text in [
        "Usage: mqtt-gui",
        "--log-level",
        "--log-to-console",
        "--log-to-file",
        "--rotate-log-file-by-day",
    ] {
        assert!(stdout.contains(text), "no {text} in: {stdout}");
    }
}

#[test]
fn version_exits_zero_and_prints_the_version() {
    let output = mqtt_gui(&["--version"]);

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains(env!("CARGO_PKG_VERSION")), "{stdout}");
}

/// `--tree` is one of Rune's own flags: the window reads none of the process's arguments.
#[test]
fn an_unknown_flag_is_a_usage_error() {
    for flag in ["--host", "--tree"] {
        let output = mqtt_gui(&[flag, "x"]);

        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(&format!("unexpected argument '{flag}'")),
            "{stderr}"
        );
    }
}
