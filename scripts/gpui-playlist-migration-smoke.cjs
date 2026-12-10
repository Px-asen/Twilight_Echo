'use strict'
// Isolated source documents and actual HWND events. Never repositions the system pointer.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { spawn, execFileSync } = require('node:child_process')
const { DatabaseSync, backup } = require('node:sqlite')
const root = path.resolve(__dirname, '..')
const sourceProfile = path.resolve(process.argv[2])
const output = path.resolve(process.argv[3])
const profile = path.join(output, 'profile')
const legacy = path.join(output, 'legacy')
const exe =
  process.env.TWILIGHT_GPUI_EXECUTABLE || path.join(root, 'target/debug/twilight-echo-gpui.exe')
const helper = path.join(root, 'target/debug/examples/capture_client.exe')
let child, win, db
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const read = (name) => {
  try {
    return JSON.parse(fs.readFileSync(path.join(profile, name), 'utf8'))
  } catch {
    return null
  }
}
const ui = () => read('audit.json')
const session = () => read('audit.session.json')
const call = (args) =>
  execFileSync(helper, args.map(String), {
    encoding: 'utf8',
    windowsHide: true,
    timeout: 15000,
    env: { ...process.env, TWILIGHT_CAPTURE_KEEP_POINTER: '1' }
  })
async function until(fn, label) {
  const deadline = Date.now() + 30000
  while (Date.now() < deadline) {
    const value = fn()
    if (value) return value
    if (child && child.exitCode !== null) throw Error('Application exited: ' + child.exitCode)
    await sleep(80)
  }
  throw Error('Timed out: ' + label)
}
async function launch(name) {
  const log = fs.openSync(path.join(output, name + '.log'), 'w')
  child = spawn(exe, [], {
    cwd: path.dirname(exe),
    windowsHide: false,
    stdio: ['ignore', log, log],
    env: {
      ...process.env,
      TWILIGHT_GPUI_PROFILE: profile,
      TWILIGHT_GPUI_TEST_LEGACY_PROFILE: legacy,
      TWILIGHT_GPUI_AUDIT_STATE: path.join(profile, 'audit.json')
    }
  })
  fs.closeSync(log)
  win = await until(
    () =>
      JSON.parse(call(['--list', child.pid])).find((w) => w.visible && w.title === 'Twilight Echo'),
    'main HWND'
  )
  await until(
    () => ui()?.pid === child.pid && session()?.pid === child.pid && session()?.ready,
    'runtime'
  )
  if (!ui().menuOpen) await click('tb-menu')
  await click('nav-child-playlists')
  await until(() => ui()?.localRoute === 'playlists', 'playlist library')
}
async function click(id) {
  if (id.startsWith('nav-child-')) {
    const page = ui()?.navigationPages?.find((p) => p.id === id.slice('nav-child-'.length))
    if (page?.group_id && !ui()?.expandedGroups?.includes(page.group_id))
      await click('nav-group-' + page.group_id)
  }
  const rect = await until(() => ui()?.elements?.[id]?.find((r) => r[2] > 0 && r[3] > 0), id)
  const scale = win.dpi / 96
  call([
    '--client-click',
    win.hwnd,
    child.pid,
    Math.round((rect[0] + rect[2] / 2) * scale),
    Math.round((rect[1] + rect[3] / 2) * scale)
  ])
  await sleep(180)
}
const key = (name) => call(['--key', win.hwnd, child.pid, name])
const text = (value) => call(['--text', win.hwnd, child.pid, value])
const header = (id) => db.prepare('SELECT * FROM playlists WHERE id=?').get(id)
const entries = (id) =>
  db.prepare('SELECT * FROM playlist_items WHERE playlist_id=? ORDER BY position').all(id)
async function rename(id, name) {
  await click('pl-card-' + id)
  await until(() => ui()?.selectedPlaylist?.id === id, 'detail ' + id)
  await click('playlist-rename')
  await until(() => ui()?.dialog === '重命名歌单', 'name input')
  text(name)
  key('enter')
  await until(() => !ui()?.dialog && header(id)?.name === name, 'rename persisted')
  await click('playlist-back')
  await until(() => ui()?.localRoute === 'playlists', 'back to playlist library')
}
async function review() {
  await click('playlist-migration-review')
  await until(() => ui()?.dialog === '原版歌单迁移', 'migration dialog')
}
async function choose(id, source) {
  const index = ui().playlistMigration.conflicts.findIndex((c) => c.playlist_id === id)
  assert(index >= 0, 'expected conflict ' + id)
  await click('migration-' + (source ? 'source' : 'local') + '-' + index)
}
async function close() {
  call(['--close', win.hwnd, child.pid])
  await until(() => child.exitCode !== null, 'application close')
  assert.equal(child.exitCode, 0)
}
async function main() {
  assert(!fs.existsSync(output), 'evidence directory must be new')
  fs.mkdirSync(path.join(profile, 'data'), { recursive: true })
  fs.mkdirSync(legacy)
  const original = new DatabaseSync(path.join(sourceProfile, 'data/twilight.sqlite'), {
    readOnly: true
  })
  await backup(original, path.join(profile, 'data/twilight.sqlite'))
  original.close()
  const settings = JSON.parse(
    fs.readFileSync(path.join(sourceProfile, 'data/settings.json'), 'utf8')
  )
  Object.assign(settings, {
    closeWindowBehavior: 'quit',
    trackActivationMode: 'doubleClick',
    playbackResumeMode: 'trackAndPosition',
    watchLibrary: false,
    startupHomePage: 'local',
    smtcEnabled: false
  })
  fs.writeFileSync(path.join(profile, 'data/settings.json'), JSON.stringify(settings))
  db = new DatabaseSync(path.join(profile, 'data/twilight.sqlite'))
  const tracks = db.prepare('SELECT id,portable_path,source,title FROM tracks ORDER BY title').all()
  assert.equal(tracks.length, 3, 'three real local WAV fixtures required')
  const snapshots = Object.fromEntries(
    tracks.map((t) => [
      t.id,
      {
        id: t.id,
        title: t.title,
        source: t.source,
        filePath: t.portable_path,
        duration: 60
      }
    ])
  )
  const lists = ['migration-a', 'migration-b'].map((id) => ({
    id,
    name: id,
    trackIds: [tracks[2].id, tracks[0].id, tracks[2].id],
    trackSnapshots: snapshots,
    createdAt: '2026-01-02T03:04:05.123Z',
    updatedAt: '2026-11-20T01:00:00.000Z'
  }))
  lists.push({
    id: 'migration-external',
    name: '外部歌单 · 原始条目',
    trackIds: ['obsolete'],
    createdAt: '2026-01-02T03:04:05.123Z',
    updatedAt: '2026-11-20T01:00:00.000Z',
    imported: {
      version: 1,
      source: { kind: 'file', label: '测试 CSV' },
      complete: true,
      generation: 'generation-one',
      membershipRevision: 7,
      importedAt: '2026-11-20T01:00:00.000Z',
      entries: [
        {
          entryId: 'external-one',
          position: 0,
          revision: 3,
          original: { title: '等待匹配的歌曲' },
          resolution: { state: 'missing' }
        }
      ]
    }
  })
  const writeSource = (revision) => {
    const raw = JSON.stringify({ version: 2, revision, data: lists })
    fs.writeFileSync(path.join(legacy, 'playlists.json'), raw)
    return raw
  }
  let sourceBytes = writeSource(100)
  let recovery, finalQueue
  try {
    await launch('first')
    assert.equal(header('migration-a').created_at, Date.parse('2026-01-02T03:04:05.123Z'))
    assert.deepEqual(
      entries('migration-a').map((e) => e.track_id),
      lists[0].trackIds
    )
    assert.equal(
      ui().playlists.find((p) => p.id === 'migration-external').external_source_label,
      '测试 CSV'
    )
    assert.equal(entries('migration-external')[0].entry_id, 'external-one')
    await click('pl-card-migration-a')
    await until(() => ui()?.playlistView?.count === 3, 'migrated occurrences')
    await click('playlist-play-all')
    await until(() => session()?.transport === 'Playing', 'migrated native playback')
    finalQueue = session().queueId
    assert.deepEqual(
      db
        .prepare('SELECT track_id FROM queue_entries WHERE queue_id=? ORDER BY position')
        .all(finalQueue)
        .map((e) => e.track_id),
      lists[0].trackIds
    )
    await click('playlist-back')
    await rename('migration-a', '保留我的修改')
    await rename('migration-b', '可以恢复的版本')
    const beforeB = entries('migration-b')
    await close()
    lists[0].name = '原版更新 A'
    lists[1].name = '原版更新 B'
    lists[1].trackIds = [tracks[1].id]
    sourceBytes = writeSource(9999)
    await launch('conflicts')
    await review()
    await until(() => ui()?.playlistMigration?.conflicts.length === 2, 'source/local conflict')
    assert.equal(header('migration-a').name, '保留我的修改')
    assert.equal(header('migration-b').name, '可以恢复的版本')
    if (process.env.TWILIGHT_GPUI_CAPTURE !== '0') {
      const captured = JSON.parse(
        call([
          win.hwnd,
          child.pid,
          win.width,
          win.height,
          path.join(output, 'migration-conflicts.png')
        ])
      )
      fs.writeFileSync(
        path.join(output, 'migration-conflicts.capture.json'),
        JSON.stringify(captured, null, 2)
      )
    }
    db.exec(
      "CREATE TRIGGER migration_smoke_failure BEFORE UPDATE OF name ON playlists WHEN OLD.id='migration-b' BEGIN SELECT RAISE(ABORT,'injected migration failure'); END"
    )
    await choose('migration-b', true)
    await until(
      () => ui()?.playlistMigration?.error.includes('injected migration failure'),
      'write error'
    )
    assert.equal(header('migration-b').name, '可以恢复的版本')
    assert.equal(
      db.prepare('SELECT COUNT(*) AS n FROM legacy_playlist_recovery').get().n,
      0,
      'transaction rollback includes recovery record'
    )
    db.exec('DROP TRIGGER migration_smoke_failure')
    await choose('migration-b', true)
    await until(
      () => !ui()?.playlistMigration?.pending && ui()?.playlistMigration?.conflicts.length === 1,
      'replacement retry'
    )
    assert.equal(header('migration-b').name, '原版更新 B')
    recovery = ui().playlistMigration.replacements[0].id
    await choose('migration-a', false)
    await until(
      () => !ui()?.playlistMigration?.pending && ui()?.playlistMigration?.conflicts.length === 0,
      'keep GPUI'
    )
    await click('dlg-cancel')
    await close()
    await launch('recovery-restart')
    await review()
    assert.equal(header('migration-a').name, '保留我的修改')
    await click('migration-restore-' + recovery)
    await until(
      () => !ui()?.playlistMigration?.pending && ui()?.playlistMigration?.replacements.length === 0,
      'recovery after restart'
    )
    assert.equal(header('migration-b').name, '可以恢复的版本')
    assert.deepEqual(entries('migration-b'), beforeB)
    // A malformed read must remain visible and recover via the same native retry control.
    fs.writeFileSync(path.join(legacy, 'playlists.json'), '{')
    await click('migration-retry')
    await until(
      () => !ui()?.playlistMigration?.pending && ui()?.playlistMigration?.error,
      'source read error'
    )
    assert.equal(header('migration-b').name, '可以恢复的版本')
    lists[0].name = '原版再次更新 A'
    lists[1].name = '原版再次更新 B'
    sourceBytes = writeSource(10000)
    await click('migration-retry')
    await until(
      () => !ui()?.playlistMigration?.pending && !ui()?.playlistMigration?.error,
      'source retry'
    )
    assert.equal(ui().playlistMigration.conflicts.length, 0)
    assert.equal(header('migration-a').name, '保留我的修改')
    assert.equal(header('migration-b').name, '可以恢复的版本')
    assert.equal(fs.readFileSync(path.join(legacy, 'playlists.json'), 'utf8'), sourceBytes)
    await click('dlg-cancel')
    await close()
    await launch('final-restart')
    assert.equal(header('migration-a').name, '保留我的修改')
    assert.equal(header('migration-b').name, '可以恢复的版本')
    assert.deepEqual(entries('migration-b'), beforeB)
    await until(
      () => session()?.queueId === finalQueue && session()?.transport === 'Paused',
      'queue restart'
    )
    await close()
    const result = {
      passed: true,
      exe,
      profile,
      legacy,
      sourceProfile,
      finalQueue,
      recovery,
      mouseRepositioned: false,
      capture: process.env.TWILIGHT_GPUI_CAPTURE !== '0',
      tested: [
        'source-shaped import',
        'native playback',
        'rename conflict',
        'keep local',
        'source replacement',
        'rollback and retry',
        'restart recovery',
        'malformed source retry',
        'final restart'
      ]
    }
    fs.writeFileSync(path.join(output, 'result.json'), JSON.stringify(result, null, 2))
    console.log(JSON.stringify(result))
  } catch (error) {
    fs.writeFileSync(
      path.join(output, 'failure.json'),
      JSON.stringify({ error: String(error), ui: ui(), session: session() }, null, 2)
    )
    if (child?.exitCode === null) child.kill()
    throw error
  } finally {
    db.close()
  }
}
main().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
