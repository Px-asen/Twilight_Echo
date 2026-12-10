CREATE INDEX IF NOT EXISTS removal_local_file_path ON tracks(portable_path COLLATE NOCASE) WHERE source='local';
CREATE TABLE IF NOT EXISTS local_recycle_claims (
    path TEXT PRIMARY KEY COLLATE NOCASE,
    snapshot_json TEXT NOT NULL
) STRICT;
