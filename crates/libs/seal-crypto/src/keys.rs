//! Identity and recipient handling: generation, the standard age identity
//! file (save and load), and recipient parsing from literals and files.
//! Only [`write_identity`] turns a secret key into text, and it writes that
//! text straight from its `SecretString`. [`load_identities`] reads an
//! identity file into plain buffers (the bytes and the decoded text), which
//! are freed but not wiped.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::str::FromStr;

pub use age::pq::Identity;
pub use age::pq::Recipient;
use age::secrecy::{ExposeSecret, SecretString};
use anyhow::{Context, anyhow, bail};
use common_file_utils::permissions::{create_dir_all_owner_only, open_owner_only};

use crate::errors::{
    MSG_NO_RECIPIENTS, MSG_NOT_TEXT, identity_exists, identity_file_malformed,
    identity_file_unreadable, invalid_recipient_in_file, invalid_recipient_literal,
    recipient_file_unreadable,
};

/// Generates a fresh hybrid post-quantum identity (ML-KEM-768 plus X25519).
/// Thin passthrough over the age crate so consumers never import `age`
/// directly.
pub fn generate_identity() -> Identity {
    Identity::generate()
}

/// The identity's public key in its `age1pq1...` string form.
pub fn public_key_of(identity: &Identity) -> String {
    identity.to_public().to_string()
}

/// Writes `identity` as a standard age identity file: a `# created:` RFC3339
/// timestamp, the `# public key:` line, then the secret key. On Unix the file
/// is owner-only (0o600) and any created parent directory 0o700; on Windows
/// both inherit the parent's ACL. With `overwrite` false an existing file is
/// an error naming the path, and nothing is written.
pub fn save_identity_file(identity: &Identity, path: &Path, overwrite: bool) -> anyhow::Result<()> {
    if !overwrite {
        if create_identity_file(identity, path)? {
            return Ok(());
        }
        bail!(identity_exists(path));
    }

    create_parent(path)?;
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    let file = open_owner_only(&mut options, path).map_err(|error| open_failed(error, path))?;
    write_identity_to(identity, file, path)
}

/// [`save_identity_file`] that never replaces a file: `Ok(true)` when it
/// created `path` and wrote `identity` to it, `Ok(false)` when `path` already
/// existed, in which case nothing is written. The open itself refuses an
/// existing file, so there is no window between a check and the write.
///
/// # Errors
/// When the parent folder cannot be created, or the file cannot be created or
/// written for any reason other than already existing.
pub fn create_identity_file(identity: &Identity, path: &Path) -> anyhow::Result<bool> {
    create_parent(path)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    let file = match open_owner_only(&mut options, path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => return Ok(false),
        Err(error) => return Err(open_failed(error, path)),
    };
    write_identity_to(identity, file, path)?;
    Ok(true)
}

/// Creates `path`'s parent folder, owner-only, when it is missing.
fn create_parent(path: &Path) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        create_dir_all_owner_only(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    Ok(())
}

fn open_failed(error: io::Error, path: &Path) -> anyhow::Error {
    anyhow::Error::new(error).context(format!("failed to create {}", path.display()))
}

fn write_identity_to(identity: &Identity, mut file: fs::File, path: &Path) -> anyhow::Result<()> {
    write_identity(identity, &mut file)
        .with_context(|| format!("failed to write {}", path.display()))
}

/// Writes `identity` in the standard age identity-file form (a `# created:`
/// RFC3339 timestamp, the `# public key:` line, then the secret key) to any
/// writer. [`save_identity_file`] routes the file form through here; the CLI's
/// keygen-to-stdout path is the other consumer. Only the file form gets
/// permission handling, so a caller pointing this at a file should use
/// [`save_identity_file`] instead.
///
/// # Errors
/// Fails with the underlying I/O error when a write fails.
pub fn write_identity(identity: &Identity, out: &mut impl io::Write) -> anyhow::Result<()> {
    let created = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let public_key = identity.to_public().to_string();

    write_identity_lines(out, &created, &public_key, &identity.to_string())?;
    Ok(())
}

/// Writes the three identity-file lines. The secret is written straight from
/// its `SecretString`; no intermediate `String` ever holds it.
fn write_identity_lines(
    out: &mut impl io::Write,
    created: &str,
    public_key: &str,
    secret_key: &SecretString,
) -> io::Result<()> {
    writeln!(out, "# created: {created}")?;
    writeln!(out, "# public key: {public_key}")?;
    writeln!(out, "{}", secret_key.expose_secret())
}

/// Reads a text file: UTF-16 when it starts with a UTF-16 byte order mark,
/// UTF-8 otherwise. The byte order mark is not part of the result. Windows
/// PowerShell 5.1 writes UTF-16 for `>`, and some editors put a mark in front
/// of UTF-8.
///
/// # Errors
/// When the file cannot be read, or its bytes are not text in that encoding;
/// the error never holds any of the content.
fn read_text(path: &Path) -> anyhow::Result<String> {
    let bytes = fs::read(path)?;
    let text = match bytes.as_slice() {
        [0xFF, 0xFE, units @ ..] => decode_utf16(units, u16::from_le_bytes),
        [0xFE, 0xFF, units @ ..] => decode_utf16(units, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, text @ ..] => str::from_utf8(text).ok().map(str::to_owned),
        text => str::from_utf8(text).ok().map(str::to_owned),
    };
    text.context(MSG_NOT_TEXT)
}

/// `bytes` as UTF-16 text; `None` when a unit is cut in half or a surrogate
/// has no partner.
fn decode_utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> Option<String> {
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    char::decode_utf16(pairs.iter().map(|pair| unit(*pair)))
        .collect::<Result<String, _>>()
        .ok()
}

/// Parses each file as an age identity file: blank lines and `#` comments are
/// ignored, every remaining line must parse as an identity. A malformed line
/// is reported by file and 1-based line number only, never by content.
pub fn load_identities(paths: &[PathBuf]) -> anyhow::Result<Vec<Identity>> {
    let mut identities = Vec::new();

    for path in paths {
        let content = read_text(path).with_context(|| identity_file_unreadable(path))?;

        for (line_no, line) in content.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let identity = Identity::from_str(line)
                .map_err(|_| anyhow!(identity_file_malformed(path, line_no + 1)))?;
            identities.push(identity);
        }
    }

    Ok(identities)
}

/// Parses recipients from `age1pq1...` literals and/or files with one recipient
/// per line (blank lines and `#` comments ignored), literals first. A
/// literal that fails to parse is reported by argument position, a file line
/// by path and 1-based line number. An empty combined result is an error
/// carrying the no-recipients guidance, never an empty vec.
pub fn parse_recipients(literals: &[String], files: &[PathBuf]) -> anyhow::Result<Vec<Recipient>> {
    let mut recipients = Vec::new();

    for (i, lit) in literals.iter().enumerate() {
        let r = Recipient::from_str(lit).map_err(|_| anyhow!(invalid_recipient_literal(i)))?;
        recipients.push(r);
    }

    for path in files {
        let content = read_text(path).with_context(|| recipient_file_unreadable(path))?;

        for (line_no, line) in content.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let r = Recipient::from_str(line)
                .map_err(|_| anyhow!(invalid_recipient_in_file(path, line_no + 1)))?;
            recipients.push(r);
        }
    }

    if recipients.is_empty() {
        bail!(MSG_NO_RECIPIENTS);
    }

    Ok(recipients)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn rendered(err: &anyhow::Error) -> String {
        format!("{err:#}")
    }

    fn secret_line(identity: &Identity) -> String {
        identity.to_string().expose_secret().to_owned()
    }

    /// `unwrap_err` needs `Vec<Identity>: Debug`, and `Identity` has no Debug
    /// impl (secret hygiene), so the failure is extracted by match instead.
    fn load_identities_err(paths: &[PathBuf]) -> anyhow::Error {
        match load_identities(paths) {
            Ok(_) => panic!("expected load_identities to fail"),
            Err(err) => err,
        }
    }

    #[test]
    fn save_then_load_round_trips_through_nested_directories() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keys").join("nested").join("id.txt");
        let identity = generate_identity();

        save_identity_file(&identity, &path, false).unwrap();
        let loaded = load_identities(&[path]).unwrap();

        assert_eq!(loaded.len(), 1);
        assert_eq!(public_key_of(&loaded[0]), public_key_of(&identity));
    }

    #[test]
    fn write_identity_renders_the_standard_lines_to_any_writer() {
        let identity = generate_identity();
        let mut out: Vec<u8> = Vec::new();

        write_identity(&identity, &mut out).unwrap();

        let content = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = content.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].starts_with("# created: "));
        assert_eq!(
            lines[1],
            format!("# public key: {}", public_key_of(&identity))
        );
        assert_eq!(lines[2], secret_line(&identity));
    }

    #[test]
    fn saved_file_uses_the_standard_age_identity_format() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("id.txt");
        let identity = generate_identity();

        save_identity_file(&identity, &path, false).unwrap();

        let content = fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = content.lines().collect();
        assert_eq!(lines.len(), 3);

        let created = lines[0].strip_prefix("# created: ").unwrap();
        assert!(chrono::DateTime::parse_from_rfc3339(created).is_ok());
        assert_eq!(
            lines[1],
            format!("# public key: {}", public_key_of(&identity))
        );
        assert!(lines[2].starts_with("AGE-SECRET-KEY-PQ-1"));
    }

    #[test]
    fn save_without_overwrite_refuses_an_existing_file_and_keeps_its_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("id.txt");
        let first = generate_identity();
        save_identity_file(&first, &path, false).unwrap();
        let before = fs::read_to_string(&path).unwrap();

        let err = save_identity_file(&generate_identity(), &path, false).unwrap_err();

        assert!(
            rendered(&err).contains("--force"),
            "chain: {}",
            rendered(&err)
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }

    #[test]
    fn create_writes_a_new_identity_file_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("id.txt");
        let identity = generate_identity();

        let created = create_identity_file(&identity, &path).unwrap();

        assert!(created);
        let loaded = load_identities(&[path]).unwrap();
        assert_eq!(public_key_of(&loaded[0]), public_key_of(&identity));
    }

    #[test]
    fn create_onto_an_existing_file_writes_nothing_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("id.txt");
        fs::write(&path, "kept as it was\n").unwrap();

        let created = create_identity_file(&generate_identity(), &path).unwrap();

        assert!(!created);
        assert_eq!(fs::read_to_string(&path).unwrap(), "kept as it was\n");
    }

    #[test]
    fn create_under_a_file_instead_of_a_folder_is_an_error_naming_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("not-a-folder");
        fs::write(&blocker, "file").unwrap();
        let path = blocker.join("id.txt");

        let err = create_identity_file(&generate_identity(), &path).unwrap_err();

        assert!(
            rendered(&err).contains("not-a-folder"),
            "chain: {}",
            rendered(&err)
        );
        assert!(!path.exists());
    }

    #[test]
    fn save_with_overwrite_replaces_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("id.txt");
        save_identity_file(&generate_identity(), &path, false).unwrap();
        let replacement = generate_identity();

        save_identity_file(&replacement, &path, true).unwrap();

        let loaded = load_identities(&[path]).unwrap();
        assert_eq!(public_key_of(&loaded[0]), public_key_of(&replacement));
    }

    #[test]
    fn load_skips_comments_and_blank_lines_across_files() {
        let dir = tempfile::tempdir().unwrap();
        let first = generate_identity();
        let second = generate_identity();
        let path_a = dir.path().join("a.txt");
        let path_b = dir.path().join("b.txt");
        fs::write(
            &path_a,
            format!("# a comment\n\n   \n{}\n", secret_line(&first)),
        )
        .unwrap();
        fs::write(&path_b, format!("{}\n# trailing\n", secret_line(&second))).unwrap();

        let loaded = load_identities(&[path_a, path_b]).unwrap();

        let keys: Vec<String> = loaded.iter().map(public_key_of).collect();
        assert_eq!(keys, [public_key_of(&first), public_key_of(&second)]);
    }

    #[test]
    fn malformed_identity_line_is_reported_by_number_without_its_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("id.txt");
        fs::write(&path, "# comment\n\nAGE-SECRET-KEY-MISTYPED\n").unwrap();

        let err = load_identities_err(std::slice::from_ref(&path));
        let chain = rendered(&err);

        assert!(chain.contains("line 3"), "chain: {chain}");
        assert!(chain.contains(&path.display().to_string()));
        assert!(!chain.contains("MISTYPED"), "chain must not echo the line");
    }

    #[test]
    fn an_x25519_identity_is_refused_by_its_kind_without_its_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("id.txt");
        fs::write(&path, "AGE-SECRET-KEY-1OLDERKIND\n").unwrap();

        let err = load_identities_err(std::slice::from_ref(&path));
        let chain = rendered(&err);

        assert!(
            chain.contains("line 1: not a post-quantum age identity"),
            "{chain}"
        );
        assert!(
            chain.contains("older X25519 identities are refused"),
            "{chain}"
        );
        assert!(!chain.contains("OLDERKIND"), "chain must not echo the line");
    }

    fn utf8(text: &str) -> Vec<u8> {
        text.as_bytes().to_vec()
    }

    fn utf8_with_bom(text: &str) -> Vec<u8> {
        [b"\xEF\xBB\xBF", text.as_bytes()].concat()
    }

    fn utf16_le(text: &str) -> Vec<u8> {
        "\u{FEFF}"
            .encode_utf16()
            .chain(text.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    fn utf16_be(text: &str) -> Vec<u8> {
        "\u{FEFF}"
            .encode_utf16()
            .chain(text.encode_utf16())
            .flat_map(u16::to_be_bytes)
            .collect()
    }

    fn utf16_cut_in_a_character(text: &str) -> Vec<u8> {
        let mut bytes = utf16_le(text);
        bytes.pop();
        bytes
    }

    fn utf16_with_half_a_pair(text: &str) -> Vec<u8> {
        let mut bytes = utf16_le(text);
        bytes.extend(0xD800_u16.to_le_bytes());
        bytes
    }

    fn latin1_with_an_accent(text: &str) -> Vec<u8> {
        [text.as_bytes(), b"# caf\xE9\n"].concat()
    }

    #[rstest]
    #[case::utf8(utf8)]
    #[case::utf8_with_bom(utf8_with_bom)]
    #[case::utf16_le(utf16_le)]
    #[case::utf16_be(utf16_be)]
    fn identity_and_recipient_files_load_in_each_text_encoding(
        #[case] encode: fn(&str) -> Vec<u8>,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let identity = generate_identity();
        let public_key = public_key_of(&identity);
        let key_file = dir.path().join("id.txt");
        let recipients_file = dir.path().join("recipients.txt");
        let identity_text = format!("# équipe\r\n{}\r\n", secret_line(&identity));
        fs::write(&key_file, encode(&identity_text)).unwrap();
        fs::write(&recipients_file, encode(&format!("{public_key}\r\n"))).unwrap();

        let identities = load_identities(&[key_file]).unwrap();
        let recipients = parse_recipients(&[], &[recipients_file]).unwrap();

        assert_eq!(identities.len(), 1);
        assert_eq!(public_key_of(&identities[0]), public_key);
        assert_eq!(recipients.len(), 1);
        assert_eq!(recipients[0].to_string(), public_key);
    }

    #[rstest]
    #[case::odd_length_utf16(utf16_cut_in_a_character)]
    #[case::unpaired_surrogate(utf16_with_half_a_pair)]
    #[case::not_utf8_and_no_bom(latin1_with_an_accent)]
    fn a_key_file_in_no_known_text_encoding_is_refused_by_path_only(
        #[case] encode: fn(&str) -> Vec<u8>,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let identity = generate_identity();
        let key_file = dir.path().join("id.txt");
        let recipients_file = dir.path().join("recipients.txt");
        fs::write(&key_file, encode(&format!("{}\n", secret_line(&identity)))).unwrap();
        fs::write(
            &recipients_file,
            encode(&format!("{}\n", public_key_of(&identity))),
        )
        .unwrap();

        let from_identity = rendered(&load_identities_err(std::slice::from_ref(&key_file)));
        let from_recipients =
            rendered(&parse_recipients(&[], std::slice::from_ref(&recipients_file)).unwrap_err());

        for (chain, path) in [
            (&from_identity, &key_file),
            (&from_recipients, &recipients_file),
        ] {
            assert!(chain.contains(&path.display().to_string()), "{chain}");
            assert!(chain.contains("not UTF-8 or UTF-16 text"), "{chain}");
        }
        assert!(!format!("{from_identity:?}").contains("AGE-SECRET-KEY"));
    }

    #[test]
    fn unreadable_identity_file_reports_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("absent.txt");

        let err = load_identities_err(std::slice::from_ref(&path));
        let chain = rendered(&err);

        assert!(chain.contains("could not read identity file"));
        assert!(chain.contains(&path.display().to_string()));
    }

    #[test]
    fn recipients_merge_literals_first_then_file_lines() {
        let dir = tempfile::tempdir().unwrap();
        let ids: Vec<Identity> = (0..3).map(|_| generate_identity()).collect();
        let keys: Vec<String> = ids.iter().map(public_key_of).collect();
        let file = dir.path().join("recipients.txt");
        fs::write(&file, format!("# team\n{}\n\n{}\n", keys[1], keys[2])).unwrap();

        let parsed = parse_recipients(&keys[..1], &[file]).unwrap();

        let parsed_keys: Vec<String> = parsed.iter().map(|r| r.to_string()).collect();
        assert_eq!(parsed_keys, keys);
    }

    #[test]
    fn a_bad_literal_is_reported_by_argument_position() {
        let literals = vec![
            public_key_of(&generate_identity()),
            "age1-definitely-not-a-key".to_owned(),
        ];

        let err = parse_recipients(&literals, &[]).unwrap_err();

        assert!(
            rendered(&err).contains("recipient argument 2"),
            "chain: {}",
            rendered(&err)
        );
    }

    #[test]
    fn an_x25519_recipient_is_refused_with_the_kind_of_key_to_use_instead() {
        // The public key of age's own X25519 tests.
        let key = "age1t7rxyev2z3rw82stdlrrepyc39nvn86l5078zqkf5uasdy86jp6svpy7pa";
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("recipients.txt");
        fs::write(&file, format!("{key}\n")).unwrap();

        let from_argument = parse_recipients(&[key.to_owned()], &[]).unwrap_err();
        let from_file = parse_recipients(&[], &[file]).unwrap_err();

        for chain in [rendered(&from_argument), rendered(&from_file)] {
            assert!(
                chain.contains("not a post-quantum age public key"),
                "{chain}"
            );
            assert!(chain.contains("expected an age1pq1... value"), "{chain}");
            assert!(chain.contains("older age1... keys are refused"), "{chain}");
        }
    }

    #[test]
    fn a_bad_recipient_file_line_is_reported_by_path_and_number() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("recipients.txt");
        fs::write(
            &file,
            format!("{}\nnot-a-recipient\n", public_key_of(&generate_identity())),
        )
        .unwrap();

        let err = parse_recipients(&[], std::slice::from_ref(&file)).unwrap_err();
        let chain = rendered(&err);

        assert!(chain.contains("line 2"), "chain: {chain}");
        assert!(chain.contains(&file.display().to_string()));
    }

    #[test]
    fn unreadable_recipient_file_reports_the_path() {
        let file = PathBuf::from("recipients-that-do-not-exist.txt");

        let err = parse_recipients(&[], &[file]).unwrap_err();

        assert!(rendered(&err).contains("could not read recipients file"));
    }

    #[test]
    fn no_recipients_at_all_gets_the_guidance_message() {
        let err = parse_recipients(&[], &[]).unwrap_err();
        assert!(rendered(&err).contains(MSG_NO_RECIPIENTS));
    }

    #[test]
    fn secret_debug_rendering_is_redacted() {
        let identity = generate_identity();
        let secret = identity.to_string();

        assert!(!format!("{secret:?}").contains("AGE-SECRET-KEY"));
        assert!(secret.expose_secret().starts_with("AGE-SECRET-KEY-PQ-1"));
    }

    #[cfg(unix)]
    mod unix_permissions {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        #[test]
        fn saved_identity_file_is_owner_only_and_created_parents_are_private() {
            let root = tempfile::tempdir().unwrap();
            let parent = root.path().join("keys");
            let path = parent.join("id.txt");

            save_identity_file(&generate_identity(), &path, false).unwrap();

            // The open ends in a handle-based set_permissions (fchmod), which
            // umask does not filter, so the file assertion is exact.
            let file_mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(file_mode & 0o777, 0o600, "identity file must be 0o600");

            // mkdir(2) applies `mode & !umask`; assert only that group/other
            // bits are clear.
            let dir_mode = fs::metadata(&parent).unwrap().permissions().mode();
            assert_eq!(dir_mode & 0o077, 0, "created parent must be private");
        }
    }
}
