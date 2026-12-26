//! The EventHub writes of the archive: binding it to its event hub, and
//! storing an event with its partition's checkpoint. Each returns `Err` for a
//! storage failure (the batch fails) and a refusal for a request the archive
//! does not take (another hub, a different event at the same key), which
//! writes nothing.

use crate::store::read_binding;
use crate::store::schema::{
    CHECKPOINTS, CREATED_ON_KEY, EVENT_HUB_KEY, NAMESPACE_KEY, encode_checkpoint, encode_created_on,
};
use anyhow::{Context, anyhow};
use chrono::{DateTime, TimeDelta, Utc};
use common_capture::record::{CaptureRecord, StoreOutcome};
use common_capture_store::archive::{Applied, ArchiveTxn};
use eh_core::connection::EventHubIdentity;
use eh_core::engine::Checkpoint;
use eh_core::models::CapturedMessage;
use tracing::{info, trace, warn};

/// How much earlier than the event hub's creation time an archived event may be enqueued
/// before it counts as an older hub's: the creation time and the enqueue times come from
/// different service clocks.
const CREATION_CLOCK_TOLERANCE: TimeDelta = TimeDelta::minutes(1);

type Txn<'a, 'txn> = &'a mut ArchiveTxn<'txn, CapturedMessage>;

pub(super) fn bind(txn: Txn<'_, '_>, hub: &EventHubIdentity) -> anyhow::Result<Applied<()>> {
    match read_binding(txn)? {
        Some(bound) if same_event_hub(&bound, hub) => rebind(txn, &bound, hub),
        Some(bound) => Ok(Applied::Refused(anyhow!(
            "This data folder's archive belongs to '{}/{}'; the run targets '{}/{}'. Use \
             another data folder.",
            bound.fully_qualified_namespace,
            bound.event_hub_name,
            hub.fully_qualified_namespace,
            hub.event_hub_name
        ))),
        None => {
            txn.set_meta(NAMESPACE_KEY, hub.fully_qualified_namespace.as_str())
                .context("Failed to record the archive's namespace")?;
            txn.set_meta(EVENT_HUB_KEY, hub.event_hub_name.as_str())
                .context("Failed to record the archive's event hub")?;
            if let Some(created_on) = hub.created_on {
                record_created_on(txn, created_on)?;
            }
            info!(
                namespace = %hub.fully_qualified_namespace,
                event_hub = %hub.event_hub_name,
                created_on = %describe_created_on(hub.created_on),
                "Bound the archive to its event hub"
            );
            Ok(Applied::Done(()))
        }
    }
}

/// Binds again to the event hub `bound` names, checking that it is the same hub: one
/// created at another time, or one created after the archive's earliest event, is a
/// deleted and recreated hub. An archive bound without a creation time records the
/// reported one.
fn rebind(
    txn: Txn<'_, '_>,
    bound: &EventHubIdentity,
    hub: &EventHubIdentity,
) -> anyhow::Result<Applied<()>> {
    let Some(reported) = hub.created_on else {
        if bound.created_on.is_some() {
            warn!(
                namespace = %hub.fully_qualified_namespace,
                event_hub = %hub.event_hub_name,
                "The service did not report the event hub's creation time; a recreated \
                 event hub cannot be detected on this run"
            );
        }
        return Ok(Applied::Done(()));
    };
    if let Some(archived) = bound.created_on
        && archived != reported
    {
        warn!(
            namespace = %hub.fully_qualified_namespace,
            event_hub = %hub.event_hub_name,
            archived_created_on = %encode_created_on(archived),
            reported_created_on = %encode_created_on(reported),
            "The event hub's creation time differs from the archive's"
        );
        return Ok(Applied::Refused(anyhow!(
            "The event hub '{}/{}' was created on {}; this data folder's archive holds the \
             one created on {}: the event hub was deleted and recreated (or replaced). Use \
             another data folder.",
            hub.fully_qualified_namespace,
            hub.event_hub_name,
            display_time(reported),
            display_time(archived)
        )));
    }
    if let Some(earliest) = txn.earliest_time()?
        && reported.signed_duration_since(earliest) > CREATION_CLOCK_TOLERANCE
    {
        warn!(
            namespace = %hub.fully_qualified_namespace,
            event_hub = %hub.event_hub_name,
            earliest_enqueued = %encode_created_on(earliest),
            reported_created_on = %encode_created_on(reported),
            "The archive holds events older than the event hub"
        );
        return Ok(Applied::Refused(anyhow!(
            "This data folder's archive holds events enqueued on {}, before the event hub \
             '{}/{}' was created on {}: the event hub was deleted and recreated (or \
             replaced). Use another data folder.",
            display_time(earliest),
            hub.fully_qualified_namespace,
            hub.event_hub_name,
            display_time(reported)
        )));
    }
    if bound.created_on.is_none() {
        record_created_on(txn, reported)?;
        info!(
            namespace = %hub.fully_qualified_namespace,
            event_hub = %hub.event_hub_name,
            created_on = %encode_created_on(reported),
            "Recorded the event hub's creation time in the archive"
        );
    }
    trace!(
        namespace = %hub.fully_qualified_namespace,
        event_hub = %hub.event_hub_name,
        "The archive is already bound to this event hub"
    );
    Ok(Applied::Done(()))
}

fn record_created_on(txn: Txn<'_, '_>, created_on: DateTime<Utc>) -> anyhow::Result<()> {
    txn.set_meta(CREATED_ON_KEY, encode_created_on(created_on).as_str())
        .context("Failed to record the event hub's creation time")
}

pub(super) fn store(
    txn: Txn<'_, '_>,
    message: &CapturedMessage,
    checkpoint: &Checkpoint,
    dedup: bool,
) -> anyhow::Result<Applied<StoreOutcome>> {
    if read_binding(txn)?.is_none() {
        return Ok(Applied::Refused(anyhow!(
            "The archive is not bound to an event hub; bind it before storing messages"
        )));
    }
    let existing = match txn.existing(message.key_parts())? {
        Ok(existing) => existing,
        Err(refused) => return Ok(Applied::Refused(refused)),
    };
    let encoded_checkpoint = encode_checkpoint(checkpoint)?;

    if let Some(stored) = &existing {
        // A sequence number names one event only while the hub exists: a
        // recreated hub starts over, so the same key with another enqueue
        // time is a different event, never a duplicate or an update.
        if let (Some(stored_time), Some(new_time)) = (stored.enqueued_time, message.enqueued_time)
            && stored_time != new_time
        {
            return Ok(Applied::Refused(anyhow!(
                "The archive already holds a different event at partition {}, sequence {}; \
                 the event hub was likely deleted and recreated. Use another data folder.",
                message.key.partition_id,
                message.key.sequence_number
            )));
        }
        if dedup {
            return Ok(Applied::Done(StoreOutcome {
                newly_stored: false,
            }));
        }
    }

    txn.put(message, existing.as_ref())?;
    txn.transaction()
        .open_table(CHECKPOINTS)
        .context("Failed to open the archive's checkpoints table")?
        .insert(
            checkpoint.partition_id.as_str(),
            encoded_checkpoint.as_slice(),
        )
        .context("Failed to update a checkpoint")?;

    Ok(Applied::Done(StoreOutcome { newly_stored: true }))
}

/// A time as the archive's refusal messages show it: `2026-11-14 21:30:05.123 UTC`.
fn display_time(time: DateTime<Utc>) -> String {
    time.format("%Y-%m-%d %H:%M:%S%.3f UTC").to_string()
}

/// A creation time for the log in its stored form, or "not reported".
fn describe_created_on(created_on: Option<DateTime<Utc>>) -> String {
    created_on.map_or_else(|| "not reported".to_owned(), encode_created_on)
}

/// Event hub names compare case-insensitively; the namespace arrives
/// lowercased from validation, so it is compared the same way.
fn same_event_hub(left: &EventHubIdentity, right: &EventHubIdentity) -> bool {
    left.fully_qualified_namespace
        .eq_ignore_ascii_case(&right.fully_qualified_namespace)
        && left
            .event_hub_name
            .eq_ignore_ascii_case(&right.event_hub_name)
}
