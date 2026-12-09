'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  { createRequire } = require('node:module'),
  { pathToFileURL } = require('node:url'),
  { execFileSync } = require('node:child_process')
async function main() {
  const [ref, out] = process.argv.slice(2).map((x) => path.resolve(x)),
    req = createRequire(path.join(ref, 'package.json')),
    root = path.join(ref, 'src/renderer/src')
  fs.mkdirSync(out, { recursive: true })
  const entry = path.join(out, 'entry.mjs')
  fs.writeFileSync(
    entry,
    `import {createApp,h,ref} from 'vue';import {createPinia,setActivePinia} from 'pinia';import SongList from '@renderer/components/SongList.vue';import {installMusicCoreFixture} from '@renderer/components/musicCore.fixture.mjs';import '@renderer/assets/base.css';import '@renderer/assets/primeicons.css';import '@renderer/assets/icon-fonts.ts';
window.ready=(async()=>{ const pinia=createPinia();setActivePinia(pinia); const tracks=await wire('fixture',{});window.api={library:{getStorageMode:async()=>'sqlite',onChanged:()=>()=>{}},data:{loadPlaybackBookmarks:async()=>null},providers:{list:async()=>[]}};window.searchPlayer={currentTrack:ref(null),isPlaying:ref(false),currentTime:ref(0),queue:ref([]),playTrack(t,list){window.playReceipt={track:t,queue:list};this.currentTrack.value=t},setPlayMode(){}};await installMusicCoreFixture({revision:1,authoritative:[],localTracks:tracks});const fn=window.api.core.request;window.api.core.request=async(id,r)=>['library.metadata','library.tracks','search.songs','tags.list','exploration.query'].includes(r.name)?({ok:true,value:await wire(r.name,r.payload)}):fn(id,r);createApp({render:()=>h(SongList,{category:'allSongs',filter:null,hasPlayer:false,transitionName:'none'})}).use(pinia).mount('#app')})()`
  )
  const { build } = await import(pathToFileURL(req.resolve('vite'))),
    vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')))).default
  await build({
    configFile: false,
    root: ref,
    logLevel: 'error',
    plugins: [
      {
        name: 'isolated-player',
        enforce: 'pre',
        resolveId(id) {
          if (/\/stores\/usePlayerStore(?:\.ts)?$/.test(id)) return '\0player'
        },
        load(id) {
          if (id === '\0player') return 'export const usePlayerStore=()=>window.searchPlayer'
        }
      },
      vue()
    ],
    resolve: {
      alias: {
        '@renderer': root,
        vue: req.resolve('vue/dist/vue.esm-bundler.js'),
        pinia: path.join(path.dirname(req.resolve('pinia/package.json')), 'dist/pinia.mjs')
      }
    },
    define: { 'process.env.NODE_ENV': '"production"', 'process.env': '{}' },
    build: {
      outDir: path.join(out, 'bundle'),
      emptyOutDir: true,
      lib: { entry, formats: ['iife'], name: 'Online', fileName: 'app' }
    }
  })
  const modules = {
    LibraryDatabase: 'main/library/libraryDatabase',
    CoreStateDatabase: 'main/library/coreStateDatabase',
    CoreRecordingVersions: 'core/playlists/recordingVersions',
    CoreMusicSearchService: 'core/search/service',
    emptyCoreStateCounts: 'shared/coreState',
    projectCoreTrack: 'core/projections'
  }
  const svc = path.join(out, 'svc.mts')
  fs.writeFileSync(
    svc,
    Object.entries(modules)
      .map(
        ([name, f]) => `export {${name}} from ${JSON.stringify(path.join(ref, 'src', f + '.ts'))}`
      )
      .join(';')
  )
  req('esbuild').buildSync({
    entryPoints: [svc],
    bundle: true,
    platform: 'node',
    target: 'es2022',
    format: 'cjs',
    external: ['node:*', 'electron'],
    define: {
      'import.meta.url': JSON.stringify(pathToFileURL(path.join(out, 'service.cjs')).href)
    },
    outfile: path.join(out, 'service.cjs')
  })
  const files = fs.readdirSync(path.join(out, 'bundle'))
  fs.writeFileSync(
    path.join(out, 'index.html'),
    `<!doctype html><html data-theme=dark><meta charset=utf-8><link rel=stylesheet href="bundle/${files.find((x) => x.endsWith('.css'))}"><style>body{margin:0;background:#171819}#app{margin-top:40px;height:calc(100vh - 40px);display:flex;flex-direction:column}</style><div id=app></div><script>window.wire=(n,p)=>require('electron').ipcRenderer.invoke('search:fixture',n,p)</script><script src="bundle/${files.find((x) => x.endsWith('.js'))}"></script></html>`
  )
  fs.writeFileSync(path.join(out, 'capture.cjs'), '(' + capture.toString() + ')()')
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', path.join(out, 'capture.cjs')], {
    cwd: out,
    windowsHide: true,
    env,
    stdio: 'inherit',
    timeout: 90000
  })
}
function capture() {
  const { app, BrowserWindow, ipcMain } = require('electron'),
    fs = require('node:fs'),
    path = require('node:path'),
    assert = require('node:assert/strict'),
    s = require('./service.cjs')
  app.setPath('userData', fs.mkdtempSync(path.join(__dirname, 'source-user-')))
  app.commandLine.appendSwitch('force-device-scale-factor', '1')
  app.commandLine.appendSwitch('disable-renderer-backgrounding')
  app
    .whenReady()
    .then(async () => {
      const db = new s.LibraryDatabase(':memory:'),
        state = new s.CoreStateDatabase(':memory:')
      state.begin('upgrade', { version: 1, counts: s.emptyCoreStateCounts() })
      state.commit('upgrade')
      const versions = new s.CoreRecordingVersions({
        coreStateRead: async (...a) => state.read(...a),
        coreVersionsReplace: async (...a) => state.replaceVersions(...a)
      })
      await versions.initialize()
      const tracks = [
        {
          id: 'shared',
          source: 'local',
          fileName: 'local.wav',
          filePath: 'D:/Fixture/local.wav',
          title: 'Signal local',
          artist: 'Chamber Trio',
          album: 'Five Signals',
          duration: 12,
          format: 'wav',
          size: 0,
          cover: null,
          lyrics: null
        }
      ]
      db.replaceDocument({ version: 2, revision: 1, tracks, folders: [], exclusions: [] })
      let enabled = false
      const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
      const service = new s.CoreMusicSearchService({
        database: {
          queryTracks: async (q) => db.queryTracks(q),
          getMetadata: async () => db.getMetadata(),
          queryCollections: async (...a) => db.queryCollections(...a)
        },
        versions,
        playlists: {
          getRevision: () => 0,
          searchLocal: () => ({ items: [], total: 0, revision: 0 })
        },
        searchCollectionProvider: async () => ({ items: [], total: 0 }),
        providers: () =>
          enabled
            ? ['red', 'blue', 'down'].map((id, i) => ({
                id,
                name: ['红录音室', '蓝录音室', '离线音源'][i],
                capabilities: ['search'],
                supportedMethods: ['searchSongs'],
                available: true
              }))
            : [],
        searchProvider: async (id, q) => {
          if (q === 'slow') await sleep(1100)
          if (id === 'down' || q === 'offline') throw Error('fixture offline')
          return {
            total: 1,
            items: [{ ...tracks[0], fileName: '', filePath: '', source: id, title: q + ' ' + id }]
          }
        },
        network: { revision: () => 0, search: async () => [] }
      })
      ipcMain.handle('search:fixture', (_e, n, p) => {
        if (n === 'fixture') return tracks
        if (n === 'tags.list') return db.tagsList(p)
        if (n === 'exploration.query') return db.explorationQuery(p)
        if (n === 'library.metadata') return db.getMetadata()
        if (n === 'library.tracks') {
          const x = db.queryTracks(p)
          return { ...x, tracks: x.tracks.map((t) => s.projectCoreTrack(t)) }
        }
        return service.page(p)
      })
      const win = new BrowserWindow({
        width: 1264,
        height: 727,
        show: false,
        focusable: false,
        skipTaskbar: true,
        frame: false,
        webPreferences: {
          offscreen: true,
          backgroundThrottling: false,
          nodeIntegration: true,
          contextIsolation: false
        }
      })
      const js = (t) => win.webContents.executeJavaScript(t)
      await win.loadFile(path.join(__dirname, 'index.html'))
      await js('window.ready')
      const wait = async (t) => {
        for (let i = 0; i < 85; i++) {
          if (await js(t)) return
          await sleep(90)
        }
        throw Error(t + ' / ' + (await js('document.body.innerText')))
      }
      const input = (q) =>
        js(
          `(()=>{const i=document.querySelector('.search-input');i.value=${JSON.stringify(q)};i.dispatchEvent(new Event('input',{bubbles:true}))})()`
        )
      const snap = async (n) => {
        await sleep(300)
        assert(!win.isVisible() && !win.isFocused())
        const result = await js(
          "({summary:document.querySelector('.unified-search-summary')?.innerText,health:[...document.querySelectorAll('.unified-search-health-chip')].map(x=>x.innerText),rows:[...document.querySelectorAll('tbody tr.track-row')].map(x=>x.innerText)})"
        )
        fs.writeFileSync(
          path.join(__dirname, 'source-' + n + '.json'),
          JSON.stringify(result, null, 2)
        )
        fs.writeFileSync(
          path.join(__dirname, 'electron-' + n + '.png'),
          (await win.webContents.capturePage()).toPNG()
        )
      }
      await js("document.querySelector('.online-search-toggle input').click()")
      await input('Signal')
      await wait(
        "document.querySelector('.unified-search-summary')?.innerText.includes('找到 1 首')"
      )
      await snap('no-provider')
      enabled = true
      await input('slow')
      await sleep(410)
      await input('Signal')
      await wait(
        "document.querySelector('.unified-search-summary')?.innerText.includes('找到 3 首')"
      )
      await sleep(1200)
      await snap('partial')
      await input('offline')
      await wait("document.querySelector('.unified-search-summary')?.innerText.includes('3/3')")
      await snap('failed')
      await js("document.querySelector('.online-search-toggle input').click()")
      await wait("!document.querySelector('.unified-search-summary')")
      await snap('off')
      await service.shutdown()
      db.close()
      state.close()
      win.destroy()
      app.quit()
    })
    .catch((e) => {
      console.error(e)
      app.exit(1)
    })
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
