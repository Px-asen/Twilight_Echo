'use strict'
// Render the original companion with the same queue projection as the native lifecycle proof.
const fs = require('node:fs')
const path = require('node:path')
const { createRequire } = require('node:module')
const { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')
const [source, receiptPath, output] = process.argv.slice(-3).map((p) => path.resolve(p))
async function prepare() {
  fs.mkdirSync(output, { recursive: false })
  const req = createRequire(path.join(source, 'package.json'))
  req('esbuild').buildSync({
    stdin: {
      contents: `export { DEFAULT_MINI_PLAYER_SETTINGS } from ${JSON.stringify(path.join(source, 'src/shared/miniPlayer.ts'))}`,
      resolveDir: source
    },
    bundle: true,
    platform: 'node',
    format: 'cjs',
    outfile: path.join(output, 'settings.cjs')
  })
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(
    req('electron'),
    ['--no-sandbox', __filename, '--electron', source, receiptPath, output],
    {
      env,
      windowsHide: true,
      stdio: 'inherit',
      timeout: 60000
    }
  )
}
async function render() {
  const { app, BrowserWindow, ipcMain } = require('electron')
  const receipt = JSON.parse(fs.readFileSync(receiptPath, 'utf8'))
  const { DEFAULT_MINI_PLAYER_SETTINGS: settings } = require(path.join(output, 'settings.cjs'))
  app.setPath('userData', path.join(output, 'profile'))
  app.disableHardwareAcceleration()
  app.commandLine.appendSwitch('force-device-scale-factor', '1')
  app.commandLine.appendSwitch('disable-renderer-backgrounding')
  let state = receipt.attached
  const commands = []
  ipcMain.handle('companion-bootstrap', () => ({ state, settings, motionPreference: 'off' }))
  ipcMain.on('companion-command', (_, command) => commands.push(command))
  await app.whenReady()
  const win = new BrowserWindow({
    width: 440,
    height: 184,
    useContentSize: true,
    show: false,
    focusable: false,
    skipTaskbar: true,
    frame: false,
    transparent: true,
    webPreferences: {
      offscreen: true,
      contextIsolation: true,
      sandbox: true,
      backgroundThrottling: false,
      preload: path.join(__dirname, 'fixtures/companion-transport-preload.cjs')
    }
  })
  win.webContents.setAudioMuted(true)
  await win.loadURL(
    pathToFileURL(path.join(source, 'out/renderer/index.html')).href + '?window=mini-player'
  )
  const records = []
  const focusedSeeks = []
  async function checkFocusedRange(label, expected) {
    await win.webContents.executeJavaScript("document.querySelector('.mini-progress-range').focus()")
    const actual = []
    for (const keyCode of ['Right', 'Right', 'Left']) {
      win.webContents.sendInputEvent({ type: 'keyDown', keyCode })
      win.webContents.sendInputEvent({ type: 'keyUp', keyCode })
      await new Promise((resolve) => setTimeout(resolve, 100))
      actual.push(commands.filter((command) => command.type === 'seek').at(-1)?.value)
    }
    if (actual.some((value, i) => Math.abs(value - expected[i]) > 0.001))
      throw Error('Original focused range differs: ' + JSON.stringify({ label, actual, expected }))
    focusedSeeks.push({ label, actual, expected })
  }
  for (const [name, next] of [
    ['attached-podcast', receipt.attached],
    ['loading-podcast', receipt.loading],
    ['detached-podcast', receipt.detached],
    ['detached-radio', receipt.radio]
  ]) {
    state = next
    win.webContents.send('companion-state', state)
    const deadline = Date.now() + 12000
    let observed
    do {
      await new Promise((r) => setTimeout(r, 100))
      observed = await win.webContents.executeJavaScript(
        `({title:document.querySelector('.mini-title')?.textContent.trim(),artist:document.querySelector('.mini-artist')?.textContent.trim(),text:document.body.innerText})`
      )
      if (Date.now() > deadline)
        throw Error('Original mini did not show track: ' + JSON.stringify(observed))
    } while (observed.title !== state.track.title)
    await win.webContents.executeJavaScript('document.fonts.ready')
    await new Promise((r) => setTimeout(r, 250))
    if (state.isLoading) {
      const disabled = await win.webContents.executeJavaScript(`(() => {
        const button = document.querySelector('.mini-play-button')
        button.click()
        window.dispatchEvent(new KeyboardEvent('keydown', { key: ' ', bubbles: true }))
        return button.disabled
      })()`)
      if (!disabled || commands.length) throw Error('Original loading mini accepted playback input')
    }
    if (win.isVisible() || win.isFocused()) throw Error('Reference window became visible')
    fs.writeFileSync(
      path.join(output, 'electron-' + name + '.png'),
      (await win.webContents.capturePage()).toPNG()
    )
    const geometry = await win.webContents.executeJavaScript(`Object.fromEntries(
      ['.mini-title', '.mini-artist', '.mini-progress', '.mini-progress-rail',
       '.mini-time.elapsed', '.mini-time.trailing', '.mini-play-button'].map(selector => {
        const node = document.querySelector(selector)
        const box = node.getBoundingClientRect()
        const style = getComputedStyle(node)
        return [selector, {bounds:[box.x,box.y,box.width,box.height],
          fontSize:style.fontSize,fontWeight:style.fontWeight,color:style.color,
          background:style.background,boxShadow:style.boxShadow,columnGap:style.columnGap}]
      }))`)
    records.push({ name, ...observed, geometry, state })
    if (name === 'detached-radio') {
      await win.webContents.executeJavaScript(`(() => {
        const range = document.querySelector('.mini-progress-range')
        range.value = '6'
        range.dispatchEvent(new Event('input', { bubbles: true }))
      })()`)
      await new Promise((resolve) => setTimeout(resolve, 100))
      if (!commands.some((command) => command.type === 'seek' && command.value === 6))
        throw Error('Original standalone mini did not seek finite radio media')
      await checkFocusedRange('finite-radio', [6.1, 6.2, 6.1])
      win.webContents.send('companion-state', { ...state, duration: 0, currentTime: 0 })
      await new Promise((resolve) => setTimeout(resolve, 150))
      await checkFocusedRange('unknown-duration', [0.1, 0.2, 0.1])
    }
  }
  fs.writeFileSync(
    path.join(output, 'receipt.json'),
    JSON.stringify({ hidden: true, records, commands, focusedSeeks }, null, 2)
  )
  win.destroy()
  app.quit()
}
;(process.argv.includes('--electron') ? render() : prepare()).catch((error) => {
  console.error(error)
  process.exitCode = 1
  if (process.argv.includes('--electron')) require('electron').app.exit(1)
})
