// Both warnings act only on this run's isolated music library and cache.
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict'),
  { execFileSync } = require('node:child_process')
module.exports = async function ({
  cdp,
  ref,
  nw,
  referenceWindow,
  hit,
  click,
  ui,
  until,
  env,
  capture,
  captureOne,
  nativeProfile,
  output,
  record
}) {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms)),
    root = path.join(nativeProfile, 'data'),
    source = path.join(output, 'electron-profile')
  const native = (id) => 'settings-target-' + id
  const call = (...args) =>
    execFileSync(capture, args.map(String), {
      env,
      encoding: 'utf8',
      windowsHide: true,
      timeout: 10000
    })
  async function expose(id) {
    const z = nw.dpi / 96
    for (let i = 0; i < 28; i++) {
      const b = await until(() => ui()?.elements?.[id]?.[0], id, 3500),
        cy = b[1] + b[3] / 2
      if (cy > 78 && cy < nw.height / z - 65) {
        return
      }
      call(
        '--scroll',
        nw.hwnd,
        nw.pid,
        Math.round(nw.width * 0.74),
        Math.round(nw.height * 0.58),
        cy < 78 ? 360 : -360
      )
      await sleep(120)
    }
    throw Error('Scroll to ' + id)
  }
  const press = async (id, ratio = 0.5) => {
    await expose(id)
    await hit(id, ratio)
  }
  const saved = (dir) =>
    JSON.parse(fs.readFileSync(path.join(dir, 'settings.json'), 'utf8')).autoAnalyzeBpm
  const toggle = async (value) => {
    await until(() => ui()?.settingsSection === 'playback', 'native playback settings')
    if (!ui()?.elements?.[native('bpm-analysis')]) await press(native('playback-transitions'))
    await press(native('bpm-analysis'), 0.96)
    if (
      await ref(
        "document.querySelector('#playback-transitions button.settings-group-trigger').getAttribute('aria-expanded')==='false'"
      )
    )
      await click('#playback-transitions .settings-group-trigger')
    await click('#setting-bpm-analysis [aria-label="BPM 自动分析"]')
    await until(
      () => saved(root) === value && saved(source) === value,
      'saved auto-analysis preference ' + value
    )
  }
  const cache = (dir) => path.join(dir, 'bpm-analysis-cache.json')
  const sizes = () =>
    [source, root].map((dir) => (fs.existsSync(cache(dir)) ? fs.statSync(cache(dir)).size : 0))
  const records = () => {
    const { DatabaseSync } = require('node:sqlite')
    return [
      [
        path.join(source, 'music-library.sqlite'),
        "SELECT json_extract(payload,'$.bpmAnalysis.bpm') AS bpm FROM tracks WHERE title='Night Bloom'"
      ],
      [
        path.join(root, 'twilight.sqlite'),
        "SELECT json_extract(source_payload_json,'$.bpmAnalysis.bpm') AS bpm FROM track_ext e JOIN tracks t ON t.id=e.track_id WHERE t.title='Night Bloom'"
      ]
    ].map(([p, q]) => {
      const db = new DatabaseSync(p, { readOnly: true })
      try {
        return db.prepare(q).get()?.bpm ?? null
      } finally {
        db.close()
      }
    })
  }
  await click('.settings-btn[aria-label="设置"]')
  await hit('tb-settings')
  await click('[data-settings-category="playback"]')
  await hit('settings-nav-playback')
  await toggle(false)
  if (process.env.TWILIGHT_GPUI_VIS_INPUT_ONLY !== '1') {
    await ref("document.querySelector('#setting-bpm-analysis').scrollIntoView({block:'center'})")
    captureOne(referenceWindow, 'electron-bpm-pref')
    captureOne(nw, 'gpui-bpm-pref')
  }
  await click('[data-settings-category="storage"]')
  await hit('settings-nav-storage')
  await until(() => ui()?.settingsSection === 'storage', 'native storage settings')
  await press(native('cache-details'))
  if (
    await ref(
      "document.querySelector('#cache-details button.settings-group-trigger').getAttribute('aria-expanded')==='false'"
    )
  )
    await click('#cache-details .settings-group-trigger')
  const before = sizes()
  assert(before.every((v) => v > 0))
  const bpm = records()
  assert.equal(bpm[0], bpm[1])
  assert(bpm[0] > 0)
  async function referenceConfirm(accept) {
    await cdp.send('Page.enable')
    let resolveDialog
    const seen = new Promise((r) => (resolveDialog = r))
    const listener = (e) => {
      const msg = JSON.parse(String(e.data))
      if (msg.method === 'Page.javascriptDialogOpening') resolveDialog(msg.params)
    }
    cdp.socket.addEventListener('message', listener)
    try {
      const pressed = ref("document.querySelector('#setting-cache-bpm button').click()")
      const event = await Promise.race([
        seen,
        sleep(5000).then(() => {
          throw Error('source confirmation did not open')
        })
      ])
      assert.equal(event.type, 'confirm')
      assert(event.message.includes('确认清理 BPM 分析缓存'))
      await cdp.send('Page.handleJavaScriptDialog', { accept })
      await pressed
    } finally {
      cdp.socket.removeEventListener('message', listener)
    }
  }
  async function nativeConfirm(accept) {
    await press(native('bpm-clear-button'))
    const prompt = await until(
      () =>
        JSON.parse(call('--list', nw.pid)).find(
          (w) => w.visible && w.hwnd !== nw.hwnd && w.title === 'Warning'
        ),
      'BPM cache confirmation'
    )
    const children = JSON.parse(call('--children', prompt.hwnd, prompt.pid))
    const button = children.find((b) => b.text === (accept ? '清理' : '取消'))
    assert(button, 'confirmation response button')
    call('--click', button.hwnd, prompt.pid, 10, 10)
    await until(
      () => !JSON.parse(call('--list', nw.pid)).some((w) => w.hwnd === prompt.hwnd),
      'dismiss confirmation'
    )
  }
  await referenceConfirm(false)
  await nativeConfirm(false)
  assert.deepEqual(sizes(), before)
  assert.deepEqual(records(), bpm)
  if (process.env.TWILIGHT_GPUI_VIS_INPUT_ONLY !== '1') {
    await ref("document.querySelector('#setting-cache-bpm').scrollIntoView({block:'center'})")
    captureOne(referenceWindow, 'electron-bpm-cache')
    captureOne(nw, 'gpui-bpm-cache')
  }
  await referenceConfirm(true)
  await nativeConfirm(true)
  await until(
    () => sizes().every((v) => v === 0) && records().every((v) => v === null),
    'confirmed clear removes both persisted analyses',
    6500
  )
  record('settings-cache', {
    before,
    bpm,
    afterCancel: before,
    after: sizes(),
    cleared: records(),
    auto: [saved(source), saved(root)]
  })
}
