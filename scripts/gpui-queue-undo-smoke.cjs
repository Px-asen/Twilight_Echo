'use strict'
// Isolated silent-WAV fixture, real application controls, no system pointer repositioning.
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const { spawn, execFileSync } = require('node:child_process')
const { DatabaseSync, backup } = require('node:sqlite')
const root = path.resolve(__dirname, '..'),
  sourceProfile = path.resolve(process.argv[2]),
  output = path.resolve(process.argv[3])
const profile = path.join(output, 'profile')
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
const ui = () => read('audit.json'),
  session = () => read('audit.session.json')
const call = (args) =>
  execFileSync(helper, args.map(String), {
    encoding: 'utf8',
    windowsHide: true,
    timeout: 15000,
    env: { ...process.env, TWILIGHT_CAPTURE_KEEP_POINTER: '1' }
  })
async function until(fn, label) {
  const deadline = Date.now() + 60000
  while (Date.now() < deadline) {
    const result = fn()
    if (result) return result
    if (child?.exitCode != null) throw Error('Application exited: ' + child.exitCode)
    await sleep(100)
  }
  throw Error('Timed out: ' + label)
}
async function click(id) {
  if (id.startsWith('nav-child-')) {
    const page = ui()?.navigationPages?.find((p) => p.id === id.slice(10))
    if (page?.group_id && !ui()?.expandedGroups?.includes(page.group_id))
      await click('nav-group-' + page.group_id)
  }
  let previousRect,
    stable = 0
  const rect = await until(() => {
    const current = ui()?.elements?.[id]?.find((r) => r[2] > 0 && r[3] > 0)
    const encoded = JSON.stringify(current)
    stable = current && encoded === previousRect ? stable + 1 : 0
    previousRect = encoded
    return stable >= 2 && current
  }, id + ' settled layout')
  fs.appendFileSync(
    path.join(output, 'actions.jsonl'),
    JSON.stringify({
      id,
      rect,
      at: new Date().toISOString(),
      queue: ui()?.queue,
      workspacePending: ui()?.queueWorkspace?.pending
    }) + '\n'
  )
  call([
    '--client-click',
    win.hwnd,
    child.pid,
    Math.round(((rect[0] + rect[2] / 2) * win.dpi) / 96),
    Math.round(((rect[1] + rect[3] / 2) * win.dpi) / 96)
  ])
  await sleep(160)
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
}
async function close() {
  call(['--close', win.hwnd, child.pid])
  await until(() => child.exitCode !== null, 'close')
  assert.equal(child.exitCode, 0)
}
const rows = (id) =>
  db
    .prepare(
      'SELECT position,original_position,entry_id,track_id FROM queue_entries WHERE queue_id=? ORDER BY position'
    )
    .all(id)
async function main() {
  assert(!fs.existsSync(output), 'evidence directory must be new')
  fs.mkdirSync(path.join(profile, 'data'), { recursive: true })
  const source = new DatabaseSync(path.join(sourceProfile, 'data/twilight.sqlite'), {
    readOnly: true
  })
  await backup(source, path.join(profile, 'data/twilight.sqlite'))
  source.close()
  const settings = JSON.parse(
    fs.readFileSync(path.join(sourceProfile, 'data/settings.json'), 'utf8')
  )
  Object.assign(settings, {
    closeWindowBehavior: 'quit',
    watchLibrary: false,
    libraryFolders: [],
    smtcEnabled: false,
    launchAtLogin: false,
    onboardingCompleted: true,
    playbackResumeMode: 'trackAndPosition',
    startupHomePage: 'local',
    language: 'zh-CN'
  })
  fs.writeFileSync(path.join(profile, 'data/settings.json'), JSON.stringify(settings))
  db = new DatabaseSync(path.join(profile, 'data/twilight.sqlite'))
  const tracks = db
    .prepare(
      "SELECT id,source,portable_path FROM tracks WHERE title IN ('background-0','background-1','background-2') ORDER BY title"
    )
    .all()
  assert.equal(tracks.length, 3)
  for (const track of tracks) assert(fs.existsSync(track.portable_path))
  const order = [0, 1, 0, 2, 1]
  db.exec(
    "INSERT INTO playlists(id,name,kind,description,is_favorites_backing,revision,created_at,updated_at) VALUES('queue-undo-smoke','队列撤销验证','manual','',0,1,1,1)"
  )
  const insert = db.prepare(
    "INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,source,portable_path,portable_path_rev,added_at) VALUES('queue-undo-smoke',?,?,?,?,?,'',1)"
  )
  for (const [i, index] of order.entries())
    insert.run(i, 'undo-' + i, tracks[index].id, tracks[index].source, tracks[index].portable_path)
  try {
    await launch('first')
    if (!ui().menuOpen) await click('tb-menu')
    await click('nav-child-playlists')
    await click('pl-card-queue-undo-smoke')
    await until(() => ui()?.playlistView?.count === 5, 'playlist')
    await click('playlist-play-all')
    await until(
      () => session()?.transport === 'Playing' && ui()?.queue?.total === 5,
      'native audio'
    )
    const id = session().queueId,
      original = rows(id)
    await click('pb-queue')
    const before = session().position
    await click('q-rm-' + original[1].entry_id)
    await until(() => ui()?.queue?.total === 4 && ui()?.queue?.can_undo, 'remove next')
    await click('q-sessions-btn')
    await until(() => ui()?.dialog === '队列与会话', 'queue workspace')
    db.exec(
      "CREATE TRIGGER undo_smoke_failure BEFORE DELETE ON queue_history BEGIN SELECT RAISE(ABORT,'injected undo failure');END"
    )
    const revision = db.prepare('SELECT revision FROM queues WHERE id=?').get(id).revision
    const removed = rows(id)
    await click('q-undo-btn')
    await until(
      () => !ui()?.queue?.busy && ui()?.queue?.error?.includes('injected undo failure'),
      'visible undo failure'
    )
    assert.deepEqual(rows(id), removed)
    assert.equal(db.prepare('SELECT revision FROM queues WHERE id=?').get(id).revision, revision)
    db.exec('DROP TRIGGER undo_smoke_failure')
    await click('q-undo-btn')
    await until(
      () => !ui()?.queue?.busy && !ui()?.queue?.error && ui()?.queue?.total === 5,
      'undo retry'
    )
    assert.deepEqual(rows(id), original)
    assert.equal(session().transport, 'Playing')
    assert(session().position >= before, 'undo rewound playback')
    await click('queue-history-tab')
    await click('queue-workspace-close')
    await click('q-rm-' + original[0].entry_id)
    await until(
      () => ui()?.queue?.total === 4 && session()?.transport === 'Paused',
      'selected removal pauses'
    )
    await click('q-sessions-btn')
    await click('q-undo-btn')
    await until(() => !ui()?.queue?.busy && ui()?.queue?.total === 5, 'selected undo')
    assert.equal(session().transport, 'Paused')
    assert.equal(ui().queue.selected_entry_id, original[0].entry_id)
    await click('queue-workspace-close')
    let workspace
    if (process.env.TWILIGHT_GPUI_WORKSPACE === '1') {
      workspace = await require('./gpui-workspace-smoke.cjs')({
        ui,
        session,
        click,
        until,
        call,
        win,
        pid: child.pid,
        db
      })
    }
    await click('q-clear-btn')
    await until(() => ui()?.queue?.total === 0 && ui()?.queue?.can_undo, 'clear')
    await close()
    await launch('restart-empty')
    await until(
      () => ui()?.queue?.queue_id === id && ui()?.queue?.can_undo,
      'empty queue identity restored'
    )
    await click('pb-queue')
    await click('q-sessions-btn')
    await click('q-undo-btn')
    await until(() => !ui()?.queue?.busy && ui()?.queue?.total === 5, 'undo after restart')
    assert.equal(session().transport, 'Paused')
    assert.deepEqual(rows(id), original)
    if (workspace) {
      await until(
        () =>
          ui()?.queueWorkspace?.snapshot?.data.sessions.some(
            (s) => s.id === workspace.id && s.name === workspace.name
          ),
        'saved workspace after restart'
      )
    }
    let capture
    if (process.env.TWILIGHT_GPUI_CAPTURE === '1') {
      capture = JSON.parse(
        call([win.hwnd, child.pid, win.width, win.height, path.join(output, 'queue-undo.png')])
      )
      fs.writeFileSync(
        path.join(output, 'queue-undo.capture.json'),
        JSON.stringify(capture, null, 2)
      )
    }
    await close()
    const result = {
      passed: true,
      queueId: id,
      occurrences: original.length,
      writeFailureRetried: true,
      playbackPositionPreserved: true,
      selectedUndoPaused: true,
      emptyQueueRestoredAfterRestart: true,
      workspace,
      capture
    }
    fs.writeFileSync(path.join(output, 'result.json'), JSON.stringify(result, null, 2))
    console.log(JSON.stringify({ output, ...result }))
  } catch (error) {
    fs.writeFileSync(
      path.join(output, 'failure.json'),
      JSON.stringify({ error: String(error), ui: ui(), session: session() }, null, 2)
    )
    throw error
  } finally {
    db.close()
    if (child && child.exitCode === null) {
      try {
        call(['--close', win.hwnd, child.pid])
      } catch {}
    }
  }
}
main().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
