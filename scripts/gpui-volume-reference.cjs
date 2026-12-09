'use strict'
// Render the shipping Vue PlayerBar. Only the playback service boundary is simulated; the
// range input, wheel normalizer, command dispatch, outside dismissal and Unity button are real.
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const { createRequire } = require('node:module'),
  { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')
const { stageDefaultTheme, applyDefaultTheme } = require('./gpui-settings-source-theme.cjs')
async function prepare(ref, out) {
  const req = createRequire(path.join(ref, 'package.json')),
    root = path.join(ref, 'src/renderer/src')
  const orig = fs.readFileSync(
    path.join(root, 'components/PlayingMusic.lyrics.behavior.test.ts'),
    'utf8'
  )
  const html = orig.match(
    /return `(<!doctype html><html><head><meta charset="utf-8">\$\{stylesheet\}[\s\S]*?bundle\/\$\{bundleName\}"><\/script><\/body><\/html>)`/
  )[1]
  fs.mkdirSync(out, { recursive: true })
  const entry = path.join(out, 'volume.ts'),
    bundle = path.join(out, 'bundle')
  fs.writeFileSync(
    entry,
    `
 import '@renderer/assets/main.css'
 import {createApp,h} from 'vue'
 import {createPinia,setActivePinia} from 'pinia'
 import PlayerBar from '@renderer/components/PlayerBar.vue'
 import {installPlayingMusicCoreFixture} from '@renderer/components/playingMusicCore.fixture.mjs'
 import {useCoreConnection} from '@renderer/stores/coreConnection.ts'
 import {useSettingsStore} from '@renderer/stores/useSettingsStore.ts'
 window.startVolume=async()=>{
 const pinia=createPinia();setActivePinia(pinia);document.documentElement.dataset.theme='dark'
 window.api.desktopLyrics={onEnabledChanged:()=>()=>{}};await installPlayingMusicCoreFixture();await useCoreConnection().attach();await useSettingsStore().loadSettings();
 window.__coreFixture.select({id:'volume-probe',title:'Night Bloom',artist:'Echo Quartet',album:'Night Garden',duration:40,filePath:'',fileName:'',cover:null,source:'local'});
 createApp({render:()=>h(PlayerBar,{mode:'standard',glass:false})}).use(pinia).mount('#app')
 }`
  )
  const { build } = await import(pathToFileURL(req.resolve('vite')).href),
    vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')).href)).default
  await build({
    configFile: false,
    logLevel: 'error',
    root: ref,
    plugins: [
      {
        name: 'volume-service-fixture',
        enforce: 'pre',
        transform(s, id) {
          if (!id.endsWith('playingMusicCore.fixture.mjs')) return null
          const at = "case 'playback.seek':"
          assert(s.includes(at))
          return s
            .replace('playbackRate: 1, volume: 1', 'playbackRate: 1, volume: .7')
            .replace(
              at,
              "case 'playback.volume': snapshot={...snapshot,playback:{...snapshot.playback,volume:payload.volume}};publish();break; " +
                at
            )
        }
      },
      vue()
    ],
    resolve: {
      alias: {
        '@renderer': root,
        vue: req.resolve('vue/dist/vue.esm-bundler.js'),
        pinia: path.join(path.dirname(req.resolve('pinia/package.json')), 'dist/pinia.mjs')
      },
      dedupe: ['vue', 'pinia']
    },
    build: {
      outDir: bundle,
      emptyOutDir: false,
      minify: false,
      lib: { entry, formats: ['iife'], name: 'VolumeFixture', fileName: 'volume' }
    }
  })
  const assets = fs.readdirSync(bundle)
  fs.writeFileSync(
    path.join(out, 'index.html'),
    html
      .replace(
        '${stylesheet}',
        '<link rel="stylesheet" href="bundle/' + assets.find((n) => n.endsWith('.css')) + '">'
      )
      .replace(
        '${bundleName}',
        assets.find((n) => n.endsWith('.iife.js'))
      )
  )
  stageDefaultTheme(ref, out)
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', __filename, out], {
    env,
    stdio: 'inherit',
    windowsHide: true,
    timeout: 65000
  })
}
async function capture(out) {
  const { app, BrowserWindow } = require('electron')
  app.setPath('userData', path.join(out, 'source-profile'))
  app.commandLine.appendSwitch('force-device-scale-factor', '1')
  await app.whenReady()
  const win = new BrowserWindow({
    width: 1264,
    height: 727,
    useContentSize: true,
    frame: false,
    show: false,
    focusable: false,
    skipTaskbar: true,
    webPreferences: { offscreen: true, backgroundThrottling: false }
  })
  const wc = win.webContents,
    js = (s) => wc.executeJavaScript(s)
  wc.on('console-message', (_, m) => {
    if (m.level === 'error') console.error(m.message)
  })
  wc.setAudioMuted(true)
  await win.loadFile(path.join(out, 'index.html'))
  await js('startVolume()')
  await js(applyDefaultTheme(out))
  wc.debugger.attach('1.3')
  const delay = (ms) => new Promise((r) => setTimeout(r, ms)),
    states = {}
  const act = (s) => js('document.querySelector(' + JSON.stringify(s) + ').click()')
  const facts = () =>
    js(
      `(()=>{const q=s=>document.querySelector(s),rect=e=>{if(!e)return null;let r=e.getBoundingClientRect();return [r.x,r.y,r.width,r.height]};return {volume:window.__coreFixture.snapshot().playback.volume,speaker:rect(q('.volume-control-button')),drawer:rect(q('.volume-drawer')),slider:rect(q('.volume-drawer-slider-wrap')),unity:rect(q('.volume-unity-btn')),value:q('.volume-drawer-val')?.textContent}})()`
    )
  const snap = async (name, value, open = true) => {
    await delay(420)
    assert(!win.isVisible() && !win.isFocused())
    let s = await facts()
    assert.equal(s.volume, value, name)
    assert.equal(!!s.drawer, open, name)
    if (open) {
      assert.equal(s.value, String(Math.round(value * 100)))
      assert.equal(!!s.unity, value < 0.999)
    }
    states[name] = s
    fs.writeFileSync(path.join(out, 'electron-' + name + '.png'), (await wc.capturePage()).toPNG())
  }
  await delay(220)
  await act('.volume-control-button')
  await snap('opened', 0.7)
  await js(
    "document.querySelector('.volume-anchor').dispatchEvent(new WheelEvent('wheel',{deltaY:-300,bubbles:true,cancelable:true}))"
  )
  await snap('wheel', 0.73)
  await js("document.querySelector('.volume-drawer-slider').focus()")
  async function key(key, code) {
    for (const type of ['rawKeyDown', 'keyUp'])
      await wc.debugger.sendCommand('Input.dispatchKeyEvent', {
        type,
        key,
        code: key,
        windowsVirtualKeyCode: code
      })
  }
  await key('Home', 36)
  await snap('silent', 0)
  await key('ArrowUp', 38)
  await snap('one', 0.01)
  await act('.volume-unity-btn')
  await snap('unity', 1)
  await key('Escape', 27)
  await snap('closed', 1, false)
  fs.writeFileSync(path.join(out, 'electron.json'), JSON.stringify(states, null, 2))
  win.destroy()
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
