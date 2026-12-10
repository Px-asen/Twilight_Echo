-- A saved state of 'none' is a receipt, not an absent row.
ALTER TABLE personal_preference_history ADD COLUMN revision INTEGER;
ALTER TABLE personal_preference_history ADD COLUMN reason TEXT;
ALTER TABLE personal_preference_history ADD COLUMN legacy_seq INTEGER;
CREATE UNIQUE INDEX personal_preference_history_import ON personal_preference_history(legacy_seq);
CREATE INDEX personal_preference_history_target ON personal_preference_history(target_key,(source='electron-v9-backfill'),id DESC);
UPDATE personal_preference_history SET reason=CASE
  WHEN source='native-search' AND state='favorite' THEN 'playlist_favorite'
  WHEN source='native-search' AND state='none' THEN 'playlist_unfavorite'
  WHEN state='none' THEN 'clear' ELSE 'set' END;
CREATE TABLE release_preference_import_values(
  target_key TEXT PRIMARY KEY,state TEXT NOT NULL,revision INTEGER NOT NULL,updated_at INTEGER NOT NULL
) STRICT;
-- Exact artist references may share an already confirmed identity; display names never qualify.
CREATE TABLE music_exploration_refs(provider TEXT NOT NULL,kind TEXT NOT NULL,id_type TEXT NOT NULL,
  value TEXT NOT NULL,entity_id TEXT NOT NULL,PRIMARY KEY(provider,kind,id_type,value)) STRICT;
CREATE INDEX music_exploration_refs_entity ON music_exploration_refs(entity_id);

INSERT INTO browse_revisions(scope,revision,updated_at) VALUES('preferences',0,0);
CREATE TRIGGER preferences_value_insert AFTER INSERT ON personal_preference_values BEGIN
  UPDATE browse_revisions SET revision=revision+1 WHERE scope='preferences';
END;
CREATE TRIGGER preferences_value_update AFTER UPDATE ON personal_preference_values
WHEN OLD.state IS NOT NEW.state OR OLD.revision!=NEW.revision OR OLD.updated_at!=NEW.updated_at BEGIN
  UPDATE browse_revisions SET revision=revision+1 WHERE scope='preferences';
END;
CREATE TRIGGER preferences_value_delete AFTER DELETE ON personal_preference_values BEGIN
  UPDATE browse_revisions SET revision=revision+1 WHERE scope='preferences';
END;
CREATE TRIGGER preferences_link_insert AFTER INSERT ON metadata_identity_links
WHEN NEW.kind IN ('recording','release','artist') AND NEW.state='confirmed' BEGIN
  UPDATE browse_revisions SET revision=revision+1 WHERE scope='preferences';
END;
CREATE TRIGGER preferences_link_update AFTER UPDATE ON metadata_identity_links
WHEN NEW.kind IN ('recording','release','artist') AND (OLD.state='confirmed' OR NEW.state='confirmed')
 AND (OLD.state!=NEW.state OR OLD.revision!=NEW.revision OR OLD.target_id IS NOT NEW.target_id) BEGIN
  UPDATE browse_revisions SET revision=revision+1 WHERE scope='preferences';
END;
CREATE TRIGGER preferences_link_delete AFTER DELETE ON metadata_identity_links
WHEN OLD.kind IN ('recording','release','artist') AND OLD.state='confirmed' BEGIN
  UPDATE browse_revisions SET revision=revision+1 WHERE scope='preferences';
END;
-- Existing recording/track writers keep their entry points. All new receipts record the
-- effective per-value revision in the same transaction, including their failure paths.
CREATE TRIGGER preferences_native_receipt AFTER INSERT ON personal_preference_history
WHEN NEW.reason IS NULL AND NEW.legacy_seq IS NULL BEGIN
  UPDATE personal_preference_history SET
    revision=(SELECT revision FROM personal_preference_values WHERE target_key=NEW.target_key),
    reason=CASE WHEN NEW.source='native-search' AND NEW.state='favorite' THEN 'playlist_favorite'
      WHEN NEW.source='native-search' AND NEW.state='none' THEN 'playlist_unfavorite'
      WHEN NEW.state='none' THEN 'clear' ELSE 'set' END
    WHERE id=NEW.id;
END;
