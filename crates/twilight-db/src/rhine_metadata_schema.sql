-- Rebuildable compatibility cursors; authoritative edits remain in the shared genre store.
CREATE TABLE music_genre_legacy_documents(plugin_id TEXT PRIMARY KEY,
 revision INTEGER NOT NULL,content_revision INTEGER NOT NULL,cursor TEXT NOT NULL,
 complete INTEGER NOT NULL,rules TEXT NOT NULL) STRICT;
CREATE TABLE music_genre_legacy_albums(plugin_id TEXT NOT NULL,
 legacy_id TEXT NOT NULL,payload TEXT NOT NULL,PRIMARY KEY(plugin_id,legacy_id)) STRICT;
CREATE TABLE music_genre_legacy_targets(plugin_id TEXT NOT NULL,
 legacy_id TEXT NOT NULL,collection_id TEXT NOT NULL,
 PRIMARY KEY(plugin_id,legacy_id,collection_id)) STRICT;
-- Match the original source owner's album/binding ON DELETE CASCADE contract.
CREATE TRIGGER native_legacy_album_deleted AFTER DELETE ON metadata_legacy_albums BEGIN
 DELETE FROM metadata_legacy_bindings WHERE plugin_id=old.plugin_id AND legacy_id=old.legacy_id;
END;
