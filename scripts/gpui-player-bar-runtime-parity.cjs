// Observe actual player/viewport positions at both sides of the configured reveal threshold.
const assert = require('node:assert/strict'),
  { execFileSync } = require('node:child_process'),
  { readFileSync, writeFileSync } = require('node:fs'),
  { join } = require('node:path')
const { evaluate } = require('./theme-visual-regression.cjs')
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
module.exports = async ({
  cdp,
  referenceWindow,
  candidateWindow,
  readCandidateState: state,
  nativeProfile,
  env,
  capture,
  captureOne,
  until,
  output
}) => {
  const res = {},
    trace = () =>
      writeFileSync(join(output, 'bar-runtime-receipt.json'), JSON.stringify(res, null, 2))
  const js = (e) => evaluate(cdp, e)
  const clickSrc = (s) => js('document.querySelector(' + JSON.stringify(s) + ')?.click()')
  const source = () =>
    js(
      "(()=>{const b=document.querySelector('.app-shell-player .player-bar-shell'),v=b?.querySelector('.player-bar');return b&&{mode:b.dataset.tePlaybarMode,hidden:b.dataset.tePlaybarHidden==='true',y:v?.getBoundingClientRect().y,height:v?.getBoundingClientRect().height,viewport:innerHeight,translate:getComputedStyle(v).transform,exitY:b.querySelector('[aria-label=退出播放页]')?.getBoundingClientRect().y,spectrum:!!b.querySelector('.compact-visualizer, .compact-player-visualizer, .player-bar-compact-visualizer')}})()"
    )
  const moveSrc = async (dist) => {
    const pos = await js('({x:innerWidth/2,y:innerHeight-' + dist + '})')
    await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: pos.x, y: pos.y })
  }
  const call = (...a) =>
    execFileSync(capture, a.map(String), {
      env,
      encoding: 'utf8',
      windowsHide: true,
      timeout: 10000
    })
  const win = JSON.parse(call('--list', candidateWindow.pid)).find(
    (w) => w.hwnd === candidateWindow.hwnd
  )
  const z = win.dpi / 96,
    bar = () => state()?.barRuntime
  const move = (dist) =>
    call('--hover', win.hwnd, win.pid, Math.round(win.width / 2), win.height - Math.round(dist * z))
  async function hit(id) {
    const b = await until(
      () => state()?.elements?.[id]?.find((b) => b[2] > 0 && b[3] > 0),
      id,
      7000
    )
    call(
      '--client-click',
      win.hwnd,
      win.pid,
      Math.round((b[0] + b[2] / 2) * z),
      Math.round((b[1] + b[3] / 2) * z)
    )
    await sleep(160)
  }
  await js("document.querySelector('dialog.metadata-setup[open] button')?.click()")
  await clickSrc('.hero-actions .transport-play')
  await until(
    () => js("!!document.querySelector('.player-bar .btn-play[aria-label=暂停]')"),
    'original started'
  )
  await clickSrc('.player-bar .btn-play[aria-label=暂停]')
  await clickSrc('.player-bar [title=打开播放页面]')
  await until(async () => (await source())?.mode === 'compact', 'original playing-page bar', 8000)
  await moveSrc(240)
  await until(async () => (await source()).hidden, 'source tucked')
  await moveSrc(130)
  await sleep(180)
  assert((await source()).hidden)
  await moveSrc(110)
  await until(async () => !(await source()).hidden, 'source reveal')
  await sleep(360)
  res.electron = { revealed: await source() }
  const playingScene = await js(
    `(()=>{const root=document.querySelector('.playing-music');const names=['.stage','.layout','.cover-column','.cover-frame','.cover-meta','.lyrics-column','.backdrop-cover-wrap','canvas'];return {single:!!root?.querySelector('.layout--single'),elements:names.map(selector=>{const e=root?.querySelector(selector);return {selector,rect:e?.getBoundingClientRect().toJSON(),display:e&&getComputedStyle(e).display,background:e&&getComputedStyle(e).backgroundColor}}),text:root?.innerText}})()`
  )
  writeFileSync(
    join(output, 'playing-layout-reference.json'),
    JSON.stringify(playingScene, null, 2)
  )
  captureOne(referenceWindow, 'electron-bar-page-revealed')
  await moveSrc(240)
  const t = Date.now()
  await until(async () => (await source()).hidden, 'source hide delay')
  res.electron.hideElapsedMs = Date.now() - t
  await sleep(350)
  res.electron.tucked = await source()
  trace()
  const { DatabaseSync } = require('node:sqlite')
  const db = new DatabaseSync(join(nativeProfile, 'data/twilight.sqlite'), { readOnly: true })
  const pending = db
    .prepare(
      "SELECT 1 FROM catalog_memberships m JOIN catalog_native_bindings b ON b.id=m.source_id JOIN catalog_entities e ON e.id=b.recording WHERE e.kind='recording' LIMIT 1"
    )
    .get()
  db.close()
  if (pending) await hit('consent-decline')
  await hit('home-hero-play')
  const engine = () =>
    JSON.parse(readFileSync(join(nativeProfile, 'audit-state.session.json'), 'utf8'))
  await until(() => engine().transport === 'Playing', 'native playing')
  await hit('pb-play-pause')
  await until(() => engine().transport === 'Paused', 'native paused')
  assert.equal(bar().spectrumLease, false)
  await hit('pb-cover')
  move(5)
  await until(
    () => bar()?.presentation?.mode === 'compact' && bar().revealed && !bar().spectrumLease,
    'compact skyline stays idle while paused',
    8000
  )
  await hit('pb-play-pause')
  await until(
    () => engine().transport === 'Playing' && bar().spectrumLease,
    'visible skyline samples during playback',
    8000
  )
  await hit('pb-play-pause')
  await until(
    () => engine().transport === 'Paused' && !bar().spectrumLease,
    'pausing releases the visible skyline tap',
    8000
  )
  move(240)
  await until(() => !bar().revealed, 'native tucked')
  move(130)
  await sleep(180)
  assert.equal(bar().revealed, false)
  move(110)
  await until(() => bar().revealed, 'native reveal')
  const exitY = () => state()?.elements?.['pb-exit-playing']?.[0]?.[1]
  await sleep(360)
  res.native = { revealed: bar(), exitShown: exitY() }
  captureOne(win, 'gpui-bar-page-revealed')
  move(240)
  const nt = Date.now()
  await until(() => !bar().revealed, 'native delayed hide')
  res.native.hideElapsedMs = Date.now() - nt
  await sleep(360)
  res.native.tucked = bar()
  res.native.exitTucked = exitY() ?? null
  trace()
  assert(
    Math.abs(res.electron.tucked.y - res.electron.revealed.y - 78) < 2,
    'original compact controls moved 78 DIP'
  )
  if (res.native.exitTucked !== null) {
    assert(
      Math.abs(res.native.exitTucked - res.native.exitShown - 78) < 3,
      'native compact controls moved 78 DIP'
    )
  } else {
    assert(
      !state()?.elements?.['pb-exit-playing']?.length,
      'native compact controls clipped below viewport'
    )
  }
  for (const n of [res.electron.hideElapsedMs, res.native.hideElapsedMs])
    assert(n >= 250 && n < 1900, 'configured 500 ms hide delay: ' + n)
  move(5)
  await until(
    () => bar().revealed && exitY() != null && exitY() < win.height / z - 18,
    'native exit control'
  )
  await hit('pb-exit-playing')
  await until(
    () => bar().presentation.mode === 'standard' && !bar().spectrumLease,
    'back to regular page, analysis lease released'
  )
  res.native.returned = bar()
  trace()
}
