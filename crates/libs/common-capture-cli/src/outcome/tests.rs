use super::*;
use std::ffi::OsString;

const CONNECTION_STRING_ENV: &str = "EH_CONNECTION_STRING";

#[test]
fn a_set_variable_becomes_a_secret() {
    let secret = secret_from("X", Ok("value".to_owned())).unwrap();

    assert_eq!(secret.unwrap().expose(), "value");
}

#[rstest::rstest]
#[case::unset(Err(VarError::NotPresent))]
#[case::empty(Ok(String::new()))]
#[case::whitespace(Ok("  \t".to_owned()))]
fn an_unset_or_blank_variable_is_absent(#[case] value: Result<String, VarError>) {
    assert!(secret_from("X", value).unwrap().is_none());
}

#[test]
fn a_variable_that_is_not_unicode_fails_naming_it() {
    let error = secret_from(
        CONNECTION_STRING_ENV,
        Err(VarError::NotUnicode(OsString::from("x"))),
    )
    .unwrap_err();

    assert!(
        error.to_string().contains(CONNECTION_STRING_ENV),
        "{error:#}"
    );
}

#[test]
fn env_secret_reads_the_process_environment() {
    let secret = env_secret("COMMON_CAPTURE_CLI_A_VARIABLE_NO_TEST_SETS").unwrap();

    assert!(secret.is_none());
}

#[test]
fn a_reported_error_has_its_whole_chain_with_control_bytes_escaped() {
    let error = anyhow::anyhow!("folder 'data\u{1b}]52;c;x\u{7}\rfake'").context("Failed to open");

    let rendered = rendered_error(&error);

    assert_eq!(
        rendered,
        "Failed to open: folder 'data\\u{1b}]52;c;x\\u{7}\\rfake'"
    );
}
