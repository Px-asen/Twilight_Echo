'use strict'

// First-import consent: drive only the original renderer and read its *saved*
// choice. The matching native scenario uses this reference, never a mocked policy.
const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { readFileSync, writeFileSync } = require('node:fs')
const { join } = require('node:path')
const { evaluate } = require('./theme-visual-regression.cjs')

module.exports = async ({
  cdp,
  captureOne,
  referenceWindow,
  referenceProfile,
  readCandidateState,
  candidateWindow,
  nativeProfile,
  env,
  capture,
  until,
  output
}) => {
  const choice = process.env.TWILIGHT_GPUI_METADATA_SETUP_PROBE
  assert(['accept', 'decline'].includes(choice))
  const read = (expression) => evaluate(cdp, expression)
  const selector = 'dialog.metadata-setup[open]'
  await until(() => read(`!!document.querySelector('${selector}')`), 'first import consent')
  const visible = await read(`(() => {
    const d = document.querySelector('${selector}'), rect = d.getBoundingClientRect()
    return { copy: d.innerText, rect: [rect.x,rect.y,rect.width,rect.height],
      focused: document.activeElement.textContent.trim(), buttons: [...d.querySelectorAll('button')].map(b=>b.innerText) }
  })()`)
  captureOne(referenceWindow, 'electron-metadata-setup')
  assert.deepEqual(visible.buttons, ['暂不开启', '开启自动补全'])
  assert.match(visible.copy, /不上传音频或本地文件路径/)
  await read(
    `document.querySelector('${selector} ${choice === 'accept' ? '.metadata-setup-enable' : 'footer button'}').click()`
  )
  const saved = await until(() => {
    try {
      const m = JSON.parse(
        readFileSync(join(referenceProfile, 'settings.json'), 'utf8')
      ).musicIdentification
      return m?.setup === (choice === 'accept' ? 'accepted' : 'declined') && m
    } catch {
      return false
    }
  }, 'persisted choice')
  assert.equal(saved.history, choice === 'accept')
  assert.equal(saved.newImports, choice === 'accept')
  await until(() => read(`!document.querySelector('${selector}')`), 'saved dialog closes')
  writeFileSync(join(output, 'original-setup.json'), JSON.stringify({ visible, saved }, null, 2))
  if (process.env.TWILIGHT_GPUI_SETUP_PENDING_SOURCE) {
    await require('./gpui-metadata-pending-source.cjs')({
      env,
      readCandidateState,
      capture,
      candidateWindow,
      captureOne,
      until,
      output
    })
  }
  const rect = await until(
    () =>
      readCandidateState()?.metadataConsent?.visible &&
      readCandidateState()?.elements?.['consent-enable']?.[0],
    'native first-import consent'
  )
  captureOne(candidateWindow, 'gpui-metadata-setup')
  const key = (...args) => execFileSync(capture, args.map(String), { env, windowsHide: true })
  if (choice === 'accept')
    key(
      '--client-click',
      candidateWindow.hwnd,
      candidateWindow.pid,
      Math.round(((rect[0] + rect[2] / 2) * candidateWindow.dpi) / 96),
      Math.round(((rect[1] + rect[3] / 2) * candidateWindow.dpi) / 96)
    )
  else key('--key', candidateWindow.hwnd, candidateWindow.pid, 'escape')
  const nativeSaved = await until(() => {
    try {
      const s = JSON.parse(
        readFileSync(join(nativeProfile, 'data', 'settings.json'), 'utf8')
      ).musicIdentification
      return s?.setup === saved.setup && !readCandidateState()?.metadataConsent?.visible && s
    } catch {
      return false
    }
  }, 'native saved consent')
  assert.deepEqual(nativeSaved, saved)
  writeFileSync(
    join(output, 'paired-setup.json'),
    JSON.stringify({ choice, original: saved, native: nativeSaved }, null, 2)
  )
}
