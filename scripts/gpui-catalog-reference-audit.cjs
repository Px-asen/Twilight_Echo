'use strict'
// Compare against the fixed Electron source's actual catalog/identity read implementations.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { pathToFileURL } = require('node:url')
const { DatabaseSync } = require('node:sqlite')
const { execFileSync } = require('node:child_process')
const identifier = (value) => '"' + value.replaceAll('"', '""') + '"'
const root = path.resolve(__dirname, '..')
async function main() {
  const sourceRoot = path.resolve(process.argv[2]),
    input = path.resolve(process.argv[3])
  const target = path.resolve(process.argv[4]),
    output = path.resolve(process.argv[5])
  assert(!fs.existsSync(output))
  fs.mkdirSync(output, { recursive: true })
  const nativeFile = path.join(output, 'native.json')
  execFileSync(
    path.join(root, 'target/debug/examples/catalog_query_audit.exe'),
    [target, nativeFile],
    { windowsHide: true, timeout: 180000 }
  )
  const actual = JSON.parse(fs.readFileSync(nativeFile, 'utf8'))
  const { LibraryDatabaseCatalog } = await import(
    pathToFileURL(path.join(sourceRoot, 'src/main/library/libraryDatabaseCatalog.ts')).href
  )
  const { LibraryDatabaseIdentification } = await import(
    pathToFileURL(path.join(sourceRoot, 'src/main/library/libraryDatabaseIdentification.ts')).href
  )
  const sql = new DatabaseSync(input, { readOnly: true })
  sql.exec('BEGIN')
  const owner = {
    sql,
    transaction: (action) => action(),
    collectionSelection: () => {
      throw Error('unused collection lookup')
    }
  }
  const catalog = new LibraryDatabaseCatalog(owner),
    identity = new LibraryDatabaseIdentification(owner)
  const counts = {
    queries: 0,
    entities: 0,
    details: 0,
    sources: 0,
    identities: 0,
    candidatePages: 0,
    tableRows: 0
  }
  try {
    for (const [key, items] of Object.entries(actual.pages)) {
      const [kind, scope] = key.split(':')
      const expected = []
      let offset = 0
      for (;;) {
        const page = catalog.query({ kind, scope, offset, limit: 200 })
        expected.push(...page.items)
        offset += page.items.length
        if (offset >= page.total || page.items.length === 0) break
      }
      assert.deepEqual(items, expected, 'catalog query ' + key)
      counts.queries++
      counts.entities += items.length
    }
    for (const [id, detail] of Object.entries(actual.details)) {
      const expected = catalog.detail(id)
      delete expected.revision
      const normalized = { ...detail }
      delete normalized.revision
      assert.deepEqual(normalized, expected, 'catalog detail ' + id)
      counts.details++
    }
    for (const [id, page] of Object.entries(actual.sources)) {
      const expected = JSON.parse(JSON.stringify(catalog.sources({ entityId: id, limit: 200 })))
      assert.equal(page.total, expected.total)
      assert.equal(page.offset, expected.offset)
      assert.deepEqual(page.items, expected.items, 'complete source display projection ' + id)
      counts.sources += page.items.length
    }
    for (const [id, item] of Object.entries(actual.identities)) {
      assert.deepEqual(item, identity.detail(id), 'identity ' + id)
      counts.identities++
    }
    for (const [id, page] of Object.entries(actual.candidates)) {
      assert.deepEqual(
        page,
        identity.candidates({ entityId: id, limit: 50 }),
        'candidate page ' + id
      )
      counts.candidatePages++
    }
    const migrated = new DatabaseSync(target, { readOnly: true })
    const tables = sql
      .prepare(
        "SELECT name FROM sqlite_master WHERE type='table' AND (name LIKE 'catalog_%' OR name LIKE 'metadata_%') ORDER BY name"
      )
      .all()
    const checked = []
    for (const { name } of tables) {
      const targetName = name === 'metadata_entities' ? 'identity_targets' : name
      const exists = migrated
        .prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name=?")
        .get(targetName)
      if (!exists) continue
      const columns = sql
        .prepare(`PRAGMA table_info(${identifier(name)})`)
        .all()
        .map((c) => c.name)
      const order = sql
        .prepare(`PRAGMA table_info(${identifier(name)})`)
        .all()
        .filter((c) => c.pk)
        .sort((a, b) => a.pk - b.pk)
        .map((c) => c.name)
      const select = columns.map(identifier).join(','),
        sort = order.length ? order.map(identifier).join(',') : 'rowid'
      const left = sql.prepare(`SELECT ${select} FROM ${identifier(name)} ORDER BY ${sort}`).all()
      const right = migrated
        .prepare(`SELECT ${select} FROM ${identifier(targetName)} ORDER BY ${sort}`)
        .all()
      assert.deepEqual(right, left, 'retained table ' + name)
      counts.tableRows += left.length
      checked.push({ source: name, target: targetName, rows: left.length })
    }
    migrated.close()
    const result = {
      passed: true,
      sourceRoot,
      input,
      target,
      counts,
      checked,
      completeMigrationAcceptance: false
    }
    fs.writeFileSync(path.join(output, 'result.json'), JSON.stringify(result, null, 2))
    console.log(JSON.stringify({ passed: true, output, counts }))
  } finally {
    sql.exec('ROLLBACK')
    sql.close()
  }
}
main().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
