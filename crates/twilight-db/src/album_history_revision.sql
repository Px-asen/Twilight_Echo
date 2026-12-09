-- Only recent-play order depends on listening identities and timestamps.
INSERT OR IGNORE INTO browse_revisions(scope,revision,updated_at) VALUES('albumHistory',1,0);
CREATE TRIGGER album_history_insert AFTER INSERT ON listening_track_stats BEGIN
  UPDATE browse_revisions SET revision=revision+1,updated_at=NEW.updated_at WHERE scope='albumHistory';
END;
CREATE TRIGGER album_history_delete AFTER DELETE ON listening_track_stats BEGIN
  UPDATE browse_revisions SET revision=revision+1,updated_at=OLD.updated_at WHERE scope='albumHistory';
END;
CREATE TRIGGER album_history_update AFTER UPDATE OF last_played_at,track_snapshot_json,source_ids_json ON listening_track_stats
WHEN OLD.last_played_at!=NEW.last_played_at OR OLD.source_ids_json!=NEW.source_ids_json
  OR json_extract(OLD.track_snapshot_json,'$.id') IS NOT json_extract(NEW.track_snapshot_json,'$.id') BEGIN
  UPDATE browse_revisions SET revision=revision+1,updated_at=NEW.updated_at WHERE scope='albumHistory';
END;

-- Native play starts are recorded by the acknowledged transport, not by UI clicks.
CREATE TABLE album_native_last_played(
  track_id TEXT PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
  played_at INTEGER NOT NULL
) STRICT;
