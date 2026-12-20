//! The Dashtext draft library: the domain model and its SQLite storage.
//!
//! This crate has no UI dependencies so the desktop app, the command line and
//! future front ends (and an actions runtime) can share one library format.

pub mod collection;
mod draft;
#[cfg(feature = "markdown-file")]
pub mod markdown_file;
mod query;
mod store;
mod transfer;
mod workspace;
pub use draft::Draft;
pub use draft::DraftId;
pub use draft::Folder;
pub use draft::TextStats;
pub use draft::Timestamp;
pub use query::Scope;
pub use query::SearchQuery;
pub use query::Sort;
pub use query::SortDirection;
pub use query::SortKey;
pub use store::ActionRun;
pub use store::Batch;
pub use store::CaptureClient;
pub use store::CaptureEvent;
pub use store::ConflictPolicy;
pub use store::ImportPreview;
pub use store::LibraryReport;
pub use store::Receipt;
pub use store::Result;
pub use store::ScopeCounts;
pub use store::Store;
pub use store::StoreError;
pub use store::Submission;
pub use store::SyncDraft;
pub use store::SyncState;
pub use store::parse_tags;
pub use store::review::Comparison;
pub use store::review::ReviewChoice;
pub use transfer::ImportDraft;
pub use transfer::export_markdown;
pub use transfer::export_markdown_with_frontmatter;
pub use transfer::read_markdown;
pub use workspace::Workspace;
pub use workspace::WorkspaceId;
