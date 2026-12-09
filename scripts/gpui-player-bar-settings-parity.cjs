// The actual Settings route, durable preferences and live main bar must agree.
'use strict'
const { execFileSync } = require('node:child_process'),
  { join } = require('node:path'),
  { readFileSync, writeFileSync } = require('node:fs')
const assert = require('node:assert/strict')
const { evaluate } = require('./theme-visual-regression.cjs')
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
module.exports = async ({
  cdp,
  referenceProfile,
  referenceWindow,
  candidateWindow: win,
  nativeProfile,
  readCandidateState: state,
  capture,
  captureOne,
  until,
  output,
  env,
  restart
}) => {
  const js = (e) => evaluate(cdp, e)
  const rfile = join(referenceProfile, 'settings.json'),
    nfile = join(nativeProfile, 'data/settings.json')
  const read = (f) => JSON.parse(readFileSync(f, 'utf8')).playerBar || {}
  const cooked = (x) => ({
    mode: x.mode || 'standard',
    modeSource: x.modeSource || 'theme',
    visibility: x.visibility || 'visible',
    playingPageMode: x.playingPageMode || 'inherit',
    playingPageVisibility: x.playingPageVisibility || 'inherit',
    revealThresholdPx: x.revealThresholdPx ?? 120,
    hideDelayMs: x.hideDelayMs ?? 900,
    compactVisualizerEnabled: x.compactVisualizerEnabled !== false,
    ...(x.layout ? { layout: x.layout } : {})
  })
  const record = (tag, v) => writeFileSync(join(output, tag + '.json'), JSON.stringify(v, null, 2))
  const act = async (sel, i = 0, action = 'click', value) => {
    const e = 'document.querySelectorAll(' + JSON.stringify(sel) + ')[' + i + ']'
    await until(() => js('!!' + e), sel, 6000)
    await js(
      '(()=>{const e=' +
        e +
        ";e.scrollIntoView({block:'center',behavior:'instant'});if(e.disabled)throw Error('disabled '+e.outerHTML);" +
        (action === 'click'
          ? 'e.click()'
          : 'e.value=' +
            JSON.stringify(value) +
            ";e.dispatchEvent(new Event('" +
            action +
            "',{bubbles:true}))") +
        '})()'
    )
    await sleep(160)
  }
  const call = (...a) =>
    execFileSync(capture, a.map(String), {
      env,
      encoding: 'utf8',
      windowsHide: true,
      timeout: 10000
    })
  const box = async (id) =>
    await until(() => state()?.elements?.[id]?.find((r) => r[2] > 0 && r[3] > 0), id, 7000)
  async function hit(id, ratio = 0.5) {
    const scale = win.dpi / 96
    for (let i = 0; i < 35; i++) {
      const b = await box(id)
      let x = b[0] + ratio * b[2],
        y = b[1] + b[3] / 2
      const top = 84,
        bottom = win.height / scale - 66
      if (id.startsWith('bar-') && (y < top || y > bottom) && !id.includes('-opt-')) {
        call(
          '--scroll',
          win.hwnd,
          win.pid,
          Math.round(0.72 * win.width),
          Math.round(0.56 * win.height),
          y < top ? 360 : -360
        )
        await sleep(120)
        continue
      }
      if (x < 0 || y < 0 || x * scale >= win.width || y * scale >= win.height)
        throw Error(id + ' outside client ' + b)
      call('--client-click', win.hwnd, win.pid, Math.round(x * scale), Math.round(y * scale))
      await sleep(165)
      return
    }
    throw Error('scroll to ' + id)
  }
  const eq = async (label, check) => {
    await until(() => check(cooked(read(rfile)), cooked(read(nfile))), label, 8000)
  }
  const src = (id) => '#interface #setting-' + id
  await act('.settings-btn[aria-label="设置"]')
  await act('[data-settings-category="interface"]')
  await hit('tb-settings')
  await hit('settings-nav-interface')
  await until(() => state()?.settingsSection === 'interface', 'native interface')
  await box('bar-mode-standard')
  await sleep(180)
  captureOne(referenceWindow, 'electron-player-bar-settings')
  captureOne(win, 'gpui-player-bar-settings')
  assert(
    await js(
      "document.querySelector('#setting-player-bar-visibility button:nth-child(2)').disabled"
    )
  )
  await act(src('player-bar-mode') + ' button', 1)
  await hit('bar-mode-mini')
  await eq(
    'active main bar shape',
    (a, b) =>
      a.mode === 'mini' &&
      b.mode === a.mode &&
      b.modeSource === 'user' &&
      state().barRuntime.mode === 'mini'
  )
  await act(src('player-bar-visibility') + ' button', 1)
  await hit('bar-visibility-autoHide')
  await eq(
    'global auto hide',
    (a, b) => a.visibility === 'autoHide' && a.visibility === b.visibility
  )
  await act('#interface #player-bar-behavior-details > .settings-group-trigger')
  await hit('bar-behavior')
  await act(src('player-page-mode') + ' select', 0, 'change', 'compact')
  await hit('bar-page-mode')
  await hit('bar-page-mode-opt-3')
  await eq(
    'playing page independent shape',
    (a, b) => a.playingPageMode === 'compact' && a.playingPageMode === b.playingPageMode
  )
  await act(src('player-page-visibility') + ' select', 0, 'change', 'hidden')
  await hit('bar-page-visibility')
  await hit('bar-page-visibility-opt-3')
  await eq(
    'hidden only on playing page',
    (a, b) =>
      a.playingPageVisibility === 'hidden' && a.playingPageVisibility === b.playingPageVisibility
  )
  await hit('bar-slider-delay', 0.2)
  await until(() => {
    const n = cooked(read(nfile)).hideDelayMs
    return n !== 900 && n >= 850 && n <= 1200
  }, 'delay slider')
  await act(
    src('player-bar-delay') + ' input[type=range]',
    0,
    'input',
    cooked(read(nfile)).hideDelayMs
  )
  await hit('bar-slider-threshold', 0.67)
  await until(() => cooked(read(nfile)).revealThresholdPx > 230, 'threshold slider')
  await act(
    src('player-bar-threshold') + ' input[type=range]',
    0,
    'input',
    cooked(read(nfile)).revealThresholdPx
  )
  await act('#interface [aria-label="歌词页底部动态频谱"]')
  await hit('bar-spectrum')
  await eq(
    'spectrum and numbers',
    (a, b) =>
      !a.compactVisualizerEnabled &&
      !b.compactVisualizerEnabled &&
      a.hideDelayMs === b.hideDelayMs &&
      a.revealThresholdPx === b.revealThresholdPx
  )
  await act('#interface #player-bar-behavior-details > .settings-group-trigger')
  await hit('bar-behavior')
  await act('#interface #player-bar-layout-details > .settings-group-trigger')
  await hit('bar-layout')
  // Select the compact arrangement without changing the currently active mini bar.
  const lroot = '#interface #player-bar-layout-details'
  await act(lroot + ' .segmented-control button', 2)
  await hit('bar-edit-compact')
  await act(lroot + ' select[aria-label="往左侧添加按钮"]', 0, 'change', 'volume')
  await hit('bar-left-add') // first option is the placeholder; the remainder are source order
  const before = read(rfile).layout.compact.left.filter((v) => v !== 'volume')
  const all = [
    'cover',
    'trackInfo',
    'transport',
    'playPause',
    'time',
    'favorite',
    'playMode',
    'volume',
    'queue',
    'hifi',
    'equalizer',
    'desktopLyrics',
    'miniPlayer',
    'exitPlayingPage'
  ]
  await hit('bar-left-add-opt-' + (all.filter((v) => !before.includes(v)).indexOf('volume') + 1))
  await eq(
    'moved volume between regions',
    (a, b) =>
      a.mode === 'mini' &&
      b.mode === 'mini' &&
      b.layout?.compact.left.at(-1) === 'volume' &&
      !b.layout.compact.right.includes('volume')
  )
  await act(lroot + ' [aria-label="把音量往前移"]')
  await hit('bar-left-volume-up')
  await eq(
    'ordered compact left',
    (a, b) => JSON.stringify(a.layout.compact.left) === JSON.stringify(b.layout.compact.left)
  )
  await act(lroot + ' [aria-label="移除封面"]')
  await hit('bar-left-cover-remove')
  await eq(
    'removed cover',
    (a, b) => !a.layout.compact.left.includes('cover') && !b.layout.compact.left.includes('cover')
  )
  const custom = cooked(read(nfile))
  await act(lroot + ' button.preview-select')
  await hit('bar-layout-reset')
  await eq(
    'single shape reset',
    (a, b) => JSON.stringify(a.layout.compact) === JSON.stringify(b.layout.compact)
  )
  const result = {
    custom,
    source: cooked(read(rfile)),
    native: cooked(read(nfile)),
    barRuntime: state().barRuntime
  }
  record('player-bar-settings-paired', result)
  assert.deepEqual(result.source, result.native)
  if (restart) {
    const other = await restart()
    assert.notEqual(other.pid, win.pid)
    const runtime = await until(
      () =>
        state()?.barRuntime?.mode === 'mini' &&
        state()?.barRuntime?.visibility === 'autoHide' &&
        state().barRuntime,
      'read saved bar with a fresh process'
    )
    assert.deepEqual(cooked(read(nfile)), result.native)
    record('player-bar-restored', { pid: other.pid, bar: runtime })
  }
}
