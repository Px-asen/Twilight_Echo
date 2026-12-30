//! High-performance Rust + SQLite persistence engine for Twilight Echo GPUI.
//!
//! Architecture highlights:
//! - **WAL + `mmap` + `STRICT` SQLite v3** (`schema.rs`, `pool.rs`): 1 dedicated writer thread
//!   serializing `BEGIN IMMEDIATE` mutations alongside a `SQLITE_OPEN_READ_ONLY` WAL reader pool
//!   configured with `512 MiB` mmap and `32 MiB` page cache.
//! - **CJK Pinyin Initials & `zh-Hans-CN` Natural Collation** (`pinyin.rs`): `O(1)` 28 KiB lookup
//!   table over `U+3400..=U+4DBF`, `U+4E00..=U+9FFF`, and `U+F900..=U+FAFF`, plus `icu_collator`
//!   binary sort-key BLOBs.
//! - **FTS5 Trigram + SymSpell + BM25 Search** (`search.rs`): trigram full-text prefiltering with
//!   1–2 char `instr()` fallback, Damerau-Levenshtein `SymSpellIndex`, and field-boosted BM25.
//! - **100k+ Track Virtual Paging & Selection Leases** (`library.rs`): covering B-tree
//!   [`library::QueryWindowSnapshot`] returning `Arc<[i64]>`, 200-row LRU hydration, and
//!   [`library::SelectionLeaseManager`] (`MAX_SESSIONS = 4`, `120s` TTL, `<= 4096` ranges).
//! - **SQLite-Owned 100k+ Queues & 2-Slot Playback Window** (`queue.rs`): shuffle permutation,
//!   20-step structural undo, GC reference tracking, and [`queue::LibraryNativeQueueMaintainer`].
//! - **Zero-Loss Read-Only Legacy Incremental Sync** (`legacy_sync.rs`): watermark-driven sync
//!   from Electron `%APPDATA%\TwilightEcho` (`music-library.sqlite`, `core-state.sqlite`, JSON).

pub mod album_actions;
pub mod album_browse;
pub mod album_view;
pub mod bpm;
pub mod catalog;
pub mod remote_library;
mod catalog_migration;
pub mod collection_search;
pub mod collection_view;
pub mod error;
pub mod exploration_store;
pub mod focus_store;
pub mod folder_browse;
mod genre_alias_index;
mod genre_dictionary;
pub mod genre_store;
pub mod identity;
pub mod inbox_store;
pub mod inbox_files;
pub mod file_tags;
pub mod legacy_sync;
pub mod legacy_offline;
mod legacy_sqlite_snapshot;
pub mod legacy_local_storage;
pub mod library;
pub mod local_catalog;
pub mod logical_tracks;
mod metadata_history;
pub mod metadata_work;
pub mod music_identity;
pub mod music_preferences;
pub mod music_ratings;
pub mod music_search;
pub mod music_tags;
pub mod bookmark_document;
pub mod personal;
pub mod personal_backup;
pub mod personal_artwork;
mod personal_import;
mod personal_target;
pub mod pinyin;
pub mod playlist_lifecycle;
pub mod playlist_order;
pub mod playlist_membership;
pub mod playlist_batch;
pub mod playlist_history;
pub mod manual_members;
mod manual_resolution;
pub mod manual_documents;
pub mod playlist_shelf;
pub mod external_import;
pub mod browse_actions;
pub mod aggregate_view;
pub mod playlist_migration;
pub mod playlist_view;
pub mod plugin_playlist_import;
pub mod pool;
pub mod queue;
pub mod queue_external_playlist;
pub mod queue_playlist;
mod queue_migration;
pub mod queue_workspace;
pub mod rhine_library;
pub mod rhine_metadata;
pub mod schema;
pub mod search;
pub mod search_relevance;
pub mod search_spelling;
pub mod version_catalog;
pub mod version_rules;
pub mod version_store;

pub use error::{DbError, DbResult};
pub use legacy_sync::{LegacySyncReport, detect_legacy_userdata_dir, sync_from_legacy_userdata};
pub use library::{
    CollectionKind, CueSheetInput, DuplicateGroup, DuplicateKind, LIBRARY_MAX_PAGE_SIZE,
    LIBRARY_PAGE_SIZE, LetterOffset, LibraryCollectionPage, LibraryCollectionSummary, LibraryPage,
    LibraryPagedReader, LibraryQuery, LibrarySort, PhysicalFileInput, QueryWindowSnapshot,
    SELECTION_LEASE_TTL_MS, SELECTION_MAX_RANGES, SELECTION_MAX_SESSIONS, SelectionFenceEntry,
    SelectionLease, SelectionLeaseManager, SelectionRange, SortDirection, TrackInput, TrackPatch,
    TrackRecord,
};
pub use personal::{PlaylistItemInput, PlaylistItemRecord, PlaylistRecord, PreferenceState};
pub use pool::{CheckpointMode, DEFAULT_READER_POOL_SIZE, TwilightDb};
pub use queue::{
    LibraryNativeQueueMaintainer, LibraryQueueEdit, LibraryQueueEditResult, LibraryQueuePage,
    LibraryQueueSnapshot, QueueEntryView, QueueInsertItem, QueueOrder, QueuePlayMode,
    QueuePlaybackWindow,
};
pub use search::{
    PreparedSearchFields, PreparedSearchQuery, QuerySuggestion, SymSpellIndex,
    score_prepared_search_relevance,
};

pub mod library_removal;
