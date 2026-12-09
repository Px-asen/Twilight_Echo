'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const { DatabaseSync, backup } = require('node:sqlite')
const { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')
async function main() {
  const sourceRoot = path.resolve(process.argv[2]),
    sourceFile = path.resolve(process.argv[3]),
    nativeFile = path.resolve(process.argv[4]),
    out = path.resolve(process.argv[5])
  assert(!fs.existsSync(out))
  fs.mkdirSync(out, { recursive: true })
  for (const [source, target] of [
    [sourceFile, 'electron.sqlite'],
    [nativeFile, 'native.sqlite']
  ]) {
    const db = new DatabaseSync(source, { readOnly: true })
    await backup(db, path.join(out, target))
    db.close()
  }
  const { LibraryDatabaseIdentification } = await import(
    pathToFileURL(path.join(sourceRoot, 'src/main/library/libraryDatabaseIdentification.ts')).href
  )
  const source = new DatabaseSync(path.join(out, 'electron.sqlite'))
  const owner = {
    sql: source,
    transaction: (fn) => {
      source.exec('BEGIN IMMEDIATE')
      try {
        const result = fn()
        source.exec('COMMIT')
        return result
      } catch (error) {
        source.exec('ROLLBACK')
        throw error
      }
    }
  }
  const identity = new LibraryDatabaseIdentification(owner)
  const selected = source
    .prepare(
      "SELECT l.id,l.entity_id,l.revision FROM metadata_identity_links l WHERE l.kind='artist' AND l.state='confirmed' AND EXISTS(SELECT 1 FROM catalog_entity_sources b JOIN catalog_sources s ON s.id=b.source_id WHERE b.entity_id=l.entity_id AND s.availability<>'missing' AND EXISTS(SELECT 1 FROM catalog_memberships m WHERE m.source_id=s.id)) ORDER BY l.entity_id LIMIT 1"
    )
    .get()
  assert(selected)
  const now = 1795168800123
  const expected = identity.detach(selected.id, selected.revision, now)
  const nativeExe = path.resolve(__dirname, '../target/debug/examples/identity_detach_audit.exe')
  const raw = execFileSync(
    nativeExe,
    [path.join(out, 'native.sqlite'), selected.id, String(selected.revision), String(now)],
    { encoding: 'utf8', windowsHide: true }
  )
  fs.writeFileSync(path.join(out, 'native.json'), raw)
  const actual = JSON.parse(raw)
  assert.deepEqual(actual.current, expected)
  const history = identity.history({ entityId: selected.entity_id, limit: 100 })
  assert.deepEqual(actual.history, {
    offset: history.offset,
    total: history.total,
    items: history.items
  })
  const native = new DatabaseSync(path.join(out, 'native.sqlite'), { readOnly: true })
  const tables = [
    'metadata_identity_links',
    'metadata_identity_candidates',
    'metadata_identity_suppressions',
    'metadata_subjects',
    'metadata_link_history',
    'metadata_identity_history',
    'metadata_identification_schedule'
  ]
  const checked = []
  for (const table of tables) {
    const left = source.prepare(`SELECT * FROM ${table} ORDER BY rowid`).all(),
      right = native.prepare(`SELECT * FROM ${table} ORDER BY rowid`).all()
    // A newly inserted schedule demand uses a random ID in both implementations. Existing IDs
    // must be retained; this real fixture has an existing schedule for every chosen identity.
    assert.deepEqual(right, left, table)
    checked.push({ table, rows: left.length })
  }
  native.close()
  source.close()
  fs.writeFileSync(
    path.join(out, 'result.json'),
    JSON.stringify(
      { passed: true, checked, entityId: selected.entity_id, historyItems: history.items.length },
      null,
      2
    )
  )
  console.log(JSON.stringify({ passed: true, out, checked }))
}
main().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
