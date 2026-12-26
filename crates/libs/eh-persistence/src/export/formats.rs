//! Tests of the txt, csv, and json files an event is written to with the
//! EventHub layout.

mod tests {
    use crate::export::EhLayout;
    use crate::export::render::{METADATA_HEADER, MetadataRow, format_full_message};
    use crate::store::schema::test_messages::message;
    use common_capture_store::export::{ExportFormat, write_record_file};
    use eh_core::models::CapturedMessage;
    use rstest::rstest;
    use std::collections::BTreeMap;
    use std::path::Path;

    /// How a message is laid out in its file.
    #[derive(Clone, Copy, Debug)]
    struct Layout<'a> {
        format: ExportFormat,
        include_metadata: bool,
        condense: bool,
        entity_path: &'a str,
    }

    fn write_message(
        path: &Path,
        message: &CapturedMessage,
        layout: Layout<'_>,
    ) -> anyhow::Result<()> {
        write_record_file(
            path,
            message,
            &EhLayout {
                entity_path: layout.entity_path.to_owned(),
            },
            layout.format,
            layout.include_metadata,
            layout.condense,
        )
    }

    fn layout(format: ExportFormat, include_metadata: bool, condense: bool) -> Layout<'static> {
        Layout {
            format,
            include_metadata,
            condense,
            entity_path: "orders",
        }
    }

    fn write_all(path: &Path, messages: &[CapturedMessage], layout: Layout<'_>) {
        for message in messages {
            write_message(path, message, layout).unwrap();
        }
    }

    fn two_messages() -> Vec<CapturedMessage> {
        vec![
            message("0", 1, "first, \"quoted\""),
            message("1", 2, "second"),
        ]
    }

    #[test]
    fn txt_with_metadata_is_the_details_block() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("one.txt");
        let source = message("0", 1, "body");

        write_message(&path, &source, layout(ExportFormat::Txt, true, false)).unwrap();

        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            format_full_message(&source)
        );
    }

    #[rstest]
    #[case::metadata(true, "\n\n")]
    #[case::content_only(false, "\n")]
    fn condensed_txt_appends_with_a_separator(
        #[case] include_metadata: bool,
        #[case] separator: &str,
    ) {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("month").join("messages.txt");
        let messages = two_messages();

        write_all(
            &path,
            &messages,
            layout(ExportFormat::Txt, include_metadata, true),
        );

        let render = |message: &CapturedMessage| {
            if include_metadata {
                format_full_message(message)
            } else {
                message.body.clone()
            }
        };
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            format!(
                "{}{separator}{}",
                render(&messages[0]),
                render(&messages[1])
            )
        );
    }

    #[test]
    fn individual_txt_replaces_an_existing_file() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("one.txt");
        std::fs::write(&path, "old content").unwrap();

        write_message(
            &path,
            &message("0", 1, "new"),
            layout(ExportFormat::Txt, false, false),
        )
        .unwrap();

        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
    }

    #[test]
    fn condensed_csv_with_metadata_matches_the_golden_bytes() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("messages.csv");

        write_all(
            &path,
            &two_messages(),
            layout(ExportFormat::Csv, true, true),
        );

        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "entity_path,partition_id,event_id,timestamp,content_type,correlation_id,properties,\
             message_content\n\
             orders,0,1,2026-07-02T12:30:01.000000000Z,,,{},\"first, \"\"quoted\"\"\"\n\
             orders,1,2,2026-07-02T12:30:02.000000000Z,,,{},second\n"
        );
    }

    fn with_event_metadata(mut message: CapturedMessage) -> CapturedMessage {
        message.content_type = Some("application/json".to_owned());
        message.correlation_id = Some("run-17".to_owned());
        message.properties = BTreeMap::from([
            ("source".to_owned(), "checkout".to_owned()),
            (
                "note".to_owned(),
                "a comma, a \"quote\"\nand a second line".to_owned(),
            ),
        ]);
        message
    }

    #[test]
    fn csv_with_metadata_round_trips_the_event_metadata_through_a_csv_parser() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("messages.csv");
        let source = with_event_metadata(message("0", 1, "body"));

        write_message(&path, &source, layout(ExportFormat::Csv, true, true)).unwrap();

        let mut reader = csv::Reader::from_path(&path).unwrap();
        let header = reader.headers().unwrap().clone();
        let record = reader.records().next().unwrap().unwrap();
        let cell = |name: &str| {
            let index = header.iter().position(|column| column == name).unwrap();
            record.get(index).unwrap().to_owned()
        };
        let properties: BTreeMap<String, String> =
            serde_json::from_str(&cell("properties")).unwrap();
        assert_eq!(header.iter().collect::<Vec<_>>(), METADATA_HEADER);
        assert_eq!(cell("content_type"), "application/json");
        assert_eq!(cell("correlation_id"), "run-17");
        assert_eq!(properties, source.properties);
        assert_eq!(cell("message_content"), "body");
    }

    #[test]
    fn json_with_metadata_round_trips_the_event_metadata_through_a_json_parser() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("one.json");
        let source = with_event_metadata(message("0", 1, "body"));

        write_message(&path, &source, layout(ExportFormat::Json, true, false)).unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
        let properties: BTreeMap<String, String> =
            serde_json::from_value(parsed["properties"].clone()).unwrap();
        assert_eq!(parsed["content_type"], "application/json");
        assert_eq!(parsed["correlation_id"], "run-17");
        assert_eq!(properties, source.properties);
        assert!(
            text.find("\"properties\"").unwrap() < text.find("\"message_content\"").unwrap(),
            "{text}"
        );
    }

    #[test]
    fn a_condensed_csv_with_the_five_column_header_is_refused_and_left_alone() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("messages.csv");
        std::fs::write(
            &path,
            "entity_path,partition_id,event_id,timestamp,message_content\n\
             orders,0,1,2026-07-02T12:30:01.000000000Z,first\n",
        )
        .unwrap();
        let before = std::fs::read(&path).unwrap();

        let error = write_message(
            &path,
            &message("0", 2, "y"),
            layout(ExportFormat::Csv, true, true),
        )
        .unwrap_err();

        assert!(
            format!("{error:#}").contains("different CSV header"),
            "{error:#}"
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn a_condensed_csv_with_the_other_layout_is_refused_and_left_alone() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("messages.csv");
        write_message(
            &path,
            &message("0", 1, "x"),
            layout(ExportFormat::Csv, false, true),
        )
        .unwrap();
        let before = std::fs::read(&path).unwrap();

        let error = write_message(
            &path,
            &message("0", 2, "y"),
            layout(ExportFormat::Csv, true, true),
        )
        .unwrap_err();

        assert!(
            format!("{error:#}").contains("different CSV header"),
            "{error:#}"
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn individual_json_with_metadata_matches_the_golden_bytes() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("one.json");

        write_message(
            &path,
            &message("0", 7, "body"),
            layout(ExportFormat::Json, true, false),
        )
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "{\n  \"entity_path\": \"orders\",\n  \"partition_id\": \"0\",\n  \"event_id\": \"7\",\n  \
             \"timestamp\": \"2026-07-02T12:30:07.000000000Z\",\n  \"content_type\": null,\n  \
             \"correlation_id\": null,\n  \"properties\": {},\n  \"message_content\": \"body\"\n}"
        );
    }

    #[rstest]
    #[case::one(1)]
    #[case::two(2)]
    #[case::three(3)]
    fn condensed_json_equals_the_pretty_array(#[case] count: i64) {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("messages.json");
        let messages: Vec<CapturedMessage> = (1..=count)
            .map(|sequence| message("0", sequence, "x"))
            .collect();

        write_all(&path, &messages, layout(ExportFormat::Json, true, true));

        let rows: Vec<MetadataRow<'_>> = messages
            .iter()
            .map(|message| MetadataRow::new(message, "orders"))
            .collect();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            serde_json::to_string_pretty(&rows).unwrap()
        );
    }
}
