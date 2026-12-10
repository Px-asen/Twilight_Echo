CREATE TABLE catalog_entities (
    id TEXT PRIMARY KEY, kind TEXT NOT NULL CHECK(kind IN ('recording','release','artist','album_project')),
    title TEXT NOT NULL, artist TEXT NOT NULL, identity TEXT NOT NULL CHECK(identity IN ('source','manual'))
) STRICT;
CREATE INDEX catalog_entities_kind ON catalog_entities(kind,title COLLATE NOCASE,id);
CREATE TABLE catalog_sources (
    id TEXT PRIMARY KEY, source_key TEXT NOT NULL UNIQUE, provider TEXT NOT NULL, track_id TEXT NOT NULL,
    recording_id TEXT NOT NULL, release_id TEXT, album_key TEXT, payload TEXT NOT NULL,
    availability TEXT NOT NULL CHECK(availability IN ('indexed','unknown','missing'))
) STRICT;
CREATE INDEX catalog_source_track ON catalog_sources(provider,track_id);
CREATE INDEX catalog_source_recording ON catalog_sources(recording_id);
CREATE INDEX catalog_source_release ON catalog_sources(release_id);
CREATE TABLE catalog_aliases(namespace TEXT NOT NULL,key TEXT NOT NULL,entity_id TEXT NOT NULL,PRIMARY KEY(namespace,key)) STRICT;
CREATE TABLE catalog_source_artists(source_id TEXT NOT NULL,artist_id TEXT NOT NULL,PRIMARY KEY(source_id,artist_id)) STRICT;
CREATE INDEX catalog_artist_sources ON catalog_source_artists(artist_id,source_id);
CREATE TABLE catalog_memberships(owner TEXT NOT NULL,source_id TEXT NOT NULL,PRIMARY KEY(owner,source_id)) STRICT;
CREATE INDEX catalog_membership_sources ON catalog_memberships(source_id);
CREATE TABLE catalog_facts(source_id TEXT NOT NULL,entity_id TEXT NOT NULL,field TEXT NOT NULL,value TEXT NOT NULL,origin TEXT NOT NULL,PRIMARY KEY(source_id,entity_id,field)) STRICT;
CREATE INDEX catalog_entity_facts ON catalog_facts(entity_id,source_id);
CREATE TABLE catalog_release_projects(release_id TEXT PRIMARY KEY,project_id TEXT NOT NULL UNIQUE) STRICT;
CREATE TABLE catalog_versions(scope TEXT NOT NULL,id TEXT NOT NULL,entity_id TEXT NOT NULL,label TEXT NOT NULL,preferred_source TEXT,family_id TEXT,preferred_version TEXT,PRIMARY KEY(scope,id)) STRICT;
CREATE TABLE catalog_version_sources(scope TEXT NOT NULL,source_key TEXT NOT NULL,version_id TEXT NOT NULL,PRIMARY KEY(scope,source_key)) STRICT;
CREATE TABLE catalog_state(key TEXT PRIMARY KEY,value TEXT NOT NULL) STRICT;
CREATE TABLE catalog_pending(track_id TEXT PRIMARY KEY) STRICT;
CREATE VIEW catalog_native_bindings AS SELECT s.*,
    coalesce(tv.entity_id,s.recording_id) AS recording,
    coalesce(av.entity_id,s.release_id) AS release,
    CASE WHEN tv.preferred_source=s.source_key THEN 1 ELSE 0 END AS preferred_recording,
    CASE WHEN av.preferred_source=s.album_key THEN 1 ELSE 0 END AS preferred_release
    FROM catalog_sources s
    LEFT JOIN catalog_version_sources ts ON ts.scope='tracks' AND ts.source_key=s.source_key
    LEFT JOIN catalog_versions tv ON tv.scope=ts.scope AND tv.id=ts.version_id
    LEFT JOIN catalog_version_sources als ON als.scope='albums' AND als.source_key=s.album_key
    LEFT JOIN catalog_versions av ON av.scope=als.scope AND av.id=als.version_id;
CREATE VIEW catalog_native_entity_sources AS
    SELECT recording AS entity_id,id AS source_id FROM catalog_native_bindings
    UNION ALL SELECT release,id FROM catalog_native_bindings WHERE release IS NOT NULL
    UNION ALL SELECT artist_id,source_id FROM catalog_source_artists
    UNION ALL SELECT p.project_id,s.id FROM catalog_native_bindings s JOIN catalog_release_projects p ON p.release_id=s.release;
CREATE TABLE catalog_album_projects(id TEXT PRIMARY KEY,title TEXT NOT NULL,artist_credit TEXT NOT NULL DEFAULT '',payload_json TEXT NOT NULL DEFAULT '{}',updated_at INTEGER NOT NULL) STRICT;
CREATE TABLE catalog_import_rows(source_root TEXT NOT NULL,table_name TEXT NOT NULL,row_key TEXT NOT NULL,applied_json TEXT NOT NULL,PRIMARY KEY(source_root,table_name,row_key)) STRICT;
