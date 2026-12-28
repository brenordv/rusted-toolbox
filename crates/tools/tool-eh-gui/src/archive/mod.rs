//! The Export section's model: the archive search over eh's messages.

use crate::state::ListSection;
use common_gui_capture::archive;
use eh_core::models::CapturedMessage;

/// Something that happened in the Export section.
pub type ArchiveInput = archive::ArchiveInput<CapturedMessage>;
/// Work the Export section asks for.
pub type ArchiveEffect = archive::ArchiveEffect<CapturedMessage, ListSection>;
/// The Export section's state.
pub type ArchiveState = archive::ArchiveState<CapturedMessage>;
/// A page read of an archive search.
pub type PageRequest = archive::PageRequest<CapturedMessage>;
/// A bulk export of every match of a search.
pub type BulkRequest = archive::BulkRequest<CapturedMessage>;
/// What the Export section's list shows.
pub type Results = archive::Results<CapturedMessage>;

#[cfg(any(test, feature = "test-harness"))]
pub mod test_support;
