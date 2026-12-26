//! Saving a profile and running with it, against a port nothing listens on.

use super::*;

/// Saves the profile `bench` for a broker on the closed port, with the password in the
/// environment. The publish that saves it fails to connect, after the save.
fn save_bench_profile(root: &Path) -> Output {
    mqtt_with_password(
        root,
        &[
            "--app-header",
            "publish",
            "--profile",
            "bench",
            "--save-config",
            "-H",
            "127.0.0.1",
            "-p",
            CLOSED_PORT,
            "-u",
            "ana",
            "--client-id",
            "client-sentinel",
            "-t",
            "a",
            "-m",
            "x",
        ],
    )
}

/// A publish with the profile `bench` and nothing else about the broker.
const PUBLISH_WITH_BENCH: [&str; 8] = [
    "--app-header",
    "publish",
    "--profile",
    "bench",
    "-t",
    "a",
    "-m",
    "x",
];

#[test]
fn profile_list_empty_and_full() {
    let root = tempfile::tempdir().unwrap();

    let empty = mqtt(root.path(), &["profile", "list"]);
    save_bench_profile(root.path());
    let full = mqtt(root.path(), &["profile", "list"]);

    assert!(empty.status.success(), "{}", stderr_of(&empty));
    assert!(
        stdout_of(&empty).contains("No profiles in"),
        "{}",
        stdout_of(&empty)
    );
    assert!(
        stdout_of(&empty).contains("mqtt read --profile NAME --save-config"),
        "{}",
        stdout_of(&empty)
    );
    assert!(full.status.success(), "{}", stderr_of(&full));
    assert!(
        stdout_of(&full).contains("  bench  127.0.0.1:1, TLS off, auth user ana (password stored)"),
        "{}",
        stdout_of(&full)
    );
}

#[test]
fn save_config_round_trip() {
    let root = tempfile::tempdir().unwrap();
    let profile = root.path().join("profiles").join("bench");

    let saving = save_bench_profile(root.path());
    let recalling = mqtt(root.path(), &PUBLISH_WITH_BENCH);

    for output in [&saving, &recalling] {
        assert_eq!(output.status.code(), Some(1), "{}", stderr_of(output));
        assert!(
            stderr_of(output).contains("The publish failed: Could not connect to 127.0.0.1:1"),
            "{}",
            stderr_of(output)
        );
        assert!(!stdout_of(output).contains(PASSWORD));
        assert!(!stderr_of(output).contains(PASSWORD));
    }
    let saved = std::fs::read_to_string(profile.join("config.json")).unwrap();
    assert!(saved.contains("\"host\": \"127.0.0.1\""), "{saved}");
    assert!(saved.contains("\"stored\": \"local-db\""), "{saved}");
    assert!(!saved.contains(PASSWORD), "{saved}");
    assert!(!saved.contains("client-sentinel"), "{saved}");
    let data = DataPaths::new(profile.join(".mqtt-data"));
    assert!(data.secrets_db(&MQTT_TOOL).is_file());
    assert!(
        stdout_of(&saving).contains("  - Auth: user ana, password from MQTT_PASSWORD"),
        "{}",
        stdout_of(&saving)
    );
    assert!(
        stderr_of(&saving).contains("Saved profile bench; the password is stored in"),
        "{}",
        stderr_of(&saving)
    );
    let header = stdout_of(&recalling);
    assert!(header.contains("  - Profile: bench"), "{header}");
    assert!(header.contains("  - Broker: 127.0.0.1:1"), "{header}");
    assert!(
        header.contains("  - Auth: user ana, password from the secrets file"),
        "{header}"
    );
    assert!(
        header.contains("  - Client id: generated per connection"),
        "{header}"
    );
    assert!(header.contains("  - config.json: used"), "{header}");
    assert!(
        stderr_of(&recalling).contains("Using profile bench: 127.0.0.1:1"),
        "{}",
        stderr_of(&recalling)
    );
}

#[test]
fn stored_password_is_tied_to_the_profiles_broker() {
    let root = tempfile::tempdir().unwrap();
    save_bench_profile(root.path());

    let other_host = mqtt(
        root.path(),
        &[
            "--app-header",
            "publish",
            "--profile",
            "bench",
            "-H",
            "127.0.0.2",
            "-t",
            "a",
            "-m",
            "x",
        ],
    );
    let other_user = mqtt(
        root.path(),
        &[
            "--app-header",
            "publish",
            "--profile",
            "bench",
            "-u",
            "bo",
            "-t",
            "a",
            "-m",
            "x",
        ],
    );
    let same = mqtt(root.path(), &PUBLISH_WITH_BENCH);

    assert!(
        stdout_of(&other_host).contains("  - Auth: user ana\n"),
        "{}",
        stdout_of(&other_host)
    );
    assert!(
        stdout_of(&other_user).contains("  - Auth: user bo\n"),
        "{}",
        stdout_of(&other_user)
    );
    assert!(
        stdout_of(&same).contains("  - Auth: user ana, password from the secrets file"),
        "{}",
        stdout_of(&same)
    );
}

#[test]
fn export_with_a_profile_that_does_not_exist_fails_and_creates_nothing() {
    let root = tempfile::tempdir().unwrap();

    let output = mqtt(root.path(), &["export", "--profile", "absent"]);

    assert_eq!(output.status.code(), Some(1));
    let stderr = stderr_of(&output);
    assert!(stderr.contains("No profile named absent"), "{stderr}");
    assert!(!stderr.contains("--save-config"), "{stderr}");
    assert!(!root.path().join("profiles").join("absent").exists());
}
