-- Electron's history cursor names catalog rowids *in the importing database*.
-- Keep that sequence separate from native rowids; a native-only catalog still
-- uses its own insertion order, exactly as a new Electron catalog would.
CREATE TABLE metadata_history_imports(
 source_root TEXT PRIMARY KEY, horizon INTEGER, verified INTEGER NOT NULL CHECK(verified IN (0,1))
) STRICT;
CREATE TABLE metadata_history_sequences(
 source_root TEXT NOT NULL, seq INTEGER NOT NULL, entity_id TEXT NOT NULL,
 PRIMARY KEY(source_root,seq), UNIQUE(source_root,entity_id)
) WITHOUT ROWID, STRICT;

-- A pre-15 import has no source-rowid or platform-staging receipt. Reading the
-- same original snapshot on a later import fills it without touching its jobs.
INSERT INTO metadata_history_imports
 SELECT source_root,max(CASE WHEN table_name='metadata_identification_schedule_state'
 THEN CAST(json_extract(applied_json,'$[1]') AS INTEGER) END),
 CASE WHEN max(table_name='catalog_sources' OR CAST(json_extract(applied_json,'$[1]') AS INTEGER)>0) THEN 0 ELSE 1 END
 FROM catalog_import_rows
 WHERE (table_name='metadata_identification_schedule_state' AND row_key='["history_horizon"]')
 OR (table_name='catalog_sources' AND json_extract(applied_json,'$[2]')<>'local')
 GROUP BY source_root;

CREATE VIEW native_imported_history_catalog AS
 SELECT s.seq AS rowid,s.entity_id AS id,e.kind FROM metadata_history_sequences s
 CROSS JOIN catalog_entities e ON e.id=s.entity_id
 WHERE s.source_root=(SELECT source_root FROM metadata_history_imports
    WHERE verified=1 AND horizon IS NOT NULL ORDER BY source_root LIMIT 1);

-- Individual lookups can seek either branch. For ordered pagination the
-- caller chooses its sequence directly; an inactive UNION branch can still
-- walk every row before SQLite yields the first row of the active branch.
CREATE VIEW native_metadata_history_catalog AS
 SELECT e.rowid AS rowid,e.id,e.kind FROM catalog_entities e
 WHERE NOT EXISTS(SELECT 1 FROM metadata_history_imports WHERE horizon IS NOT NULL)
 UNION ALL SELECT rowid,id,kind FROM native_imported_history_catalog;

CREATE TABLE catalog_imports(id TEXT PRIMARY KEY,revision INTEGER NOT NULL,sequence INTEGER NOT NULL) STRICT;
CREATE TABLE catalog_import_members(import_id TEXT NOT NULL,source_id TEXT NOT NULL,PRIMARY KEY(import_id,source_id)) WITHOUT ROWID, STRICT;
-- One reason for the producer and the settings screen. Prefer a known barrier to
-- classifying unknown members as removed merely because their projection is late.
CREATE VIEW native_metadata_auto_barrier AS SELECT CASE
 WHEN EXISTS(SELECT 1 FROM metadata_history_imports WHERE verified=0) THEN 'unverified_snapshot'
 WHEN (SELECT count(*) FROM metadata_history_imports WHERE horizon IS NOT NULL)>1 THEN 'multiple_histories'
 WHEN EXISTS(SELECT 1 FROM catalog_imports) THEN 'platform_staging'
 WHEN EXISTS(SELECT 1 FROM catalog_pending)
  OR CAST((SELECT value FROM catalog_state WHERE key='local_cursor') AS INTEGER)<CAST((SELECT value FROM catalog_state WHERE key='local_horizon') AS INTEGER)
  OR CAST((SELECT value FROM catalog_state WHERE key='project_cursor') AS INTEGER)<CAST((SELECT value FROM catalog_state WHERE key='project_horizon') AS INTEGER) THEN 'pending_projection'
 ELSE '' END AS reason;

CREATE INDEX metadata_identification_schedule_dirty ON metadata_identification_schedule(dirty,id);

-- Keep native scheduling input in the very same commit as the membership or
-- identity change. The migration copies the original outbox, not fresh demands.
CREATE TRIGGER metadata_schedule_input_insert AFTER INSERT ON metadata_identification_inputs
 WHEN NOT EXISTS(SELECT 1 FROM identity_input_import_guard) BEGIN
 INSERT INTO metadata_identification_schedule(entity_id,origin) VALUES(new.entity_id,'new')
 ON CONFLICT(entity_id) DO UPDATE SET dirty=1;
END;
CREATE TRIGGER metadata_schedule_input_update AFTER UPDATE ON metadata_identification_inputs
 WHEN NOT EXISTS(SELECT 1 FROM identity_input_import_guard) BEGIN
 INSERT INTO metadata_identification_schedule(entity_id,origin) VALUES(new.entity_id,'new')
 ON CONFLICT(entity_id) DO UPDATE SET dirty=1;
END;
CREATE TRIGGER metadata_schedule_member_insert AFTER INSERT ON catalog_memberships
 WHEN NOT EXISTS(SELECT 1 FROM identity_input_import_guard) BEGIN
 INSERT INTO metadata_identification_schedule(entity_id,origin)
 SELECT DISTINCT entity_id,'new' FROM catalog_native_entity_sources WHERE source_id=new.source_id AND entity_id IS NOT NULL
 ON CONFLICT(entity_id) DO UPDATE SET dirty=1;
END;
CREATE TRIGGER metadata_schedule_member_delete BEFORE DELETE ON catalog_memberships
 WHEN NOT EXISTS(SELECT 1 FROM identity_input_import_guard) BEGIN
 INSERT INTO metadata_identification_schedule(entity_id,origin)
 SELECT DISTINCT entity_id,'new' FROM catalog_native_entity_sources WHERE source_id=old.source_id AND entity_id IS NOT NULL
 ON CONFLICT(entity_id) DO UPDATE SET dirty=1;
END;
