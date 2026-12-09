'use strict'
// Original production settings component and tray satellite, isolated hidden windows only.
const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict')
const { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')
const [reference, input, output] = process.argv.slice(-3).map((p) => path.resolve(p))
async function prepare() {
  const req = await require('./gpui-lyrics-settings-reference.cjs').buildReference(reference, output, {
    entrySuffix: 'window.prepareDesktopPreview=(patch)=>{settings.value={...settings.value,desktopLyrics:{...settings.value.desktopLyrics,...patch}}};'
  })
  require('./gpui-settings-source-theme.cjs').stageDefaultTheme(reference, output)
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', __filename, '--electron', reference, input, output], { cwd: path.dirname(__filename), windowsHide: true, env, stdio: 'inherit', timeout: 90000 })
}
async function render() {
  const { app, BrowserWindow, ipcMain } = require('electron')
  app.setPath('userData', path.join(output, 'profile'))
  app.disableHardwareAcceleration()
  app.commandLine.appendSwitch('force-device-scale-factor', '1')
  app.commandLine.appendSwitch('disable-renderer-backgrounding')
  app.commandLine.appendSwitch('disable-background-timer-throttling')
  app.on('window-all-closed', () => {})
  const scenes = JSON.parse(fs.readFileSync(input, 'utf8'))
  const commands = []
  let trayState = { track: { id: 'tray-fixture', title: 'Night Bloom', artist: 'Echo Quartet' }, currentTime: 12, duration: 120, volume: 0.7, isPlaying: false, isLoading: false, queueIndex: 0, queueLength: 2, playMode: 'sequential' }
  ipcMain.handle('companion-bootstrap', () => ({ state: trayState, motionPreference: 'off' }))
  ipcMain.on('companion-command', (_, command) => commands.push(command))
  await app.whenReady()
  const options = (width, height, preload) => ({ show: false, focusable: false, skipTaskbar: true, frame: false, transparent: !!preload, width, height, useContentSize: true, webPreferences: { offscreen: true, contextIsolation: !!preload, backgroundThrottling: false, ...(preload ? { preload, sandbox: true } : {}) } })
  const wait = () => new Promise((r) => setTimeout(r, 150))
  const win = new BrowserWindow(options(1264, 727))
  win.webContents.setAudioMuted(true)
  const js = (code) => win.webContents.executeJavaScript(code)
  await win.loadFile(path.join(output, 'index.html'))
  await js("window.prepareSettingsEvidence('dark','lyrics','solid')")
  await js(require('./gpui-settings-source-theme.cjs').applyDefaultTheme(output))
  const previews = []
  for (const scene of scenes.previews) {
    await js('prepareDesktopPreview(' + JSON.stringify(scene.settings) + ')')
    await wait()
    await js('document.querySelector(".lyrics-preview").scrollIntoView({block:"center"});document.fonts.ready')
    await wait()
    const record = await js(`(()=>{const e=document.querySelector('.lyrics-preview');return {surface:e.getBoundingClientRect().toJSON(),nodes:[e,...e.querySelectorAll('*')].map(e=>{const c=getComputedStyle(e);return {tag:e.tagName,text:e.children.length?null:e.textContent,rect:e.getBoundingClientRect().toJSON(),font:c.font,lineHeight:c.lineHeight,color:c.color,writing:c.writingMode,shadow:c.textShadow,margin:c.margin}})}})()`)
    if (['bilingual', 'vertical', 'font-weight'].includes(scene.name)) {
      const client = win.webContents.debugger
      client.attach('1.3')
      await client.sendCommand('DOM.enable')
      await client.sendCommand('CSS.enable')
      const { root } = await client.sendCommand('DOM.getDocument')
      record.faces = []
      for (const selector of ['.preview-line.primary span', '.preview-line.primary small', '.preview-line.primary .romanization']) {
        const { nodeId } = await client.sendCommand('DOM.querySelector', { nodeId: root.nodeId, selector })
        if (nodeId) record.faces.push({ selector, ...(await client.sendCommand('CSS.getPlatformFontsForNode', { nodeId })), computed: await js(`(()=>{const c=getComputedStyle(document.querySelector(${JSON.stringify(selector)}));return {weight:c.fontWeight,strokeWidth:c.webkitTextStrokeWidth,strokeColor:c.webkitTextStrokeColor,smoothing:c.webkitFontSmoothing,fontSynthesis:c.fontSynthesis}})()`) })
      }
      client.detach()
    }
    assert(!win.isVisible() && !win.isFocused())
    const image = await win.webContents.capturePage()
    fs.writeFileSync(path.join(output, 'electron-preview-' + scene.name + '-full.png'), image.toPNG())
    const r = record.surface
    fs.writeFileSync(path.join(output, 'electron-preview-' + scene.name + '.png'), image.crop({ x: Math.round(r.x), y: Math.round(r.y), width: Math.round(r.width), height: Math.round(r.height) }).toPNG())
    previews.push({ name: scene.name, hidden: true, ...record })
  }
  win.destroy()
  const tray = new BrowserWindow(options(360, 176, path.join(__dirname, 'fixtures/companion-details-preload.cjs')))
  tray.webContents.setAudioMuted(true)
  await tray.loadURL(pathToFileURL(path.join(reference, 'out/renderer/index.html')).href + '?window=tray-player')
  await tray.webContents.executeJavaScript('document.fonts.ready')
  await wait()
  const client = tray.webContents.debugger
  client.attach('1.3')
  const keys = []
  const key = async (name, code, vk, shift = false) => {
    const text = name === 'Enter' ? '\r' : name === ' ' ? ' ' : null
    for (const type of [text ? 'keyDown' : 'rawKeyDown', 'keyUp']) await client.sendCommand('Input.dispatchKeyEvent', { type, key: name, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers: shift ? 8 : 0, ...(text && type === 'keyDown' ? { text, unmodifiedText: text } : {}) })
    await wait()
    keys.push(await tray.webContents.executeJavaScript('({tag:document.activeElement.tagName,label:document.activeElement.getAttribute("aria-label")||document.activeElement.textContent.trim(),value:document.activeElement.value})'))
  }
  await key('Tab', 'Tab', 9) // close
  await key('Tab', 'Tab', 9) // seek
  await key('ArrowRight', 'ArrowRight', 39)
  await key(' ', 'Space', 32) // source input never toggles playback
  assert.deepEqual(commands, [{ type: 'seek', value: 12.1 }])
  await key('Tab', 'Tab', 9) // local
  await key('Enter', 'Enter', 13)
  await key('Tab', 'Tab', 9) // streaming
  await key('Enter', 'Enter', 13)
  await key('Tab', 'Tab', 9) // previous
  await key('Enter', 'Enter', 13)
  await key('Tab', 'Tab', 9) // play
  await key(' ', 'Space', 32)
  await key('Tab', 'Tab', 9) // next
  await key('Enter', 'Enter', 13)
  await key('Escape', 'Escape', 27)
  assert.deepEqual(commands, [{ type: 'seek', value: 12.1 }, { navigate: 'local' }, { navigate: 'streaming' }, { type: 'previous' }, { type: 'toggle-play' }, { type: 'next' }, { hide: true }])
  client.detach()
  const layout = await tray.webContents.executeJavaScript(`({nodes:[...document.querySelectorAll('.tray-player,.track-heading,.progress-section,.action-row,button,input,strong,.track-copy span')].map(e=>({tag:e.tagName,text:e.textContent.trim(),rect:e.getBoundingClientRect().toJSON(),font:getComputedStyle(e).font,background:getComputedStyle(e).background,colors:getComputedStyle(e).color}))})`)
  assert(!tray.isVisible() && !tray.isFocused())
  fs.writeFileSync(path.join(output, 'electron-tray.png'), (await tray.webContents.capturePage()).toPNG())
  fs.writeFileSync(path.join(output, 'reference.json'), JSON.stringify({ hidden: true, previews, tray: { commands, keys, ...layout } }, null, 2))
  tray.destroy()
  app.quit()
}
(process.argv.includes('--electron') ? render() : prepare()).catch((e) => { console.error(e); process.exitCode = 1; if (process.argv.includes('--electron')) require('electron').app.exit(1) })
