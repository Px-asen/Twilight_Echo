//! `STRICT` SQLite v3 schema, triggers, indexes, and pragma configuration for `twilight.sqlite`.

use rusqlite::Connection;

use crate::error::DbResult;

/// FourCC application identifier `"TWR3"` (`0x54575233`).
pub const TWILIGHT_APP_ID: i32 = 0x5457_5233;

/// Current SQLite user schema version for `twilight.sqlite`.
pub const SCHEMA_VERSION: i32 = 23;

/// Applies WAL, mmap, cache, and integrity pragmas to a read-write connection.
pub fn configure_writer_connection(conn: &Connection) -> DbResult<()> {
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA mmap_size = 536870912;
        PRAGMA cache_size = -32768;
        PRAGMA temp_store = MEMORY;
        PRAGMA foreign_keys = ON;
        PRAGMA busy_timeout = 5000;
        PRAGMA wal_autocheckpoint = 2000;
        ",
    )?;
    register_library_functions(conn)
}

/// Applies read-only, mmap, and cache pragmas to a pooled reader connection.
pub fn configure_reader_connection(conn: &Connection) -> DbResult<()> {
    conn.execute_batch(
        "
        PRAGMA query_only = ON;
        PRAGMA mmap_size = 536870912;
        PRAGMA cache_size = -32768;
        PRAGMA temp_store = MEMORY;
        PRAGMA foreign_keys = ON;
        PRAGMA busy_timeout = 5000;
        ",
    )?;
    register_library_functions(conn)
}

fn register_library_functions(conn: &Connection) -> DbResult<()> {
    crate::folder_browse::register(conn)?;
    crate::plugin_playlist_import::register(conn)?;
    conn.create_scalar_function(
        "metadata_context_matches",
        3,
        rusqlite::functions::FunctionFlags::SQLITE_UTF8
            | rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC,
        |v| {
            Ok(crate::album_browse::metadata::context_matches(
                &v.get::<String>(0)?,
                v.get::<Option<String>>(1)?.as_deref(),
                v.get::<Option<String>>(2)?.as_deref(),
            ))
        },
    )?;
    conn.create_scalar_function(
        "library_has_genre",
        3,
        rusqlite::functions::FunctionFlags::SQLITE_UTF8
            | rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            let source = ctx.get::<String>(0)?;
            let wanted = ctx.get::<String>(1)?;
            let separators = ctx.get::<String>(2)?;
            let values = crate::identity::split_genre_values_with_separators(&source, &separators);
            Ok(if values.is_empty() {
                wanted == "未知流派"
            } else {
                values.contains(&wanted)
            })
        },
    )?;
    Ok(())
}

/// Runs forward migrations and ensures `twilight.sqlite` has the latest `STRICT` schema.
pub fn apply_schema(conn: &Connection) -> DbResult<()> {
    configure_writer_connection(conn)?;
    let app_id: i32 = conn.query_row("PRAGMA application_id", [], |r| r.get(0))?;
    if app_id == 0 {
        conn.pragma_update(None, "application_id", TWILIGHT_APP_ID)?;
    }

    let current_version: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if current_version > SCHEMA_VERSION {
        return Err(crate::DbError::invalid_arg(
            "数据库版本高于当前程序支持的版本",
        ));
    }
    if current_version < 1 {
        conn.execute_batch(DDL_V1)?;
        conn.pragma_update(None, "user_version", 1)?;
    }
    if current_version < 2 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(DDL_V2)?;
        tx.pragma_update(None, "user_version", 2)?;
        tx.commit()?;
    }
    if current_version < 3 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch("ALTER TABLE physical_files ADD COLUMN source_identity_json TEXT; ALTER TABLE physical_files ADD COLUMN source_metadata_json TEXT;")?;
        tx.pragma_update(None, "user_version", 3)?;
        tx.commit()?;
    }
    if current_version < 4 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(include_str!("catalog_schema.sql"))?;
        tx.execute_batch(include_str!("identity_schema.sql"))?;
        tx.pragma_update(None, "user_version", 4)?;
        tx.commit()?;
    }
    if current_version < 5 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(include_str!("queue_migration_schema.sql"))?;
        tx.pragma_update(None, "user_version", 5)?;
        tx.commit()?;
    }
    if current_version < 6 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch("CREATE TABLE queue_workspace_imports(origin TEXT PRIMARY KEY,document_json TEXT NOT NULL,applied_revision INTEGER NOT NULL) STRICT;")?;
        tx.pragma_update(None, "user_version", 6)?;
        tx.commit()?;
    }
    conn.execute_batch(DDL_V1_SEED_ONLY)?;
    if current_version < 7 {
        let tx = conn.unchecked_transaction()?;
        // Source tagging accepts works as well as the four public catalog browse kinds.
        // catalog_entities has one index and no incoming FK in the native schema.
        tx.execute_batch("CREATE TABLE catalog_entities_v7(
            id TEXT PRIMARY KEY, kind TEXT NOT NULL CHECK(kind IN ('recording','release','artist','album_project','work')),
            title TEXT NOT NULL,artist TEXT NOT NULL,identity TEXT NOT NULL CHECK(identity IN ('source','manual'))) STRICT;
            INSERT INTO catalog_entities_v7 SELECT id,kind,title,artist,identity FROM catalog_entities;
            DROP TABLE catalog_entities;
            ALTER TABLE catalog_entities_v7 RENAME TO catalog_entities;
            CREATE INDEX catalog_entities_kind ON catalog_entities(kind,title COLLATE NOCASE,id);")?;
        tx.execute_batch(include_str!("album_history_revision.sql"))?;
        tx.pragma_update(None, "user_version", 7)?;
        tx.commit()?;
    }
    if current_version < 8 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(include_str!("ratings_schema.sql"))?;
        tx.pragma_update(None, "user_version", 8)?;
        tx.commit()?;
    }
    if current_version < 9 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch("CREATE TABLE native_catalog_progress(id INTEGER PRIMARY KEY CHECK(id=1),row_cursor INTEGER NOT NULL) STRICT;
                          INSERT INTO native_catalog_progress VALUES(1,0);
                          CREATE INDEX native_catalog_scan_file ON physical_files(portable_path COLLATE NOCASE);
                          CREATE INDEX native_catalog_scan_cue ON cue_sheets(replace(cue_path,char(92),'/') COLLATE NOCASE);
                          INSERT OR IGNORE INTO browse_revisions(scope,revision,updated_at) VALUES('catalog',1,0);")?;
        tx.pragma_update(None, "user_version", 9)?;
        tx.commit()?;
    }
    if current_version < 10 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(include_str!("preferences_schema.sql"))?;
        tx.pragma_update(None, "user_version", 10)?;
        tx.commit()?;
    }
    if current_version < 11 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(include_str!("tags_schema.sql"))?;
        tx.pragma_update(None, "user_version", 11)?;
        verify_tag_schema(&tx)?;
        tx.commit()?;
    } else {
        verify_tag_schema(conn)?;
    }
    if current_version < 12 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(include_str!("version_schema.sql"))?;
        tx.pragma_update(None, "user_version", 12)?;
        tx.commit()?;
    }
    if current_version < 13 {
        let tx = conn.unchecked_transaction()?;
        if current_version > 0 {
            crate::music_identity::reconcile_schema12(&tx)?;
        }
        tx.execute_batch(include_str!("identity_input_schema.sql"))?;
        tx.pragma_update(None, "user_version", 13)?;
        tx.commit()?;
    }
    if current_version < 14 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(include_str!("metadata_worker_schema.sql"))?;
        tx.pragma_update(None, "user_version", 14)?;
        tx.commit()?;
    }
    if current_version < 15 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(include_str!("metadata_automation_schema.sql"))?;
        tx.pragma_update(None, "user_version", 15)?;
        tx.commit()?;
    }
    if current_version < 16 {
        let tx = conn.unchecked_transaction()?;
        apply_v16_migration(&tx)?;
        tx.pragma_update(None, "user_version", 16)?;
        tx.commit()?;
    }
    if current_version < 17 {
        let tx = conn.unchecked_transaction()?;
        crate::genre_dictionary::install(&tx)?;
        tx.pragma_update(None, "user_version", 17)?;
        tx.commit()?;
    }
    if current_version < 18 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(include_str!("listening_revision.sql"))?;
        tx.pragma_update(None, "user_version", 18)?;
        tx.commit()?;
    }
    if current_version < 19 {
        let tx = conn.unchecked_transaction()?;
        if !table_has_column(&tx, "library_exclusions", "title")? {
            tx.execute_batch("ALTER TABLE library_exclusions ADD COLUMN title TEXT NOT NULL DEFAULT ''")?;
        }
        if !table_has_column(&tx, "library_exclusions", "artist")? {
            tx.execute_batch("ALTER TABLE library_exclusions ADD COLUMN artist TEXT NOT NULL DEFAULT ''")?;
        }
        tx.execute_batch(include_str!("library_removal.sql"))?;
        tx.pragma_update(None, "user_version", 19)?;
        tx.commit()?;
    }
    if current_version < 20 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(include_str!("playlist_order.sql"))?;
        tx.pragma_update(None, "user_version", 20)?;
        tx.commit()?;
    }
    if current_version < 21 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(include_str!("rhine_metadata_schema.sql"))?;
        tx.pragma_update(None, "user_version", 21)?;
        tx.commit()?;
    }
    if current_version < 22 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(crate::plugin_playlist_import::INDEX_SQL)?;
        tx.pragma_update(None, "user_version", 22)?;
        tx.commit()?;
    }
    if current_version < 23 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch("CREATE TABLE playlist_history(
            id INTEGER PRIMARY KEY AUTOINCREMENT, created_at INTEGER NOT NULL,
            label TEXT NOT NULL, deleted INTEGER NOT NULL, snapshots TEXT NOT NULL CHECK(json_valid(snapshots))
        ) STRICT;")?;
        tx.pragma_update(None, "user_version", 23)?;
        tx.commit()?;
    }
    crate::library::upgrade_local_credit_index(conn)?;
    conn.prepare("SELECT origin,revision,payload_json FROM version_import_baselines LIMIT 0")?;
    conn.prepare(
        "SELECT playlist_id,track_id,position,retained_json FROM version_playlist_sources LIMIT 0",
    )?;
    Ok(())
}

fn verify_tag_schema(c: &rusqlite::Connection) -> DbResult<()> {
    let count:i64=c.query_row("SELECT count(*) FROM sqlite_schema WHERE
       (type='table' AND name IN ('tag_import_baselines','music_exploration_sets','music_exploration_relations')) OR
       (type='trigger' AND name IN ('tags_created','tags_deleted','tags_renamed','tag_member_added','tag_member_removed','tags_link_insert','tags_link_update','tags_link_delete'))
       OR (type='index' AND name='personal_tag_entity_tags')",[],|r|r.get(0))?;
    let revisions: i64 = c.query_row(
        "SELECT count(*) FROM browse_revisions WHERE scope IN ('tags','tagLinks')",
        [],
        |r| r.get(0),
    )?;
    if count != 12 || revisions != 2 {
        return Err(crate::DbError::invalid_arg(
            "标签数据库结构不完整，请从备份恢复曲库",
        ));
    }
    c.prepare("SELECT name_revision,members_revision FROM personal_tags LIMIT 0")?;
    Ok(())
}

fn table_has_column(conn: &Connection, table: &str, column: &str) -> DbResult<bool> {
    let sql = format!("PRAGMA table_info({table})");
    let mut stmt = conn.prepare(&sql)?;
    let names = stmt.query_map([], |r| r.get::<_, String>(1))?;
    for name in names {
        if name? == column {
            return Ok(true);
        }
    }
    Ok(false)
}

fn apply_v16_migration(tx: &Connection) -> DbResult<()> {
    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS library_inbox_decisions (
            issue_key TEXT PRIMARY KEY,
            fingerprint TEXT NOT NULL,
            status TEXT NOT NULL CHECK(status IN ('ignored', 'done')),
            order_seq INTEGER NOT NULL DEFAULT 0,
            updated_at INTEGER NOT NULL
        ) STRICT;
        CREATE INDEX IF NOT EXISTS library_inbox_order_idx ON library_inbox_decisions(order_seq, issue_key);

        CREATE TABLE IF NOT EXISTS personal_focus_presets (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            ast_json TEXT NOT NULL,
            sort_order INTEGER NOT NULL DEFAULT 0,
            is_pinned INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        ) STRICT;

        CREATE TABLE IF NOT EXISTS music_genres (
            id TEXT PRIMARY KEY,
            slug TEXT NOT NULL UNIQUE,
            name TEXT NOT NULL,
            is_builtin INTEGER NOT NULL DEFAULT 0,
            description TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        ) STRICT;

        CREATE TABLE IF NOT EXISTS music_genre_scoped_aliases (
            provider TEXT NOT NULL,
            normalized TEXT NOT NULL,
            raw_value TEXT NOT NULL,
            genre_id TEXT REFERENCES music_genres(id) ON DELETE SET NULL,
            ignored INTEGER NOT NULL DEFAULT 0 CHECK(ignored IN (0, 1)),
            normalization_version INTEGER NOT NULL DEFAULT 1,
            user_modified INTEGER NOT NULL DEFAULT 0 CHECK(user_modified IN (0, 1)),
            PRIMARY KEY(provider, normalized)
        ) STRICT;

        CREATE TABLE IF NOT EXISTS music_genre_evidence (
            target_kind TEXT NOT NULL CHECK(target_kind IN ('source', 'collection')),
            target_id TEXT NOT NULL,
            evidence_key TEXT NOT NULL,
            provider TEXT NOT NULL,
            origin TEXT NOT NULL CHECK(origin IN ('source', 'external')),
            provenance TEXT NOT NULL,
            raw_json TEXT NOT NULL,
            values_json TEXT NOT NULL,
            PRIMARY KEY(target_kind, target_id, evidence_key)
        ) STRICT;
        CREATE INDEX IF NOT EXISTS music_genre_evidence_provider_idx
            ON music_genre_evidence(provider, target_kind, target_id);

        CREATE TABLE IF NOT EXISTS music_genre_overrides (
            target_kind TEXT NOT NULL CHECK(target_kind IN ('source', 'collection')),
            target_id TEXT NOT NULL,
            genre_ids_json TEXT NOT NULL,
            updated_at INTEGER NOT NULL,
            PRIMARY KEY(target_kind, target_id)
        ) STRICT;

        INSERT OR IGNORE INTO browse_revisions(scope, revision, updated_at) VALUES ('inbox', 0, 0);
        INSERT OR IGNORE INTO browse_revisions(scope, revision, updated_at) VALUES ('focus', 0, 0);
        INSERT OR IGNORE INTO browse_revisions(scope, revision, updated_at) VALUES ('genres', 0, 0);
        ",
    )?;

    if !table_has_column(tx, "personal_focus_presets", "normalized_name")? {
        tx.execute_batch(
            "ALTER TABLE personal_focus_presets ADD COLUMN normalized_name TEXT NOT NULL DEFAULT '';",
        )?;
    }
    if !table_has_column(tx, "personal_focus_presets", "name_revision")? {
        tx.execute_batch(
            "ALTER TABLE personal_focus_presets ADD COLUMN name_revision INTEGER NOT NULL DEFAULT 1;",
        )?;
    }
    if !table_has_column(tx, "personal_focus_presets", "query_revision")? {
        tx.execute_batch(
            "ALTER TABLE personal_focus_presets ADD COLUMN query_revision INTEGER NOT NULL DEFAULT 1;",
        )?;
    }

    if !table_has_column(tx, "music_genres", "name_en")? {
        tx.execute_batch("ALTER TABLE music_genres ADD COLUMN name_en TEXT NOT NULL DEFAULT '';")?;
    }
    if !table_has_column(tx, "music_genres", "dictionary_version")? {
        tx.execute_batch(
            "ALTER TABLE music_genres ADD COLUMN dictionary_version INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    if !table_has_column(tx, "music_genres", "user_modified")? {
        tx.execute_batch(
            "ALTER TABLE music_genres ADD COLUMN user_modified INTEGER NOT NULL DEFAULT 0;",
        )?;
    }

    // Backfill normalized_name for existing focus presets.
    use unicode_normalization::UnicodeNormalization;
    let existing: Vec<(String, String)> = {
        let mut stmt = tx.prepare(
            "SELECT id, name FROM personal_focus_presets WHERE normalized_name = '' AND name <> ''",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?
    };
    if !existing.is_empty() {
        let mut upd =
            tx.prepare("UPDATE personal_focus_presets SET normalized_name = ?2 WHERE id = ?1")?;
        for (id, name) in existing {
            let norm: String = name
                .nfkc()
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();
            upd.execute(rusqlite::params![id, norm])?;
        }
    }

    Ok(())
}

const DDL_V2: &str = r#"
ALTER TABLE playlists ADD COLUMN metadata_json TEXT NOT NULL DEFAULT '{}';
ALTER TABLE playlist_items ADD COLUMN external_entry_json TEXT;
CREATE TABLE legacy_playlist_sources (
    source_root TEXT PRIMARY KEY,
    source_kind TEXT NOT NULL,
    source_revision INTEGER NOT NULL,
    document_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
-- No FK: retained rows are also local-deletion receipts and must survive playlist deletion.
CREATE TABLE legacy_playlist_imports (
    source_root TEXT NOT NULL,
    playlist_id TEXT NOT NULL,
    source_revision INTEGER NOT NULL,
    source_document_json TEXT,
    applied_revision INTEGER,
    keep_local INTEGER NOT NULL DEFAULT 0,
    conflict TEXT,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY(source_root, playlist_id)
) STRICT;
CREATE TABLE legacy_playlist_recovery (
    id INTEGER PRIMARY KEY,
    source_root TEXT NOT NULL,
    playlist_id TEXT NOT NULL,
    header_json TEXT,
    items_json TEXT NOT NULL,
    replaced_revision INTEGER,
    restored INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
) STRICT;
"#;

const DDL_V1: &str = r#"
BEGIN IMMEDIATE;

CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
) STRICT;

-- =========================================================================
-- 1. Library Roots, Exclusions, Physical Files & CUE Sheets
-- =========================================================================

CREATE TABLE IF NOT EXISTS library_roots (
    id TEXT PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    label TEXT NOT NULL DEFAULT '',
    enabled INTEGER NOT NULL DEFAULT 1,
    scan_mode TEXT NOT NULL DEFAULT 'recursive',
    last_scanned_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS library_exclusions (
    path TEXT PRIMARY KEY,
    reason TEXT NOT NULL DEFAULT 'user',
    created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS physical_files (
    file_key TEXT PRIMARY KEY,
    root_id TEXT REFERENCES library_roots(id) ON DELETE SET NULL,
    abs_path TEXT NOT NULL UNIQUE,
    portable_path TEXT NOT NULL,
    portable_path_rev TEXT NOT NULL,
    dir_path TEXT NOT NULL,
    file_name TEXT NOT NULL,
    ext TEXT NOT NULL DEFAULT '',
    size INTEGER NOT NULL DEFAULT 0,
    mtime_ms INTEGER NOT NULL DEFAULT 0,
    content_hash TEXT,
    replaygain_track_db REAL,
    replaygain_album_db REAL,
    lufs_integrated REAL,
    true_peak_db REAL,
    dynamic_range REAL,
    missing_since INTEGER,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE INDEX IF NOT EXISTS physical_files_portable_idx ON physical_files(portable_path);
CREATE INDEX IF NOT EXISTS physical_files_rev_idx ON physical_files(portable_path_rev);
CREATE INDEX IF NOT EXISTS physical_files_dir_idx ON physical_files(dir_path);

CREATE TABLE IF NOT EXISTS cue_sheets (
    cue_key TEXT PRIMARY KEY,
    audio_file_key TEXT REFERENCES physical_files(file_key) ON DELETE SET NULL,
    cue_path TEXT NOT NULL UNIQUE,
    cue_mtime_ms INTEGER NOT NULL DEFAULT 0,
    cue_hash TEXT NOT NULL DEFAULT '',
    encoding TEXT NOT NULL DEFAULT 'utf-8',
    raw_meta_json TEXT NOT NULL DEFAULT '{}',
    track_count INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL
) STRICT;

-- =========================================================================
-- 2. Artists, Albums, Tracks & Credits
-- =========================================================================

CREATE TABLE IF NOT EXISTS artists (
    artist_key TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    sort_name_blob BLOB NOT NULL,
    pinyin_initials TEXT NOT NULL DEFAULT '',
    index_letter TEXT NOT NULL DEFAULT '#',
    track_count INTEGER NOT NULL DEFAULT 0,
    album_count INTEGER NOT NULL DEFAULT 0,
    cover_ref TEXT,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE INDEX IF NOT EXISTS artists_sort_idx ON artists(sort_name_blob, artist_key);
CREATE INDEX IF NOT EXISTS artists_letter_idx ON artists(index_letter, sort_name_blob);

CREATE TABLE IF NOT EXISTS albums (
    album_key TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    album_artist TEXT NOT NULL DEFAULT '',
    dir_path TEXT NOT NULL DEFAULT '',
    sort_title_blob BLOB NOT NULL,
    sort_artist_blob BLOB NOT NULL,
    pinyin_initials TEXT NOT NULL DEFAULT '',
    index_letter TEXT NOT NULL DEFAULT '#',
    release_date TEXT,
    release_year INTEGER,
    track_count INTEGER NOT NULL DEFAULT 0,
    total_duration REAL NOT NULL DEFAULT 0.0,
    cover_ref TEXT,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE INDEX IF NOT EXISTS albums_sort_title_idx ON albums(sort_title_blob, album_key);
CREATE INDEX IF NOT EXISTS albums_sort_artist_idx ON albums(sort_artist_blob, sort_title_blob);
CREATE INDEX IF NOT EXISTS albums_letter_idx ON albums(index_letter, sort_title_blob);

CREATE TABLE IF NOT EXISTS album_key_aliases (
    alias_key TEXT PRIMARY KEY,
    canonical_album_key TEXT NOT NULL REFERENCES albums(album_key) ON DELETE CASCADE
) STRICT;

CREATE TABLE IF NOT EXISTS tracks (
    rowid_seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    file_key TEXT NOT NULL DEFAULT '',
    version INTEGER NOT NULL DEFAULT 1,
    source TEXT NOT NULL DEFAULT 'local',
    source_track_id TEXT,
    logical_track_key TEXT NOT NULL,
    recording_key TEXT NOT NULL,
    recording_version_hint TEXT NOT NULL DEFAULT '',
    album_key TEXT NOT NULL DEFAULT '',
    title TEXT NOT NULL DEFAULT '',
    artist TEXT NOT NULL DEFAULT '',
    album TEXT NOT NULL DEFAULT '',
    album_artist TEXT NOT NULL DEFAULT '',
    genre TEXT NOT NULL DEFAULT '',
    composer TEXT NOT NULL DEFAULT '',
    year INTEGER,
    release_date TEXT,
    track_number INTEGER,
    disc_number INTEGER,
    duration REAL NOT NULL DEFAULT 0.0,
    sample_rate INTEGER,
    bits_per_sample INTEGER,
    channels INTEGER,
    bitrate INTEGER,
    codec TEXT NOT NULL DEFAULT '',
    is_lossless INTEGER NOT NULL DEFAULT 0,
    is_hi_res INTEGER NOT NULL DEFAULT 0,
    cue_sheet_key TEXT,
    cue_track_no INTEGER,
    cue_start_sec REAL,
    cue_end_sec REAL,
    sacd_iso_track INTEGER,
    portable_path TEXT NOT NULL DEFAULT '',
    portable_path_rev TEXT NOT NULL DEFAULT '',
    dir_path TEXT NOT NULL DEFAULT '',
    file_name TEXT NOT NULL DEFAULT '',
    cover_ref TEXT,
    cover_source TEXT,
    lyrics_path TEXT,
    sort_title_blob BLOB NOT NULL,
    sort_artist_blob BLOB NOT NULL,
    sort_album_blob BLOB NOT NULL,
    pinyin_title TEXT NOT NULL DEFAULT '',
    pinyin_artist TEXT NOT NULL DEFAULT '',
    pinyin_album TEXT NOT NULL DEFAULT '',
    search_norm_text TEXT NOT NULL DEFAULT '',
    index_letter TEXT NOT NULL DEFAULT '#',
    added_at INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL DEFAULT 0,
    play_count INTEGER NOT NULL DEFAULT 0,
    last_played_at INTEGER NOT NULL DEFAULT 0,
    is_favorite INTEGER NOT NULL DEFAULT 0,
    rating_steps INTEGER
) STRICT;

-- Covering and B-tree indexes for fast 100k+ virtual sorting & lookup (zero table seeks)
CREATE INDEX IF NOT EXISTS tracks_sort_title_idx ON tracks(sort_title_blob, rowid_seq, index_letter, duration);
CREATE INDEX IF NOT EXISTS tracks_sort_artist_idx ON tracks(sort_artist_blob, sort_album_blob, disc_number, track_number, rowid_seq, index_letter, duration);
CREATE INDEX IF NOT EXISTS tracks_sort_album_idx ON tracks(sort_album_blob, disc_number, track_number, rowid_seq, index_letter, duration);
CREATE INDEX IF NOT EXISTS tracks_sort_duration_idx ON tracks(duration, sort_title_blob, rowid_seq, index_letter);
CREATE INDEX IF NOT EXISTS tracks_sort_sr_idx ON tracks(sample_rate, sort_title_blob, rowid_seq, index_letter, duration);
CREATE INDEX IF NOT EXISTS tracks_sort_added_idx ON tracks(added_at DESC, rowid_seq, index_letter, duration);
CREATE INDEX IF NOT EXISTS tracks_sort_played_idx ON tracks(last_played_at DESC, rowid_seq, index_letter, duration);
CREATE INDEX IF NOT EXISTS tracks_sort_plays_idx ON tracks(play_count DESC, rowid_seq, index_letter, duration);
CREATE INDEX IF NOT EXISTS tracks_sort_letter_idx ON tracks(index_letter, sort_title_blob, rowid_seq, duration);
CREATE INDEX IF NOT EXISTS tracks_album_key_idx ON tracks(album_key, disc_number, track_number, rowid_seq);
CREATE INDEX IF NOT EXISTS tracks_logical_idx ON tracks(logical_track_key);
CREATE INDEX IF NOT EXISTS tracks_recording_idx ON tracks(recording_key);
CREATE INDEX IF NOT EXISTS tracks_dir_idx ON tracks(dir_path);
CREATE INDEX IF NOT EXISTS tracks_file_key_idx ON tracks(file_key);
CREATE INDEX IF NOT EXISTS tracks_portable_idx ON tracks(portable_path);
CREATE INDEX IF NOT EXISTS tracks_portable_rev_idx ON tracks(portable_path_rev);
CREATE INDEX IF NOT EXISTS tracks_source_idx ON tracks(source, source_track_id);

CREATE TABLE IF NOT EXISTS track_ext (
    track_id TEXT PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
    replaygain_json TEXT,
    cue_meta_json TEXT,
    external_urls_json TEXT,
    extra_tags_json TEXT,
    source_payload_json TEXT
) STRICT;

CREATE TABLE IF NOT EXISTS track_artist_credits (
    track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    ord INTEGER NOT NULL,
    artist_key TEXT NOT NULL,
    artist_name TEXT NOT NULL,
    role TEXT NOT NULL DEFAULT 'primary',
    PRIMARY KEY(track_id, ord, role)
) STRICT;

CREATE INDEX IF NOT EXISTS track_artist_credits_artist_idx ON track_artist_credits(artist_key, track_id);

-- FTS5 trigram index synced automatically from tracks content table
CREATE VIRTUAL TABLE IF NOT EXISTS tracks_fts USING fts5(
    title,
    artist,
    album,
    pinyin_title,
    pinyin_artist,
    pinyin_album,
    file_name,
    genre,
    content='tracks',
    content_rowid='rowid_seq',
    tokenize='trigram'
);

CREATE TRIGGER IF NOT EXISTS tracks_fts_ai AFTER INSERT ON tracks BEGIN
    INSERT INTO tracks_fts(rowid, title, artist, album, pinyin_title, pinyin_artist, pinyin_album, file_name, genre)
    VALUES (new.rowid_seq, new.title, new.artist, new.album, new.pinyin_title, new.pinyin_artist, new.pinyin_album, new.file_name, new.genre);
END;

CREATE TRIGGER IF NOT EXISTS tracks_fts_ad AFTER DELETE ON tracks BEGIN
    INSERT INTO tracks_fts(tracks_fts, rowid, title, artist, album, pinyin_title, pinyin_artist, pinyin_album, file_name, genre)
    VALUES ('delete', old.rowid_seq, old.title, old.artist, old.album, old.pinyin_title, old.pinyin_artist, old.pinyin_album, old.file_name, old.genre);
END;

CREATE TRIGGER IF NOT EXISTS tracks_fts_au AFTER UPDATE OF title, artist, album, pinyin_title, pinyin_artist, pinyin_album, file_name, genre ON tracks BEGIN
    INSERT INTO tracks_fts(tracks_fts, rowid, title, artist, album, pinyin_title, pinyin_artist, pinyin_album, file_name, genre)
    VALUES ('delete', old.rowid_seq, old.title, old.artist, old.album, old.pinyin_title, old.pinyin_artist, old.pinyin_album, old.file_name, old.genre);
    INSERT INTO tracks_fts(rowid, title, artist, album, pinyin_title, pinyin_artist, pinyin_album, file_name, genre)
    VALUES (new.rowid_seq, new.title, new.artist, new.album, new.pinyin_title, new.pinyin_artist, new.pinyin_album, new.file_name, new.genre);
END;

-- =========================================================================
-- 3. Multi-Version Groups, Catalog & Entity Metadata
-- =========================================================================

CREATE TABLE IF NOT EXISTS version_groups (
    group_id TEXT PRIMARY KEY,
    recording_key TEXT NOT NULL UNIQUE,
    primary_source_key TEXT,
    selection_mode TEXT NOT NULL DEFAULT 'auto',
    title TEXT NOT NULL DEFAULT '',
    artist TEXT NOT NULL DEFAULT '',
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS version_group_sources (
    group_id TEXT NOT NULL REFERENCES version_groups(group_id) ON DELETE CASCADE,
    source_key TEXT NOT NULL,
    track_id TEXT,
    source TEXT NOT NULL DEFAULT 'local',
    quality_score REAL NOT NULL DEFAULT 0.0,
    is_available INTEGER NOT NULL DEFAULT 1,
    metadata_json TEXT NOT NULL DEFAULT '{}',
    updated_at INTEGER NOT NULL,
    PRIMARY KEY(group_id, source_key)
) STRICT;

CREATE TABLE IF NOT EXISTS catalog_recordings (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    artist_credit TEXT NOT NULL DEFAULT '',
    duration REAL,
    isrc TEXT,
    mbid TEXT,
    payload_json TEXT NOT NULL DEFAULT '{}',
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS catalog_releases (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    artist_credit TEXT NOT NULL DEFAULT '',
    release_date TEXT,
    country TEXT,
    barcode TEXT,
    mbid TEXT,
    payload_json TEXT NOT NULL DEFAULT '{}',
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS catalog_artists (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    sort_name TEXT NOT NULL DEFAULT '',
    mbid TEXT,
    payload_json TEXT NOT NULL DEFAULT '{}',
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS catalog_works (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    mbid TEXT,
    payload_json TEXT NOT NULL DEFAULT '{}',
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS catalog_track_bindings (
    track_id TEXT PRIMARY KEY,
    recording_id TEXT REFERENCES catalog_recordings(id) ON DELETE SET NULL,
    release_id TEXT REFERENCES catalog_releases(id) ON DELETE SET NULL,
    confidence REAL NOT NULL DEFAULT 0.0,
    method TEXT NOT NULL DEFAULT '',
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS catalog_entity_sources (
    entity_kind TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    source TEXT NOT NULL,
    source_entity_id TEXT NOT NULL,
    confidence REAL NOT NULL DEFAULT 0.0,
    payload_json TEXT NOT NULL DEFAULT '{}',
    updated_at INTEGER NOT NULL,
    PRIMARY KEY(entity_kind, entity_id, source, source_entity_id)
) STRICT;

CREATE TABLE IF NOT EXISTS metadata_entities (
    entity_key TEXT PRIMARY KEY,
    entity_kind TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    payload_json TEXT NOT NULL DEFAULT '{}',
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS metadata_field_provenance (
    entity_key TEXT NOT NULL REFERENCES metadata_entities(entity_key) ON DELETE CASCADE,
    field_name TEXT NOT NULL,
    source TEXT NOT NULL,
    confidence REAL NOT NULL DEFAULT 0.0,
    value_json TEXT NOT NULL DEFAULT 'null',
    updated_at INTEGER NOT NULL,
    PRIMARY KEY(entity_key, field_name, source)
) STRICT;

CREATE TABLE IF NOT EXISTS classification_dimension_values (
    target_key TEXT NOT NULL,
    dimension TEXT NOT NULL,
    value TEXT NOT NULL,
    source TEXT NOT NULL DEFAULT 'user',
    confidence REAL NOT NULL DEFAULT 1.0,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY(target_key, dimension, value)
) STRICT;

-- =========================================================================
-- 4. Genres (Acyclic DAG), Tags, Ratings, Preferences & Focus
-- =========================================================================

CREATE TABLE IF NOT EXISTS music_genres (
    id TEXT PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    is_builtin INTEGER NOT NULL DEFAULT 0,
    description TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS music_genre_aliases (
    alias TEXT PRIMARY KEY,
    genre_id TEXT NOT NULL REFERENCES music_genres(id) ON DELETE CASCADE
) STRICT;

CREATE TABLE IF NOT EXISTS music_genre_edges (
    parent_genre_id TEXT NOT NULL REFERENCES music_genres(id) ON DELETE CASCADE,
    child_genre_id TEXT NOT NULL REFERENCES music_genres(id) ON DELETE CASCADE,
    PRIMARY KEY(parent_genre_id, child_genre_id),
    CHECK(parent_genre_id <> child_genre_id)
) STRICT;

CREATE TABLE IF NOT EXISTS music_genre_entity_links (
    target_key TEXT NOT NULL,
    genre_id TEXT NOT NULL REFERENCES music_genres(id) ON DELETE CASCADE,
    source TEXT NOT NULL DEFAULT 'user',
    updated_at INTEGER NOT NULL,
    PRIMARY KEY(target_key, genre_id)
) STRICT;

CREATE TABLE IF NOT EXISTS personal_rating_values (
    target_key TEXT PRIMARY KEY,
    steps INTEGER CHECK(steps IS NULL OR (steps >= 1 AND steps <= 10)),
    updated_at INTEGER NOT NULL,
    revision INTEGER NOT NULL DEFAULT 1
) STRICT;

CREATE TABLE IF NOT EXISTS personal_rating_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    target_key TEXT NOT NULL,
    steps INTEGER,
    changed_at INTEGER NOT NULL,
    source TEXT NOT NULL DEFAULT 'local'
) STRICT;

CREATE TABLE IF NOT EXISTS personal_preference_values (
    target_key TEXT PRIMARY KEY,
    state TEXT NOT NULL CHECK(state IN ('none', 'favorite', 'ban')),
    updated_at INTEGER NOT NULL,
    revision INTEGER NOT NULL DEFAULT 1
) STRICT;

CREATE TABLE IF NOT EXISTS personal_preference_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    target_key TEXT NOT NULL,
    state TEXT NOT NULL CHECK(state IN ('none', 'favorite', 'ban')),
    changed_at INTEGER NOT NULL,
    source TEXT NOT NULL DEFAULT 'local'
) STRICT;

CREATE TABLE IF NOT EXISTS personal_tags (
    id TEXT PRIMARY KEY,
    normalized_name TEXT NOT NULL UNIQUE,
    display_name TEXT NOT NULL,
    color TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS personal_tag_assignments (
    tag_id TEXT NOT NULL REFERENCES personal_tags(id) ON DELETE CASCADE,
    target_key TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY(tag_id, target_key)
) STRICT;

CREATE TABLE IF NOT EXISTS personal_tag_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    tag_id TEXT NOT NULL,
    target_key TEXT NOT NULL,
    action TEXT NOT NULL CHECK(action IN ('add', 'remove')),
    changed_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS personal_focus_presets (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    ast_json TEXT NOT NULL,
    sort_order INTEGER NOT NULL DEFAULT 0,
    is_pinned INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS personal_focus_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    preset_id TEXT,
    ast_json TEXT NOT NULL,
    used_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS music_exploration_items (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    target_key TEXT NOT NULL,
    title TEXT NOT NULL DEFAULT '',
    subtitle TEXT NOT NULL DEFAULT '',
    score REAL NOT NULL DEFAULT 0.0,
    metadata_json TEXT NOT NULL DEFAULT '{}',
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS music_exploration_aliases (
    alias_key TEXT PRIMARY KEY,
    canonical_key TEXT NOT NULL
) STRICT;

-- =========================================================================
-- 5. Playlists (Normalized Local, Favorites, Aggregate & Imported)
-- =========================================================================

CREATE TABLE IF NOT EXISTS playlists (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'manual',
    description TEXT NOT NULL DEFAULT '',
    cover_ref TEXT,
    is_favorites_backing INTEGER NOT NULL DEFAULT 0,
    aggregate_rule_json TEXT,
    external_source_path TEXT,
    revision INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS playlist_items (
    playlist_id TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    entry_id TEXT NOT NULL,
    track_id TEXT NOT NULL,
    source TEXT NOT NULL DEFAULT 'local',
    portable_path TEXT NOT NULL DEFAULT '',
    portable_path_rev TEXT NOT NULL DEFAULT '',
    snapshot_json TEXT,
    added_at INTEGER NOT NULL,
    PRIMARY KEY(playlist_id, entry_id)
) STRICT;

CREATE INDEX IF NOT EXISTS playlist_items_pos_idx ON playlist_items(playlist_id, position);
CREATE INDEX IF NOT EXISTS playlist_items_track_idx ON playlist_items(track_id);
CREATE INDEX IF NOT EXISTS playlist_items_path_idx ON playlist_items(portable_path);
CREATE INDEX IF NOT EXISTS playlist_items_path_rev_idx ON playlist_items(portable_path_rev);

-- =========================================================================
-- 6. Listening Stats, Lyrics Overrides & Playback Bookmarks
-- =========================================================================

CREATE TABLE IF NOT EXISTS listening_track_stats (
    stat_key TEXT PRIMARY KEY,
    title TEXT NOT NULL DEFAULT '',
    artist TEXT NOT NULL DEFAULT '',
    cover TEXT,
    cover_source TEXT,
    seconds REAL NOT NULL DEFAULT 0.0,
    plays INTEGER NOT NULL DEFAULT 0,
    skips INTEGER NOT NULL DEFAULT 0,
    completions INTEGER NOT NULL DEFAULT 0,
    first_played_at INTEGER NOT NULL DEFAULT 0,
    last_played_at INTEGER NOT NULL DEFAULT 0,
    source_ids_json TEXT NOT NULL DEFAULT '[]',
    track_snapshot_json TEXT,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS listening_daily_stats (
    day_key TEXT NOT NULL,
    stat_key TEXT NOT NULL,
    seconds REAL NOT NULL DEFAULT 0.0,
    plays INTEGER NOT NULL DEFAULT 0,
    skips INTEGER NOT NULL DEFAULT 0,
    completions INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY(day_key, stat_key)
) STRICT;

CREATE INDEX IF NOT EXISTS listening_daily_stat_idx ON listening_daily_stats(stat_key, day_key);

CREATE TABLE IF NOT EXISTS lyrics_overrides (
    track_id TEXT PRIMARY KEY,
    lrc_path TEXT,
    offset_ms INTEGER NOT NULL DEFAULT 0,
    format TEXT NOT NULL DEFAULT 'lrc',
    inline_text TEXT,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS bookmarks (
    id TEXT PRIMARY KEY,
    track_id TEXT NOT NULL,
    title TEXT NOT NULL DEFAULT '',
    position_sec REAL NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE INDEX IF NOT EXISTS bookmarks_track_idx ON bookmarks(track_id, position_sec);

-- =========================================================================
-- 7. Queues, Snapshots, 20-Step Undo History & References
-- =========================================================================

CREATE TABLE IF NOT EXISTS queues (
    id TEXT PRIMARY KEY,
    state TEXT NOT NULL DEFAULT 'ready' CHECK(state IN ('ready', 'building', 'abandoned')),
    ordering TEXT NOT NULL DEFAULT 'original' CHECK(ordering IN ('original', 'shuffle')),
    play_mode TEXT CHECK(play_mode IS NULL OR play_mode IN ('sequential', 'loop', 'repeat_one', 'shuffle')),
    selected_entry TEXT,
    total_count INTEGER NOT NULL DEFAULT 0,
    revision INTEGER NOT NULL DEFAULT 1,
    source_kind TEXT NOT NULL DEFAULT 'manual',
    source_meta_json TEXT NOT NULL DEFAULT '{}',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS queue_entries (
    queue_id TEXT NOT NULL REFERENCES queues(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    original_position INTEGER NOT NULL,
    entry_id TEXT NOT NULL,
    track_id TEXT NOT NULL,
    PRIMARY KEY(queue_id, entry_id)
) STRICT;

CREATE INDEX IF NOT EXISTS queue_entries_pos_idx ON queue_entries(queue_id, position);
CREATE INDEX IF NOT EXISTS queue_entries_orig_idx ON queue_entries(queue_id, original_position);
CREATE INDEX IF NOT EXISTS queue_entries_track_idx ON queue_entries(queue_id, track_id);

CREATE TABLE IF NOT EXISTS queue_snapshots (
    queue_id TEXT NOT NULL REFERENCES queues(id) ON DELETE CASCADE,
    entry_id TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    PRIMARY KEY(queue_id, entry_id)
) STRICT;

CREATE TABLE IF NOT EXISTS queue_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    queue_id TEXT NOT NULL REFERENCES queues(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('insert', 'remove', 'move', 'order', 'clear')),
    payload_json TEXT NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;

CREATE INDEX IF NOT EXISTS queue_history_rev_idx ON queue_history(queue_id, revision, id);

CREATE TABLE IF NOT EXISTS queue_history_entries (
    history_id INTEGER NOT NULL REFERENCES queue_history(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    original_position INTEGER NOT NULL,
    entry_id TEXT NOT NULL,
    track_id TEXT NOT NULL,
    snapshot_json TEXT,
    PRIMARY KEY(history_id, entry_id)
) STRICT;

CREATE TABLE IF NOT EXISTS queue_references (
    owner TEXT NOT NULL,
    queue_id TEXT NOT NULL REFERENCES queues(id) ON DELETE CASCADE,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY(owner, queue_id)
) STRICT;

-- =========================================================================
-- 8. App KV Domains, Legacy Incremental Sync Watermarks & Revisions
-- =========================================================================

CREATE TABLE IF NOT EXISTS app_kv_domains (
    domain TEXT PRIMARY KEY,
    revision INTEGER NOT NULL DEFAULT 1,
    payload_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS legacy_sync_watermarks (
    domain TEXT PRIMARY KEY,
    watermark_revision INTEGER NOT NULL DEFAULT 0,
    watermark_ms INTEGER NOT NULL DEFAULT 0,
    watermark_text TEXT NOT NULL DEFAULT '',
    source_mtime_ms INTEGER NOT NULL DEFAULT 0,
    source_size INTEGER NOT NULL DEFAULT 0,
    synced_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS library_history (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    revision INTEGER NOT NULL,
    kind TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS browse_revisions (
    scope TEXT PRIMARY KEY,
    revision INTEGER NOT NULL DEFAULT 1,
    updated_at INTEGER NOT NULL
) STRICT;

COMMIT;
"#;

const DDL_V1_SEED_ONLY: &str = r#"
INSERT OR IGNORE INTO browse_revisions(scope, revision, updated_at) VALUES ('library', 1, 0);
INSERT OR IGNORE INTO browse_revisions(scope, revision, updated_at) VALUES ('metadata', 1, 0);
INSERT OR IGNORE INTO browse_revisions(scope, revision, updated_at) VALUES ('playlists', 1, 0);
"#;
