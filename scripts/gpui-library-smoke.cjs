'use strict'

// Controls the actual native app with Win32 input. Audit output is read-only;
// every mutation below is a visible application action or an isolated fixture file.
const { spawn, execFileSync } = require('node:child_process')
const { existsSync, mkdirSync, writeFileSync, readFileSync, openSync, closeSync } = require('node:fs')
const { join, resolve, delimiter } = require('node:path')
const assert = require('node:assert/strict')
const sleep = ms => new Promise(done => setTimeout(done, ms))

function wav(path, genre) {
  const b = Buffer.alloc(244)
  b.write('RIFF'); b.writeUInt32LE(236, 4); b.write('WAVEfmt ', 8)
  b.writeUInt32LE(16, 16); b.writeUInt16LE(1, 20); b.writeUInt16LE(1, 22)
  b.writeUInt32LE(8000, 24); b.writeUInt32LE(16000, 28)
  b.writeUInt16LE(2, 32); b.writeUInt16LE(16, 34); b.write('data', 36); b.writeUInt32LE(200, 40)
  if (genre) {
    const tag = Buffer.from(genre + '\0'), payload = Buffer.alloc(12 + tag.length + (tag.length % 2))
    payload.write('INFOIGNR'); payload.writeUInt32LE(tag.length, 8); tag.copy(payload, 12)
    const chunk = Buffer.alloc(8); chunk.write('LIST'); chunk.writeUInt32LE(payload.length, 4)
    const tagged = Buffer.concat([b, chunk, payload]); tagged.writeUInt32LE(tagged.length - 8, 4)
    writeFileSync(path, tagged)
  } else writeFileSync(path, b)
}

async function main() {
  const root = resolve(__dirname, '..')
  const output = resolve(process.argv[2] || join(root, '.cache/library-smoke', String(Date.now())))
  assert(!existsSync(output), 'Evidence directory already exists')
  const profile = join(output, 'profile'), music = join(output, 'music')
  const catalog = process.env.TWILIGHT_GPUI_SMOKE_NATIVE_CATALOG === '1'
  const trackCount = catalog ? 3 : Number(process.env.TWILIGHT_GPUI_SMOKE_TRACKS || 603)
  if (!catalog) assert(Number.isInteger(trackCount) && trackCount > 500 && trackCount <= 100000)
  const checkControls = process.env.TWILIGHT_GPUI_SMOKE_CONTROLS === '1'
  const checkMaintenance = process.env.TWILIGHT_GPUI_SMOKE_MAINTENANCE === '1'
  mkdirSync(join(profile, 'data'), { recursive: true }); mkdirSync(music)
  if (catalog) {
    const source = resolve(process.env.TWILIGHT_REFERENCE_ROOT || 'D:/Project/Twilight_Echo')
    execFileSync(process.execPath, ['--experimental-transform-types', '--import', './scripts/register-renderer-aliases.mjs',
      join(root, 'scripts/gpui-scan-catalog-reference.cjs'), source, output], { cwd: source, windowsHide: true })
  } else {
    for (let n = 0; n < trackCount; n++) wav(join(music, `song-${String(n).padStart(6, '0')}.wav`), checkMaintenance ? (n % 2 ? 'Rock/Jazz' : 'Rock|Jazz') : undefined)
    writeFileSync(join(music, 'broken.flac'), 'invalid flac')
  }
  writeFileSync(join(profile, 'data/settings.json'), JSON.stringify({
    language: 'zh-CN', theme: 'dark', homePageMode: 'local', startupHomePage: 'local',
    ...(process.env.TWILIGHT_GPUI_SCAN_CONSENT ? {} : {musicIdentification:{newImports:false,history:false,setup:'declined'}}),
    libraryFolders: [music], watchLibrary: false, windowTransparency: false,
    smtcEnabled: false, closeToTray: false, launchAtLogin: false, onboardingCompleted: true,
    ...(catalog || process.env.TWILIGHT_GPUI_SCAN_CENTER==='1' || process.env.TWILIGHT_GPUI_SCAN_CONSENT ? { closeWindowBehavior: 'quit' } : {})
  }))
  const helper = join(root, 'target/debug/examples/capture_client.exe')
  const executable = process.env.TWILIGHT_GPUI_EXECUTABLE || join(root, 'target/release/twilight-echo-gpui.exe')
  const audit = join(profile, 'audit.json')
  const env = { ...process.env, PATH: [join(root, 'target/debug'), process.env.PATH].join(delimiter),
    TWILIGHT_GPUI_PROFILE: profile, TWILIGHT_GPUI_AUDIT_STATE: audit }
  if (catalog || process.env.TWILIGHT_GPUI_SCAN_CENTER==='1' || process.env.TWILIGHT_GPUI_SCAN_CONSENT) {
    delete env.TWILIGHT_GPUI_TEST_LEGACY_PROFILE
    env.TWILIGHT_CAPTURE_KEEP_POINTER = '1'
  }
  const call = args => execFileSync(helper, args.map(String), { env, encoding: 'utf8', windowsHide: true, timeout: 15000 })
  const read = () => { try { return JSON.parse(readFileSync(audit, 'utf8')) } catch { return null } }
  const until = async (predicate, label, ms = 30000) => {
    const end = Date.now() + ms
    while (Date.now() < end) { const value = predicate(); if (value) return value; await sleep(50) }
    throw new Error(`Timed out: ${label}; state: ${JSON.stringify(read())}`)
  }
  let child, window
  const scale = () => (window?.dpi > 0 ? window.dpi / 96 : 1.5)
  const capture = name => JSON.parse(call([window.hwnd, window.pid, Math.round(1200 * scale()), Math.round(800 * scale()), join(output, name + '.png')]))
  const launch = async name => {
    const log = openSync(join(output, name + '.log'), 'w')
    child = spawn(executable, [], { cwd: root, env, windowsHide: false, stdio: ['ignore', log, log] })
    closeSync(log)
    window = await until(() => JSON.parse(call(['--list', child.pid])).find(w => w.width > 500 && /^Twilight\s?Echo/.test(w.title)), 'main window')
    window = { ...window, ...JSON.parse(call([window.hwnd, window.pid, Math.round(1200 * scale()), Math.round(800 * scale()), join(output, name + '-initial.png'), '--prepare'])) }
    await until(() => read()?.pid === child.pid && read()?.width === 1200, 'native state')
  }
  const close = async () => {
    call(['--close', window.hwnd, child.pid])
    await until(() => child.exitCode !== null, 'normal application close', 15000)
  }
  const clickAt = (x, y) => call([catalog || process.env.TWILIGHT_GPUI_SCAN_CENTER==='1' || process.env.TWILIGHT_GPUI_SCAN_CONSENT ? '--client-click' : '--click', window.hwnd, window.pid, Math.round(x * scale()), Math.round(y * scale())])
  const element = id => {
    const value = read()?.elements?.[id]?.find(r => r[2] > 0 && r[3] > 0)
    return value && { x: value[0] + value[2] / 2, y: value[1] + value[3] / 2 }
  }
  const click = async id => {
    if (id.startsWith('nav-child-')) {
      const page = read()?.navigationPages?.find(page => page.id === id.slice('nav-child-'.length))
      if (page?.group_id && !read()?.expandedGroups?.includes(page.group_id)) await click('nav-group-' + page.group_id)
    }

    let point = await until(() => element(id), `visible ${id}`)
    for (let i = 0; !id.startsWith('tb-') && (point.y < 50 || point.y > 785) && i < 8; i++) {
      call(['--scroll', window.hwnd, window.pid, Math.round(1000 * scale()), Math.round(600 * scale()), point.y > 785 ? -240 : 240])
      await sleep(150)
      point = await until(() => element(id), id)
    }
    assert(point.y > (id.startsWith('tb-') ? 0 : 40) && point.y < 795, `${id} outside client: ${JSON.stringify(point)}`)
    clickAt(point.x, point.y)
    await sleep(100)
  }
  const dialog = async () => until(() => JSON.parse(call(['--list', child.pid])).find(w => w.visible && w.hwnd !== window.hwnd && w.title === 'Warning'), 'reset confirmation')
  const respond = async (prompt, label) => {
    const button = JSON.parse(call(['--children', prompt.hwnd, prompt.pid])).find(b => b.text === label)
    assert(button, `Missing dialog button ${label}`)
    // Real button HWND receives mouse input, as Windows hit-testing would route it.
    call(['--click', button.hwnd, prompt.pid, 10, 10])
    await until(() => !JSON.parse(call(['--list', child.pid])).some(w => w.hwnd === prompt.hwnd), 'dismiss confirmation')
  }
  let maintenance
  try {
    if (catalog) return await require('./gpui-scan-catalog-smoke.cjs')({
      output, profile, executable, launch, close, capture, read, click, until, type: value => call(['--text', window.hwnd, window.pid, value])
    })
    await launch('first-launch')
    clickAt(595, 439)
    await until(() => read()?.settingsSection === 'library' && read()?.tool === 'Settings', 'library settings navigation')
    await click('settings-scan-toggle')
    await until(() => read()?.diagnosticsOpen, 'scan disclosure')
    capture('scan-ready')
    if (process.env.TWILIGHT_GPUI_SCAN_CONSENT) assert(!read()?.metadataConsent?.visible, 'empty library must not prompt')
    await click('settings-scan-library')
    if(process.env.TWILIGHT_GPUI_SCAN_CONSENT) {
      const savedPath=join(profile,'data/settings.json')
      await until(()=>read()?.libraryCount===trackCount && read()?.scan?.state==='completed' && read()?.metadataConsent?.visible,'native first import reaches an indexed catalog',180000)
      capture('scan-first-consent')
      call(['--key',window.hwnd,window.pid,'tab']);call(['--key',window.hwnd,window.pid,'enter'])
      await until(()=>JSON.parse(readFileSync(savedPath,'utf8')).musicIdentification?.setup==='declined' && !read()?.metadataConsent?.visible,'decline using keyboard focus trap')
      await close();await launch('scan-consent-restart')
      await until(()=>read()?.libraryCount===trackCount && read()?.catalogIndex?.state==='ready','reopened scanned library')
      assert(!read()?.metadataConsent?.visible)
      const {DatabaseSync}=require('node:sqlite'), db=new DatabaseSync(join(profile,'data/twilight.sqlite'),{readOnly:true})
      try{
        const jobs=db.prepare('SELECT count(*) n FROM metadata_jobs').get().n
        assert.equal(jobs,0)
        writeFileSync(join(output,'scan-consent.json'),JSON.stringify({tracks:trackCount,jobs,reopened:true,saved:JSON.parse(readFileSync(savedPath,'utf8')).musicIdentification},null,2))
      }finally{db.close()}
      await close();return
    }
    if (process.env.TWILIGHT_GPUI_SCAN_CENTER === '1') {
      const shelfClick = id => require('./gpui-task-click.cjs')({
        state: read, click, native: (...args) => call(args), candidateWindow: window
      })(id)
      return await require('./gpui-task-scan.cjs')({
        output, profile, trackCount, read, until, capture, close, launch,
        click: id => id.startsWith('tc-') ? shelfClick(id.slice(3)) : click(id)
      })
    }
    if (checkControls) {
      await click('settings-scan-pause')
      await until(() => read()?.scan?.state === 'paused', 'paused scan')
      capture('scan-paused')
      await click('settings-scan-resume')
    }
    await until(() => read()?.scan?.state === 'completed' && read()?.libraryCount === trackCount, 'persisted complete library', 120000)
    const completed = read()
    assert.equal(completed.scan.progress.checkedFiles, trackCount + 1)
    assert.equal(completed.scan.progress.failedFiles, 1)
    assert.equal(completed.scan.progress.persistedTracks, trackCount)
    capture('scan-completed')
    if (checkControls) {
      await click('settings-scan-library')
      await click('settings-scan-pause')
      await until(() => read()?.scan?.state === 'paused', 'paused retry')
      await click('settings-scan-cancel')
      await until(() => read()?.scan?.state === 'cancelled', 'cancelled retry')
      assert.equal(read().libraryCount, trackCount)
      capture('scan-cancelled')
    }
    if (checkMaintenance) {
      assert.equal(read().genres.find(g => g.name === 'Rock|Jazz')?.track_count, Math.ceil(trackCount / 2))
      await click('settings-genre-separators')
      call(['--key', window.hwnd, window.pid, 'end'])
      for (let i = 0; i < 6; i++) { call(['--key', window.hwnd, window.pid, 'backspace']); await sleep(50) }
      call(['--text', window.hwnd, window.pid, '|+'])
      assert.equal(read().genreSeparators, ',，;；、/', 'draft must not mutate persisted settings')
      capture('genre-draft')
      call(['--key', window.hwnd, window.pid, 'enter'])
      await until(() => read()?.genreSeparators === '|+', 'committed genre separators')
      await until(() => read()?.genres.find(g => g.name === 'Rock/Jazz')?.track_count === Math.floor(trackCount / 2), 'effective genre regrouping')
      capture('genre-committed')
      // Blur commits Chinese punctuation; Escape restores the saved draft.
      call(['--text', window.hwnd, window.pid, '，'])
      clickAt(700, 380)
      await until(() => read()?.genreSeparators === '|+，', 'Unicode value committed on blur')
      await click('settings-genre-separators')
      call(['--key', window.hwnd, window.pid, 'end'])
      call(['--key', window.hwnd, window.pid, 'a'])
      call(['--key', window.hwnd, window.pid, 'space'])
      call(['--key', window.hwnd, window.pid, 'enter'])
      await until(() => read()?.genreSeparators === '|+，a ', 'native keyboard translation')
      await click('settings-genre-separators')
      call(['--key', window.hwnd, window.pid, 'end'])
      call(['--key', window.hwnd, window.pid, 'backspace'])
      await sleep(100)
      call(['--key', window.hwnd, window.pid, 'backspace'])
      call(['--key', window.hwnd, window.pid, 'enter'])
      await until(() => read()?.genreSeparators === '|+，', 'restore after keyboard test')
      await click('settings-genre-separators')
      call(['--text', window.hwnd, window.pid, '!'])
      call(['--key', window.hwnd, window.pid, 'escape'])
      await sleep(100)
      assert.equal(read().genreSeparators, '|+，')
      await click('settings-genre-separators')
      call(['--key', window.hwnd, window.pid, 'end'])
      call(['--key', window.hwnd, window.pid, 'backspace'])
      call(['--key', window.hwnd, window.pid, 'enter'])
      await until(() => read()?.genreSeparators === '|+', 'restore custom separators')

      await click('tb-settings')
      await until(() => read()?.tool === null, 'close settings')
      if (!read()?.menuOpen) { await click('tb-menu'); await sleep(350) }
      capture('genre-navigation')
      await click('nav-child-genres')
      await until(() => read()?.page === 'genres', 'genre navigation')
      capture('genre-browse')
      assert.equal(read().genres.length, 3, 'no fabricated genre cards')
      await click('genre-card-Rock')
      await until(() => read()?.activeGenre === 'Rock' && read()?.libraryCount === Math.ceil(trackCount / 2), 'exact genre track list')
      capture('genre-tracks')
      await click('genre-back')
      await until(() => read()?.activeGenre === null, 'return to genre browse')
      await click('tb-settings')
      await until(() => read()?.tool === 'Settings', 'reopen settings')
      await click('settings-reset-library')
      const cancelled = await dialog()
      call([cancelled.hwnd, cancelled.pid, cancelled.width, cancelled.height, join(output, 'reset-confirmation.png')])
      await respond(cancelled, '取消')
      assert.equal(read().libraryCount, trackCount)
      await click('settings-reset-library')
      await respond(await dialog(), '重置库')
      await until(() => read()?.libraryCount === 0 && read()?.resetMessage && !read()?.resetPending, 'committed library reset')
      const reset = read()
      capture('reset-completed')
      assert(existsSync(join(music, 'song-000000.wav')))
      await close(); await launch('reset-restart')
      await until(() => read()?.libraryCount === 0 && read()?.genreSeparators === '|+', 'reset and settings persisted')
      const resetRestart = read()
      capture('reset-restart-empty')
      if (read()?.settingsSection !== 'library' || read()?.tool !== 'Settings') clickAt(595, 439)
      await until(() => read()?.settingsSection === 'library' && read()?.tool === 'Settings', 'settings after reset')
      await click('settings-scan-toggle'); await click('settings-scan-library')
      await until(() => read()?.scan?.state === 'completed' && read()?.libraryCount === trackCount, 'explicit rescan restores media', 120000)
      capture('reset-reimported')
      maintenance = { reset, resetRestart, reimported: read() }
    }
    await click('settings-watch-library')
    await until(() => read()?.watchLibrary, 'watcher enabled')
    wav(join(music, 'watcher-added.wav'))
    await until(() => read()?.libraryCount === trackCount + 1 && read()?.scan?.fromWatcher, 'watcher database refresh', 120000)
    capture('watcher-completed')
    const beforeRestart = read()
    await click('settings-scan-toggle')
    await until(() => !read()?.diagnosticsOpen, 'close scan disclosure')
    await click('music-metadata-toggle')
    await until(() => read()?.metadataOpen, 'metadata disclosure')
    await click('settings-workspace-b-metadataHistory')
    await until(() => JSON.parse(readFileSync(join(profile, 'data/settings.json'), 'utf8')).musicIdentification?.history === true, 'persisted metadata preference')
    capture('metadata-settings')
    await close()
    await launch('restart')
    await until(() => read()?.libraryCount === trackCount + 1 && read()?.watchLibrary, 'persisted library after restart')
    capture('restart-library')
    const afterRestart = read()
    assert.equal(JSON.parse(readFileSync(join(profile, 'data/settings.json'), 'utf8')).musicIdentification.history, true)
    await close()
    writeFileSync(join(output, 'result.json'), JSON.stringify({ passed: true, executable: resolve(executable),
      window, completed, beforeRestart, afterRestart, maintenance }, null, 2))
    console.log(JSON.stringify({ output, passed: true, scannedTracks: trackCount, afterWatcherAndRestart: trackCount + 1, checkControls, checkMaintenance }, null, 2))
  } finally {
    if (child && child.exitCode === null) { try { call(['--close', window.hwnd, child.pid]); await sleep(500) } catch {} }
    if (child && child.exitCode === null) child.kill()
  }
}
main().catch(error => { console.error(error); process.exitCode = 1 })
