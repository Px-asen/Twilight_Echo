import type { DatabaseSync } from 'node:sqlite'

// Derived entirely from the jobs and their consumers. The same writer transaction that
// publishes a job, attaches a manual consumer or changes a retry time publishes its rank.
// Both database owners use this module; no queue payload or import format changes.
const ready = 'metadata_claim_order'
const candidates = 'metadata_claim_candidates'
const allRanks = Array.from({ length: 27 }, (_, n) => n).filter((n) => n < 3 || n >= 9)
const oldBackgroundRanks = allRanks.filter((n) => n >= 9)
const requestedRanks = allRanks.filter((n) => n < 3)

// Manual enrichments first, then other requested work. Within each background lane,
// prefer enrichments, NCM, then other services; speculative album work precedes tracks.
const projection = `CREATE VIEW ${candidates} AS
  SELECT id AS job_id, next_attempt, fifo,
    CASE WHEN lane=0 THEN stage ELSE lane*9+stage*3+
      CASE WHEN stage=0 THEN 0 WHEN kind='album_project' THEN 0 WHEN kind='release' THEN 1 ELSE 2 END END AS priority
  FROM (SELECT j.id,j.next_attempt,j.rowid AS fifo,
    CASE WHEN EXISTS(SELECT 1 FROM metadata_demands d WHERE d.job_id=j.id AND NOT EXISTS(
        SELECT 1 FROM metadata_identification_schedule s WHERE s.demand_id=d.batch_id)) THEN 0
      WHEN EXISTS(SELECT 1 FROM metadata_demands d JOIN metadata_identification_schedule s ON s.demand_id=d.batch_id
        WHERE d.job_id=j.id AND s.origin='new') THEN 1 ELSE 2 END AS lane,
    CASE WHEN json_extract(j.payload,'$.type')='enrich' THEN 0
      WHEN json_extract(j.payload,'$.provider')='platform.ncm' THEN 1 ELSE 2 END AS stage,
    coalesce(json_extract(j.payload,'$.entityKind'),e.kind) AS kind
    FROM metadata_jobs j LEFT JOIN catalog_entities e ON e.id=j.entity_id
    WHERE j.state IN ('queued','retry_wait') AND (json_extract(j.payload,'$.type')<>'legacy' OR EXISTS(
      SELECT 1 FROM metadata_legacy_batches b WHERE b.id=json_extract(j.payload,'$.legacy.batchId') AND b.state='published')))`

type Dependency = { table: string; columns: string[]; jobs: (keys: string) => string }
const dependencies: Dependency[] = [
  {
    table: 'metadata_jobs',
    columns: ['id', 'entity_id', 'state', 'next_attempt', 'payload'],
    jobs: (keys) => keys
  },
  { table: 'metadata_demands', columns: ['job_id', 'batch_id'], jobs: (keys) => keys },
  {
    table: 'metadata_identification_schedule',
    columns: ['demand_id', 'origin'],
    jobs: (keys) => `SELECT job_id FROM metadata_demands WHERE batch_id IN (${keys})`
  },
  {
    table: 'metadata_legacy_batches',
    columns: ['id', 'state'],
    jobs: (keys) =>
      `SELECT id FROM metadata_jobs WHERE json_extract(payload,'$.legacy.batchId') IN (${keys})`
  },
  {
    table: 'catalog_entities',
    columns: ['id', 'kind'],
    jobs: (keys) => `SELECT id FROM metadata_jobs WHERE entity_id IN (${keys})`
  }
]

/** Install once, inside the claim's write transaction. Existing pending work is indexed in place. */
export function ensureMetadataClaimOrder(db: DatabaseSync): void {
  if (
    db
      .prepare("SELECT 1 FROM sqlite_schema WHERE type='table' AND name='metadata_claim_order'")
      .get()
  )
    return
  const run = (sql: string) => db.prepare(sql).run()
  run(`CREATE TABLE ${ready}(job_id TEXT PRIMARY KEY REFERENCES metadata_jobs(id) ON DELETE CASCADE,
    next_attempt INTEGER NOT NULL, fifo INTEGER NOT NULL, priority INTEGER NOT NULL) WITHOUT ROWID`)
  run(`CREATE INDEX metadata_claim_rank ON ${ready}(priority,next_attempt,fifo)`)
  run('CREATE INDEX IF NOT EXISTS metadata_demands_batch_jobs ON metadata_demands(batch_id,job_id)')
  run(
    "CREATE INDEX IF NOT EXISTS metadata_jobs_legacy_batch ON metadata_jobs(json_extract(payload,'$.legacy.batchId'))"
  )
  run(
    "CREATE INDEX IF NOT EXISTS metadata_fact_expiry ON metadata_facts(json_extract(payload,'$.usage.expiresAt')) WHERE json_extract(payload,'$.usage.expiresAt') IS NOT NULL"
  )
  run(projection)
  for (const { table, columns, jobs } of dependencies) {
    const key = columns[0]
    for (const [name, event, keys, guard] of [
      ['insert', 'INSERT', `NEW.${key}`, ''],
      ['delete', 'DELETE', `OLD.${key}`, ''],
      [
        'update',
        `UPDATE OF ${columns.join(',')}`,
        `OLD.${key},NEW.${key}`,
        `WHEN ${columns.map((col) => `OLD.${col} IS NOT NEW.${col}`).join(' OR ')}`
      ]
    ]) {
      const affected = `job_id IN (${jobs(keys)})`
      run(`CREATE TRIGGER claim_order_${table}_${name} AFTER ${event} ON ${table} ${guard} BEGIN
        DELETE FROM ${ready} WHERE ${affected};
        INSERT INTO ${ready} SELECT * FROM ${candidates} WHERE ${affected};
      END`)
    }
  }
  run(`INSERT INTO ${ready} SELECT * FROM ${candidates}`)
}

/** Each priority is one range seek, even if higher-ranked jobs all await a future retry. */
export function metadataClaimSql(scope: string, requestedOnly: boolean, aged: boolean): string {
  const ranks = requestedOnly ? requestedRanks : aged ? oldBackgroundRanks : allRanks
  return `SELECT j.* FROM ${ready} c CROSS JOIN metadata_jobs j ON j.id=c.job_id
    WHERE c.priority IN (${ranks.join(',')}) AND c.next_attempt<=?${scope}
    ORDER BY c.priority,c.next_attempt,c.fifo LIMIT 1`
}

// Only ready work consumes this window; a provider's long retry delay must not stall
// other sources. Manual requests bypass the producer and are never rejected by it.
export function metadataProducerWindow(
  db: DatabaseSync,
  now: number,
  identifiers: number,
  enrichers: number
) {
  const perEntity = Math.max(identifiers, enrichers)
  if (!perEntity) return { entities: 200, detailsOnly: false }
  ensureMetadataClaimOrder(db)
  const highWater = 512
  const pending = db
    .prepare(
      `SELECT count(*) n FROM (SELECT 1 FROM ${ready}
    WHERE priority IN (${allRanks.join(',')}) AND next_attempt<=? LIMIT ?)`
    )
    .get(now, highWater)
  const entities = Math.min(200, Math.floor((highWater - Number(pending!.n)) / perEntity))
  if (entities > 0) return { entities, detailsOnly: false }
  // An existing large speculative backlog must not hide a newly confirmed profile.
  // Admit one exact-ID follow-up entity only when no such job is already ready.
  const needsDetail =
    enrichers > 0 &&
    !db
      .prepare(
        `SELECT 1 FROM ${ready}
    WHERE priority IN (0,9,18) AND next_attempt<=? LIMIT 1`
      )
      .get(now)
  return { entities: needsDetail ? 1 : 0, detailsOnly: true }
}
