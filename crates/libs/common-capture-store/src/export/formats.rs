//! Writing one record to a txt, csv, or json file, either alone or appended
//! to a condensed file. Every append leaves the file complete for its format.

use crate::export::render::{CONTENT_HEADER, ContentRow};
use crate::export::{ExportFormat, ExportLayout};
use anyhow::Context;
use common_capture::record::CaptureRecord;
use serde::Serialize;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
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
/// header or does not end in a json array (the file is left as it was).
pub fn write_record_file<R: CaptureRecord, L: ExportLayout<R>>(
    path: &Path,
    record: &R,
    layout: &L,
    format: ExportFormat,
    include_metadata: bool,
    condense: bool,
) -> anyhow::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create the folder '{}'", parent.display()))?;
    }
    let shape = Shape {
        include_metadata,
        condense,
    };
    let append = condense && path.exists();

    match format {
        ExportFormat::Txt => write_txt(path, record, layout, shape, append),
        ExportFormat::Csv => write_csv(path, record, layout, shape, append),
        ExportFormat::Json if include_metadata => {
            write_json(path, &layout.metadata_row(record), shape, append)
        }
        ExportFormat::Json => write_json(
            path,
            &ContentRow {
                message_content: record.body(),
            },
            shape,
            append,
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
) -> anyhow::Result<()> {
    let content = if shape.include_metadata {
        layout.details(record)
    } else {
        record.body().to_owned()
    };
    if !append {
        return std::fs::write(path, content).context("Failed to write the file");
    }

    let separator = if shape.include_metadata { "\n\n" } else { "\n" };
    let mut file = OpenOptions::new()
        .append(true)
        .open(path)
        .context("Failed to open the file for appending")?;
    file.write_all(format!("{separator}{content}").as_bytes())
        .context("Failed to append to the file")
}

fn write_csv<R: CaptureRecord, L: ExportLayout<R>>(
    path: &Path,
    record: &R,
    layout: &L,
    shape: Shape,
    append: bool,
) -> anyhow::Result<()> {
    let header: &[&str] = if shape.include_metadata {
        layout.metadata_header()
    } else {
        &CONTENT_HEADER
    };
    let append = append && !is_empty(path)?;
    if append {
        check_csv_header(path, header)?;
    }

    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .open(path)
        .context("Failed to open the file")?;
    let mut writer = csv::Writer::from_writer(file);
    if !append {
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

    writer.flush().context("Failed to flush the CSV file")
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
/// `serde_json::to_string_pretty` of the whole array.
fn write_json(path: &Path, row: &impl Serialize, shape: Shape, append: bool) -> anyhow::Result<()> {
    if !shape.condense {
        let object =
            serde_json::to_string_pretty(row).context("Failed to serialize the message")?;
        return std::fs::write(path, object).context("Failed to write the file");
    }

    let array = serde_json::to_string_pretty(&[row]).context("Failed to serialize the message")?;
    if !append {
        return std::fs::write(path, array).context("Failed to write the file");
    }
    let element = array
        .strip_prefix("[\n")
        .and_then(|rest| rest.strip_suffix("\n]"))
        .context("The serialized message is not a one-element array")?;
    append_array_element(path, element)
}

/// Appends an already indented `element` to the json array in `path`, by
/// rewriting only the array's closing bracket. A file that does not end in an
/// array is a failure and stays as it was; an empty or blank file starts a new
/// array.
fn append_array_element(path: &Path, element: &str) -> anyhow::Result<()> {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .context("Failed to open the file")?;
    let length = file
        .metadata()
        .context("Failed to read the file's metadata")?
        .len();

    let Some((closing, last)) = last_non_whitespace(&mut file, length)? else {
        file.set_len(0).context("Failed to reset the blank file")?;
        file.seek(SeekFrom::Start(0))
            .context("Failed to seek to the start")?;
        return file
            .write_all(format!("[\n{element}\n]").as_bytes())
            .context("Failed to write the file");
    };
    if last != b']' {
        anyhow::bail!("The file does not end in a JSON array, so it was left unchanged");
    }
    let (keep, separator) = match last_non_whitespace(&mut file, closing)? {
        Some((position, b'[')) => (position + 1, "\n"),
        Some((position, _)) => (position + 1, ",\n"),
        None => anyhow::bail!("The file does not hold a JSON array, so it was left unchanged"),
    };

    file.set_len(keep)
        .context("Failed to truncate the array's end")?;
    file.seek(SeekFrom::End(0))
        .context("Failed to seek to the end")?;
    file.write_all(format!("{separator}{element}\n]").as_bytes())
        .context("Failed to append to the file")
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
