'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const { DatabaseSync, backup } = require('node:sqlite')
const { spawn, execFileSync } = require('node:child_process')
const root = path.resolve(__dirname, '..'),
  source = path.resolve(process.argv[2]),
  output = path.resolve(process.argv[3]),
  profile = path.join(output, 'profile')
const exe =
    process.env.TWILIGHT_GPUI_EXECUTABLE || path.join(root, 'target/debug/twilight-echo-gpui.exe'),
  helper = path.join(root, 'target/debug/examples/capture_client.exe')
let child, win, db
const snapshots = new Map()
const read = (name) => {
  try {
    const state = JSON.parse(fs.readFileSync(path.join(profile, name), 'utf8'))
    if (state.pid === child?.pid) snapshots.set(name, state)
  } catch {
    // The native audit file can be between truncate and write; that is not a closed dialog.
  }
  const state = snapshots.get(name)
  return state?.pid === child?.pid ? state : null
}
const ui = () => read('audit.json'),
  session = () => read('audit.session.json'),
  model = () => ui()?.commandPalette
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const call = (args) =>
  execFileSync(helper, args.map(String), {
    encoding: 'utf8',
    windowsHide: true,
    timeout: 15000,
    env: { ...process.env, TWILIGHT_CAPTURE_KEEP_POINTER: '1' }
  })
async function until(fn, label) {
  const end = Date.now() + 30000
  while (Date.now() < end) {
    const result = fn()
    if (result) return result
    if (child?.exitCode != null) throw Error('app exited')
    await sleep(100)
  }
  throw Error('Timed out ' + label)
}
let restoredViewports = 0
async function click(id) {
  // Windows may minimize this disposable test client while preserving its last GPUI layout.
  // Outside-client errors happen before posting input. Restore only an observed zero-sized HWND.
  for (let attempt = 0; attempt < 2; attempt++) {
    let prior,
      stable = 0
    const rect = await until(() => {
      const r = ui()?.elements?.[id]?.find((r) => r[2] > 0 && r[3] > 0),
        s = JSON.stringify(r)
      stable = r && s === prior ? stable + 1 : 0
      prior = s
      return stable >= 2 && r
    }, id)
    try {
      call([
        '--client-click',
        win.hwnd,
        child.pid,
        Math.round(((rect[0] + rect[2] / 2) * win.dpi) / 96),
        Math.round(((rect[1] + rect[3] / 2) * win.dpi) / 96)
      ])
      await sleep(140)
      return
    } catch (error) {
      const target = JSON.parse(call(['--list', child.pid])).find((w) => w.hwnd === win.hwnd)
      if (
        attempt !== 0 ||
        restoredViewports !== 0 ||
        !error.message.includes('outside the client area') ||
        !target ||
        target.width !== 0 ||
        target.height !== 0
      )
        throw error
      call([
        win.hwnd,
        child.pid,
        win.width,
        win.height,
        path.join(output, 'restored-viewport-' + ++restoredViewports + '.png'),
        '--prepare'
      ])
    }
  }
}
const key = (name) => call(['--key', win.hwnd, child.pid, name])
async function open() {
  // Dialog actions are queued on the app loop; the source shortcut ignores other open dialogs.
  await until(() => ui()?.dialog === null, 'previous dialog closed before shortcut')
  call(['--client-hotkey', win.hwnd, child.pid, 'Ctrl+K'])
  await until(() => ui()?.dialog === '命令面板' && model()?.rows?.length, 'palette open')
}
async function query(text) {
  await click('cmd-search')
  key('end')
  const previous = ui()?.commandQuery || ''
  for (const _ of previous) key('backspace')
  call(['--text', win.hwnd, child.pid, text])
  await until(() => ui()?.commandQuery === text && !model()?.loading, 'query ' + text)
}
async function command(text, id) {
  await open()
  await query(text)
  const row = await until(() => model()?.rows.find((row) => row.id === id), 'command ' + id)
  assert.equal(row.disabled, null)
  key('enter')
}
async function main() {
  assert(!fs.existsSync(output))
  fs.mkdirSync(path.join(profile, 'data'), { recursive: true })
  const original = new DatabaseSync(path.join(source, 'data/twilight.sqlite'), { readOnly: true })
  await backup(original, path.join(profile, 'data/twilight.sqlite'))
  original.close()
  const settings = JSON.parse(fs.readFileSync(path.join(source, 'data/settings.json'), 'utf8'))
  Object.assign(settings, {
    // The fixture copies no playback-session file, so startup is empty while shutdown may save it.
    playbackResumeMode: 'trackAndPosition',
    watchLibrary: false,
    libraryFolders: [],
    smtcEnabled: false,
    closeWindowBehavior: 'quit',
    launchAtLogin: false,
    onboardingCompleted: true
  })
  fs.writeFileSync(path.join(profile, 'data/settings.json'), JSON.stringify(settings))
  db = new DatabaseSync(path.join(profile, 'data/twilight.sqlite'))
  const sample = db.prepare("SELECT * FROM tracks WHERE title='background-0'").get()
  assert(sample)
  // Each source key is a real, different pathname; identical WAV content is shared on disk.
  const music = path.join(output, 'music')
  fs.mkdirSync(music)
  const silent = path.join(music, 'fixture.wav')
  fs.copyFileSync(sample.portable_path, silent)
  const columns = Object.keys(sample).filter((k) => k !== 'rowid_seq')
  const insert = db.prepare(
    `INSERT INTO tracks(${columns.map((k) => '"' + k + '"').join(',')}) VALUES(${columns.map(() => '?').join(',')})`
  )
  for (let i = 0; i < 45; i++) {
    const number = String(i).padStart(3, '0')
    const fileName = 'Needle ' + number + '.wav'
    const audio = path.join(music, fileName)
    fs.linkSync(silent, audio)
    const portable = audio.replaceAll('\\', '/')
    const row = {
      ...sample,
      id: 'palette-' + number,
      title: 'Needle ' + number,
      artist: 'Needle Quartet',
      album_artist: 'Needle Quartet',
      file_key: 'file:needle-' + number,
      logical_track_key: 'logic:needle-' + number,
      recording_key: 'logic:needle-' + number,
      portable_path: portable,
      portable_path_rev: [...portable].reverse().join(''),
      dir_path: path.posix.dirname(portable),
      file_name: fileName,
      search_norm_text: 'needle' + number + 'needlequartetneedlealbum',
      album: 'Needle Album',
      album_key: 'id:needle-album'
    }
    insert.run(...columns.map((k) => row[k]))
  }
  const fixtureId = 'com.example.palettesearch'
  const plugin = path.join(profile, 'data/plugins/palette-search')
  fs.mkdirSync(plugin, { recursive: true })
  fs.writeFileSync(
    path.join(plugin, 'plugin.json'),
    JSON.stringify({
      id: fixtureId,
      name: 'Palette search fixture',
      description: 'Isolated test',
      author: 'Test',
      license: 'MIT',
      version: '1.0.0',
      type: ['provider'],
      main: 'index.js',
      engines: { twilightEcho: '>=0.20.0' },
      apiVersion: 4,
      permissions: []
    })
  )
  fs.writeFileSync(
    path.join(plugin, 'index.js'),
    `module.exports={async activate(ctx){
    const collections=async(query,limit,offset)=>({total:query==='Online'?45:0,items:query==='Online'?Array.from({length:Math.max(0,Math.min(limit,45-offset))},(_,i)=>({id:offset+i,name:'Online Collection '+(offset+i),artist:'Fixture',cover:null,trackCount:65,musicSize:65})):[]});
    const detail=(n,start=0)=>Array.from({length:n},(_,i)=>({id:'palette-online:'+(start+i),source:'palette-online',title:'Detail '+(start+i),artist:'Fixture',album:'Online Collection',duration:40}));
    await ctx.twilight.mediaProviders.register({id:'palette-online',name:'测试在线音源',capabilities:['search','playbackUrl','playlist'],
      searchAlbums:collections,searchArtists:collections,searchPlaylists:collections,
      async fetchAlbumTracks(id){if(id===3)throw Error('intentional album failure');return detail(65)},async fetchArtistTopSongs(){return detail(35)},
      async fetchPlaylistTracksPage(id,offset){return {tracks:detail(offset===0?7:2,offset),total:null,nextOffset:offset+50,hasMore:offset===0}},
      async searchSongs(query,limit,offset){if(query==='late')await new Promise(resolve=>setTimeout(resolve,450));return {total:query==='Online'?45:0,items:query==='Online'?Array.from({length:Math.max(0,Math.min(limit,45-offset))},(_,i)=>({id:'palette-online:'+(offset+i),title:'Online '+(offset+i),artist:'Fixture',album:'Test',duration:40,source:'palette-online'})):[]}},
      async getPlaybackUrl(){return {url:${JSON.stringify(sample.portable_path)}}}});
    await ctx.twilight.mediaProviders.register({id:'palette-lists',name:'仅支持歌单',capabilities:['playlist'],searchPlaylists:collections});
    await ctx.twilight.mediaProviders.register({id:'palette-broken',name:'测试故障音源',capabilities:['search'],async searchSongs(query){if(query==='Online')throw new Error('intentional fixture failure');return {items:[],total:0}}});
  }}`
  )
  fs.mkdirSync(path.join(profile, 'data/plugin-data'), { recursive: true })
  const pluginState = (enabled) => ({
    enabled,
    installedAt: '2026-11-20T00:00:00Z',
    updatedAt: '2026-11-20T00:00:00Z',
    source: 'directory'
  })
  fs.writeFileSync(
    path.join(profile, 'data/plugin-data/plugin-states.json'),
    JSON.stringify({
      version: 1,
      plugins: {
        [fixtureId]: pluginState(true),
        'com.twilightecho.provider.ncm': pluginState(false)
      }
    })
  )
  const launch = async (name) => {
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
        JSON.parse(call(['--list', child.pid])).find(
          (w) => w.visible && w.title === 'Twilight Echo' && w.width > 500 && w.height > 400
        ),
      'main HWND'
    )
    await until(
      () => ui()?.pid === child.pid && session()?.pid === child.pid && session()?.ready,
      'ready'
    )
  }
  try {
    await launch('app')
    assert.equal(session().queueId, null)
    const searchOnly = process.env.TWILIGHT_GPUI_SEARCH_PAGE === 'only'
    if (!searchOnly) {
      await open()
      await query('>清空播放队列')
      assert(model().rows[0].disabled)
      key('enter')
      await sleep(200)
      assert.equal(ui().dialog, '命令面板')
      key('escape')
      await until(() => !ui()?.dialog, 'escape')
      await open()
      call(['--client-hotkey', win.hwnd, child.pid, 'Ctrl+K'])
      await until(() => !ui()?.dialog, 'shortcut toggles closed')
      await command('>管理队列会话', 'queue-sessions')
      await until(() => ui()?.dialog === '队列与会话', 'fresh startup saved sessions')
      call(['--client-hotkey', win.hwnd, child.pid, 'Ctrl+K'])
      await sleep(250)
      assert.equal(ui().dialog, '队列与会话')
      const saved = ui().queueWorkspace.snapshot.data.sessions[0]
      assert(saved)
      await click('workspace-session-' + saved.id)
      await click('workspace-restore')
      await until(() => !ui()?.queueWorkspace?.pending && session()?.queueId, 'restore saved')
      assert.equal(session().transport, 'Paused')
      await click('queue-workspace-close')
      const queueId = session().queueId,
        mode = db.prepare('SELECT play_mode FROM queues WHERE id=?').get(queueId).play_mode
      await command('>实际播放顺序', 'playback-order')
      await until(() => ui()?.queueWorkspace?.history_tab, 'history tab')
      assert.equal(
        db.prepare('SELECT play_mode FROM queues WHERE id=?').get(queueId).play_mode,
        mode
      )
      await click('queue-workspace-close')
      db.exec(
        "CREATE TRIGGER palette_clear_failure BEFORE DELETE ON queue_entries BEGIN SELECT RAISE(ABORT,'injected palette failure');END"
      )
      await command('>清空播放队列', 'clear-queue')
      await until(
        () => !model()?.busy && model()?.error?.includes('injected palette failure'),
        'visible clear failure'
      )
      assert.equal(ui().dialog, '命令面板')
      assert(ui().queue.total > 0)
      db.exec('DROP TRIGGER palette_clear_failure')
      await click('cmd-retry')
      await until(() => !ui()?.dialog && ui()?.queue?.total === 0, 'clear retry')
      await command('>撤销', 'undo-queue')
      await until(() => !ui()?.dialog && ui()?.queue?.total > 0, 'undo')
      await command('>关闭主窗口', 'setting:25')
      await until(
        () => ui()?.settingsSection === 'general' && ui()?.settingsAnchor === 'close-window',
        'settings navigation'
      )
      await command('>打开所有歌曲', 'page:allSongs')
      await until(() => !ui()?.dialog && ui()?.page === 'allSongs', 'navigation page command')
      await open()
      await query('Needle')
      let songs = model().rows.filter((r) => r.group === '歌曲')
      assert.equal(songs.length, 20)
      assert(model().has_more)
      await click('cmd-next')
      await until(() => model()?.offset === 20 && !model()?.loading, 'page two')
      songs = model().rows.filter((r) => r.group === '歌曲')
      assert.equal(songs.length, 20)
      await click('cmd-previous')
      await until(() => model()?.offset === 0 && !model()?.loading, 'return to first page')
      key('down')
      await until(() => model()?.selected === 1, 'keyboard focus after previous page')
      await click('cmd-next')
      await until(() => model()?.offset === 20 && !model()?.loading, 'page two again')
      await click('cmd-next')
      await until(() => model()?.offset === 40 && !model()?.loading, 'page three')
      songs = model().rows.filter((r) => r.group === '歌曲')
      assert.equal(songs.length, 5)
      assert(!model().has_more)
      key('down')
      key('enter')
      await until(
        () => !ui()?.dialog && session()?.transport === 'Playing',
        'keyboard song playback'
      )
      assert(
        db
          .prepare('SELECT track_id FROM queue_entries WHERE queue_id=?')
          .get(session().queueId)
          .track_id.startsWith('palette-')
      )
      await open()
      await query('Online')
      assert(model().provider_errors.includes('测试故障音源'))
      assert.equal(model().rows.filter((r) => r.group === '歌曲').length, 20)
      await click('cmd-next')
      await until(() => model()?.offset === 20 && !model()?.loading, 'online second page')
      await click('cmd-next')
      await until(() => model()?.offset === 40 && !model()?.loading, 'online last page')
      assert.equal(model().rows.filter((r) => r.group === '歌曲').length, 5)
      key('enter')
      await until(
        () =>
          !ui()?.dialog &&
          session()?.transport === 'Playing' &&
          db.prepare('SELECT track_id FROM queue_entries WHERE queue_id=?').get(session().queueId)
            ?.track_id === 'palette-online:40',
        'provider native playback'
      )
      await open()
      await query('>会话')
      const selected = model().selected
      key('down')
      await until(() => model()?.selected !== selected, 'keyboard selection')
      key('escape')
      await until(() => !ui()?.dialog, 'close palette')
    }
    let capture
    let searchPage
    if (searchOnly || process.env.TWILIGHT_GPUI_SEARCH_PAGE === '1') {
      searchPage = await require('./gpui-search-page-flow.cjs')({
        ui,
        session,
        call,
        click,
        key,
        until,
        command,
        db,
        win,
        pid: child.pid,
        output,
        sleep
      })
    }
    if (process.env.TWILIGHT_GPUI_CAPTURE === '1' && !searchPage) {
      await open()
      await query('>会话')
      capture = JSON.parse(
        call([win.hwnd, child.pid, win.width, win.height, path.join(output, 'palette.png')])
      )
      fs.writeFileSync(path.join(output, 'palette.capture.json'), JSON.stringify(capture, null, 2))
    }
    const playedQueue = session().queueId
    call(['--close', win.hwnd, child.pid])
    await until(() => child.exitCode !== null, 'close')
    assert.equal(child.exitCode, 0)
    const persistedSettings = JSON.parse(
      fs.readFileSync(path.join(profile, 'data/settings.json'), 'utf8')
    )
    Object.assign(persistedSettings, {
      playbackResumeMode: 'trackAndPosition',
      shortcutEnabled: { ...persistedSettings.shortcutEnabled, commandPalette: false }
    })
    fs.writeFileSync(path.join(profile, 'data/settings.json'), JSON.stringify(persistedSettings))
    await launch('restart')
    await until(
      () => session()?.queueId === playedQueue && session()?.transport === 'Paused',
      'palette queue restart'
    )
    if (searchPage?.collections?.localAlbumQueue) {
      await until(() => session()?.queueIndex === 30, 'restored selected album member')
      const restored = db
        .prepare(
          'SELECT e.position,e.track_id,q.total_count FROM queues q JOIN queue_entries e ON q.id=e.queue_id AND q.selected_entry=e.entry_id WHERE q.id=?'
        )
        .get(playedQueue)
      assert.deepEqual({ ...restored }, { position: 30, track_id: 'palette-030', total_count: 45 })
      searchPage.collections.restartSelected = 31
    }
    if (searchPage) {
      assert(
        db
          .prepare(
            "SELECT 1 FROM playlist_items i JOIN playlists p ON p.id=i.playlist_id WHERE p.is_favorites_backing=1 AND i.track_id='palette-online:0'"
          )
          .get()
      )
      searchPage.favoriteRestart = true
    }
    call(['--client-hotkey', win.hwnd, child.pid, 'Ctrl+K'])
    await sleep(400)
    assert.equal(ui().dialog, null)
    call(['--close', win.hwnd, child.pid])
    await until(() => child.exitCode !== null, 'close restarted app')
    assert.equal(child.exitCode, 0)
    const result = {
      passed: true,
      ...(searchOnly
        ? {}
        : {
            freshSessionRestore: true,
            historyDoesNotChangeMode: true,
            clearFailureRetried: true,
            undo: true,
            settingsAnchor: true,
            libraryNavigation: true,
            searchPages: [20, 20, 5],
            keyboardPlayback: true,
            providerSearchPages: [20, 20, 5],
            providerFailureVisible: true,
            providerNativePlayback: true,
            previousPageKeyboardFocus: true,
            shortcutToggleAndModalGuard: true
          }),
      shortcutDisabledAfterRestart: true,
      playbackQueueRestart: true,
      mouseRepositioned: false,
      restoredViewports,
      capture,
      searchPage
    }
    fs.writeFileSync(path.join(output, 'result.json'), JSON.stringify(result, null, 2))
    console.log(JSON.stringify({ output, ...result }))
  } catch (error) {
    const windows = JSON.parse(call(['--list', child.pid]))
    fs.writeFileSync(
      path.join(output, 'failure.json'),
      JSON.stringify({ error: String(error), windows, ui: ui(), session: session() }, null, 2)
    )
    throw error
  } finally {
    if (child && child.exitCode === null) {
      try {
        call(['--close', win.hwnd, child.pid])
      } catch {}
    }
    db.close()
  }
}
main().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
