'use strict'
// Both implementations mutate independent copies; source profiles remain read-only.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { DatabaseSync, backup } = require('node:sqlite')
const { execFileSync } = require('node:child_process')
const { pathToFileURL } = require('node:url')
const root = path.resolve(__dirname, '..')
const mode = (value) => ({ listLoop: 'loop', repeat: 'repeat_one' })[value] ?? value ?? null
const plain = (value) => JSON.parse(JSON.stringify(value))
const queue = (value) => ({
  id: value.id,
  revision: value.revision,
  total: value.total,
  index: value.index,
  selectedEntryId: value.selectedEntryId,
  order: value.order ?? value.ordering,
  playMode: mode(value.playMode),
  canUndo: value.canUndo,
  undoLabel: value.undoLabel
})
async function main() {
  const reference = path.resolve(process.argv[2]),
    sourceRoot = path.resolve(process.argv[3]),
    output = path.resolve(process.argv[4])
  assert(!fs.existsSync(output), 'evidence directory must be new')
  fs.mkdirSync(output, { recursive: true })
  const target = path.join(output, 'native.sqlite')
  const imported = execFileSync(
    path.join(root, 'target/debug/examples/legacy_migration_audit.exe'),
    [sourceRoot, target],
    { encoding: 'utf8', windowsHide: true, timeout: 180000 }
  )
  fs.writeFileSync(path.join(output, 'import.json'), imported)
  const frozen = new DatabaseSync(path.join(sourceRoot, 'music-library.sqlite'), { readOnly: true })
  await backup(frozen, path.join(output, 'electron.sqlite'))
  frozen.close()
  const source = new DatabaseSync(path.join(output, 'electron.sqlite'))
  const native = new DatabaseSync(target, { readOnly: true })
  const histories = source.prepare('SELECT * FROM queue_history ORDER BY id').all()
  const mapping = new Map(
    native
      .prepare('SELECT source_id,local_id FROM legacy_queue_history_ids')
      .all()
      .map((r) => [r.source_id, r.local_id])
  )
  assert.equal(mapping.size, histories.length)
  let occurrences = 0
  for (const history of histories) {
    const actual = native
      .prepare('SELECT * FROM queue_history WHERE id=?')
      .get(mapping.get(history.id))
    const header = source.prepare('SELECT revision FROM queues WHERE id=?').get(history.queue_id)
    const localHeader = native
      .prepare('SELECT revision FROM queues WHERE id=?')
      .get(history.queue_id)
    const payload = JSON.parse(history.payload)
    payload.previousHistoryId = mapping.get(payload.previousHistoryId) ?? null
    payload.playMode = mode(payload.playMode)
    assert.equal(actual.queue_id, history.queue_id)
    assert.equal(actual.kind, history.kind)
    assert.equal(
      actual.revision,
      history.revision === header.revision ? localHeader.revision : -history.revision - 1
    )
    assert.equal(actual.created_at, 0, 'source has no history timestamp')
    assert.deepEqual(JSON.parse(actual.payload_json), payload)
    const rows = source
      .prepare(
        'SELECT position,original_position,entry_id,track_id,snapshot FROM queue_history_entries WHERE history_id=? ORDER BY position'
      )
      .all(history.id)
    const importedRows = native
      .prepare(
        'SELECT position,original_position,entry_id,track_id,snapshot_json AS snapshot FROM queue_history_entries WHERE history_id=? ORDER BY position'
      )
      .all(actual.id)
    assert.deepEqual(importedRows, rows)
    const receipt = JSON.parse(
      native
        .prepare('SELECT source_document_json FROM legacy_queue_imports WHERE queue_id=?')
        .get(history.queue_id).source_document_json
    )
    assert.equal(receipt.history.find((r) => r.id === history.id).payload, history.payload)
    occurrences += rows.length
  }
  const { LibraryDatabaseQueues } = await import(
    pathToFileURL(path.join(reference, 'src/main/library/libraryDatabaseQueues.ts')).href
  )
  const queues = new LibraryDatabaseQueues({
    sql: source,
    transaction(fn) {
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
  })
  const selected = source
    .prepare(
      "SELECT DISTINCT q.id FROM queues q JOIN queue_history h ON h.queue_id=q.id AND h.revision=q.revision WHERE q.state='ready' ORDER BY q.id"
    )
    .all()
  const records = selected.map(({ id }) => {
    const before = queues.get(id)
    const after = queues.edit(id, before.revision, { kind: 'undo' })
    return {
      id,
      before,
      after,
      rows: source
        .prepare(
          'SELECT position,original_position,entry_id,track_id FROM queue_entries WHERE queue_id=? ORDER BY position'
        )
        .all(id)
    }
  })
  native.close()
  const raw = execFileSync(
    path.join(root, 'target/debug/examples/queue_undo_audit.exe'),
    [target, ...selected.map((r) => r.id)],
    { encoding: 'utf8', windowsHide: true, maxBuffer: 16 * 1024 * 1024 }
  )
  fs.writeFileSync(path.join(output, 'native.json'), raw)
  fs.writeFileSync(path.join(output, 'electron.json'), JSON.stringify(records, null, 2))
  const actual = JSON.parse(raw).records
  assert.equal(actual.length, records.length)
  for (const [index, expected] of records.entries()) {
    assert.deepEqual(queue(actual[index].before), queue(expected.before))
    assert.deepEqual(queue(actual[index].after.queue), queue(expected.after.queue))
    assert.equal(actual[index].after.reachedEnd, expected.after.reachedEnd)
    assert.deepEqual(actual[index].rows, plain(expected.rows))
  }
  source.close()
  const result = {
    passed: true,
    histories: histories.length,
    historyOccurrences: occurrences,
    undo: records.map((r) => ({
      id: r.id,
      occurrences: r.rows.length,
      revision: r.after.queue.revision
    }))
  }
  fs.writeFileSync(path.join(output, 'result.json'), JSON.stringify(result, null, 2))
  console.log(JSON.stringify({ output, ...result }))
}
main().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
