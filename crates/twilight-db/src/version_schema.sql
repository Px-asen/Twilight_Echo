CREATE TABLE version_import_baselines(origin TEXT PRIMARY KEY,revision INTEGER NOT NULL,payload_json TEXT NOT NULL CHECK(json_valid(payload_json))) STRICT;
INSERT INTO version_import_baselines
    SELECT '',w.watermark_revision,d.payload_json FROM legacy_sync_watermarks w
    JOIN app_kv_domains d ON d.domain='core:versions' WHERE w.domain='core_versions';
-- The source picker includes cached snapshots, even for a song not in the playlist's rows.
-- Preserve source insertion order without duplicating member snapshots.
CREATE TABLE version_playlist_sources(
    playlist_id TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    track_id TEXT NOT NULL,position INTEGER NOT NULL,retained_json TEXT,
    PRIMARY KEY(playlist_id,track_id)
) STRICT;
INSERT INTO version_playlist_sources
    SELECT p.id,j.key,j.id,CASE WHEN NOT EXISTS(SELECT 1 FROM playlist_items i WHERE i.playlist_id=p.id AND i.track_id=j.key AND json(i.snapshot_json)=json(j.value)) THEN j.value END
    FROM playlists p JOIN legacy_playlist_imports l ON l.playlist_id=p.id AND l.applied_revision=p.revision
    JOIN json_each(l.source_document_json,'$.trackSnapshots') j WHERE l.keep_local=0 AND l.conflict IS NULL;
