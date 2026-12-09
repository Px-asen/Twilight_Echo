// Compare the identities on each side of a captured history boundary, not just its numbers.
// Run via node --experimental-transform-types --import ./scripts/register-renderer-aliases.mjs.
'use strict'
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')
const { DatabaseSync } = require('node:sqlite')

async function main() {
  const [reference, output] = process.argv.slice(2).map((p) => path.resolve(p))
  assert(reference && output && !fs.existsSync(output), 'Use a new evidence directory')
  const source = path.join(output, 'original'),
    target = path.join(output, 'native.sqlite')
  fs.mkdirSync(source, { recursive: true })
  const { LibraryDatabase } = await import(
    pathToFileURL(path.join(reference, 'src/main/library/libraryDatabase.ts')).href
  )
  const db = new LibraryDatabase(path.join(source, 'music-library.sqlite'))
  let frozen, schedule, expectedJobs
  try {
    // Deleted older catalog entries can leave gaps in SQLite rowids. Leave one
    // occupied slot while adding music, then remove it before enabling history.
    db.sql
      .prepare(
        "INSERT INTO catalog_entities(rowid,id,kind,title,artist,identity) VALUES(1000,'retired','recording','Old','','source')"
      )
      .run()
    const seed = (count) => {
      db.replaceDocument({
        version: 2,
        revision: count,
        folders: [],
        exclusions: [],
        tracks: Array.from({ length: count }, (_, i) => ({
          id: 'local-' + i,
          source: 'local',
          filePath: 'D:/isolated/' + i + '.flac',
          fileName: i + '.flac',
          title: 'Song ' + i,
          artist: 'Artist ' + i,
          album: '',
          duration: 200,
          size: 0,
          cover: null,
          lyrics: null
        }))
      })
      while (db.catalogStatus().localPending) db.catalogAdvance()
    }
    seed(120)
    db.sql.prepare("DELETE FROM catalog_entities WHERE id='retired'").run()
    db.sql.exec('DELETE FROM metadata_identification_schedule')
    const conf = {
      enabled: true,
      newImports: false,
      history: true,
      providers: [
        { id: 'platform.fixture', matcherVersion: 'history-v1', kinds: ['artist', 'recording'] }
      ]
    }
    schedule = conf
    const first = db.identificationSchedule(conf, 1000)
    assert.equal(first.processed, 200)
    assert(first.more)
    seed(121)
    const membership = (sql, horizon) =>
      sql
        .prepare('SELECT id FROM catalog_entities WHERE rowid <= ? ORDER BY id')
        .all(horizon)
        .map((x) => x.id)
    frozen = {
      ...first.history,
      eligible: membership(db.sql, first.history.horizon),
      scanned: membership(db.sql, first.history.cursor)
    }
    assert.equal(frozen.eligible.length, 240)
    assert.equal(frozen.scanned.length, 200)
  } finally {
    db.close()
  }
  execFileSync(
    path.join(__dirname, '../target/debug/examples/legacy_migration_audit.exe'),
    [source, target],
    { windowsHide: true }
  )
  const original = new LibraryDatabase(path.join(source, 'music-library.sqlite'))
  try {
    while (original.identificationSchedule(schedule, 1001).more) {
      /* bounded by the fixed horizon */
    }
    expectedJobs = original.sql
      .prepare('SELECT entity_id FROM metadata_jobs ORDER BY entity_id')
      .all()
      .map((r) => r.entity_id)
  } finally {
    original.close()
  }
  const audit = JSON.parse(
    execFileSync(
      path.join(__dirname, '../target/debug/examples/metadata_schedule_audit.exe'),
      [target, 'schedule', JSON.stringify(schedule)],
      { encoding: 'utf8', windowsHide: true }
    )
  )
  assert.equal(audit.status.blocker, '')
  assert(audit.pages.every((p) => p.processed <= 200))
  const native = new DatabaseSync(target, { readOnly: true })
  try {
    const boundary = (key) =>
      Number(
        native
          .prepare('SELECT value FROM metadata_identification_schedule_state WHERE key=?')
          .get(key).value
      )
    const ids = (limit) =>
      new Set(
        native
          .prepare('SELECT id FROM native_metadata_history_catalog WHERE rowid<=?')
          .all(limit)
          .map((x) => x.id)
      )
    const report = (original, actual) => ({
      original: original.length,
      native: actual.size,
      extra: [...actual].filter((x) => !original.includes(x)),
      missing: original.filter((x) => !actual.has(x))
    })
    const cursor = frozen.cursor,
      horizon = boundary('history_horizon')
    fs.writeFileSync(
      path.join(output, 'history-boundary.json'),
      JSON.stringify(
        {
          cursor,
          horizon,
          completedCursor: boundary('history_cursor'),
          jobCount: expectedJobs.length,
          pages: audit.pages.map((p) => p.processed),
          issuedBeforeCursor: report(frozen.scanned, ids(cursor)),
          eligibleAtHorizon: report(frozen.eligible, ids(horizon))
        },
        null,
        2
      )
    )
    assert.equal(expectedJobs.length, 240)
    const actualJobs = native
      .prepare('SELECT entity_id FROM metadata_jobs ORDER BY entity_id')
      .all()
      .map((r) => r.entity_id)
    assert.deepEqual(actualJobs, expectedJobs)
    assert.equal(boundary('history_cursor'), horizon)
    assert.deepEqual([...ids(cursor)].sort(), frozen.scanned.slice().sort())
    assert.deepEqual([...ids(horizon)].sort(), frozen.eligible.slice().sort())
  } finally {
    native.close()
  }
}
main().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
