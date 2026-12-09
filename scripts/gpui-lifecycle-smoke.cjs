'use strict'
const { spawn, execFileSync } = require('node:child_process')
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const root = path.resolve(__dirname, '..'),
  output = path.resolve(process.argv[2] || path.join(root, '.cache/lifecycle', String(Date.now())))
assert(!fs.existsSync(output))
fs.mkdirSync(path.join(output, 'profile/data'), { recursive: true })
const profile = path.join(output, 'profile'),
  music = path.join(output, 'music')
fs.mkdirSync(music)
function wav(file, seconds) {
  const data = Buffer.alloc(44 + seconds * 44100 * 4)
  data.write('RIFF')
  data.writeUInt32LE(data.length - 8, 4)
  data.write('WAVEfmt ', 8)
  data.writeUInt32LE(16, 16)
  data.writeUInt16LE(1, 20)
  data.writeUInt16LE(2, 22)
  data.writeUInt32LE(44100, 24)
  data.writeUInt32LE(176400, 28)
  data.writeUInt16LE(4, 32)
  data.writeUInt16LE(16, 34)
  data.write('data', 36)
  data.writeUInt32LE(data.length - 44, 40)
  fs.writeFileSync(file, data)
}
for (let i = 0; i < 3; i++) wav(path.join(music, `background-${i}.wav`), 40)
const settings = path.join(profile, 'data/settings.json')
fs.writeFileSync(
  settings,
  JSON.stringify({
    language: 'zh-CN',
    theme: 'dark',
    homePageMode: 'local',
    startupHomePage: 'local',
    musicIdentification: { newImports: false, history: false, setup: 'declined' },
    libraryFolders: [music],
    watchLibrary: false,
    windowTransparency: false,
    smtcEnabled: process.env.TWILIGHT_GPUI_SMOKE_SMTC === '1',
    closeWindowBehavior: 'quit',
    launchAtLogin: false,
    onboardingCompleted: true,
    playbackResumeMode: 'trackAndPosition'
  })
)
const helper = path.join(root, 'target/debug/examples/capture_client.exe'),
  exe =
    process.env.TWILIGHT_GPUI_EXECUTABLE || path.join(root, 'target/debug/twilight-echo-gpui.exe')
const env = {
  ...process.env,
  TWILIGHT_GPUI_PROFILE: profile,
  TWILIGHT_GPUI_AUDIT_STATE: path.join(profile, 'audit.json')
}
const call = (args) =>
  execFileSync(helper, args.map(String), { encoding: 'utf8', windowsHide: true, timeout: 15000 })
const lastRead = new Map()
const read = (file) => {
  try {
    const parsed = JSON.parse(fs.readFileSync(path.join(profile, file), 'utf8'))
    lastRead.set(file, parsed)
    return parsed
  } catch {
    return lastRead.get(file) ?? null
  }
}
const ui = () => read('audit.json'),
  session = () => read('audit.session.json'),
  sleep = (ms) => new Promise((r) => setTimeout(r, ms))
let child, win
async function until(fn, label, ms = 30000) {
  const end = Date.now() + ms
  while (Date.now() < end) {
    const v = fn()
    if (v) return v
    if (child?.exitCode !== null && child?.exitCode !== undefined)
      throw Error('Application exited: ' + child.exitCode)
    await sleep(70)
  }
  throw Error('Timed out ' + label + ' ' + JSON.stringify({ session: session(), ui: ui() }))
}
const windows = () => JSON.parse(call(['--list', child.pid]))
const scaleOf = (w) => (w?.dpi > 0 ? w.dpi / 96 : 1.5)
const scale = () => scaleOf(win)
async function attach(name, prepare = false) {
  win = await until(
    () => windows().find((w) => w.visible && w.width > 500 && w.title === 'Twilight Echo'),
    name
  )
  if (prepare) call([win.hwnd, win.pid, Math.round(1200 * scale()), Math.round(800 * scale()), path.join(output, name + '.png'), '--prepare'])
  await until(() => ui()?.pid === child.pid, 'audit')
}
async function launch(name, prepare = false) {
  const log = fs.openSync(path.join(output, name + '.log'), 'w')
  child = spawn(exe, [], { cwd: root, env, windowsHide: false, stdio: ['ignore', log, log] })
  fs.closeSync(log)
  await attach(name, prepare)
  await until(() => session()?.pid === child.pid && session()?.ready, 'runtime ready')
}
function capture(name) {
  call([win.hwnd, win.pid, Math.round(1200 * scale()), Math.round(800 * scale()), path.join(output, name + '.png')])
}
function point(id) {
  const a = ui()?.elements?.[id]?.find((r) => r[2] > 0 && r[3] > 0)
  return a && { x: a[0] + a[2] / 2, y: a[1] + a[3] / 2 }
}
function clickAt(x, y) {
  call(['--click', win.hwnd, win.pid, Math.round(x * scale()), Math.round(y * scale())])
}
async function click(id) {
    if (id.startsWith('nav-child-')) {
      const page = ui()?.navigationPages?.find(page => page.id === id.slice('nav-child-'.length))
      if (page?.group_id && !ui()?.expandedGroups?.includes(page.group_id)) await click('nav-group-' + page.group_id)
    }

  let p = await until(() => point(id), 'element ' + id)
  for (let n = 0; (p.y > 775 || (!id.startsWith('tb-') && p.y < 44)) && n < 12; n++) {
    call(['--scroll', win.hwnd, win.pid, Math.round(p.x * scale()), Math.round(567 * scale()), p.y > 775 ? -240 : 240])
    await sleep(150)
    p = await until(() => point(id), id)
  }
  assert(p.y >= 0 && p.y < 800, id + ' outside window ' + JSON.stringify(p))
  clickAt(p.x, p.y)
  await sleep(180)
}
async function main() {
  try {
    await launch('launch', true)
    clickAt(595, 439)
    await until(() => ui()?.settingsSection === 'library', 'library settings')
    await click('settings-scan-toggle')
    await click('settings-scan-library')
    await until(() => ui()?.libraryCount === 3 && ui()?.scan?.state === 'completed', 'scan')
    await click('tb-settings')
    await sleep(200)
    capture('library-before-play')
    await click('tb-menu')
    await click('nav-child-allSongs')
    await sleep(200)
    capture('all-songs')
    clickAt(310, 127)
    await until(
      () => session()?.transport === 'Playing' && session()?.position > 0.5,
      'native playback'
    )
    const playing = session()
    capture('playing')
    call(['--thumbbar', win.hwnd, child.pid, 'play-pause'])
    await until(() => session()?.transport === 'Paused', 'taskbar pause')
    call(['--thumbbar', win.hwnd, child.pid, 'play-pause'])
    await until(() => session()?.transport === 'Playing', 'taskbar resume')
    call(['--thumbbar', win.hwnd, child.pid, 'favorite'])
    await until(() => session()?.favorite === true, 'taskbar favorite persistence')
    const tray = windows().find((w) => w.title === 'Twilight Echo Tray')
    assert(tray)
    call(['--tray-event', tray.hwnd, child.pid, 'click'])
    const flyout = await until(
      () => windows().find((w) => w.visible && w.title === 'Twilight Echo Tray Player'),
      'tray flyout'
    )
    call([
      flyout.hwnd,
      child.pid,
      flyout.width,
      flyout.height,
      path.join(output, 'tray-player.png')
    ])
    call(['--key', flyout.hwnd, child.pid, 'escape'])
    await until(() => !windows().some((w) => w.hwnd === flyout.hwnd && w.visible), 'flyout escape')

    await click('tb-settings')
    await click('settings-nav-library')
    if (!ui()?.diagnosticsOpen) await click('settings-scan-toggle')
    await click('settings-watch-library')
    await until(() => ui()?.watchLibrary, 'watch on')
    await click('settings-nav-system')
    await until(() => ui()?.settingsSection === 'system', 'system section')
    capture('afterglow-settings')
    await click('settings-enter-afterglow')
    await until(() => session()?.phase === 'active' && !session()?.mainHwnd, 'unloaded')
    const unloaded = session()
    wav(path.join(music, 'headless-added.wav'), 1)
    await until(
      () => session()?.scan?.fromWatcher && session()?.scan?.state === 'completed',
      'watcher while unloaded'
    )
    assert(
      !windows().some((w) => String(w.hwnd) === String(win.hwnd)),
      'old main HWND still exists'
    )
    await sleep(1600)
    const background = session()
    assert.equal(background.runtimeIdentity, playing.runtimeIdentity)
    assert.equal(background.queueId, playing.queueId)
    assert(background.position > unloaded.position + 0.8)
    if (process.env.TWILIGHT_GPUI_SMOKE_SMTC === '1') {
      assert(background.smtc.active, 'SMTC bound to anchor')
    } else {
      call(['--hotkey', background.anchorHwnd, child.pid, 'MediaPlayPause'])
      await until(() => session()?.transport === 'Paused', 'headless media pause')
      call(['--hotkey', background.anchorHwnd, child.pid, 'MediaPlayPause'])
      await until(() => session()?.transport === 'Playing', 'headless media resume')
    }
    call(['--hotkey', background.anchorHwnd, child.pid, background.restoreAccelerator])
    await until(() => session()?.phase === 'inactive' && session()?.mainHwnd, 'hotkey restored')
    await attach('restored')
    const restored = session()
    await until(() => ui()?.libraryCount === 4, 'headless scan reflected after restore')
    assert.equal(restored.runtimeIdentity, playing.runtimeIdentity)
    assert.equal(restored.queueId, playing.queueId)
    assert(restored.position >= background.position - 0.1)
    capture('restored')
    if (process.env.TWILIGHT_GPUI_SMOKE_SMTC === '1')
      assert(restored.smtc.active, 'SMTC rebound to main')
    await click('settings-nav-general')
    await click('settings-close-behavior-trigger')
    await click('settings-close-behavior-opt-0')
    await until(() => ui()?.windowLifecycle?.close_behavior === 'tray', 'tray saved')
    await click('settings-nav-system')
    await click('settings-afterglow-auto-trigger')
    await click('settings-afterglow-auto-opt-1')
    await until(() => ui()?.windowLifecycle?.auto_entry === 'minimize', 'auto minimize saved')
    call(['--window-state', win.hwnd, child.pid, 'minimize'])
    await until(() => session()?.phase === 'active' && !session()?.mainHwnd, 'minimize unload')
    const minimized = session()
    assert.equal(minimized.runtimeIdentity, playing.runtimeIdentity)
    assert(minimized.anchorHwnd)
    call(['--window-state', minimized.anchorHwnd, child.pid, 'restore'])
    await until(
      () => session()?.phase === 'inactive' && session()?.mainHwnd,
      'anchor taskbar restore'
    )
    await attach('minimize-restored')
    capture('minimize-restored')
    await click('settings-afterglow-auto-trigger')
    await click('settings-afterglow-auto-opt-2')
    await until(() => ui()?.windowLifecycle?.auto_entry === 'hide', 'auto hide saved')
    call(['--close', win.hwnd, child.pid])
    await until(() => session()?.phase === 'active' && !session()?.mainHwnd, 'close to afterglow')
    const autoHidden = session()
    call(['--hotkey', autoHidden.anchorHwnd, child.pid, autoHidden.restoreAccelerator])
    await until(() => session()?.phase === 'inactive' && session()?.mainHwnd, 'restore auto')
    await attach('auto-restored')
    await click('settings-nav-general')
    await click('settings-close-behavior-trigger')
    await click('settings-close-behavior-opt-1')
    await until(() => ui()?.windowLifecycle?.close_behavior === 'miniPlayer', 'mini saved')
    call(['--close', win.hwnd, child.pid])
    await until(() => windows().some((w) => w.visible && /mini/i.test(w.title)), 'mini window')
    await until(
      () => session()?.hiddenUnloaded === true && !session()?.mainHwnd,
      'hidden main released',
      40000
    )
    const hiddenUnloaded = session()
    const companionWindows = windows()
    assert.equal(hiddenUnloaded.phase, 'inactive')
    assert.equal(hiddenUnloaded.runtimeIdentity, playing.runtimeIdentity)
    assert.equal(hiddenUnloaded.queueId, playing.queueId)
    const mini = companionWindows.find((w) => w.visible && w.title === 'Twilight Echo Mini Player')
    assert(mini, 'mini survives')
    const miniScale = scaleOf(mini)
    call([mini.hwnd, mini.pid, mini.width, mini.height, path.join(output, 'mini-background.png')])
    const miniPlay = await until(() => session()?.miniElements?.['mp-play']?.[0], 'mini play element')
    const miniCenter = (rect) => [
      Math.round((rect[0] + rect[2] / 2) * miniScale),
      Math.round((rect[1] + rect[3] / 2) * miniScale)
    ]
    const beforePause = session()
    call(['--click', mini.hwnd, mini.pid, ...miniCenter(miniPlay)])
    await until(() => session()?.transport === 'Paused', 'retained mini pause')
    await sleep(600)
    assert(Math.abs(session().position - beforePause.position) < 1.5)
    call(['--click', mini.hwnd, mini.pid, ...miniCenter(miniPlay)])
    await until(() => session()?.transport === 'Playing', 'retained mini resume')
    call(['--hover', mini.hwnd, mini.pid, Math.round((mini.width / 2)), Math.round((mini.height / 2))])
    const miniReturn = await until(
      () => session()?.miniElements?.['mp-return-main']?.[0],
      'mini return element'
    )
    call(['--click', mini.hwnd, mini.pid, ...miniCenter(miniReturn)])
    await until(() => session()?.mainHwnd && !session()?.hiddenUnloaded, 'mini restore')
    await attach('mini-restored')
    capture('mini-restored')
    const miniRestored = session()
    assert.equal(miniRestored.runtimeIdentity, playing.runtimeIdentity)
    assert.equal(miniRestored.queueId, playing.queueId)
    await click('settings-close-behavior-trigger')
    await click('settings-close-behavior-opt-2')
    await until(() => ui()?.windowLifecycle?.close_behavior === 'quit', 'quit saved')
    call(['--close', win.hwnd, child.pid])
    await until(() => child.exitCode !== null, 'normal quit', 15000)
    assert.equal(child.exitCode, 0)
    const saved = JSON.parse(
      fs.readFileSync(path.join(profile, 'data/playback-session.json'), 'utf8')
    )
    await launch('restart')
    await until(
      () => session()?.queueId === playing.queueId && session()?.transport === 'Paused',
      'persisted paused session'
    )
    const restarted = session()
    assert(Math.abs(restarted.position - saved.position) < 0.5)
    capture('restart')
    assert.equal(ui()?.windowLifecycle?.close_behavior, 'quit')
    assert.equal(ui()?.windowLifecycle?.auto_entry, 'hide')
    // A real write failure must leave the application and transport available for retry.
    const blocker = path.join(profile, 'data/settings.json.tmp')
    fs.mkdirSync(blocker)
    call(['--close', win.hwnd, child.pid])
    await until(
      () => session()?.error?.includes('退出保存失败') && !session()?.quitting,
      'failed quit remains usable'
    )
    const rejectedQuit = session()
    fs.rmdirSync(blocker)
    call(['--close', win.hwnd, child.pid])
    await until(() => child.exitCode !== null, 'quit retry', 15000)
    assert.equal(child.exitCode, 0)
    fs.writeFileSync(
      path.join(output, 'result.json'),
      JSON.stringify(
        {
          passed: true,
          executable: exe,
          playing,
          unloaded,
          background,
          restored,
          autoHidden,
          minimized,
          hiddenUnloaded,
          companionWindows,
          miniRestored,
          saved,
          restarted,
          rejectedQuit
        },
        null,
        2
      )
    )
    console.log(
      JSON.stringify({
        output,
        passed: true,
        restoredRuntimeIdentity: restored.runtimeIdentity,
        queue: playing.queueId,
        headlessScan: restored.scan
      })
    )
  } catch (e) {
    fs.writeFileSync(
      path.join(output, 'failure.json'),
      JSON.stringify({ error: String(e), session: session(), ui: ui() }, null, 2)
    )
    if (child && child.exitCode === null) child.kill()
    throw e
  }
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
