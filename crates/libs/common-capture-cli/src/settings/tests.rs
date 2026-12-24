use super::*;
use crate::args::FormatArg;
use crate::test_fixtures::TestStorage;
use chrono::{DateTime, TimeZone, Utc};
use common_capture::filters::TimeWindow;
use common_capture_store::export::{DiskWriteMode, ExportFormat};
use common_capture_store::paths::DataPaths;
use std::path::PathBuf;

const OUTSIDE_EXPORT_FOLDER: &str = "config.json names an export folder outside this folder";

fn here() -> ConfigHome {
    ConfigHome::CurrentFolder(PathBuf::from("."))
}

fn recalled_storage() -> TestStorage {
    let mut storage = TestStorage {
        base_data_folder: "recalled-data".to_owned(),
        ..TestStorage::default()
    };
    storage.disk_write.mode = DiskWriteMode::AtEnd;
    storage.disk_write.received_msg_path = "recalled-inbound".to_owned();
    storage.export.format = ExportFormat::Csv;
    storage.export.include_metadata = false;
    storage.export.export_folder = "recalled-exports".to_owned();
    storage
}

fn at(hour: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 7, 2, hour, 0, 0).unwrap()
}

/// An export job from no flag at all.
fn export_job_without_flags(
    recalled: Option<&TestStorage>,
    config_source: ConfigSource,
) -> Result<ExportJob> {
    export_job(
        None,
        ExportFlags::default(),
        &TextFilterArgs::default(),
        &TimeFilterArgs::default(),
        recalled,
        here(),
        config_source,
    )
}

#[test]
fn export_takes_recalled_export_settings_and_its_own_filters_only() {
    let recalled = recalled_storage();

    let job = export_job_without_flags(Some(&recalled), ConfigSource::Loaded).unwrap();

    assert_eq!(job.export, recalled.export);
    assert_eq!(job.paths, DataPaths::new("recalled-data"));
    assert_eq!(job.filters, CaptureFilters::default());
}

#[test]
fn export_flags_beat_the_recalled_export_settings() {
    let recalled = recalled_storage();
    let flags = ExportFlags {
        format: Some(FormatArg::Json),
        export_folder: Some("flag-exports".to_owned()),
        condense_output: true,
        include_metadata: Some(true),
        use_local_time: true,
        ignore_export_log: true,
    };
    let text = TextFilterArgs {
        dump_filter: None,
        filter_regex: Some(TextFilter::regex("order-\\d+").unwrap()),
    };
    let time = TimeFilterArgs {
        between: Some(TimeWindow {
            start: at(1),
            end: at(2),
        }),
        ..TimeFilterArgs::default()
    };

    let job = export_job(
        Some("flag-data".to_owned()),
        flags,
        &text,
        &time,
        Some(&recalled),
        here(),
        ConfigSource::Loaded,
    )
    .unwrap();

    assert_eq!(job.paths, DataPaths::new("flag-data"));
    assert_eq!(
        job.export,
        ExportSettings {
            format: ExportFormat::Json,
            include_metadata: true,
            condense_output: true,
            use_local_time: true,
            export_folder: "flag-exports".to_owned(),
            skip_already_exported: false,
        }
    );
    assert_eq!(
        job.filters.time,
        Some(TimeFilter::Between {
            start: at(1),
            end: at(2)
        })
    );
    assert_eq!(
        job.filters.text,
        Some(TextFilter::regex("order-\\d+").unwrap())
    );
}

#[test]
fn export_defaults_apply_without_config() {
    let job = export_job_without_flags(None, ConfigSource::Missing).unwrap();

    assert_eq!(job.export, ExportSettings::default());
    assert_eq!(job.paths, DataPaths::new(".eh-data"));
}

#[test]
fn a_recalled_export_folder_outside_the_current_folder_is_refused_for_export() {
    let mut recalled = recalled_storage();
    recalled.export.export_folder = "/elsewhere/exports".to_owned();

    let error = export_job_without_flags(Some(&recalled), ConfigSource::Loaded).unwrap_err();

    assert_eq!(
        error.to_string(),
        format!(
            "{OUTSIDE_EXPORT_FOLDER} ('/elsewhere/exports'). Pass --export-folder FOLDER to \
             choose one for this run, or keep the setup in a profile (--profile NAME)."
        )
    );
}

#[test]
fn parse_regex_rejects_an_invalid_pattern() {
    let error = parse_regex("(unclosed").unwrap_err();

    assert!(error.contains("Invalid text filter regex"), "{error}");
}
