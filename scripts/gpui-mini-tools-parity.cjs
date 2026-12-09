const { join } = require('node:path')
const { readFileSync, writeFileSync } = require('node:fs')
const { evaluate } = require('./theme-visual-regression.cjs')
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const forms = [
  ['stage', 640, 260],
  ['poster', 300, 480],
  ['strip', 360, 88],
  ['card', 440, 184]
]
function host({ capture, env, output, until }, mini, prefix) {
  const call = (...a) =>
    require('node:child_process').execFileSync(capture, a.map(String), {
      env,
      windowsHide: true,
      encoding: 'utf8'
    })
  const list = () => JSON.parse(call('--list', mini.pid)),
    current = () => list().find((v) => v.hwnd === mini.hwnd)
  const snap = (name) => {
    const w = current()
    call(w.hwnd, w.pid, w.width, w.height, join(output, prefix + '-mini-' + name + '.png'))
  }
  const expect = async (width, height) =>
    await until(
      () => {
        const w = current()
        return (
          w &&
          Math.abs(w.width - (width * w.dpi) / 96) <= 1.01 &&
          Math.abs(w.height - (height * w.dpi) / 96) <= 1.01 &&
          w
        )
      },
      prefix + ' ' + width + '×' + height
    )
  return { call, list, current, snap, expect }
}
exports.reference = async (ctx, mini) => {
  const w = host(ctx, mini, 'electron'),
    { mainCdp, until, output } = ctx
  const js = (expr) =>
    evaluate(
      mainCdp,
      "(async()=>{const w=process.mainModule.require('electron').BrowserWindow.getAllWindows().find(w=>w.webContents.getURL().includes('window=mini-player'));return await w.webContents.executeJavaScript(" +
        JSON.stringify(expr) +
        ')})()'
    )
  const button = (i) => js("document.querySelectorAll('.mini-tools button')[" + i + '].click()')
  const results = []
  for (const [name, x, y] of forms) {
    await button(1)
    const dim = await w.expect(x, y)
    await sleep(430)
    w.snap(name)
    results.push({ name, width: dim.width, height: dim.height, dpi: dim.dpi })
  }
  await button(0)
  await w.expect(520, 340)
  await until(
    () => js("!!document.querySelector('[aria-label=关闭自定义面板]')"),
    'original customizer'
  )
  await sleep(460)
  w.snap('customizer')
  await js("document.querySelector('[aria-label=关闭自定义面板]').click()")
  await w.expect(440, 184)
  await button(2)
  await until(() => w.current()?.topmost, 'reference pin')
  await button(2)
  await until(() => !w.current()?.topmost, 'reference unpin')
  await button(3)
  await until(
    () => js("document.querySelector('.tool-lock').getAttribute('aria-pressed')==='true'"),
    'reference position lock'
  )
  await button(3)
  await button(4)
  await until(() => w.current()?.minimized, 'reference minimize')
  w.call('--window-state', mini.hwnd, mini.pid, 'restore')
  await button(5)
  await until(
    () => !w.current() && w.list().some((x) => x.hwnd === ctx.referenceWindow.hwnd && x.visible),
    'original returns to main'
  )
  writeFileSync(join(output, 'mini-tools-reference.json'), JSON.stringify(results, null, 2))
}
exports.native = async (ctx, mini) => {
  const { until, output, nativeProfile, readCandidateState: state, candidateWindow: main } = ctx,
    w = host(ctx, mini, 'gpui')
  const saved = () =>
    JSON.parse(readFileSync(join(nativeProfile, 'data/settings.json'), 'utf8')).miniPlayer
  async function button(id) {
    const m = w.current()
    w.call('--hover', m.hwnd, m.pid, Math.round(m.width / 2), Math.round(m.height / 2))
    await sleep(170)
    const b = await until(
      () =>
        state()?.elements?.[id]?.find(
          (r) => r[2] > 0 && r[3] > 0 && r[0] >= 0 && r[0] + r[2] / 2 < (m.width * 96) / m.dpi
        ),
      id
    )
    w.call(
      '--click',
      m.hwnd,
      m.pid,
      Math.round(((b[0] + b[2] / 2) * m.dpi) / 96),
      Math.round(((b[1] + b[3] / 2) * m.dpi) / 96)
    )
    await sleep(150)
  }
  const results = []
  for (const [name, x, y] of forms) {
    await button('mp-form-next')
    const dim = await w.expect(x, y)
    await until(() => saved().windowWidth === x && saved().windowHeight === y, 'persist ' + name)
    await sleep(240)
    w.snap(name)
    results.push({ name, width: dim.width, height: dim.height, dpi: dim.dpi })
  }
  await button('mp-cust-open')
  await w.expect(520, 340)
  await until(() => state()?.elements?.['mp-cust-done']?.length, 'native appearance editor')
  await sleep(250)
  w.snap('customizer')
  await button('mp-cust-done')
  await w.expect(440, 184)
  await button('mp-pin')
  await until(() => saved().alwaysOnTop && w.current()?.topmost, 'saved + Win32 topmost')
  await button('mp-pin')
  await until(() => !saved().alwaysOnTop && !w.current()?.topmost, 'saved + Win32 unpinned')
  await button('mp-lock')
  await until(() => saved().positionLocked, 'locked')
  const pos = () => [w.current().x, w.current().y],
    start = pos()
  const drag = () =>
    w.call(
      '--screen-drag',
      mini.hwnd,
      mini.pid,
      Math.round((90 * mini.dpi) / 96),
      Math.round((75 * mini.dpi) / 96),
      Math.round((56 * mini.dpi) / 96),
      Math.round((47 * mini.dpi) / 96)
    )
  drag()
  await sleep(180)
  if (String(pos()) !== String(start)) throw Error('locked window moved during drag')
  await button('mp-lock')
  await until(() => !saved().positionLocked, 'unlocked')
  const old = [saved().windowX, saved().windowY]
  drag()
  await until(
    () =>
      String(pos()) !== String(start) && String([saved().windowX, saved().windowY]) !== String(old),
    'unlocked drag moves and persists the mini window'
  )
  const expectedDelta = [-34, -28]
  if (
    [saved().windowX, saved().windowY].some((p, i) => Math.abs(p - old[i] - expectedDelta[i]) > 2)
  )
    throw Error(
      'Drag did not follow pointer: ' +
        JSON.stringify({ before: old, after: [saved().windowX, saved().windowY], expectedDelta })
    )
  const dragReceipt = {
    expectedDelta,
    lockedClientOrigin: start,
    movedClientOrigin: pos(),
    beforeSaved: old,
    afterSaved: [saved().windowX, saved().windowY]
  }
  await button('mp-minimize')
  await until(() => w.current()?.minimized, 'native minimized')
  w.call('--window-state', mini.hwnd, mini.pid, 'restore')
  await button('mp-return-main')
  await until(
    () => !w.current() && w.list().some((x) => x.hwnd === main.hwnd && x.visible),
    'native returns to main'
  )
  writeFileSync(
    join(output, 'mini-tools-paired.json'),
    JSON.stringify(
      {
        original: JSON.parse(readFileSync(join(output, 'mini-tools-reference.json'))),
        native: results,
        returned: true,
        pinRoundTrip: true,
        lockRoundTrip: true,
        drag: dragReceipt,
        minimized: true
      },
      null,
      2
    )
  )
}
