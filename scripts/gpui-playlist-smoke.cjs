'use strict'
// Actual HWND messages and PrintWindow capture, without repositioning the system pointer.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { spawn, execFileSync } = require('node:child_process')
const { DatabaseSync, backup } = require('node:sqlite')
const root = path.resolve(__dirname, '..')
const sourceProfile = path.resolve(process.argv[2])
const output = path.resolve(process.argv[3])
const profile = path.join(output, 'profile')
const exe =
  process.env.TWILIGHT_GPUI_EXECUTABLE || path.join(root, 'target/debug/twilight-echo-gpui.exe')
const helper = path.join(root, 'target/debug/examples/capture_client.exe')
let child, win, db
const captures = []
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
      TWILIGHT_GPUI_AUDIT_STATE: path.join(profile, 'audit.json')
    }
  })
  fs.closeSync(log)
  win = await until(
    () =>
      JSON.parse(call(['--list', child.pid])).find((w) => w.visible && w.title === 'Twilight Echo'),
    'main HWND'
  )
  fs.writeFileSync(path.join(output, name + '.window.json'), JSON.stringify(win, null, 2))
  if (win.minimized && process.env.TWILIGHT_GPUI_PRIVATE_DESKTOP) {
    call(['--window-state', win.hwnd, child.pid, 'restore'])
    win = await until(
      () =>
        JSON.parse(call(['--list', child.pid])).find((w) => w.hwnd === win.hwnd && !w.minimized),
      'restored private-desktop window'
    )
  }
  await until(
    () => ui()?.pid === child.pid && session()?.pid === child.pid && session()?.ready,
    'runtime'
  )
  await until(() => {
    const settings = JSON.parse(fs.readFileSync(path.join(profile, 'data/settings.json'), 'utf8'))
    return ui()?.metadataConsent?.visible || settings.musicIdentification?.setup !== 'pending'
  }, 'metadata setup choice')
  if (ui()?.metadataConsent?.visible) {
    capture(name + '-metadata-choice')
    await click('consent-decline')
    await until(() => !ui()?.metadataConsent?.visible, 'metadata choice saved')
  }
}
async function click(id, right = false, twice = false) {
  if (id.startsWith('nav-child-')) {
    const page = ui()?.navigationPages?.find((p) => p.id === id.slice('nav-child-'.length))
    if (page?.group_id && !ui()?.expandedGroups?.includes(page.group_id))
      await click('nav-group-' + page.group_id)
  }
  let previous
  let stable = 0
  const rect = await until(() => {
    const state = ui()
    const next = state?.elements?.[id]?.find(
      (r) =>
        r[2] > 0 &&
        r[3] > 0 &&
        r[0] >= 0 &&
        r[1] >= 0 &&
        r[0] + r[2] <= state.width &&
        r[1] + r[3] <= state.height
    )
    if (next && previous && next.every((value, i) => Math.abs(value - previous[i]) < 0.1)) {
      stable++
    } else stable = 0
    previous = next
    return stable >= 2 && next
  }, id)
  const scale = win.dpi / 96
  // The title/artist/album cells are separate controls. Exercise the row's
  // blank index column so their own click handlers do not consume playback.
  const rowTarget = /^sl-row-\d+$/.test(id)
  call([
    right ? '--client-right-click' : twice ? '--client-double-click' : '--client-click',
    win.hwnd,
    child.pid,
    Math.round((rect[0] + (rowTarget ? 20 : rect[2] / 2)) * scale),
    Math.round((rect[1] + rect[3] / 2) * scale)
  ])
  await sleep(160)
}
const key = (name) => call(['--key', win.hwnd, child.pid, name])
const capture = (name) => {
  if (process.env.TWILIGHT_GPUI_CAPTURE === '0') return
  if (
    process.env.TWILIGHT_GPUI_CAPTURE_ONLY &&
    !process.env.TWILIGHT_GPUI_CAPTURE_ONLY.split(',').includes(name)
  )
    return
  const result = JSON.parse(
    call([win.hwnd, child.pid, win.width, win.height, path.join(output, name + '.png')])
  )
  fs.writeFileSync(path.join(output, name + '.capture.json'), JSON.stringify(result, null, 2))
  captures.push(name)
}
async function close() {
  call(['--close', win.hwnd, child.pid])
  await until(() => child.exitCode !== null, 'application close')
  assert.equal(child.exitCode, 0)
}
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
    trackActivationMode: 'doubleClick',
    playbackResumeMode: 'trackAndPosition',
    watchLibrary: false,
    startupHomePage: 'local',
    smtcEnabled: false
  })
  fs.writeFileSync(path.join(profile, 'data/settings.json'), JSON.stringify(settings))
  db = new DatabaseSync(path.join(profile, 'data/twilight.sqlite'))
  const tracks = db.prepare('SELECT id,portable_path,source FROM tracks ORDER BY title').all()
  assert.equal(tracks.length, 3, 'source fixture must have three local WAVs')
  const order = [2, 0, 2, 1, 0]
  db.exec(
    "INSERT INTO playlists(id,name,kind,description,is_favorites_backing,revision,created_at,updated_at) VALUES('smoke-playlist','顺序与重复歌曲','manual','',0,1,1,1)"
  )
  const insert = db.prepare(
    "INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,source,portable_path,portable_path_rev,added_at) VALUES('smoke-playlist',?,?,?,?,?,'',1)"
  )
  for (let index = 0; index < order.length; index++) {
    const track = tracks[order[index]]
    insert.run(index, 'smoke-entry-' + index, track.id, track.source, track.portable_path)
  }
  try {
    await launch('first')
    if (!ui().menuOpen) await click('tb-menu')
    let navigationExpected
    if (process.env.TWILIGHT_GPUI_NAVIGATION === '1') {
      navigationExpected = await require('./gpui-navigation-smoke.cjs')({
        ui,
        click,
        key,
        capture,
        call,
        until,
        win,
        pid: child.pid,
        profile
      })
    }
    await click('nav-child-playlists')
    await click('pl-card-smoke-playlist')
    await until(() => ui()?.playlistView?.count === 5, 'playlist page loaded')
    capture('playlist-detail')
    await click('sl-row-2')
    assert.equal(
      session().queueId,
      null,
      'single click in double-click mode does not start playback'
    )
    await click('sl-row-2', false, true)
    await until(
      () => session()?.transport === 'Playing' && session()?.queueIndex === 2,
      'duplicate occurrence playback'
    )
    const queueId = session().queueId
    assert.deepEqual(
      db
        .prepare('SELECT track_id FROM queue_entries WHERE queue_id=? ORDER BY position')
        .all(queueId)
        .map((r) => r.track_id),
      order.map((index) => tracks[index].id)
    )
    // Double-click playback leaves selection unchanged. Space explicitly
    // selects the focused occurrence before exercising selection context.
    key('space')
    await until(() => ui()?.selection?.length > 0, 'selected playlist occurrence')
    const selected = ui().selection
    await click('sl-row-2', true)
    await until(() => ui()?.trackContext?.usesSelection, 'selected occurrence context')
    assert.deepEqual(ui().selection, selected)
    capture('playlist-context')
    await click('library-context-item-manual:remove')
    await until(
      () => ui()?.playlistView?.count === 3,
      'remove track identities from current playlist'
    )
    assert.equal(session().queueId, queueId, 'playlist edit leaves playback queue independent')
    assert.equal(db.prepare('SELECT COUNT(*) AS count FROM tracks').get().count, 3)
    assert.deepEqual(
      db
        .prepare(
          "SELECT entry_id FROM playlist_items WHERE playlist_id='smoke-playlist' ORDER BY position"
        )
        .all()
        .map((r) => r.entry_id),
      ['smoke-entry-1', 'smoke-entry-3', 'smoke-entry-4']
    )
    await click('sl-search')
    call(['--text', win.hwnd, child.pid, 'background-1'])
    await until(() => ui()?.playlistView?.count === 1, 'playlist search')
    capture('playlist-search')
    key('escape')
    await until(() => ui()?.playlistView?.count === 3, 'clear playlist search')
    await click('playlist-play-all')
    await until(
      () => session()?.queueId !== queueId && session()?.transport === 'Playing',
      'play all remaining occurrences'
    )
    const finalQueue = session().queueId
    assert.deepEqual(
      db
        .prepare('SELECT track_id FROM queue_entries WHERE queue_id=? ORDER BY position')
        .all(finalQueue)
        .map((r) => r.track_id),
      [tracks[0].id, tracks[1].id, tracks[0].id]
    )
    capture('playlist-playing')
    if (process.env.TWILIGHT_GPUI_PLAYLIST_LIFECYCLE === '1') {
      const sendText = (text) => call(['--text', win.hwnd, child.pid, text])
      await click('playlist-rename')
      await until(() => ui()?.dialog === '重命名歌单', 'rename dialog')
      // Opening the native input selects the old name; typing must replace it.
      sendText('夜间收藏')
      db.exec(
        "CREATE TRIGGER smoke_rename_failure BEFORE UPDATE OF name ON playlists BEGIN SELECT RAISE(ABORT,'injected rename failure'); END"
      )
      await click('dlg-confirm')
      await until(
        () => ui()?.playlistDialogError?.includes('injected rename failure'),
        'inline rename failure'
      )
      assert.equal(
        db.prepare("SELECT name FROM playlists WHERE id='smoke-playlist'").get().name,
        '顺序与重复歌曲'
      )
      capture('playlist-rename-error')
      db.exec('DROP TRIGGER smoke_rename_failure')
      await click('dlg-confirm')
      await until(
        () => !ui()?.dialog && ui()?.selectedPlaylist?.title === '夜间收藏',
        'rename retry'
      )
      await click('playlist-copy')
      await until(() => ui()?.dialog === '复制歌单', 'copy dialog')
      sendText('夜间副本')
      key('enter')
      const copied = await until(
        () => !ui()?.dialog && ui()?.playlists?.find((p) => p.title === '夜间副本'),
        'copy complete'
      )
      assert.equal(copied.track_count, 3)
      await click('sl-row-1')
      key('space')
      await until(() => ui()?.selection?.length > 0, 'occurrence selected for reorder')
      await click('playlist-move-first')
      await until(
        () =>
          db
            .prepare(
              "SELECT track_id FROM playlist_items WHERE playlist_id='smoke-playlist' ORDER BY position LIMIT 1"
            )
            .get().track_id === tracks[1].id,
        'move selected track first'
      )
      await click('tb-back')
      await until(() => ui()?.localRoute === 'playlists', 'back to playlist library')
      await click('playlist-library-search')
      sendText('夜间副本')
      await until(() => ui()?.playlistSearch === '夜间副本', 'playlist library search')
      capture('playlist-library-filtered')
      key('escape')
      await until(() => ui()?.playlistSearch === '', 'clear library search')
      await click('pl-delete-' + copied.id)
      await until(() => ui()?.dialog === '删除歌单', 'delete confirmation')
      await click('dlg-cancel')
      assert(db.prepare('SELECT 1 FROM playlists WHERE id=?').get(copied.id))
      await click('pl-delete-' + copied.id)
      await until(() => ui()?.dialog === '删除歌单', 'delete confirmation retry')
      capture('playlist-delete-confirm')
      await click('dlg-confirm')
      await until(
        () => !ui()?.dialog && !ui()?.playlists?.some((p) => p.id === copied.id),
        'delete accepted'
      )
      assert.equal(db.prepare('SELECT COUNT(*) AS count FROM tracks').get().count, 3)
      assert.equal(
        db.prepare('SELECT COUNT(*) AS count FROM queue_entries WHERE queue_id=?').get(finalQueue)
          .count,
        3
      )
      await click('pl-card-smoke-playlist')
      await until(() => ui()?.playlistView?.count === 3, 'open renamed playlist')
      await click('playlist-rename')
      await until(() => ui()?.dialog === '重命名歌单', 'rename cancellation')
      sendText('不会保存')
      key('escape')
      await until(() => !ui()?.dialog, 'Escape dismisses input dialog')
      assert.equal(
        db.prepare("SELECT name FROM playlists WHERE id='smoke-playlist'").get().name,
        '夜间收藏'
      )
    }
    await close()
    await launch('restart')
    if (navigationExpected) {
      assert.deepEqual(ui().navigationPages, navigationExpected, 'sidebar preferences restart')
    }
    await until(
      () => session()?.queueId === finalQueue && session()?.transport === 'Paused',
      'playlist queue restart'
    )
    if (!ui().menuOpen) await click('tb-menu')
    await click('nav-child-playlists')
    await click('pl-card-smoke-playlist')
    await until(() => ui()?.playlistView?.count === 3, 'playlist membership restart')
    capture('playlist-restart')
    await close()
    fs.writeFileSync(
      path.join(output, 'result.json'),
      JSON.stringify(
        {
          passed: true,
          exe,
          workingDirectory: path.dirname(exe),
          profile,
          finalQueue,
          sourceProfile,
          mouseRepositioned: false,
          lifecycle: process.env.TWILIGHT_GPUI_PLAYLIST_LIFECYCLE === '1',
          navigation: !!navigationExpected,
          captures
        },
        null,
        2
      )
    )
    console.log(JSON.stringify({ passed: true, output }))
  } catch (error) {
    try {
      capture('failure')
    } catch {}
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
