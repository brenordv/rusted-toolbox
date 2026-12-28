//! Merging the shared flags with the recalled storage settings, checking
//! folder settings, and turning the filter flags into filters. Everything
//! here is pure.

use crate::args::{DiskArgs, ExportFlags, TextFilterArgs, TimeFilterArgs};
use crate::export::ExportJob;
use crate::outcome::ConfigSource;
use crate::render::display;
use anyhow::{Context, Result, bail};
use common_capture::filters::{CaptureFilters, TextFilter, TimeFilter};
use common_capture_store::config_file::{ExportSettings, StorageSettings};
use common_capture_store::workspace::ConfigHome;

/// The error for a `--dump-filter` that holds no keyword.
pub const NO_KEYWORD: &str =
    "--dump-filter needs at least one keyword, as in --dump-filter error,timeout";

/// A folder setting of `config.json`: what messages call it, and the flag
/// that sets it for one run.
#[derive(Clone, Copy, Debug)]
pub struct FolderSetting {
    pub name: &'static str,
    pub flag: &'static str,
}

pub const DATA_FOLDER: FolderSetting = FolderSetting {
    name: "a data folder",
    flag: "-b",
};
pub const EXPORT_FOLDER: FolderSetting = FolderSetting {
    name: "an export folder",
    flag: "--export-folder",
};

/// Checks one folder setting from its text alone, so no folder is touched.
/// A folder `typed` on this run is used as given. Without one, the `recalled`
/// folder must be one `home` uses
/// ([`ConfigHome::uses_recalled_folder`]): a `config.json` in the current
/// folder can come with a cloned repository, and may only name folders
/// inside that folder.
///
/// # Errors
/// Fails for a recalled folder `home` does not use, and for a typed one that
/// `save_config` would write into a `config.json` whose home would not use
/// it on the next run.
pub fn check_folder(
    setting: &FolderSetting,
    typed: Option<&str>,
    recalled: Option<&str>,
    home: &ConfigHome,
    save_config: bool,
) -> Result<()> {
    match (typed, recalled) {
        (Some(folder), _) if save_config && !home.uses_recalled_folder(folder) => bail!(
            "--save-config cannot save {} outside this folder ('{}'): a config.json here is \
             recalled only with folders inside it. Keep the setup in a profile (--profile NAME).",
            setting.name,
            display(folder)
        ),
        (None, Some(folder)) if !home.uses_recalled_folder(folder) => bail!(
            "config.json names {} outside this folder ('{}'). Pass {} FOLDER to choose one for \
             this run, or keep the setup in a profile (--profile NAME).",
            setting.name,
            display(folder),
            setting.flag
        ),
        (Some(_), _) | (None, Some(_) | None) => Ok(()),
    }
}

/// Builds an export run from the flags and the recalled storage settings;
/// a flag wins over a recalled setting. Filters come from the flags only: the
/// recalled capture filters describe what a capture shows, not what to export.
///
/// # Errors
/// Fails when the current folder's `config.json` names a data folder or an
/// export folder outside that folder and no flag replaces it, or when
/// `--dump-filter` holds no keyword.
pub fn export_job<S: StorageSettings>(
    base_data_folder: Option<String>,
    flags: ExportFlags,
    text: &TextFilterArgs,
    time: &TimeFilterArgs,
    recalled: Option<&S>,
    home: ConfigHome,
    config_source: ConfigSource,
) -> Result<ExportJob> {
    check_folder(
        &DATA_FOLDER,
        base_data_folder.as_deref(),
        recalled.map(S::base_data_folder),
        &home,
        false,
    )?;
    check_folder(
        &EXPORT_FOLDER,
        flags.export_folder.as_deref(),
        recalled.map(|storage| storage.export().export_folder.as_str()),
        &home,
        false,
    )?;
    let storage = recalled.cloned().unwrap_or_default();
    let defaults = storage.export().clone();
    let export = ExportSettings {
        format: flags.format.map_or(defaults.format, Into::into),
        include_metadata: flags.include_metadata.unwrap_or(defaults.include_metadata),
        condense_output: flags.condense_output || defaults.condense_output,
        use_local_time: flags.use_local_time || defaults.use_local_time,
        export_folder: flags.export_folder.unwrap_or(defaults.export_folder),
        skip_already_exported: !flags.ignore_export_log && defaults.skip_already_exported,
    };

    let base_data_folder =
        base_data_folder.unwrap_or_else(|| storage.base_data_folder().to_owned());

    Ok(ExportJob {
        paths: home.data_paths(&base_data_folder),
        home,
        export,
        filters: CaptureFilters {
            time: time_filter(time),
            text: text_filter(text)?,
        },
        config_source,
    })
}

/// The storage settings of a capture run: `-b` and the disk flags over the
/// recalled settings, or over the tool's defaults when nothing was recalled.
pub fn merge_disk_storage<S: StorageSettings>(
    base_data_folder: Option<&str>,
    disk: &DiskArgs,
    recalled: Option<&S>,
) -> S {
    let mut storage = recalled.cloned().unwrap_or_default();
    if let Some(folder) = base_data_folder {
        *storage.base_data_folder_mut() = folder.to_owned();
    }
    let disk_write = storage.disk_write_mut();
    if let Some(mode) = disk.disk_mode {
        disk_write.mode = mode.into();
    }
    if let Some(path) = &disk.received_msg_path {
        disk_write.received_msg_path = path.clone();
    }
    disk_write.content_only = disk.dump_content_only || disk_write.content_only;
    storage
}

/// The time filter the flags name.
pub fn time_filter(args: &TimeFilterArgs) -> Option<TimeFilter> {
    let TimeFilterArgs {
        older_than,
        older_or_equal,
        newer_than,
        newer_or_equal,
        during,
        between,
    } = args;

    older_than
        .map(TimeFilter::OlderThan)
        .or(older_or_equal.map(TimeFilter::OlderOrEqual))
        .or(newer_than.map(TimeFilter::NewerThan))
        .or(newer_or_equal.map(TimeFilter::NewerOrEqual))
        .or(during.map(TimeFilter::During))
        .or(between.map(TimeFilter::from))
}

/// The text filter the flags name: `--filter-regex` as compiled, or
/// `--dump-filter` through [`TextFilter::keywords`].
///
/// # Errors
/// Fails when `--dump-filter` holds no keyword.
pub fn text_filter(args: &TextFilterArgs) -> Result<Option<TextFilter>> {
    if let Some(regex) = &args.filter_regex {
        return Ok(Some(regex.clone()));
    }
    args.dump_filter
        .as_ref()
        .map(|values| TextFilter::keywords(values.iter().map(String::as_str)).context(NO_KEYWORD))
        .transpose()
}

/// Compiles a `--filter-regex` pattern.
///
/// # Errors
/// Fails with the compile error's text when the pattern is not a valid regex.
pub fn parse_regex(value: &str) -> Result<TextFilter, String> {
    TextFilter::regex(value).map_err(|error| format!("{error:#}"))
}

#[cfg(test)]
mod tests;
