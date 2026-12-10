-- A source import brings its own matcher revisions in the same transaction. Native changes
-- advance those revisions even if the old content subsequently returns (A -> B -> A).
CREATE TABLE identity_input_import_guard(id INTEGER PRIMARY KEY CHECK(id=1)) STRICT;
CREATE TRIGGER identity_input_entity AFTER UPDATE OF title,artist,kind ON catalog_entities
WHEN NOT EXISTS(SELECT 1 FROM identity_input_import_guard) AND (old.title IS NOT new.title OR old.artist IS NOT new.artist OR old.kind IS NOT new.kind) BEGIN
 INSERT INTO metadata_identification_inputs VALUES(new.id,1) ON CONFLICT(entity_id) DO UPDATE SET revision=revision+1;
END;
CREATE TRIGGER identity_input_source_old BEFORE UPDATE ON catalog_sources
WHEN NOT EXISTS(SELECT 1 FROM identity_input_import_guard) AND (old.availability IS NOT new.availability OR old.release_id IS NOT new.release_id OR old.recording_id IS NOT new.recording_id OR old.provider IS NOT new.provider OR old.track_id IS NOT new.track_id OR old.source_key IS NOT new.source_key OR EXISTS(
  WITH basis(a,b) AS (SELECT json_extract(old.payload,'$.title','$.artist','$.artists','$.album','$.albumArtist','$.albumId','$.isrc','$.duration','$.discNumber','$.trackNumber','$.cueRange','$.identityTags'),json_extract(new.payload,'$.title','$.artist','$.artists','$.album','$.albumArtist','$.albumId','$.isrc','$.duration','$.discNumber','$.trackNumber','$.cueRange','$.identityTags'))
  SELECT 1 FROM basis WHERE a IS NOT b AND (
    EXISTS(SELECT fullkey,CASE WHEN type IN ('integer','real') THEN 'number' ELSE type END,atom FROM json_tree(a) EXCEPT SELECT fullkey,CASE WHEN type IN ('integer','real') THEN 'number' ELSE type END,atom FROM json_tree(b))
    OR EXISTS(SELECT fullkey,CASE WHEN type IN ('integer','real') THEN 'number' ELSE type END,atom FROM json_tree(b) EXCEPT SELECT fullkey,CASE WHEN type IN ('integer','real') THEN 'number' ELSE type END,atom FROM json_tree(a))
  )
)) BEGIN
 INSERT INTO metadata_identification_inputs SELECT DISTINCT entity_id,1 FROM catalog_native_entity_sources WHERE source_id=old.id AND entity_id IS NOT NULL ON CONFLICT(entity_id) DO UPDATE SET revision=revision+1;
END;
CREATE TRIGGER identity_input_source_new AFTER UPDATE ON catalog_sources
WHEN NOT EXISTS(SELECT 1 FROM identity_input_import_guard) AND (old.availability IS NOT new.availability OR old.release_id IS NOT new.release_id OR old.recording_id IS NOT new.recording_id OR old.provider IS NOT new.provider OR old.track_id IS NOT new.track_id OR old.source_key IS NOT new.source_key OR EXISTS(
  WITH basis(a,b) AS (SELECT json_extract(old.payload,'$.title','$.artist','$.artists','$.album','$.albumArtist','$.albumId','$.isrc','$.duration','$.discNumber','$.trackNumber','$.cueRange','$.identityTags'),json_extract(new.payload,'$.title','$.artist','$.artists','$.album','$.albumArtist','$.albumId','$.isrc','$.duration','$.discNumber','$.trackNumber','$.cueRange','$.identityTags'))
  SELECT 1 FROM basis WHERE a IS NOT b AND (
    EXISTS(SELECT fullkey,CASE WHEN type IN ('integer','real') THEN 'number' ELSE type END,atom FROM json_tree(a) EXCEPT SELECT fullkey,CASE WHEN type IN ('integer','real') THEN 'number' ELSE type END,atom FROM json_tree(b))
    OR EXISTS(SELECT fullkey,CASE WHEN type IN ('integer','real') THEN 'number' ELSE type END,atom FROM json_tree(b) EXCEPT SELECT fullkey,CASE WHEN type IN ('integer','real') THEN 'number' ELSE type END,atom FROM json_tree(a))
  )
)) BEGIN
 INSERT INTO metadata_identification_inputs SELECT DISTINCT entity_id,1 FROM catalog_native_entity_sources WHERE source_id=new.id AND entity_id IS NOT NULL ON CONFLICT(entity_id) DO UPDATE SET revision=revision+1;
END;
CREATE TRIGGER identity_input_insert AFTER INSERT ON catalog_sources
WHEN NOT EXISTS(SELECT 1 FROM identity_input_import_guard) BEGIN
 INSERT INTO metadata_identification_inputs SELECT DISTINCT entity_id,1 FROM catalog_native_entity_sources WHERE source_id=new.id AND entity_id IS NOT NULL ON CONFLICT(entity_id) DO UPDATE SET revision=revision+1;
END;
CREATE TRIGGER identity_input_credit_added AFTER INSERT ON catalog_source_artists
WHEN NOT EXISTS(SELECT 1 FROM identity_input_import_guard) BEGIN
 INSERT INTO metadata_identification_inputs VALUES(new.artist_id,1) ON CONFLICT(entity_id) DO UPDATE SET revision=revision+1;
END;
CREATE TRIGGER identity_input_credit_removed BEFORE DELETE ON catalog_source_artists
WHEN NOT EXISTS(SELECT 1 FROM identity_input_import_guard) BEGIN
 INSERT INTO metadata_identification_inputs VALUES(old.artist_id,1) ON CONFLICT(entity_id) DO UPDATE SET revision=revision+1;
END;
