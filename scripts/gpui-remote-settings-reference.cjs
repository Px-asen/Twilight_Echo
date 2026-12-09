'use strict'
const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const [reference, native, output] = process.argv.slice(-3).map((p) => path.resolve(p))
async function prepare() {
  const req = await require('./gpui-lyrics-settings-reference.cjs').buildReference(reference, output, {
    recoveryCore: 'export function useCoreConnection(){return {state:{value:{phase:"ready"}},status:{value:null},attach:async()=>{},query:async name=>name==="remote.status"?window.remoteEvidence:null,command:async()=>window.remoteEvidence}}',
    entrySuffix: 'window.prepareRemoteEvidence=(enabled,status)=>{window.remoteEvidence=status;settings.value={...settings.value,remoteControlEnabled:enabled,discordRpcEnabled:false}};'
  })
  require('./gpui-settings-source-theme.cjs').stageDefaultTheme(reference, output, 'pureWhite')
  fs.mkdirSync(path.join(output, 'dark-theme'), { recursive: true })
  fs.writeFileSync(path.join(output, 'dark-theme/tokens.json'), require('./gpui-settings-source-theme.cjs').defaultThemeTokens(reference, 'dark'))
  const env = { ...process.env }; delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', __filename, '--electron', reference, native, output], { windowsHide: true, env, stdio: 'inherit', timeout: 90000 })
}
async function render() {
  const { app, BrowserWindow } = require('electron')
  app.setPath('userData', path.join(output, 'profile'))
  app.disableHardwareAcceleration(); app.commandLine.appendSwitch('force-device-scale-factor', '1')
  app.commandLine.appendSwitch('disable-renderer-backgrounding'); app.commandLine.appendSwitch('disable-background-timer-throttling')
  await app.whenReady()
  const win = new BrowserWindow({ show: false, focusable: false, skipTaskbar: true, frame: false, width: 1264, height: 727, webPreferences: { offscreen: true, backgroundThrottling: false, contextIsolation: false } })
  win.webContents.setAudioMuted(true)
  const js = (code) => win.webContents.executeJavaScript(code)
  const wait = (ms) => new Promise((r) => setTimeout(r, ms))
  await win.loadFile(path.join(output, 'index.html'))
  await js("window.prepareSettingsEvidence('pureWhite','connections','solid')")
  await js(require('./gpui-settings-source-theme.cjs').applyDefaultTheme(output))
  const records = []
  for (const name of ['off', 'enabled-collapsed', 'manual', 'browser-paired', 'device-pending', 'device-trusted', 'device-revoked', 'disabled', 'dark-disabled']) {
    const file = path.join(native, name + '.json'); if (!fs.existsSync(file)) continue
    const { connections: c } = JSON.parse(fs.readFileSync(file, 'utf8'))
    if (name === 'dark-disabled') {
      await js("window.prepareSettingsEvidence('dark','connections','solid')")
      await js(require('./gpui-settings-source-theme.cjs').applyDefaultTheme(path.join(output, 'dark-theme')))
    }
    const status = { enabled: c.remoteControlEnabled, running: c.remoteRunning, port: c.remotePort, serverName: c.remoteServerName, paired: c.remotePaired, clientCount: c.remoteClientCount, pin: c.remotePin, urls: c.remoteUrls, discovery: c.remoteDiscoveryStatus, discoveryError: c.remoteDiscoveryError, pairingRequests: c.remotePairingRequests, trustedDevices: c.remoteTrustedDevices, lastError: c.remoteError }
    await js('prepareRemoteEvidence(' + JSON.stringify(c.remoteControlEnabled) + ',' + JSON.stringify(status) + ')')
    await wait(3200)
    await js('(()=>{const b=document.querySelector("#external-connections > button");if(b&&b.getAttribute("aria-expanded")!=="true")b.click();})()')
    await wait(150)
    if (c.remoteControlEnabled) await js('(()=>{const d=document.querySelector(".remote-manual-access");if(d.open!==' + JSON.stringify(c.remoteManualOpen) + ')d.querySelector("summary").click();})()')
    await js('document.querySelector(' + JSON.stringify(c.remoteControlEnabled && c.remoteManualOpen ? '#setting-remote-pairing' : '#external-connections') + ').scrollIntoView({block:"start"});document.fonts.ready')
    await wait(250)
    const layout = await js(`(()=>{const root=document.querySelector('#external-connections');return {text:root.innerText,rect:root.getBoundingClientRect().toJSON(),nodes:[...root.querySelectorAll('[data-setting-id],button,summary,.setting-copy,.remote-control-panel,.remote-pin-row,.remote-pin,.remote-device-row,.remote-qr,.remote-url-list')].filter(e=>e.checkVisibility()).map(e=>{const c=getComputedStyle(e);return {tag:e.tagName,id:e.id,label:e.getAttribute('aria-label')||e.textContent.trim(),rect:e.getBoundingClientRect().toJSON(),font:c.font,weight:c.fontWeight,lineHeight:c.lineHeight,padding:c.padding,gap:c.gap,bg:c.backgroundColor,border:c.border,margin:c.margin}})}})()`)
    if (name === 'manual') {
      win.webContents.debugger.attach('1.3')
      const doc = await win.webContents.debugger.sendCommand('DOM.getDocument')
      const found = await win.webContents.debugger.sendCommand('DOM.querySelector', { nodeId: doc.root.nodeId, selector: '.remote-pin' })
      await win.webContents.debugger.sendCommand('CSS.enable')
      layout.pinFonts = await win.webContents.debugger.sendCommand('CSS.getPlatformFontsForNode', { nodeId: found.nodeId })
      win.webContents.debugger.detach()
    }
    assert(!win.isVisible() && !win.isFocused())
    fs.writeFileSync(path.join(output, 'electron-' + name + '.png'), (await win.webContents.capturePage()).toPNG())
    fs.writeFileSync(path.join(output, name + '.json'), JSON.stringify({ hidden: true, input: status, ...layout }, null, 2))
    records.push({ name, hidden: true, source: name + '.json' })
  }
  fs.writeFileSync(path.join(output, 'reference.json'), JSON.stringify(records, null, 2))
  win.destroy(); app.quit()
}
(process.argv.includes('--electron') ? render() : prepare()).catch((e) => { console.error(e); process.exitCode = 1; if (process.argv.includes('--electron')) require('electron').app.exit(1) })
