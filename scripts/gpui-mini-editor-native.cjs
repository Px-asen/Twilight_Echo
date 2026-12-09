'use strict'
const { execFileSync } = require('node:child_process'),
  { readFileSync, writeFileSync, existsSync } = require('node:fs'),
  { join } = require('node:path')
const assert = require('node:assert/strict')
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
module.exports = async (ctx, mini) => {
  const { capture, env, until, readCandidateState: state, nativeProfile, output } = ctx
  const call = (...a) =>
    execFileSync(capture, a.map(String), {
      env,
      windowsHide: true,
      encoding: 'utf8',
      timeout: 15000
    })
  const current = () =>
    JSON.parse(call('--list', mini.pid)).find((w) => w.hwnd === mini.hwnd && w.visible)
  const saved = () =>
    JSON.parse(readFileSync(join(nativeProfile, 'data/settings.json'), 'utf8')).miniPlayer
  const profile = () => saved().profiles[saved().activeStyleId]
  const before = saved(),
    scenes = []
  const expect = async (x, y) =>
    await until(
      () => {
        const w = current()
        return (
          w &&
          Math.abs(w.width - (x * w.dpi) / 96) <= 1 &&
          Math.abs(w.height - (y * w.dpi) / 96) <= 1 &&
          w
        )
      },
      'native editor client ' + x + '×' + y
    )
  const snap = async (name) => {
    await sleep(360)
    const w = current()
    call(w.hwnd, w.pid, w.width, w.height, join(output, 'gpui-editor-' + name + '.png'))
    scenes.push(name)
  }
  async function hit(id, ratio = 0.5) {
    const body = /^mp-(show-|slider-|color-|bg-|image-|layout-|style-|text-|accent-)/.test(id)
    for (let i = 0; i < 26; i++) {
      const w = current(),
        z = w.dpi / 96,
        b = await until(() => state()?.elements?.[id]?.find((r) => r[2] > 0 && r[3] > 0), id)
      const x = b[0] + b[2] * ratio,
        y = b[1] + b[3] / 2
      if (body && (y < 90 || y > w.height / z - 50)) {
        call(
          '--scroll',
          w.hwnd,
          w.pid,
          Math.round((w.width / z - 90) * z),
          Math.round(176 * z),
          y < 90 ? 240 : -240
        )
        await sleep(150)
        continue
      }
      call('--client-click', w.hwnd, w.pid, Math.round(x * z), Math.round(y * z))
      await sleep(150)
      return
    }
    throw Error('control not reachable: ' + id)
  }
  const color = async (id, hex, check) => {
    await hit(id)
    const dlg = await until(
      () =>
        JSON.parse(call('--list', mini.pid)).find(
          (v) =>
            v.visible &&
            v.hwnd !== mini.hwnd &&
            v.title &&
            v.width > 240 &&
            v.width !== current().width &&
            v.height > 175
        ),
      id + ' color chooser'
    )
    writeFileSync(join(output, id + '-dialog.json'), call('--children', dlg.hwnd, dlg.pid))
    call(dlg.hwnd, dlg.pid, dlg.width, dlg.height, join(output, id + '-dialog.png'))
    call('--color-choice', dlg.hwnd, dlg.pid, hex)
    await until(check, 'color choice applied')
  }
  const file = async (selection) => {
    execFileSync(
      'powershell.exe',
      [
        '-NoProfile',
        '-NonInteractive',
        '-File',
        join(__dirname, 'gpui-artwork-picker.ps1'),
        '-ProcessId',
        String(mini.pid),
        '-Selection',
        selection
      ],
      { env, windowsHide: true, timeout: 18000 }
    )
    await sleep(200)
  }
  await hit('mp-cust-open')
  await expect(520, 340)
  for (const tab of ['theme', 'background', 'appearance', 'layout']) {
    await hit('mp-editor-tab-' + tab)
    await snap(tab)
  }
  await hit('mp-show-artwork')
  await until(() => !profile().visibility.artwork, 'hide artwork')
  await hit('mp-show-queuePosition')
  await until(() => !profile().visibility.queuePosition, 'scroll and toggle queue position')
  await hit('mp-layout-poster')
  await until(() => profile().layout.preference === 'poster', 'poster layout')
  await hit('mp-editor-tab-background')
  await hit('mp-bg-solid')
  await until(() => profile().background.kind === 'solid', 'solid background')
  await color('mp-color-solid', '334455', () => profile().background.solidColor === '#334455')
  await snap('background-solid')
  await hit('mp-bg-gradient')
  await until(() => profile().background.kind === 'gradient', 'gradient')
  await hit('mp-slider-angle', 0.25)
  await until(() => Math.abs(profile().background.gradientAngle - 90) < 3, 'gradient angle')
  const angle = profile().background.gradientAngle
  await snap('background-gradient')
  const { PNG } = require('pngjs')
  const pic = new PNG({ width: 120, height: 48 })
  for (let i = 0; i < pic.data.length; i += 4) {
    const x = (i / 4) % 120,
      y = Math.floor(i / 480)
    pic.data[i] = x < 50 ? 235 : 32
    pic.data[i + 1] = y < 24 ? 60 : 194
    pic.data[i + 2] = x < 80 ? 64 : 239
    pic.data[i + 3] = 255
  }
  const src = join(output, 'three-colors.png')
  writeFileSync(src, PNG.sync.write(pic))
  await hit('mp-bg-image')
  await file(src)
  await until(
    () =>
      profile().background.kind === 'image' &&
      /^background:\/\/[a-f0-9]{24}\.png$/.test(profile().background.imageUrl),
    'import background'
  )
  const imageRef = profile().background.imageUrl
  assert(
    existsSync(join(nativeProfile, 'data/backgrounds', imageRef.slice('background://'.length)))
  )
  await hit('mp-image-contain')
  await until(() => profile().background.imageFit === 'contain', 'fit')
  // File persistence alone cannot prove that the renderer decoded and painted the image.
  // Sample the exposed left preview (artwork is hidden); wait for the async filter.
  const paint = await until(
    () => {
      const w = current(),
        path = join(output, 'gpui-editor-background-imported.png')
      call(w.hwnd, w.pid, w.width, w.height, path)
      const p = PNG.sync.read(readFileSync(path))
      const at = (y) => {
        const i =
          4 * (Math.floor((y * p.height) / 340) * p.width + Math.floor((70 * p.width) / 520))
        return [...p.data.slice(i, i + 3)]
      }
      const top = at(120),
        bottom = at(210)
      return top[0] > top[1] + 20 && bottom[1] > top[1] + 12 && { top, bottom }
    },
    'decoded red and green image regions on the actual native client',
    20000
  )
  scenes.push('background-imported')
  await hit('mp-image-pick')
  await file(':cancel')
  assert.equal(profile().background.imageUrl, imageRef)
  await hit('mp-image-remove')
  await until(
    () => profile().background.kind === 'solid' && !profile().background.imageUrl,
    'remove image'
  )
  await hit('mp-editor-tab-appearance')
  await hit('mp-accent-custom')
  await hit('mp-text-custom')
  await until(
    () =>
      profile().appearance.accentMode === 'custom' && profile().appearance.textMode === 'custom',
    'custom accent/text'
  )
  await color('mp-color-accent', 'b34274', () => profile().appearance.accentColor === '#b34274')
  await color(
    'mp-color-primary',
    '06a12b',
    () => profile().appearance.primaryTextColor === '#06a12b'
  )
  await hit('mp-slider-radius', 0.75)
  await until(() => Math.abs(profile().appearance.cornerRadius - 27) < 2, 'radius')
  await snap('appearance-on-solid')
  const edits = {
    color: profile().background.solidColor,
    angle,
    radius: profile().appearance.cornerRadius,
    accent: profile().appearance.accentColor,
    primary: profile().appearance.primaryTextColor,
    artwork: profile().visibility.artwork,
    queue: profile().visibility.queuePosition,
    layout: profile().layout.preference
  }
  await hit('mp-reset')
  await until(
    () => profile().background.kind === 'cover' && profile().layout.preference === 'auto',
    'active skin reset'
  )
  assert.deepEqual(saved().profiles, before.profiles)
  await hit('mp-editor-tab-theme')
  await hit('mp-style-porcelain')
  await until(() => saved().activeStyleId === 'porcelain', 'live style')
  await snap('porcelain')
  await hit('mp-undo')
  await expect(440, 184)
  assert.equal(saved().activeStyleId, before.activeStyleId)
  assert.deepEqual(saved().profiles, before.profiles)
  const refFile = join(output, 'mini-editor-reference.json')
  if (existsSync(refFile)) {
    const original = JSON.parse(readFileSync(refFile, 'utf8'))
    assert.deepEqual([saved().windowWidth, saved().windowHeight], original.restoredSize)
    assert.equal(saved().activeStyleId, original.undoStyle)
    for (const [k, v] of Object.entries(original.edits)) {
      if (k === 'angle' || k === 'radius') assert(Math.abs(edits[k] - v) < 3)
      else assert.deepEqual(edits[k], v, k)
    }
  }
  writeFileSync(
    join(output, 'mini-editor-native.json'),
    JSON.stringify(
      {
        scenes,
        edits,
        resetKeptOpen: true,
        undone: true,
        imageRef,
        paint,
        editedColor: '#334455',
        size: [saved().windowWidth, saved().windowHeight]
      },
      null,
      2
    )
  )
}
