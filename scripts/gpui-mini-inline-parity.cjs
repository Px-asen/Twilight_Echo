'use strict'
const { execFileSync } = require('node:child_process'),
  { join } = require('node:path'),
  { readFileSync, writeFileSync } = require('node:fs'),
  assert = require('node:assert/strict')
const { evaluate } = require('./theme-visual-regression.cjs')
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
exports.reference = async (ctx) => {
  const { mainCdp, cdp, until, referenceProfile, output, captureOne, referenceWindow: w } = ctx
  const js = (e) => evaluate(cdp, e),
    settings = () =>
      JSON.parse(readFileSync(join(referenceProfile, 'settings.json'), 'utf8')).miniPlayer
  await evaluate(
    mainCdp,
    `(async()=>{const w=process.mainModule.require('electron').BrowserWindow.getAllWindows().find(w=>w.webContents.getURL().includes('window=mini-player'));await w.webContents.executeJavaScript("document.querySelector('[title=返回完整播放器]').click()")})()`
  )
  const click = async (sel, i = 0) => {
    const el = 'document.querySelectorAll(' + JSON.stringify(sel) + ')[' + i + ']'
    await until(() => js('!!' + el), sel)
    await js(el + '.click()')
  }
  await click('.settings-btn[aria-label="设置"]')
  await click('[data-settings-category="interface"]')
  const root = '#interface #mini-player'
  await until(
    () =>
      js('!!document.querySelector(' + JSON.stringify(root + ' .customizer-theme-option') + ')'),
    'inline original'
  )
  const before = settings()
  await js(
    'document.querySelector(' +
      JSON.stringify(root) +
      ").scrollIntoView({block:'start',behavior:'instant'})"
  )
  await sleep(280)
  captureOne(w, 'electron-inline-mini')
  await click(root + ' [aria-label="迷你播放器显示在任务栏"]')
  await until(() => settings().showInTaskbar !== before.showInTaskbar, 'taskbar choice')
  await click(root + ' .customizer-theme-option', 1)
  await until(() => settings().activeStyleId === 'porcelain', 'inline saved style')
  await click(root + ' .mini-customizer-footer button', 0)
  await until(
    () =>
      settings().activeStyleId === before.activeStyleId &&
      settings().showInTaskbar === before.showInTaskbar,
    'undo inline'
  )
  const open = await js(
    'document.querySelector(' +
      JSON.stringify(root + ' .settings-accordion-trigger') +
      ").getAttribute('aria-expanded')"
  )
  assert.equal(open, 'true')
  const result = {
    taskbar: settings().showInTaskbar,
    style: settings().activeStyleId,
    undoKeptOpen: true
  }
  writeFileSync(join(output, 'mini-inline-reference.json'), JSON.stringify(result, null, 2))
}
exports.native = async (ctx, mini) => {
  const {
    until,
    capture,
    env,
    nativeProfile,
    output,
    candidateWindow: main,
    readCandidateState: state
  } = ctx
  const call = (...a) =>
    execFileSync(capture, a.map(String), { env, windowsHide: true, encoding: 'utf8' })
  const saved = () =>
    JSON.parse(readFileSync(join(nativeProfile, 'data/settings.json'), 'utf8')).miniPlayer
  let w = mini
  async function hit(id, body = false) {
    for (let n = 0; n < 26; n++) {
      const z = w.dpi / 96,
        b = await until(() => state()?.elements?.[id]?.find((r) => r[2] > 0 && r[3] > 0), id)
      const x = b[0] + b[2] / 2,
        y = b[1] + b[3] / 2
      if (body && (y < 81 || y > w.height / z - 14)) {
        call(
          '--scroll',
          w.hwnd,
          w.pid,
          Math.round((w.width / z) * 0.68 * z),
          Math.round((w.height / z) * 0.65 * z),
          y < 81 ? 300 : -300
        )
        await sleep(150)
        continue
      }
      call('--client-click', w.hwnd, w.pid, Math.round(x * z), Math.round(y * z))
      await sleep(170)
      return
    }
    throw Error('cannot reveal ' + id)
  }
  await hit('mp-return-main')
  await until(
    () => JSON.parse(call('--list', mini.pid)).some((v) => v.hwnd === main.hwnd && v.visible),
    'back to main'
  )
  w = main
  // The paired harness prepares the main client at 1,200 × 800 logical pixels.
  w = JSON.parse(call('--list', main.pid)).find((v) => v.hwnd === main.hwnd)
  await hit('tb-settings')
  await hit('settings-nav-interface')
  await until(() => state()?.settingsSection === 'interface', 'interface settings')
  const before = saved()
  await until(
    () => state()?.elements?.['settings-mini-disclosure']?.length,
    'mounted inline mini editor'
  )
  call(w.hwnd, w.pid, w.width, w.height, join(output, 'gpui-inline-mini.png'))
  await hit('settings-mini-taskbar', true)
  await until(() => saved().showInTaskbar !== before.showInTaskbar, 'inline taskbar')
  await hit('mp-style-porcelain', true)
  await until(() => saved().activeStyleId === 'porcelain', 'inline saved 月白')
  await hit('mp-undo', true)
  await until(
    () =>
      saved().activeStyleId === before.activeStyleId &&
      saved().showInTaskbar === before.showInTaskbar,
    'inline undo'
  )
  assert(state().elements['mp-style-aurora']?.length)
  await hit('settings-mini-disclosure', true)
  await until(
    () => !state()?.elements?.['mp-cust-done'] && !state()?.elements?.['mp-style-porcelain'],
    'disclosure folded'
  )
  await hit('settings-mini-disclosure', true)
  await until(() => state()?.elements?.['mp-style-porcelain']?.length, 'disclosure reopened')
  const result = {
    taskbar: saved().showInTaskbar,
    style: saved().activeStyleId,
    undoKeptOpen: true
  }
  assert.deepEqual(
    result,
    JSON.parse(readFileSync(join(output, 'mini-inline-reference.json'), 'utf8'))
  )
  writeFileSync(join(output, 'mini-inline-paired.json'), JSON.stringify(result, null, 2))
}
