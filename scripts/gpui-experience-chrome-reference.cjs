'use strict'
// Render the unchanged original ExperienceView wrapper. Window commands are recorded,
// so the hidden fixture never changes the foreground window or closes a real session.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { createRequire } = require('node:module')
const { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')

async function prepare(reference, output) {
  assert(!fs.existsSync(output), 'evidence directory must be new')
  fs.mkdirSync(output, { recursive: true })
  const req = createRequire(path.join(reference, 'package.json'))
  const { build } = await import(pathToFileURL(req.resolve('vite')).href)
  const vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')).href)).default
  const root = path.join(reference, 'src/renderer/src')
  const entry = path.join(output, 'entry.mjs')
  fs.writeFileSync(entry, `
import {createApp,h} from 'vue';
import ExperienceView from ${JSON.stringify(path.join(root, 'components/experience/ExperienceView.vue'))};
import ${JSON.stringify(path.join(root, 'assets/primeicons.css'))};
import ${JSON.stringify(path.join(root, 'assets/fonts.css'))};
import ${JSON.stringify(path.join(root, 'assets/base.css'))};
window.commands=[];
window.api={window:Object.fromEntries(['minimize','toggleMaximize','close'].map(name=>[name,()=>window.commands.push(name)]))};
createApp({render:()=>h(ExperienceView,{experience:{pluginId:'com.example.chrome',id:'chrome',name:'Rhine',version:'0.2.9',bridgeVersion:2,permissions:['ui:inject'],url:'plugin-ui://com.example.chrome/frame'},onExit:()=>window.commands.push('back')})}).mount('#app');
`)
  await build({
    configFile: false, root: reference, base: './', logLevel: 'error',
    plugins: [{
      name: 'isolated-host-boundaries', enforce: 'pre',
      resolveId(source) {
        if (source.endsWith('/experienceBridge')) return '\0bridge'
        if (source.endsWith('/ExperienceConsole.vue')) return '\0console'
      },
      load(id) {
        if (id === '\0bridge') return 'export function createExperienceBridge(){return ()=>{}}'
        if (id === '\0console') return 'export default {render:()=>null}'
      }
    }, vue()],
    resolve: { alias: { vue: req.resolve('vue/dist/vue.esm-bundler.js') } },
    define: { 'process.env.NODE_ENV': '"production"' },
    build: { outDir: path.join(output, 'bundle'), emptyOutDir: false, minify: false,
      lib: { entry, name: 'ExperienceChromeReference', formats: ['iife'], fileName: 'reference' } }
  })
  const files = fs.readdirSync(path.join(output, 'bundle'))
  fs.writeFileSync(path.join(output, 'index.html'), `<!doctype html><html><head><meta charset="utf-8">${files.filter(f => f.endsWith('.css')).map(f => `<link rel="stylesheet" href="bundle/${f}">`).join('')}<style>html,body{margin:0;width:100%;height:100%}</style></head><body><div id="app"></div><script src="bundle/${files.find(f => f.endsWith('.js'))}"></script></body></html>`)
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', __filename, '--electron', reference, output], {
    cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 60000
  })
}

async function capture(output) {
  const { app, BrowserWindow, protocol } = require('electron')
  app.setPath('userData', path.join(output, 'profile'))
  app.commandLine.appendSwitch('force-device-scale-factor', '1')
  protocol.registerSchemesAsPrivileged([{ scheme: 'plugin-ui', privileges: { standard: true, secure: true, supportFetchAPI: true } }])
  app.on('window-all-closed', () => {})
  await app.whenReady()
  protocol.handle('plugin-ui', () => new Response('<!doctype html><script>window.setTone=tone=>parent.postMessage({type:"twilight-experience-tone",tone},"*")</script>', { headers: { 'Content-Type': 'text/html' } }))
  const win = new BrowserWindow({ show: false, focusable: false, skipTaskbar: true, frame: false, width: 1440, height: 960, useContentSize: true,
    webPreferences: { offscreen: true, contextIsolation: true, sandbox: true, backgroundThrottling: false } })
  win.webContents.setAudioMuted(true)
  const js = code => win.webContents.executeJavaScript(code)
  await win.loadFile(path.join(output, 'index.html'))
  await js('document.fonts.ready.then(()=>true)')
  const wait = () => new Promise(resolve => setTimeout(resolve, 150))
  await wait()
  const observations = []
  for (const tone of ['day', 'night']) {
    if (tone === 'night') {
      const guest = win.webContents.mainFrame.frames.find(f => f.url.startsWith('plugin-ui:'))
      assert(guest)
      await guest.executeJavaScript('setTone("night")')
      await wait()
    }
    assert(!win.isVisible() && !win.isFocused())
    const observation = await js(`(()=>({tone:document.querySelector('.experience-window').dataset.tone,buttons:[...document.querySelectorAll('.experience-chrome button')].map(e=>({label:e.getAttribute('aria-label'),rect:e.getBoundingClientRect().toJSON(),font:getComputedStyle(e).font,icon:getComputedStyle(e.firstElementChild).font,color:getComputedStyle(e).color})),drag:document.querySelector('.experience-drag').getBoundingClientRect().toJSON(),frame:document.querySelector('iframe').getBoundingClientRect().toJSON()}))()`)
    assert.equal(observation.tone, tone)
    assert.equal(observation.frame.height, 960)
    assert(observation.buttons.every(b => b.rect.width === 42 && b.rect.height === 30))
    observations.push(observation)
    fs.writeFileSync(path.join(output, tone + '.png'), (await win.webContents.capturePage(undefined, { stayHidden: true })).toPNG())
  }
  await js("[...document.querySelectorAll('.experience-chrome button')].forEach(button=>button.click())")
  const commands = await js('window.commands')
  assert.deepEqual(commands, ['back', 'minimize', 'toggleMaximize', 'close'])
  fs.writeFileSync(path.join(output, 'receipt.json'), JSON.stringify({ hidden: true, source: 'ExperienceView.vue', bridgeVersion: 2, commands, observations }, null, 2))
  win.destroy()
  app.quit()
}

const [reference, output] = process.argv.slice(-2).map(p => path.resolve(p))
;(process.versions.electron ? capture(output) : prepare(reference, output)).catch(error => {
  console.error(error)
  process.exitCode = 1
  if (process.versions.electron) require('electron').app.quit()
})
