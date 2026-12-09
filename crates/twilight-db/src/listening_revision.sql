-- Previews and their destructive confirmations must refer to the same listening history.
INSERT OR IGNORE INTO browse_revisions(scope,revision,updated_at) VALUES('statistics',1,0);
CREATE TRIGGER IF NOT EXISTS stats_day_insert AFTER INSERT ON listening_daily_stats BEGIN
  UPDATE browse_revisions SET revision=revision+1 WHERE scope='statistics';
END;
CREATE TRIGGER IF NOT EXISTS stats_day_update AFTER UPDATE ON listening_daily_stats BEGIN
  UPDATE browse_revisions SET revision=revision+1 WHERE scope='statistics';
END;
CREATE TRIGGER IF NOT EXISTS stats_day_delete AFTER DELETE ON listening_daily_stats BEGIN
  UPDATE browse_revisions SET revision=revision+1 WHERE scope='statistics';
END;
CREATE TRIGGER IF NOT EXISTS stats_track_insert AFTER INSERT ON listening_track_stats BEGIN
  UPDATE browse_revisions SET revision=revision+1 WHERE scope='statistics';
END;
CREATE TRIGGER IF NOT EXISTS stats_track_update AFTER UPDATE ON listening_track_stats BEGIN
  UPDATE browse_revisions SET revision=revision+1 WHERE scope='statistics';
END;
CREATE TRIGGER IF NOT EXISTS stats_track_delete AFTER DELETE ON listening_track_stats BEGIN
  UPDATE browse_revisions SET revision=revision+1 WHERE scope='statistics';
END;
