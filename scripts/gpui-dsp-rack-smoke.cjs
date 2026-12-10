'use strict'
// Exercise a real rack against a disposable profile. A blocked settings destination injects a
// save failure after the engine ACK; the live service must roll back and leave the draft retryable.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { spawn, execFileSync } = require('node:child_process')
const root = path.resolve(__dirname, '..')
const output = path.resolve(
  process.argv[2] || path.join(root, '.cache/dsp-rack', String(Date.now()))
)
assert(!fs.existsSync(output), 'Choose a fresh evidence directory')
const profile = path.join(output, 'profile'),
  data = path.join(profile, 'data'),
  settings = path.join(data, 'settings.json')
fs.mkdirSync(data, { recursive: true })
const graph = {
  version: 3,
  enabled: true,
  nodes: [
    {
      id: 'rack-stereo',
      type: 'stereoField',
      enabled: true,
      params: { width: 1.31, unexposed: 'keep-me' }
    },
    { id: 'rack-cross', type: 'crossfeed', enabled: true, params: { strength: 0.23 } },
    { id: 'rack-meter', type: 'meter', enabled: false, params: {} }
  ],
  outputStage: {
    targetSampleRateMode: 'fixed',
    targetSampleRate: 96000,
    headroomEnabled: true,
    headroomGainDb: -4.5,
    dither: 'tpdf'
  }
}
fs.writeFileSync(
  settings,
  JSON.stringify({
    language: 'zh-CN',
    theme: 'dark',
    startupHomePage: 'local',
    onboardingCompleted: true,
    libraryFolders: [],
    watchLibrary: false,
    smtcEnabled: false,
    launchAtLogin: false,
    closeWindowBehavior: 'quit',
    audioProcessing: { dspEnabled: true, directMode: false, fftResolution: 8192, gapless: false },
    dspRackGraph: graph
  })
)
const helper = path.join(root, 'target/debug/examples/capture_client.exe')
const exe =
  process.env.TWILIGHT_GPUI_EXECUTABLE || path.join(root, 'target/debug/twilight-echo-gpui.exe')
const audit = path.join(profile, 'audit.json')
const env = {
  ...process.env,
  TWILIGHT_CAPTURE_KEEP_POINTER: '1',
  TWILIGHT_GPUI_PROFILE: profile,
  TWILIGHT_GPUI_AUDIT_STATE: audit
}
const call = (...args) =>
  execFileSync(helper, args.map(String), {
    env,
    encoding: 'utf8',
    windowsHide: true,
    timeout: 15000
  })
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
let child, win, latest
function ui() {
  try {
    const model = JSON.parse(fs.readFileSync(audit, 'utf8'))
    if (model.pid === child.pid) latest = model
  } catch {}
  return latest
}
const m = () => ui()?.dspRack
async function wait(fn, label) {
  const end = Date.now() + 20000
  while (Date.now() < end) {
    const value = fn()
    if (value) return value
    if (child.exitCode !== null) throw Error('App exited: ' + child.exitCode)
    await sleep(100)
  }
  throw Error('Timed out: ' + label)
}
async function click(id) {
  // Logical state is published before prepaint updates the bounds of controls below a removed row.
  await sleep(180)
  const rect = await wait(
    () => ui()?.elements?.[id]?.find((v) => v[2] > 0 && v[3] > 0),
    'control ' + id
  )
  const scale = win.width / ui().width
  call(
    '--click',
    win.hwnd,
    child.pid,
    Math.round((rect[0] + rect[2] / 2) * scale),
    Math.round((rect[1] + rect[3] / 2) * scale)
  )
}
async function launch(name) {
  latest = null
  const log = fs.openSync(path.join(output, name + '.log'), 'w')
  child = spawn(exe, [], { cwd: root, env, windowsHide: false, stdio: ['ignore', log, log] })
  fs.closeSync(log)
  win = await wait(
    () =>
      JSON.parse(call('--list', child.pid)).find(
        (w) => w.visible && w.width > 600 && w.title === 'Twilight Echo'
      ),
    'window'
  )
  await wait(() => ui()?.elements?.['tb-dsp'], 'desktop ready')
  await wait(() => {
    try {
      const session = JSON.parse(fs.readFileSync(path.join(profile, 'audit.session.json'), 'utf8'))
      return session.pid === child.pid && session.ready
    } catch {
      return false
    }
  }, 'runtime ready')
  if (ui().tool !== 'Dsp') await click('tb-dsp')
  await wait(() => ui().tool === 'Dsp', 'DSP workspace')
  if (m().activeTab !== 'dspRack') await click('dsp-workspace-tab-rack')
  await wait(
    () => m()?.activeTab === 'dspRack' && m().ackRevision != null && m().nodes.length === 3,
    'real engine graph'
  )
}
async function close() {
  call('--close', win.hwnd, child.pid)
  await new Promise((resolve, reject) => {
    if (child.exitCode !== null) {
      resolve()
      return
    }
    const timer = setTimeout(() => reject(Error('Timed out quitting')), 15000)
    child.once('exit', () => {
      clearTimeout(timer)
      resolve()
    })
  })
}
async function main() {
  try {
    await launch('first')
    const rev = m().ackRevision
    await click('rack-toggle-1')
    await wait(() => m().dirty && !m().nodes[1].enabled, 'bypass draft')
    await click('rack-up-1')
    await wait(() => m().nodes[0].id === 'rack-cross', 'order draft')
    await click('rack-remove-2')
    await wait(() => m().nodes.length === 2, 'remove draft')
    await click('rack-add-trigger')
    await wait(() => m().openDropdown === 'rack-add', 'add menu')
    await click('rack-add-opt-0')
    await wait(() => m().nodes.length === 3 && m().nodes[2].kind === 'replayGain', 'add processor')
    assert.equal(m().ackRevision, rev)
    const held = path.join(data, 'held-settings.json')
    fs.renameSync(settings, held)
    fs.mkdirSync(settings)
    try {
      await click('rack-save')
      await wait(
        () => m().dirty && m().statusMessage.includes('保存 DSP 设置失败'),
        'failed save retains draft'
      )
      assert.equal(JSON.parse(fs.readFileSync(held)).dspRackGraph.nodes[0].id, 'rack-stereo')
    } finally {
      fs.rmdirSync(settings)
      fs.renameSync(held, settings)
    }
    await click('rack-save')
    await wait(() => !m().dirty && m().ackRevision > rev, 'retry ACK')
    const saved = JSON.parse(fs.readFileSync(settings))
    assert.deepEqual(
      saved.dspRackGraph.nodes.map((v) => v.id),
      ['rack-cross', 'rack-stereo', m().nodes[2].id]
    )
    assert.equal(saved.dspRackGraph.nodes[0].enabled, false)
    assert.equal(saved.dspRackGraph.nodes[2].enabled, false)
    assert.equal(saved.dspRackGraph.nodes[2].params.mode, 'track')
    assert.deepEqual(saved.dspRackGraph.nodes[1].params, graph.nodes[0].params)
    assert.equal(saved.dspRackGraph.outputStage.targetSampleRate, 96000)
    assert.equal(saved.dspRackGraph.outputStage.headroomGainDb, -4.5)
    assert.equal(saved.audioProcessing.fftResolution, 8192)
    await click('rack-remove-1')
    await wait(() => m().dirty && m().nodes.length === 2, 'second draft')
    await click('rack-revert')
    await wait(() => !m().dirty && m().nodes.length === 3, 'revert without write')
    await close()
    await launch('restart')
    assert.deepEqual(
      m().nodes.map((v) => v.id),
      saved.dspRackGraph.nodes.map((v) => v.id)
    )
    assert.equal(m().nodes[0].enabled, false)
    call(win.hwnd, child.pid, win.width, win.height, path.join(output, 'rack.png'))
    await close()
    fs.writeFileSync(
      path.join(output, 'result.json'),
      JSON.stringify(
        {
          passed: true,
          executable: exe,
          order: saved.dspRackGraph.nodes.map((v) => v.id),
          headroomDb: -4.5,
          failedSaveRetainedDraft: true,
          restoredAfterRestart: true
        },
        null,
        2
      )
    )
  } catch (error) {
    if (win && child?.exitCode === null)
      call(win.hwnd, child.pid, win.width, win.height, path.join(output, 'failed-window.png'))
    fs.writeFileSync(
      path.join(output, 'failure.json'),
      JSON.stringify({ error: String(error), pid: child?.pid, win, state: latest }, null, 2)
    )
    throw error
  } finally {
    if (child?.exitCode === null) child.kill()
  }
}
main().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
