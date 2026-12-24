use super::*;
use crate::test_record::{TestLayout, archive_with, record};

#[tokio::test]
async fn export_names_files_with_the_layouts_stem() {
    let (root, archive) = archive_with(&[record("s", 7, "body")]).await;
    let options = ExportOptions {
        format: ExportFormat::Txt,
        include_metadata: false,
        condense_output: false,
        use_local_time: false,
        export_folder: root.path().join("out"),
        skip_already_exported: false,
    };

    let outcome = archive
        .export(
            &SearchQuery::default(),
            &|_| true,
            &options,
            &TestLayout,
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();

    let file = root
        .path()
        .join("out")
        .join("2026-07")
        .join("02")
        .join("2026-07-02-T-12-30-07-000000000-7.txt");
    assert_eq!(outcome.exported, 1);
    assert_eq!(std::fs::read_to_string(file).unwrap(), "body");
}
