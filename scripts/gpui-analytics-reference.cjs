'use strict'
// Original Vue page, original CoreStatisticsService and isolated fixture transport.
const fs = require('node:fs'),
  path = require('node:path')
const { createRequire } = require('node:module'),
  { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')
async function prepare(ref, out) {
  fs.mkdirSync(out, { recursive: true })
  const req = createRequire(path.join(ref, 'package.json')),
    root = path.join(ref, 'src/renderer/src')
  const { build } = await import(pathToFileURL(req.resolve('vite')))
  const vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')))).default
  fs.writeFileSync(
    path.join(out, 'player.mjs'),
    "import {ref} from 'vue';export const usePlayerStore=()=>({currentTrack:ref(null)})"
  )
  fs.writeFileSync(
    path.join(out, 'entry.mjs'),
    `import {createApp,h,ref} from 'vue'
import Page from '@renderer/components/ListeningAnalyticsPage.vue'
import {installListeningCoreFixture} from '@renderer/components/listeningCore.fixture.mjs'
import {waitForListeningStatsReady} from '@renderer/stores/useListeningStatsStore'
window.api={library:{getStorageMode:async()=>'json',onChanged:()=>()=>{}}};
const t={id:'journal-song',source:'local',format:'FLAC',title:'海面',artist:'暮色四重奏',album:'',cover:null,duration:240};
window.prepareJournal=async()=>{const fixture=await installListeningCoreFixture(ref([t]),[]);await waitForListeningStatsReady();createApp({render:()=>h(Page)}).mount('#app');await fixture.replace({days:{'2026-08-28':300,'2026-10-18':960,'2026-11-21':420,'2026-11-23':840,'2026-11-24':1200},tracks:{'journal-session':{title:t.title,artist:t.artist,seconds:3720,plays:5,skips:0,completions:0,lastPlayed:Date.now(),track:t,sourceIds:[{source:'local',trackId:t.id}]}}});}`
  )
  await build({
    root: ref,
    configFile: false,
    logLevel: 'error',
    plugins: [vue()],
    resolve: {
      alias: [
        { find: '@renderer/stores/usePlayerStore', replacement: path.join(out, 'player.mjs') },
        { find: '@renderer', replacement: root },
        { find: 'vue', replacement: req.resolve('vue/dist/vue.esm-bundler.js') }
      ]
    },
    define: { 'process.env.NODE_ENV': '"production"' },
    build: {
      outDir: path.join(out, 'bundle'),
      emptyOutDir: false,
      minify: false,
      lib: {
        entry: path.join(out, 'entry.mjs'),
        name: 'Journal',
        formats: ['iife'],
        fileName: 'journal'
      }
    }
  })
  const files = fs.readdirSync(path.join(out, 'bundle'))
  fs.copyFileSync(path.join(root, 'assets/base.css'), path.join(out, 'base.css'))
  const icon = path.join(ref, 'resources/icon.png')
  if (fs.existsSync(icon)) fs.copyFileSync(icon, path.join(out, 'icon.png'))
  fs.writeFileSync(
    path.join(out, 'index.html'),
    `<!doctype html><html data-theme=light><meta charset=utf-8><link rel=stylesheet href=base.css><link rel=stylesheet href="bundle/${files.find((x) => x.endsWith('.css'))}"><style>body{margin:0;background:#fff;color:#18181b;font:14px "Segoe UI","Microsoft YaHei UI",sans-serif}#app{margin:40px 4px 0}.analytics-page{width:100%;height:calc(100vh - 40px)}</style><div id=app></div><script>const RealDate=Date;window.Date=class extends RealDate{constructor(...a){super(...(a.length?a:['2026-11-25T12:00:00Z']))}static now(){return RealDate.parse('2026-11-25T12:00:00Z')}}</script><script src="bundle/${files.find((x) => x.endsWith('.js'))}"></script></html>`
  )
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', __filename, '--capture', out], {
    cwd: out,
    env,
    windowsHide: true,
    stdio: 'inherit',
    timeout: 75000
  })
}
async function capture(out) {
  const { app, BrowserWindow } = require('electron'),
    assert = require('node:assert/strict')
  app.setPath('userData', path.join(out, 'electron-profile'))
  app.commandLine.appendSwitch('disable-background-networking')
  await app.whenReady()
  const w = new BrowserWindow({
    width: 1264,
    height: 727,
    frame: false,
    useContentSize: true,
    show: false,
    focusable: false,
    skipTaskbar: true,
    webPreferences: { offscreen: true, backgroundThrottling: false }
  })
  const js = (s) => w.webContents.executeJavaScript(s),
    pause = (ms) => new Promise((r) => setTimeout(r, ms))
  w.webContents.setAudioMuted(true)
  w.webContents.session.webRequest.onBeforeRequest((r, cb) =>
    cb({ cancel: /^https?:/.test(r.url) })
  )
  w.webContents.on('console-message', (_e, ...msg) => console.log(...msg))
  await w.loadURL(pathToFileURL(path.join(out, 'index.html')).href)
  await js('prepareJournal()')
  const snap = async (name) => {
    await pause(200)
    assert(!w.isVisible() && !w.isFocused())
    fs.writeFileSync(
      path.join(out, 'electron-' + name + '.png'),
      (await w.webContents.capturePage()).toPNG()
    )
  }
  for (let i = 0; i < 40 && !(await js("!!document.querySelector('.rhythm-panel')")); i++)
    await pause(50)
  assert.equal(await js("document.querySelector('.hero-totals strong').textContent"), '5')
  await js("Promise.all([...document.querySelectorAll('.favorite-sleeve img,.ranking-art img')].map(img=>img.decode()))")
  await pause(350)
  await snap('overview')
  await js(
    "document.querySelectorAll('.rhythm-panel .an-segments button')[2].click();document.querySelector('.rhythm-panel summary').click();document.querySelector('.rhythm-panel summary').scrollIntoView({block:'center'})"
  )
  await pause(200)
  const rhythm = await js(
    "Array.from(document.querySelectorAll('.rhythm-panel tbody tr'),r=>r.innerText)"
  )
  assert.equal(rhythm.length, 90)
  assert.match(rhythm[0], /2026-08-28.*5分钟/s)
  await snap('ninety-days')
  await js(
    "document.querySelector('.rhythm-panel summary').click();document.querySelector('.footprint-footer button').click()"
  )
  await pause(50)
  await js(
    "document.querySelector('[aria-label=查看较早日期]').click();document.querySelector('.calendar-pagination').scrollIntoView({block:'center'})"
  )
  await pause(100)
  const footprint = await js(
    "Array.from(document.querySelectorAll('#calendar-data tbody tr'),r=>r.innerText)"
  )
  assert.equal(footprint.length, 31)
  assert.match(footprint[0], /2026-10-25/)
  await snap('calendar-page-two')
  fs.writeFileSync(
    path.join(out, 'reference-data.json'),
    JSON.stringify({ rhythm, footprint }, null, 2)
  )
  w.destroy()
  app.exit(0)
}
const args = process.argv.slice(2)
;(process.versions.electron
  ? capture(path.resolve(process.argv.at(-1)))
  : prepare(path.resolve(args[0]), path.resolve(args[1]))
).catch((e) => {
  console.error(e)
  if (process.versions.electron) require('electron').app.exit(1)
  else process.exitCode = 1
})
