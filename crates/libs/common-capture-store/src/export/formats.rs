//! Writing one record to a txt, csv, or json file, either alone or appended
//! to a condensed file. Every append leaves the file complete for its format,
//! and a failed one leaves the file as it was.

use crate::export::render::{CONTENT_HEADER, ContentRow};
use crate::export::{ExportFormat, ExportLayout};
use anyhow::Context;
use common_capture::record::CaptureRecord;
use common_file_utils::atomic_write::write_via_temp;
use serde::Serialize;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// How a record is laid out in its file.
#[derive(Clone, Copy, Debug)]
struct Shape {
    include_metadata: bool,
    condense: bool,
}

/// Writes `record` to `path` in `format` (creating missing folders): appended
/// when `condense` is set and the file exists, otherwise replacing the file.
/// With `include_metadata` the layout's details block (txt) or metadata row
/// (csv, json) is written; without it, only the body.
///
/// # Errors
/// Fails when a folder or the file cannot be written, when the record cannot
/// be serialized, and when a condensed file to append to has another csv
/// header or does not end in a json array. A condensed file is then as it was,
/// or the error says that its end is damaged.
pub fn write_record_file<R: CaptureRecord, L: ExportLayout<R>>(
    path: &Path,
    record: &R,
    layout: &L,
    format: ExportFormat,
    include_metadata: bool,
    condense: bool,
) -> anyhow::Result<()> {
    let shape = Shape {
        include_metadata,
        condense,
    };
    write_record_with(path, record, layout, format, shape, |file, bytes| {
        file.write_all(bytes)
    })
}

/// [`write_record_file`], where `write` puts the bytes into a condensed file.
fn write_record_with<R: CaptureRecord, L: ExportLayout<R>>(
    path: &Path,
    record: &R,
    layout: &L,
    format: ExportFormat,
    shape: Shape,
    write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
) -> anyhow::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create the folder '{}'", parent.display()))?;
    }
    let append = shape.condense && path.exists();

    match format {
        ExportFormat::Txt => write_txt(path, record, layout, shape, append, write),
        ExportFormat::Csv => write_csv(path, record, layout, shape, append, write),
        ExportFormat::Json if shape.include_metadata => {
            write_json(path, &layout.metadata_row(record), shape, append, write)
        }
        ExportFormat::Json => write_json(
            path,
            &ContentRow {
                message_content: record.body(),
            },
            shape,
            append,
            write,
        ),
    }
    .with_context(|| format!("Failed to export to '{}'", path.display()))
}

fn write_txt<R: CaptureRecord, L: ExportLayout<R>>(
    path: &Path,
    record: &R,
    layout: &L,
    shape: Shape,
    append: bool,
    write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
) -> anyhow::Result<()> {
    let content = if shape.include_metadata {
        layout.details(record)
    } else {
        record.body().to_owned()
    };
    let separator = match (append, shape.include_metadata) {
        (false, _) => "",
        (true, true) => "\n\n",
        (true, false) => "\n",
    };
    write_text(
        path,
        format!("{separator}{content}").as_bytes(),
        shape,
        append,
        write,
    )
}

fn write_csv<R: CaptureRecord, L: ExportLayout<R>>(
    path: &Path,
    record: &R,
    layout: &L,
    shape: Shape,
    append: bool,
    write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
) -> anyhow::Result<()> {
    let header: &[&str] = if shape.include_metadata {
        layout.metadata_header()
    } else {
        &CONTENT_HEADER
    };
    let has_header = append && !is_empty(path)?;
    if has_header {
        check_csv_header(path, header)?;
    }

    let mut writer = csv::Writer::from_writer(Vec::new());
    if !has_header {
        writer
            .write_record(header)
            .context("Failed to write the CSV header")?;
    }
    if shape.include_metadata {
        let row = layout.metadata_row(record);
        writer
            .write_record(layout.csv_fields(&row)?)
            .context("Failed to write the CSV record")?;
    } else {
        writer
            .write_record([record.body()])
            .context("Failed to write the CSV record")?;
    }
    let rows = writer
        .into_inner()
        .context("Failed to finish the CSV record")?;

    write_text(path, &rows, shape, append, write)
}

/// Writes the rendered `bytes` of a txt or csv record: at the end of the
/// condensed file `path` when `append` is set, otherwise as the whole file.
/// `write` puts them into a condensed file.
fn write_text(
    path: &Path,
    bytes: &[u8],
    shape: Shape,
    append: bool,
    write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
) -> anyhow::Result<()> {
    if append {
        let (mut file, length) = open_to_append(path)?;
        return replace_end(&mut file, length, bytes, write);
    }
    if shape.condense {
        return write_first(path, bytes, write);
    }
    std::fs::write(path, bytes).context("Failed to write the file")
}

/// Creates the condensed file `path` with `bytes`, which `write` puts there. A
/// failed write leaves no file.
fn write_first(
    path: &Path,
    bytes: &[u8],
    write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
) -> anyhow::Result<()> {
    write_via_temp(path, |temp| {
        let mut file = File::create(temp).context("Failed to create the file")?;
        write(&mut file, bytes).context("Failed to write the file")
    })
}

/// The file at `path`, open for reading and writing, and its length.
fn open_to_append(path: &Path) -> anyhow::Result<(File, u64)> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .context("Failed to open the file")?;
    let length = file
        .metadata()
        .context("Failed to read the file's metadata")?
        .len();
    Ok((file, length))
}

/// Refuses to append to a csv file whose header is not this layout's, so
/// rows with different columns never mix in one file.
fn check_csv_header(path: &Path, header: &[&str]) -> anyhow::Result<()> {
    let mut first_line = String::new();
    BufReader::new(File::open(path).context("Failed to open the file")?)
        .read_line(&mut first_line)
        .context("Failed to read the CSV header")?;
    let expected = header.join(",");

    if first_line.trim_end_matches(['\r', '\n']) != expected {
        anyhow::bail!(
            "The file has a different CSV header than this export writes ('{expected}'); export \
             to another folder or move the file"
        );
    }
    Ok(())
}

fn is_empty(path: &Path) -> anyhow::Result<bool> {
    Ok(std::fs::metadata(path)
        .context("Failed to read the file's metadata")?
        .len()
        == 0)
}

/// Writes one json row: a pretty object for an individual file, or an element
/// of a pretty array for a condensed one. The condensed file always equals
/// `serde_json::to_string_pretty` of the whole array. `write` puts the bytes
/// into a condensed file.
fn write_json(
    path: &Path,
    row: &impl Serialize,
    shape: Shape,
    append: bool,
    write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
) -> anyhow::Result<()> {
    if !shape.condense {
        let object =
            serde_json::to_string_pretty(row).context("Failed to serialize the message")?;
        return std::fs::write(path, object).context("Failed to write the file");
    }

    let array = serde_json::to_string_pretty(&[row]).context("Failed to serialize the message")?;
    write_condensed_json(path, &array, append, write)
}

/// Writes the one-element `array` to the condensed file `path`: as a new file,
/// or its element appended to the file's array when `append` is set. `write`
/// puts the bytes into the file.
fn write_condensed_json(
    path: &Path,
    array: &str,
    append: bool,
    write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
) -> anyhow::Result<()> {
    if !append {
        return write_first(path, array.as_bytes(), write);
    }
    let element = array
        .strip_prefix("[\n")
        .and_then(|rest| rest.strip_suffix("\n]"))
        .context("The serialized message is not a one-element array")?;
    append_array_element(path, element, write)
}

/// Appends an already indented `element` to the json array in `path`, by
/// rewriting only the array's end. A file that does not end in an array is a
/// failure and stays as it was; an empty or blank file starts a new array.
fn append_array_element(
    path: &Path,
    element: &str,
    write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
) -> anyhow::Result<()> {
    let (mut file, length) = open_to_append(path)?;

    let (keep, separator) = match last_non_whitespace(&mut file, length)? {
        None => (0, "[\n"),
        Some((closing, b']')) => match last_non_whitespace(&mut file, closing)? {
            Some((position, b'[')) => (position + 1, "\n"),
            Some((position, _)) => (position + 1, ",\n"),
            None => anyhow::bail!("The file does not hold a JSON array, so it was left unchanged"),
        },
        Some(_) => {
            anyhow::bail!("The file does not end in a JSON array, so it was left unchanged")
        }
    };
    replace_end(
        &mut file,
        keep,
        format!("{separator}{element}\n]").as_bytes(),
        write,
    )
}

/// Replaces everything after the first `keep` bytes of `file` with `bytes`,
/// which `write` puts there. When that fails, the replaced bytes are put back:
/// they need no new space, so a full disk does not stop it.
fn replace_end(
    file: &mut File,
    keep: u64,
    bytes: &[u8],
    write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
) -> anyhow::Result<()> {
    let mut replaced = Vec::new();
    file.seek(SeekFrom::Start(keep))
        .and_then(|_| file.read_to_end(&mut replaced))
        .and_then(|_| file.seek(SeekFrom::Start(keep)))
        .context("Failed to read the end of the file")?;

    let Err(error) = write(file, bytes).and_then(|()| file.set_len(keep + bytes.len() as u64))
    else {
        return Ok(());
    };
    let error = anyhow::Error::new(error).context("Failed to append to the file");
    let put_back = file
        .seek(SeekFrom::Start(keep))
        .and_then(|_| file.write_all(&replaced))
        .and_then(|()| file.set_len(keep + replaced.len() as u64));
    Err(match put_back {
        Ok(()) => error,
        Err(put_back) => error.context(format!(
            "The end of the file is damaged and could not be put back ({put_back})"
        )),
    })
}

/// The position and value of the last byte before `end` that is not ASCII
/// whitespace, read backwards in chunks.
fn last_non_whitespace(file: &mut File, end: u64) -> anyhow::Result<Option<(u64, u8)>> {
    const CHUNK: u64 = 4096;
    let mut buffer = [0_u8; CHUNK as usize];
    let mut end = end;

    while end > 0 {
        let start = end.saturating_sub(CHUNK);
        let length = usize::try_from(end - start).context("A chunk length overflowed")?;
        let chunk = &mut buffer[..length];
        file.seek(SeekFrom::Start(start))
            .context("Failed to seek in the file")?;
        file.read_exact(chunk).context("Failed to read the file")?;
        if let Some(index) = chunk.iter().rposition(|byte| !byte.is_ascii_whitespace()) {
            return Ok(Some((start + index as u64, chunk[index])));
        }
        end = start;
    }

    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_record::{TestLayout, TestRecord, record};
    use rstest::rstest;

    fn write_message(
        path: &Path,
        record: &TestRecord,
        (format, include_metadata, condense): (ExportFormat, bool, bool),
    ) -> anyhow::Result<()> {
        write_record_file(
            path,
            record,
            &TestLayout,
            format,
            include_metadata,
            condense,
        )
    }

    fn layout(
        format: ExportFormat,
        include_metadata: bool,
        condense: bool,
    ) -> (ExportFormat, bool, bool) {
        (format, include_metadata, condense)
    }

    fn message(source: &str, number: i64, body: &str) -> TestRecord {
        record(source, number, body)
    }

    #[rstest]
    #[case::csv(ExportFormat::Csv, "message_content\nbody\n")]
    #[case::json(ExportFormat::Json, "{\n  \"message_content\": \"body\"\n}")]
    #[case::txt(ExportFormat::Txt, "body")]
    fn an_export_without_metadata_holds_only_the_body(
        #[case] format: ExportFormat,
        #[case] expected: &str,
    ) {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("one");
        let source = message("0", 1, "body");

        write_message(&path, &source, layout(format, false, false)).unwrap();

        assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
    }

    #[test]
    fn content_only_csv_has_one_column() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("one.csv");

        write_message(
            &path,
            &message("0", 1, "only"),
            layout(ExportFormat::Csv, false, false),
        )
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "message_content\nonly\n"
        );
    }

    #[rstest]
    #[case::empty_array("[]")]
    #[case::trailing_newline("[\n  {\n    \"message_content\": \"a\"\n  }\n]\n")]
    #[case::blank("  \n")]
    fn condensed_json_appends_to_odd_but_valid_files(#[case] existing: &str) {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("messages.json");
        std::fs::write(&path, existing).unwrap();

        write_message(
            &path,
            &message("0", 1, "b"),
            layout(ExportFormat::Json, false, true),
        )
        .unwrap();

        let parsed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let contents: Vec<&str> = parsed
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["message_content"].as_str().unwrap())
            .collect();
        assert_eq!(contents.last(), Some(&"b"));
    }

    #[test]
    fn appending_to_an_empty_json_array_matches_the_pretty_array() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("messages.json");
        std::fs::write(&path, "[]").unwrap();

        write_message(
            &path,
            &message("0", 1, "b"),
            layout(ExportFormat::Json, false, true),
        )
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            serde_json::to_string_pretty(&[ContentRow {
                message_content: "b"
            }])
            .unwrap()
        );
    }

    #[rstest]
    #[case::not_an_array("{\"a\": 1}")]
    #[case::only_a_bracket("]")]
    fn a_condensed_json_file_that_is_not_an_array_is_refused_and_left_alone(
        #[case] existing: &str,
    ) {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("messages.json");
        std::fs::write(&path, existing).unwrap();

        let error = write_message(
            &path,
            &message("0", 1, "b"),
            layout(ExportFormat::Json, false, true),
        )
        .unwrap_err();

        assert!(format!("{error:#}").contains("left unchanged"), "{error:#}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), existing);
    }

    /// Writes the first half of `bytes`, then fails as a full disk does.
    fn write_half(file: &mut File, bytes: &[u8]) -> io::Result<()> {
        file.write_all(&bytes[..bytes.len() / 2])?;
        Err(io::Error::from(io::ErrorKind::StorageFull))
    }

    #[rstest]
    #[case::an_array("[\n  {\n    \"message_content\": \"a\"\n  }\n]")]
    #[case::an_array_with_a_long_tail(&format!("[\n  1\n]{}\n", " ".repeat(10_000)))]
    #[case::an_empty_array("[]")]
    #[case::a_blank_file("  \n")]
    #[case::an_empty_file("")]
    fn a_failed_append_leaves_a_condensed_json_file_as_it_was(#[case] existing: &str) {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("messages.json");
        std::fs::write(&path, existing).unwrap();
        let array = serde_json::to_string_pretty(&["b".repeat(20_000)]).unwrap();

        let error = write_condensed_json(&path, &array, true, write_half).unwrap_err();
        let after_the_failure = std::fs::read_to_string(&path).unwrap();
        write_message(
            &path,
            &message("0", 1, "c"),
            layout(ExportFormat::Json, false, true),
        )
        .unwrap();

        let source = error.downcast_ref::<io::Error>().unwrap();
        assert_eq!(source.kind(), io::ErrorKind::StorageFull);
        assert_eq!(after_the_failure, existing);
        let parsed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let last = parsed.as_array().unwrap().last().unwrap();
        assert_eq!(last["message_content"], "c");
    }

    #[test]
    fn an_end_that_cannot_be_put_back_is_named_beside_the_first_failure() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("messages.json");
        std::fs::write(&path, "[\n  1\n]").unwrap();

        let error = write_condensed_json(&path, "[\n  2\n]", true, |file, _| {
            *file = File::open(&path)?;
            Err(io::Error::from(io::ErrorKind::StorageFull))
        })
        .unwrap_err();

        assert!(
            error
                .to_string()
                .contains("The end of the file is damaged and could not be put back"),
            "{error:#}"
        );
        let source = error.downcast_ref::<io::Error>().unwrap();
        assert_eq!(source.kind(), io::ErrorKind::StorageFull);
    }

    #[test]
    fn a_failed_first_write_leaves_no_condensed_json_file() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("messages.json");

        let result = write_condensed_json(&path, "[\n  1\n]", false, write_half);

        assert!(result.is_err());
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
    }

    /// Writes a message with a long body to a condensed file and fails halfway.
    fn write_message_halfway(
        path: &Path,
        format: ExportFormat,
        include_metadata: bool,
    ) -> anyhow::Error {
        let shape = Shape {
            include_metadata,
            condense: true,
        };
        write_record_with(
            path,
            &message("s", 1, &"b".repeat(20_000)),
            &TestLayout,
            format,
            shape,
            write_half,
        )
        .unwrap_err()
    }

    #[rstest]
    #[case::csv(ExportFormat::Csv, true, "source,body\ns,a\n", "s,c\n")]
    #[case::csv_body_only(ExportFormat::Csv, false, "message_content\na\n", "c\n")]
    #[case::an_empty_csv(ExportFormat::Csv, true, "", "source,body\ns,c\n")]
    #[case::txt(ExportFormat::Txt, true, "details:a", "\n\ndetails:c")]
    #[case::txt_body_only(ExportFormat::Txt, false, "a", "\nc")]
    #[case::an_empty_txt(ExportFormat::Txt, false, "", "\nc")]
    fn a_failed_append_leaves_a_condensed_txt_or_csv_file_as_it_was(
        #[case] format: ExportFormat,
        #[case] include_metadata: bool,
        #[case] existing: &str,
        #[case] next_append: &str,
    ) {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("messages");
        std::fs::write(&path, existing).unwrap();

        let error = write_message_halfway(&path, format, include_metadata);
        let after_the_failure = std::fs::read_to_string(&path).unwrap();
        write_message(
            &path,
            &message("s", 2, "c"),
            layout(format, include_metadata, true),
        )
        .unwrap();

        let source = error.downcast_ref::<io::Error>().unwrap();
        assert_eq!(source.kind(), io::ErrorKind::StorageFull);
        assert_eq!(after_the_failure, existing);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            format!("{existing}{next_append}")
        );
    }

    #[rstest]
    fn a_failed_first_write_leaves_no_condensed_file(
        #[values(ExportFormat::Txt, ExportFormat::Csv, ExportFormat::Json)] format: ExportFormat,
    ) {
        let root = tempfile::tempdir().unwrap();

        write_message_halfway(&root.path().join("messages"), format, true);

        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
    }

    #[rstest]
    #[case::csv(ExportFormat::Csv, true, "source,body\ns,a\ns,\"b,\"\"\"\n")]
    #[case::csv_body_only(ExportFormat::Csv, false, "message_content\na\n\"b,\"\"\"\n")]
    #[case::txt(ExportFormat::Txt, true, "details:a\n\ndetails:b,\"")]
    #[case::txt_body_only(ExportFormat::Txt, false, "a\nb,\"")]
    fn a_condensed_txt_or_csv_file_holds_each_message_in_order(
        #[case] format: ExportFormat,
        #[case] include_metadata: bool,
        #[case] expected: &str,
    ) {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("messages");

        for (number, body) in [(1, "a"), (2, "b,\"")] {
            write_message(
                &path,
                &message("s", number, body),
                layout(format, include_metadata, true),
            )
            .unwrap();
        }

        assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_long_whitespace_tail_is_scanned_across_chunks() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("messages.json");
        std::fs::write(&path, format!("[]{}", " ".repeat(10_000))).unwrap();

        write_message(
            &path,
            &message("0", 1, "b"),
            layout(ExportFormat::Json, false, true),
        )
        .unwrap();

        let parsed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(parsed.as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_destination_that_cannot_be_written_names_the_path() {
        let root = tempfile::tempdir().unwrap();
        let blocker = root.path().join("blocker");
        std::fs::write(&blocker, "a file, not a folder").unwrap();
        let path = blocker.join("one.txt");

        let error = write_message(
            &path,
            &message("0", 1, "x"),
            layout(ExportFormat::Txt, true, false),
        )
        .unwrap_err();

        assert!(format!("{error:#}").contains("blocker"), "{error:#}");
    }

    #[test]
    fn a_metadata_export_writes_the_layouts_details_header_and_row() {
        let root = tempfile::tempdir().unwrap();
        let source = message("s", 7, "body");
        let txt = root.path().join("one.txt");
        let csv = root.path().join("one.csv");
        let json = root.path().join("one.json");

        write_message(&txt, &source, layout(ExportFormat::Txt, true, false)).unwrap();
        write_message(&csv, &source, layout(ExportFormat::Csv, true, false)).unwrap();
        write_message(&json, &source, layout(ExportFormat::Json, true, false)).unwrap();

        assert_eq!(std::fs::read_to_string(&txt).unwrap(), "details:body");
        assert_eq!(
            std::fs::read_to_string(&csv).unwrap(),
            "source,body\ns,body\n"
        );
        assert_eq!(
            std::fs::read_to_string(&json).unwrap(),
            "{\n  \"source\": \"s\",\n  \"body\": \"body\"\n}"
        );
    }
}
