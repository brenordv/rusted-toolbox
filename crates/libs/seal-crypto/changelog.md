# Changelog

## Unreleased
- The errors for a key that does not parse name the kind of key to use, and say that the older X25519
  kind is refused. The error for a recipient also shows the expected `age1pq1...` form.
- The readme and the comments describe the post-quantum keys. They still described X25519 keys.
- `keys::load_identities` and `keys::parse_recipients` read files in UTF-8 with a byte order mark and
  in UTF-16 with one. The error for a file in another encoding names the path and no content.

## 2.0.0
- Built on `age` 0.13.0, with age's hybrid post-quantum keys (`age::pq`, ML-KEM-768 plus
  X25519) in place of plain X25519. `keys::generate_identity` makes an `AGE-SECRET-KEY-PQ-1...`
  identity whose public key starts with `age1pq1`, and the re-exported `Identity` and
  `Recipient` are `age::pq`'s.
- Breaking: `keys::load_identities` and `keys::parse_recipients` refuse X25519 keys
  (`AGE-SECRET-KEY-1...`, plain `age1...`), so a file encrypted to an X25519 key by 1.1.0 or
  earlier can't be decrypted through this version.

## 1.1.0
- `keys::create_identity_file(identity, path)` creates an identity file only if none is
  there: `Ok(true)` once written, `Ok(false)` when the file already existed (nothing written),
  and an error for any other failure, so a caller can tell "already exists" from the rest.
  `save_identity_file(.., false)` calls it and keeps its message for an existing file.

## 1.0.0
- Initial release: X25519 identity generation and identity files (atomic
  create guard, owner-only permissions on Unix), recipient parsing from
  literals and files, streaming encrypt/decrypt over the age format (binary
  and ASCII armor, multi-recipient), passphrase-file refusal, the shared
  failure wording table, and the `output_name_for` default naming rule.
- `keys::write_identity` renders the standard identity-file lines to any
  writer; `save_identity_file` routes through it, and the seal CLI's
  keygen-to-stdout path is the other consumer.
- `output_name_for` strips the decrypt `.age` suffix ASCII
  case-insensitively, so `report.pdf.AGE` from a case-folding filesystem
  derives `report.pdf` instead of demanding an explicit output path.