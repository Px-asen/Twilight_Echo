'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')
async function main() {
  const reference = path.resolve(process.argv[2]),
    source = path.resolve(process.argv[3]),
    output = path.resolve(process.argv[4])
  assert(!fs.existsSync(output))
  fs.mkdirSync(output, { recursive: true })
  const raw = fs.readFileSync(source, 'utf8'),
    original = JSON.parse(raw)
  fs.writeFileSync(path.join(output, 'source.json'), raw)
  const load = (file) => import(pathToFileURL(path.join(reference, file)).href)
  const { isQueueWorkspaceDocument } = await load('src/shared/queueWorkspace.ts')
  const { VersionedDataStore } = await load('src/core/persistence/versionedDataStore.ts')
  const { createQueueWorkspaceStore } = await load('src/core/workspace/controller.ts')
  assert(isQueueWorkspaceDocument(original.data))
  const exe = path.resolve(__dirname, '../target/debug/examples/queue_workspace_audit.exe')
  const run = (name, request) => {
    const file = path.join(output, name + '.request.json')
    fs.writeFileSync(file, JSON.stringify(request))
    const result = execFileSync(exe, [path.join(output, name + '.sqlite'), file], {
      encoding: 'utf8',
      windowsHide: true,
      maxBuffer: 16 * 1024 * 1024
    })
    fs.writeFileSync(path.join(output, name + '.native.json'), result)
    return JSON.parse(result)
  }
  const migrated = run('actual', { source: path.join(output, 'source.json') })
  assert.deepEqual(migrated.snapshot, original)
  const baseTrack = original.data.history[0].track
  const session = {
    id: 'reference-array',
    name: 'Reference',
    createdAt: '2026-11-19T01:02:03.004Z',
    updatedAt: '2026-11-19T02:03:04.005Z',
    playMode: 'shuffle',
    entries: [
      { ...baseTrack, queueEntryId: 'second' },
      { ...baseTrack, queueEntryId: 'first' }
    ],
    originalEntryIds: ['first', 'second'],
    currentEntryId: 'first',
    position: 3.5
  }
  const fixture = { ...original, data: { ...original.data, sessions: [session] } }
  assert(isQueueWorkspaceDocument(fixture.data))
  const file = path.join(output, 'electron.json')
  fs.writeFileSync(file, JSON.stringify(fixture))
  fs.writeFileSync(path.join(output, 'fixture.json'), JSON.stringify(fixture))
  const now = 1795168800123
  const repository = new VersionedDataStore({
    filePath: file,
    label: 'workspace audit',
    maxBytes: 32 * 1024 * 1024,
    isData: isQueueWorkspaceDocument,
    isLegacy: isQueueWorkspaceDocument,
    now: () => new Date(now).toISOString()
  })
  const store = createQueueWorkspaceStore(
    {
      now: () => now,
      newId: () => 'audit',
      cell: (value) => ({ value }),
      changed: () => undefined,
      timers: { setTimeout, clearTimeout }
    },
    () => ({
      loadQueueWorkspace: () => repository.load(),
      saveQueueWorkspace: (doc, revision) => repository.save(doc, revision)
    })
  )
  await store.ensureLoaded()
  const expected = []
  await store.rename(session.id, '中文会话', { revision: fixture.revision })
  expected.push(await repository.load())
  await store.remove(session.id, { revision: fixture.revision + 1 })
  expected.push(await repository.load())
  const result = run('edits', {
    source: path.join(output, 'fixture.json'),
    commands: [
      { kind: 'rename', id: session.id, name: '中文会话', revision: fixture.revision, now },
      { kind: 'remove', id: session.id, revision: fixture.revision + 1, now }
    ]
  })
  assert.deepEqual(result.results, expected)
  for (const item of result.results) assert(isQueueWorkspaceDocument(item.data))
  const report = {
    passed: true,
    sourceRevision: original.revision,
    originalSessions: original.data.sessions.length,
    fullHistoryRecords: original.data.history.length,
    sourceImplementation: '14834fe4',
    exactEditReceipts: expected.length
  }
  fs.writeFileSync(path.join(output, 'result.json'), JSON.stringify(report, null, 2))
  console.log(JSON.stringify({ output, ...report }))
}
main().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
