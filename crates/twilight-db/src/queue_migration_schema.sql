CREATE TABLE legacy_queue_imports(
    source_root TEXT NOT NULL,queue_id TEXT NOT NULL,source_document_json TEXT,
    applied_revision INTEGER,PRIMARY KEY(source_root,queue_id)
) STRICT;
CREATE TABLE legacy_queue_history_ids(
    source_root TEXT NOT NULL,queue_id TEXT NOT NULL,source_id INTEGER NOT NULL,local_id INTEGER NOT NULL,
    PRIMARY KEY(source_root,source_id)
) STRICT;
