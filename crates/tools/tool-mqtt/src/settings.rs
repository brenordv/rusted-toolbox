//! Merging the command line with the environment and a profile's `config.json` (flags over
//! the environment over the profile over the defaults) and validating the result. Nothing
//! here connects or opens the secrets file.

use crate::cli_utils::{ConnectionArgs, MQTT_WORDS, MqttExportArgs, PublishArgs, ReadArgs};
use crate::models::{
    DryRun, Environment, MqttCommand, MqttExportRun, PASSWORD_ENV, PublishJob, ReadJob,
};
use anyhow::{Context, Result, anyhow, bail};
use common_capture::filters::CaptureFilters;
use common_capture::pacing::Pacing;
use common_capture_cli::body::{
    BodyFlags, BodySource, compile_template, load_body, template_line, template_notices,
};
use common_capture_cli::dry_run::DryRunJob;
use common_capture_cli::outcome::ConfigSource;
use common_capture_cli::settings::{export_job, merge_disk_storage, text_filter};
use common_capture_store::config_file::StoredSecret;
use common_capture_store::workspace::ConfigHome;
use common_mock_data::template::Template;
use mqtt_core::config::{
    AuthConfig, MqttConfig, PasswordSource, ReadConfig, SensitiveValues, TargetConfig, TlsConfig,
    password_secret_name,
};
use mqtt_core::connection::{
    MAX_PAYLOAD_BYTES, Qos, Topic, TopicFilter, check_host, check_password_pairing, check_username,
};
use mqtt_core::publisher::{PublishBody, PublishPlan};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// The two flags that give `mqtt publish` its message.
pub(crate) const MQTT_BODY_FLAGS: BodyFlags = BodyFlags {
    inline: "--message",
    file: "--message-file",
};

/// The QoS of a publication without `--qos`.
const DEFAULT_PUBLISH_QOS: Qos = Qos::AtLeastOnce;

/// Where a run's settings come from besides its flags.
#[derive(Clone, Copy)]
pub(crate) struct Sources<'a> {
    /// The profile's `config.json`; `None` for a run without a profile and for a new profile.
    pub recalled: Option<&'a MqttConfig>,
    pub environment: &'a Environment,
    /// Anchors a relative `--ca-file` that a profile run names.
    pub current_folder: &'a Path,
}

/// Builds a read run from the arguments, the profile's `config.json`, and the environment.
///
/// # Errors
/// Fails when the host or the user name breaks its rule, when a password comes without a user
/// name, when a `--topic` is not a valid topic filter, and when `--dump-filter` holds no
/// keyword.
pub(crate) fn read_job(
    args: ReadArgs,
    sources: Sources<'_>,
    verbose: bool,
    home: ConfigHome,
    config_source: ConfigSource,
) -> Result<ReadJob> {
    let recalled = sources.recalled;
    let (target, given) = merge_connection(&args.connection, sources, &home)?;
    let mut config = MqttConfig::new(target);
    config.read = merge_read(&args, recalled.map(|recalled| &recalled.read))?;
    config.storage = merge_disk_storage(
        args.base.base_data_folder.as_deref(),
        &args.disk,
        recalled.map(|recalled| &recalled.storage),
    );
    let paths = home.data_paths(&config.storage.base_data_folder);

    Ok(ReadJob {
        config,
        client_id: args.connection.client_id,
        given,
        save_config: args.connection.save_config,
        payload_only: args.payload_only,
        verbose,
        home,
        paths,
        config_source,
    })
}

/// What a read subscribes to and shows: the flags over the profile's settings. A read has no
/// time filter: a live message's time is the moment it arrives.
fn merge_read(args: &ReadArgs, recalled: Option<&ReadConfig>) -> Result<ReadConfig> {
    let recalled = recalled.cloned().unwrap_or_default();
    for (index, topic) in args.topics.iter().enumerate() {
        TopicFilter::parse(topic).with_context(|| format!("--topic {}", index + 1))?;
    }
    let topics = if args.topics.is_empty() {
        recalled.topics
    } else {
        args.topics.clone()
    };

    Ok(ReadConfig {
        topics,
        qos: args.qos.map_or(recalled.qos, |qos| Qos::from(qos).level()),
        filters: CaptureFilters {
            time: None,
            text: text_filter(&args.text)?.or(recalled.filters.text),
        },
    })
}

/// Builds an export run from the arguments and the profile's storage settings.
///
/// # Errors
/// Fails when `--topic` is not a valid topic filter and when `--dump-filter` holds no keyword.
pub(crate) fn export_run(
    args: MqttExportArgs,
    recalled: Option<&MqttConfig>,
    home: ConfigHome,
    config_source: ConfigSource,
) -> Result<MqttExportRun> {
    let topic = args
        .topic
        .as_deref()
        .map(TopicFilter::parse)
        .transpose()
        .context("--topic")?;
    let job = export_job(
        args.base.base_data_folder,
        args.flags,
        &args.text,
        &args.time,
        recalled.map(|recalled| &recalled.storage),
        home,
        config_source,
    )?;
    Ok(MqttExportRun { job, topic })
}

/// Checks the topic, loads the message, compiles it under `--template`, and builds the publish
/// run or the dry run. A topic, message, or template error returns before any broker setting
/// is looked at.
///
/// # Errors
/// Fails when `--topic` is not a valid topic name, when the message cannot be read or is over
/// [`MAX_PAYLOAD_BYTES`], when the template does not compile, when `--dry-run` comes without
/// `--template`, and as [`publish_job`] does.
pub(crate) fn publish_command(
    args: PublishArgs,
    sources: Sources<'_>,
    home: ConfigHome,
    config_source: ConfigSource,
) -> Result<MqttCommand> {
    let topic = Topic::parse(&args.topic).context("--topic")?;
    let (message, body_source) = load_body(
        args.message.as_ref(),
        args.message_file.as_deref(),
        MAX_PAYLOAD_BYTES as u64,
        &MQTT_BODY_FLAGS,
    )?;
    let template = if args.template {
        Some(compile_template(&message)?)
    } else {
        None
    };
    match (args.dry_run, template) {
        (true, Some(template)) => Ok(MqttCommand::DryRun(Box::new(DryRun {
            job: DryRunJob {
                template: Arc::new(template),
                count: args.count,
                body_len: message.len(),
                body_source,
            },
            topic,
        }))),
        (true, None) => bail!("--dry-run needs --template"),
        (false, template) => publish_job(
            args,
            topic,
            (message, body_source),
            template,
            sources,
            home,
            config_source,
        )
        .map(|job| MqttCommand::Publish(Box::new(job))),
    }
}

/// Builds a publish run. The broker merges exactly as for `read`; every other setting is the
/// profile's, except the data folder `-b` names.
///
/// # Errors
/// Fails as [`read_job`] does for the broker, when the count or the interval is out of range,
/// and when the message is empty without `--retain`.
fn publish_job(
    args: PublishArgs,
    topic: Topic,
    (message, body_source): (Vec<u8>, BodySource),
    template: Option<Template>,
    sources: Sources<'_>,
    home: ConfigHome,
    config_source: ConfigSource,
) -> Result<PublishJob> {
    let (target, given) = merge_connection(&args.connection, sources, &home)?;
    let mut config = match sources.recalled {
        Some(recalled) => MqttConfig {
            target,
            ..recalled.clone()
        },
        None => MqttConfig::new(target),
    };
    if let Some(base_data_folder) = args.base.base_data_folder {
        config.storage.base_data_folder = base_data_folder;
    }
    let qos = args.qos.map_or(DEFAULT_PUBLISH_QOS, Qos::from);
    let pacing = match args.interval_ms {
        Some(interval_ms) => Pacing::interval(Duration::from_millis(interval_ms))?,
        None => Pacing::batched(),
    };
    let message_len = message.len();
    let template_line = template_line(template.as_ref());
    let template_notices = template
        .as_ref()
        .map(|template| template_notices(template, &MQTT_WORDS))
        .unwrap_or_default();
    let body = match template {
        Some(template) => PublishBody::Template(template),
        None => PublishBody::Fixed(message),
    };
    let plan = PublishPlan::new(topic.clone(), body, args.count, pacing, qos, args.retain)?;
    let paths = home.data_paths(&config.storage.base_data_folder);

    Ok(PublishJob {
        config,
        client_id: args.connection.client_id,
        given,
        save_config: args.connection.save_config,
        home,
        paths,
        config_source,
        plan,
        topic,
        qos,
        retain: args.retain,
        count: args.count,
        pacing,
        message_len,
        body_source,
        template_line,
        template_notices,
    })
}

/// The broker of a run and the password given for it: each flag over the profile's value over
/// the default, and the password from `--password`, else from the environment.
///
/// The result marks a password as stored when one is given (so `--save-config` stores it), or
/// when the profile marks one and the run still names the profile's broker and user name. A
/// run that changes the host, the port, or the user name has no stored password: the profile's
/// password belongs to the profile's broker.
///
/// # Errors
/// Fails when the host or the user name breaks its rule, and when a password comes without a
/// user name; the text names where the password came from, never the password.
fn merge_connection(
    args: &ConnectionArgs,
    sources: Sources<'_>,
    home: &ConfigHome,
) -> Result<(TargetConfig, SensitiveValues)> {
    let recalled = sources.recalled.map(|recalled| &recalled.target);
    let base = recalled.cloned().unwrap_or_default();
    let host = args.host.clone().unwrap_or(base.host);
    check_host(&host).map_err(|issue| anyhow!(issue))?;
    let username = args.username.clone().or(base.auth.username);
    if let Some(username) = &username {
        check_username(username).map_err(|issue| anyhow!(issue))?;
    }
    let tls = match (&args.ca_file, args.tls, base.tls) {
        (Some(path), _, _) => TlsConfig::CaFile {
            path: ca_file_path(path, home, sources.current_folder),
        },
        (None, true, TlsConfig::Off) => TlsConfig::SystemRoots,
        (None, true, kept @ (TlsConfig::SystemRoots | TlsConfig::CaFile { .. }))
        | (
            None,
            false,
            kept @ (TlsConfig::Off | TlsConfig::SystemRoots | TlsConfig::CaFile { .. }),
        ) => kept,
    };

    let password = args
        .password
        .clone()
        .filter(|password| !password.expose().is_empty())
        .map(|password| (password, PasswordSource::Flag))
        .or_else(|| {
            sources
                .environment
                .password
                .clone()
                .map(|password| (password, PasswordSource::Environment))
        });
    if let Some((_, source)) = &password {
        let source = match source {
            PasswordSource::Flag => "--password",
            PasswordSource::Environment => PASSWORD_ENV,
            PasswordSource::Typed => "a password field",
        };
        check_password_pairing(username.as_deref(), true).map_err(|issue| {
            anyhow!("{issue}: add --username NAME (the password comes from {source})")
        })?;
    }

    let mut target = TargetConfig {
        host,
        port: args.port.or(base.port),
        tls,
        auth: AuthConfig {
            username,
            stored: None,
        },
    };
    target.auth.stored = if password.is_some() {
        Some(StoredSecret::LocalDb)
    } else {
        recalled.and_then(|recalled| stored_for_same_broker(recalled, &target))
    };

    Ok((target, SensitiveValues { password }))
}

/// The stored mark of the profile's broker, when `merged` names the same host, port, and user
/// name: the three parts of the name the password is stored under.
fn stored_for_same_broker(recalled: &TargetConfig, merged: &TargetConfig) -> Option<StoredSecret> {
    let name = |target: &TargetConfig| {
        target
            .auth
            .username
            .as_deref()
            .map(|username| password_secret_name(target, username))
    };
    match (name(recalled), name(merged)) {
        (Some(stored), Some(wanted)) if stored == wanted => recalled.auth.stored,
        (Some(_), Some(_)) | (None, _) | (_, None) => None,
    }
}

/// The `--ca-file` path as the config holds it. A profile resolves a relative CA path inside
/// its own folder, so a relative path typed on a profile run is anchored to `current_folder`,
/// where the user typed it. A current folder that is not Unicode gives a path with replacement
/// characters, which then fails to open, naming that path.
fn ca_file_path(typed: &str, home: &ConfigHome, current_folder: &Path) -> String {
    match home.profile_name() {
        Some(_) if Path::new(typed).is_relative() => {
            current_folder.join(typed).to_string_lossy().into_owned()
        }
        Some(_) | None => typed.to_owned(),
    }
}

#[cfg(test)]
mod tests;
