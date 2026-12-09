-- Slots outlive deletion so migration recovery restores the same catalog position.
CREATE TABLE playlist_catalog_order (
    playlist_id TEXT PRIMARY KEY,
    position INTEGER NOT NULL CHECK(position >= 0)
) STRICT;
INSERT INTO playlist_catalog_order(playlist_id,position)
SELECT id,ROW_NUMBER() OVER (ORDER BY rowid)-1 FROM playlists;
CREATE INDEX playlist_catalog_order_position ON playlist_catalog_order(position,playlist_id);
CREATE TRIGGER playlist_catalog_order_insert AFTER INSERT ON playlists BEGIN
    INSERT OR IGNORE INTO playlist_catalog_order(playlist_id,position)
    VALUES(NEW.id,(SELECT COALESCE(MAX(position),-1)+1 FROM playlist_catalog_order));
END;
CREATE TABLE legacy_playlist_order_baselines (
    source_root TEXT PRIMARY KEY,
    applied_order_json TEXT NOT NULL,
    keep_local INTEGER NOT NULL DEFAULT 0 CHECK(keep_local IN (0,1))
) STRICT;
