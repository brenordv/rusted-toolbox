use super::*;
use crate::test_fixtures::{EH_WORDS, ZZ_WORDS};
use std::io::Cursor;

const MAX_BODY_BYTES: u64 = 20 * 1024 * 1024;

const EH_BODY_FLAGS: BodyFlags = BodyFlags {
    inline: "--body",
    file: "--body-file",
};

/// Loads the body as the eh tool does, from its two flags' values.
fn load(body: Option<&str>, body_file: Option<PathBuf>) -> anyhow::Result<(Vec<u8>, BodySource)> {
    load_body(
        body.map(|body| ArgText(body.to_owned())).as_ref(),
        body_file.as_deref(),
        MAX_BODY_BYTES,
        &EH_BODY_FLAGS,
    )
}

#[test]
fn an_inline_body_is_taken_as_utf8_bytes() {
    let (body, source) = load(Some("héllo"), None).unwrap();

    assert_eq!(body, "héllo".as_bytes());
    assert_eq!(source, BodySource::Inline);
}

#[test]
fn a_body_file_is_read_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("event.bin");
    std::fs::write(&path, [0xff, 0x00, b'x']).unwrap();

    let (body, source) = load(None, Some(path.clone())).unwrap();

    assert_eq!(body, [0xff, 0x00, b'x']);
    assert_eq!(source, BodySource::File(path));
}

#[test]
fn an_empty_body_file_is_allowed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("empty.json");
    std::fs::write(&path, []).unwrap();

    let (body, _) = load(None, Some(path)).unwrap();

    assert!(body.is_empty());
}

#[test]
fn a_missing_body_file_names_its_path() {
    let error = load(None, Some(PathBuf::from("missing.json"))).unwrap_err();

    assert!(
        format!("{error:#}").contains("Failed to read the body file 'missing.json'"),
        "{error:#}"
    );
}

#[test]
fn a_body_file_over_the_cap_is_refused_before_it_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("big.bin");
    std::fs::File::create(&path)
        .unwrap()
        .set_len(MAX_BODY_BYTES + 1)
        .unwrap();

    let error = load(None, Some(path)).unwrap_err();

    assert!(
        error.to_string().contains("over the 20971520-byte limit"),
        "{error:#}"
    );
}

#[test]
fn the_bounded_read_refuses_a_source_one_byte_over_the_cap() {
    let error = read_capped(Cursor::new(vec![b'x'; 11]), 10, "stdin").unwrap_err();

    assert_eq!(
        error.to_string(),
        "Refusing stdin: it is over the 10-byte limit"
    );
}

#[test]
fn no_body_source_is_refused() {
    let error = load(None, None).unwrap_err();

    assert!(
        error.to_string().contains("--body or --body-file"),
        "{error:#}"
    );
}

#[test]
fn the_bounded_read_accepts_a_source_at_the_cap() {
    let body = read_capped(Cursor::new(vec![b'x'; 10]), 10, "stdin").unwrap();

    assert_eq!(body.len(), 10);
}

#[test]
fn a_template_of_only_now_gets_no_notice() {
    let template = compile_template(b"{\"at\": \"{{now}}\"}").unwrap();

    assert!(template_notices(&template, &EH_WORDS).is_empty());
}

#[test]
fn a_template_body_that_is_not_utf8_names_the_offset() {
    let error = compile_template(b"ok \xff rest").unwrap_err();

    assert_eq!(
        error.to_string(),
        "The --template body is not UTF-8: the byte at offset 3 is not valid"
    );
}

#[test]
fn a_template_with_no_placeholders_gets_a_notice() {
    let template = compile_template(b"plain").unwrap();

    assert_eq!(
        template_notices(&template, &EH_WORDS),
        ["The template has no placeholders; every event is the same."]
    );
}

#[test]
fn an_inert_locale_gets_a_notice_and_a_plain_template_none() {
    let inert = compile_template(b"{{random.integer locale=pt-br}}").unwrap();
    let plain = compile_template(b"{{person.city}}").unwrap();

    assert_eq!(template_notices(&inert, &EH_WORDS).len(), 1);
    assert!(template_notices(&plain, &EH_WORDS).is_empty());
}

#[test]
fn load_body_names_the_tools_flags() {
    let flags = BodyFlags {
        inline: "--message",
        file: "--message-file",
    };

    let error = load_body(None, None, 10, &flags).unwrap_err();

    assert_eq!(
        error.to_string(),
        "Give the body with --message or --message-file"
    );
    assert_eq!(
        body_line(&BodySource::Inline, 3, &flags),
        "--message, 3 bytes"
    );
}

#[test]
fn load_body_refuses_over_the_given_cap() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("eleven.bin");
    std::fs::write(&path, [b'x'; 11]).unwrap();

    let file = load_body(None, Some(&path), 10, &EH_BODY_FLAGS).unwrap_err();
    let pipe = read_capped(Cursor::new(vec![b'x'; 11]), 10, "stdin").unwrap_err();

    assert!(
        file.to_string().ends_with("it is over the 10-byte limit"),
        "{file:#}"
    );
    assert!(
        pipe.to_string().ends_with("it is over the 10-byte limit"),
        "{pipe:#}"
    );
}

#[test]
fn the_body_and_template_lines_describe_without_the_content() {
    let template = compile_template(b"{{person.email}} {{random.integer}}").unwrap();
    let one = compile_template(b"{{person.email}}").unwrap();

    assert_eq!(
        body_line(&BodySource::Stdin, 16, &EH_BODY_FLAGS),
        "stdin, 16 bytes"
    );
    assert_eq!(
        body_line(
            &BodySource::File(PathBuf::from("a\u{1b}.json")),
            2,
            &EH_BODY_FLAGS
        ),
        "file a\\u{1b}.json, 2 bytes"
    );
    assert_eq!(template_line(Some(&template)), "yes, 2 placeholders");
    assert_eq!(template_line(Some(&one)), "yes, 1 placeholder");
    assert_eq!(template_line(None), "no");
}

#[test]
fn a_template_with_no_placeholders_names_the_tools_unit() {
    let template = compile_template(b"plain").unwrap();

    assert_eq!(
        template_notices(&template, &ZZ_WORDS),
        ["The template has no placeholders; every zz is the same."]
    );
}
