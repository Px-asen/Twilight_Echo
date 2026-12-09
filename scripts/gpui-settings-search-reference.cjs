'use strict'
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { buildReference } = require('./gpui-lyrics-settings-reference.cjs')
const { stageDefaultTheme, applyDefaultTheme } = require('./gpui-settings-source-theme.cjs')

async function prepare(reference, dir) {
  const req = await buildReference(reference, dir, { playback: true })
  stageDefaultTheme(reference, dir)
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', __filename, dir], {
    env,
    stdio: 'inherit',
    windowsHide: true,
    timeout: 90000
  })
}
async function capture(dir) {
  const { app, BrowserWindow } = require('electron')
  app.setPath('userData', path.join(dir, 'profile'))
  app.commandLine.appendSwitch('force-device-scale-factor', '1')
  app.commandLine.appendSwitch('disable-renderer-backgrounding')
  app.commandLine.appendSwitch('disable-background-timer-throttling')
  app.on('window-all-closed', () => {})
  await app.whenReady()
  const timer = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
  for (const [name, width, height] of [
    ['compact', 820, 720],
    ['desktop', 1264, 727]
  ]) {
    const win = new BrowserWindow({
      width,
      height,
      useContentSize: true,
      frame: false,
      show: false,
      focusable: false,
      skipTaskbar: true,
      webPreferences: { offscreen: true, backgroundThrottling: false }
    })
    const wc = win.webContents,
      js = (s) => wc.executeJavaScript(s)
    const snap = async (label) => {
      assert(!win.isVisible() && !win.isFocused())
      fs.writeFileSync(
        path.join(dir, 'electron-' + name + '-' + label + '.png'),
        (await wc.capturePage()).toPNG()
      )
    }
    wc.setAudioMuted(true)
    await win.loadFile(path.join(dir, 'index.html'))
    await js("prepareSettingsEvidence('dark','playback','solid')")
    await js(applyDefaultTheme(dir))
    if (name === 'desktop')
      await js(
        "const initial=document.querySelector('[data-setting-id=previous-action] select');initial.value='previous';initial.dispatchEvent(new Event('change',{bubbles:true}))"
      )
    await js("document.querySelector('.settings-search-input').focus()")
    await wc.insertText('previous')
    await timer(230)
    assert.match(
      await js("document.querySelector('#settings-search-results').textContent"),
      /上一首按钮行为/
    )
    await snap('results')
    wc.debugger.attach('1.3')
    async function key(key, code) {
      for (const type of ['rawKeyDown', 'keyUp'])
        await wc.debugger.sendCommand('Input.dispatchKeyEvent', {
          type,
          key,
          code: key,
          windowsVirtualKeyCode: code
        })
    }
    await key('Enter', 13)
    await timer(450)
    const state = await js(
      `(()=>{const row=document.querySelector('[data-setting-id="previous-action"]');const rect=e=>{let r=e.getBoundingClientRect();return [r.x,r.y,r.width,r.height]};return {query:document.querySelector('.settings-search-input').value,focused:document.activeElement.tagName,hasFocus:row.contains(document.activeElement),highlight:row.classList.contains('search-target-flash'),target:rect(row),navigation:rect(document.querySelector('.settings-preview-nav')),section:rect(row.closest('.preview-section'))}})()`
    )
    assert(state.hasFocus && state.highlight && state.query === '')
    assert.equal(state.focused, 'SELECT')
    await snap('selected')
    await key(name === 'compact' ? 'End' : 'Home', name === 'compact' ? 35 : 36)
    await timer(100)
    state.value = await js('document.activeElement.value')
    assert.equal(state.value, name === 'compact' ? 'previous' : 'restart')
    fs.writeFileSync(path.join(dir, 'reference-' + name + '.json'), JSON.stringify(state, null, 2))
    wc.debugger.detach()
    win.destroy()
  }
  app.quit()
}
const args = process.argv.slice(process.versions.electron ? 1 : 2)
;(process.versions.electron
  ? capture(path.resolve(args.at(-1)))
  : prepare(path.resolve(args[0]), path.resolve(args[1]))
).catch((e) => {
  console.error(e)
  if (process.versions.electron) require('electron').app.exit(1)
  else process.exitCode = 1
})
