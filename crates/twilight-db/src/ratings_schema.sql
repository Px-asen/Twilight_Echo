-- Keep unversioned GPUI receipts: v7 never recorded their per-value revision.
ALTER TABLE personal_rating_history ADD COLUMN revision INTEGER;
ALTER TABLE personal_rating_history ADD COLUMN reason TEXT;
ALTER TABLE personal_rating_history ADD COLUMN legacy_seq INTEGER;
CREATE UNIQUE INDEX personal_rating_history_import ON personal_rating_history(legacy_seq);
CREATE INDEX personal_rating_history_target
  ON personal_rating_history(target_key,(source='electron-v7-backfill'),id DESC);
CREATE TABLE release_rating_import_values(
  target_key TEXT PRIMARY KEY, steps INTEGER, revision INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
UPDATE personal_rating_history SET reason=CASE WHEN steps IS NULL THEN 'clear' ELSE 'set' END;
INSERT INTO browse_revisions(scope,revision,updated_at) VALUES ('ratings',0,0);

-- Every writer, including the retained raw setter and legacy import, fences active editors.
CREATE TRIGGER ratings_value_insert AFTER INSERT ON personal_rating_values BEGIN
  UPDATE browse_revisions SET revision=revision+1 WHERE scope='ratings';
END;
CREATE TRIGGER ratings_value_update AFTER UPDATE ON personal_rating_values
WHEN OLD.steps IS NOT NEW.steps OR OLD.revision!=NEW.revision OR OLD.updated_at!=NEW.updated_at BEGIN
  UPDATE browse_revisions SET revision=revision+1 WHERE scope='ratings';
END;
CREATE TRIGGER ratings_value_delete AFTER DELETE ON personal_rating_values BEGIN
  UPDATE browse_revisions SET revision=revision+1 WHERE scope='ratings';
END;
CREATE TRIGGER ratings_identity_insert AFTER INSERT ON metadata_identity_links
WHEN NEW.kind IN ('release','recording') AND NEW.state='confirmed' BEGIN
  UPDATE browse_revisions SET revision=revision+1 WHERE scope='ratings';
END;
CREATE TRIGGER ratings_identity_update AFTER UPDATE ON metadata_identity_links
WHEN NEW.kind IN ('release','recording') AND (NEW.state='confirmed' OR OLD.state='confirmed')
 AND (OLD.revision!=NEW.revision OR OLD.state!=NEW.state OR OLD.target_id IS NOT NEW.target_id) BEGIN
  UPDATE browse_revisions SET revision=revision+1 WHERE scope='ratings';
END;
CREATE TRIGGER ratings_identity_delete AFTER DELETE ON metadata_identity_links
WHEN OLD.kind IN ('release','recording') AND OLD.state='confirmed' BEGIN
  UPDATE browse_revisions SET revision=revision+1 WHERE scope='ratings';
END;
