'use strict'
// Work exclusively on an online backup of a populated schema-14 GPUI snapshot.
// Its original source path is retained because that path owns the import receipts.
const { DatabaseSync, backup } = require('node:sqlite')
const { execFileSync } = require('node:child_process')
const { existsSync, mkdirSync, writeFileSync } = require('node:fs')
const { resolve, join } = require('node:path')
const assert = require('node:assert/strict')
async function main() {
  const [baseline, source, output] = process.argv.slice(2).map((x) => resolve(x))
  assert(!existsSync(output))
  mkdirSync(output, { recursive: true })
  const file = join(output, 'upgraded.sqlite')
  const prior = new DatabaseSync(baseline, { readOnly: true })
  try {
    assert.equal(prior.prepare('PRAGMA user_version').get().user_version, 14)
    await backup(prior, file)
  } finally {
    prior.close()
  }
  const audit = (...args) =>
    JSON.parse(
      execFileSync(
        resolve(__dirname, '../target/debug/examples/metadata_schedule_audit.exe'),
        [file, ...args],
        { encoding: 'utf8', windowsHide: true }
      )
    )
  const before = audit('status')
  assert.equal(before.status.blocker, 'unverified_snapshot')
  const db = new DatabaseSync(file, { readOnly: true })
  try {
    db.prepare('ATTACH ? AS old').run(baseline)
    const tables = db
      .prepare("SELECT name FROM old.sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%'")
      .all()
      .map((r) => r.name)
    const quote = (n) => '"' + n.replaceAll('"', '""') + '"'
    let rows = 0
    for (const table of tables) {
      const t = quote(table),
        columns = db
          .prepare('PRAGMA old.table_info(' + t + ')')
          .all()
          .map((f) => quote(f.name))
          .join(',')
      const a = 'SELECT ' + columns + ' FROM old.' + t,
        b = 'SELECT ' + columns + ' FROM main.' + t
      assert(
        !db.prepare('SELECT 1 FROM (' + a + ' EXCEPT ' + b + ') LIMIT 1').get(),
        table + ' lost data'
      )
      assert(
        !db.prepare('SELECT 1 FROM (' + b + ' EXCEPT ' + a + ') LIMIT 1').get(),
        table + ' gained data during upgrade'
      )
      const n = db.prepare('SELECT count(*) n FROM old.' + t).get().n
      assert.equal(n, db.prepare('SELECT count(*) n FROM main.' + t).get().n)
      rows += n
    }
    const config = JSON.stringify({
      enabled: true,
      newImports: false,
      history: true,
      providers: [
        { id: 'platform.fixture', matcherVersion: 'history-v1', kinds: ['artist', 'recording'] }
      ]
    })
    const waiting = audit('schedule', config)
    assert.equal(waiting.pages[0].processed, 0)
    assert.deepEqual(waiting.status, before.status)
    const restored = audit('sync', source)
    assert.equal(restored.status.blocker, '')
    const after = audit('schedule', config)
    assert.equal(after.status.history.cursor, before.status.history.horizon)
    const count = db.prepare('SELECT count(*) n FROM metadata_jobs').get().n
    assert.equal(count, 240)
    writeFileSync(
      join(output, 'upgrade.json'),
      JSON.stringify(
        {
          old: 14,
          current: 15,
          tables: tables.length,
          rows,
          before: before.status,
          waiting: waiting.pages[0],
          restored: restored.status,
          completed: after.status,
          jobs: count
        },
        null,
        2
      )
    )
  } finally {
    db.close()
  }
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
