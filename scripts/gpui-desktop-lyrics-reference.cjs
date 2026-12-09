'use strict'
// Render the original built satellite in an invisible Electron window; never activate the desktop.
const { app, BrowserWindow, ipcMain } = require('electron')
const fs = require('node:fs')
const path = require('node:path')
const [reference, input, output] = process.argv.slice(-3).map((p) => path.resolve(p))
const scenes = JSON.parse(fs.readFileSync(input, 'utf8'))
fs.mkdirSync(output, { recursive: true })
app.setPath('userData', path.join(output, 'reference-render-profile'))
app.disableHardwareAcceleration()
app.commandLine.appendSwitch('disable-renderer-backgrounding')
app.commandLine.appendSwitch('disable-background-timer-throttling')
app.commandLine.appendSwitch('enable-logging', 'stderr')
// Match the existing desktop harness in the elevated local test executor.
if (
  process.env.DSH_SESSION_ID ||
  require('node:child_process').spawnSync('net', ['session'], {
    windowsHide: true,
    stdio: 'ignore'
  }).status === 0
) {
  app.commandLine.appendSwitch('no-sandbox')
}
app.commandLine.appendSwitch('force-device-scale-factor', process.env.TWILIGHT_RENDER_SCALE || '1')
app.on('window-all-closed', () => {})
let scene
let patches = []
ipcMain.handle('lyric-render-bootstrap', () => scene)
ipcMain.handle('lyric-render-patch', (_, patch) => {
  patches.push(patch)
  scene.settings = { ...scene.settings, ...patch }
  return scene.settings
})
app
  .whenReady()
  .then(async () => {
    const receipts = []
    for (scene of scenes) {
      patches = []
      const win = new BrowserWindow({
        width: scene.settings.windowWidth,
        height: scene.settings.windowHeight,
        frame: false,
        transparent: true,
        resizable: false,
        show: false,
        focusable: false,
        skipTaskbar: true,
        webPreferences: {
          offscreen: true,
          backgroundThrottling: false,
          preload: path.join(__dirname, 'fixtures/desktop-lyrics-render-preload.cjs'),
          sandbox: true,
          contextIsolation: true
        }
      })
      win.webContents.setAudioMuted(true)
      win.setContentSize(scene.settings.windowWidth, scene.settings.windowHeight)
      let painted
      win.webContents.on('paint', (_, __, picture) => {
        painted = picture
      })
      win.webContents.setFrameRate(30)
      win.webContents.on('render-process-gone', (_, details) =>
        console.error('renderer exited', details)
      )
      win.webContents.on('did-fail-load', (_, code, description, url, main) =>
        console.error({ code, description, url, main })
      )
      const url =
        require('node:url').pathToFileURL(path.join(reference, 'out/renderer/index.html')).href +
        '?window=desktop-lyrics'
      await win.loadURL(url)
      await win.webContents.executeJavaScript('document.fonts.ready')
      for (let i = 0; i < 40; i++) {
        if (await win.webContents.executeJavaScript('!!document.querySelector(".dl-root")')) break
        await new Promise((r) => setTimeout(r, 50))
      }
      if (scene.hover)
        await win.webContents.executeJavaScript(
          'document.querySelector(".dl-root").dispatchEvent(new PointerEvent("pointerenter", {clientX:20,clientY:20}));true'
        )
      await new Promise((r) => setTimeout(r, 650))
      if (scene.name === 'palette') {
        await win.webContents.executeJavaScript(
          'document.querySelector("[aria-label=歌词配色]").click();true'
        )
      }
      if (scene.name === 'keyboard') {
        const client = win.webContents.debugger
        client.attach('1.3')
        const key = async (key, code, vk) => {
          const text = key === 'Enter' ? '\r' : key === ' ' ? ' ' : null
          for (const type of [text ? 'keyDown' : 'rawKeyDown', 'keyUp']) {
            await client.sendCommand('Input.dispatchKeyEvent', {
              type,
              key,
              code,
              windowsVirtualKeyCode: vk,
              nativeVirtualKeyCode: vk,
              ...(text && type === 'keyDown' ? { text, unmodifiedText: text } : {})
            })
          }
          await new Promise((r) => setTimeout(r, 35))
        }
        await win.webContents.executeJavaScript(
          'document.querySelector("[aria-label=上一首]").focus();true'
        )
        for (let i = 0; i < 4; i++) await key('Tab', 'Tab', 9)
        await key('Enter', 'Enter', 13)
        await key('Tab', 'Tab', 9)
        await key(' ', 'Space', 32)
        for (let i = 0; i < 3; i++) await key('Tab', 'Tab', 9)
        await key('Enter', 'Enter', 13)
        await new Promise((r) => setTimeout(r, 250))
        await key('Tab', 'Tab', 9)
        await key(' ', 'Space', 32)
        client.detach()
        if (
          scene.settings.fontSize !== 38 ||
          scene.settings.palette !== 'twilight' ||
          !scene.settings.translationVisible
        )
          throw Error(
            'Reference keyboard changes missing: ' +
              JSON.stringify({ patches, settings: scene.settings })
          )
      }
      await new Promise((r) => setTimeout(r, 150))
      const rendered = await win.webContents.executeJavaScript(
        '({text:document.body.innerText,slots:document.querySelectorAll(".dl-slot-shell").length,toolbar:!!document.querySelector(".dl-toolbar"),fit:[...document.querySelectorAll(".dl-line-content")].map(e=>({transform:getComputedStyle(e).transform,clipped:e.classList.contains("is-clipped"),width:e.scrollWidth,height:e.scrollHeight,available:e.parentElement.clientWidth,availableHeight:e.parentElement.clientHeight,rect:e.getBoundingClientRect().toJSON(),children:[...e.children].map(c=>({rect:c.getBoundingClientRect().toJSON(),font:getComputedStyle(c).font,color:getComputedStyle(c).color,shadow:getComputedStyle(c).textShadow}))}))})'
      )
      if (scene.name === 'bilingual') {
        const client = win.webContents.debugger
        client.attach('1.3')
        await client.sendCommand('DOM.enable')
        await client.sendCommand('CSS.enable')
        const { root } = await client.sendCommand('DOM.getDocument')
        rendered.fonts = []
        for (const selector of ['.dl-primary-line', '.dl-translation', '.dl-romanization']) {
          const { nodeId } = await client.sendCommand('DOM.querySelector', {
            nodeId: root.nodeId,
            selector
          })
          rendered.fonts.push({
            selector,
            ...(await client.sendCommand('CSS.getPlatformFontsForNode', { nodeId }))
          })
        }
        client.detach()
      }
      if (!rendered.slots) throw Error('Original lyrics did not render: ' + rendered.text)
      if (win.isVisible() || win.isFocused())
        throw Error('Background fixture became visible or focused')
      win.webContents.invalidate()
      await new Promise((r) => setTimeout(r, 100))
      if (!painted) throw Error('No offscreen paint for ' + scene.name)
      const picture = painted
      const scales = picture.getScaleFactors()
      fs.writeFileSync(
        path.join(output, 'electron-' + scene.name + '.png'),
        picture.toPNG({ scaleFactor: Math.max(...scales) })
      )
      if (scene.hover && scene.name !== 'keyboard' && scene.name !== 'palette') {
        await win.webContents.executeJavaScript(
          'document.querySelector("[aria-label=增大字号]").click();true'
        )
        await new Promise((r) => setTimeout(r, 30))
        if (patches.length !== 1 || patches[0].fontSize !== 38)
          throw Error('Reference toolbar patch missing')
      }
      receipts.push({
        name: scene.name,
        hidden: !win.isVisible(),
        patches,
        scales,
        ...rendered,
        ...picture.getSize(Math.max(...scales))
      })
      win.destroy()
    }
    fs.writeFileSync(path.join(output, 'reference-render.json'), JSON.stringify(receipts, null, 2))
    app.quit()
  })
  .catch((e) => {
    console.error(e)
    app.exit(1)
  })
