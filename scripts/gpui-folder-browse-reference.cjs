'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { createRequire } = require('node:module')
const { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')

async function main() {
  const [ref, out] = process.argv.slice(2).map((p) => path.resolve(p))
  fs.mkdirSync(out, { recursive: true })
  const req = createRequire(path.join(ref, 'package.json')),
    root = path.join(ref, 'src/renderer/src')
  const entry = path.join(out, 'entry.mjs')
  fs.writeFileSync(
    entry,
    `import {createApp,h,ref} from 'vue'
import {createPinia,setActivePinia} from 'pinia'
import SongList from '@renderer/components/SongList.vue'
import {installMusicCoreFixture} from '@renderer/components/musicCore.fixture.mjs'
import '@renderer/assets/base.css'
import '@renderer/assets/primeicons.css'
import '@renderer/assets/icon-fonts.ts'
async function start(){
 const pinia=createPinia();setActivePinia(pinia)
 const db=(name,payload)=>window.folderWire(name,payload);
 const {tracks,folders}=await db('fixture',{})
 window.api={library:{getStorageMode:async()=>'sqlite',onChanged:()=>()=>{}},data:{loadPlaybackBookmarks:async()=>null},providers:{list:async()=>[]}}
 await installMusicCoreFixture({localTracks:tracks,revision:1,authoritative:[],recentTracks:[]})
 const other=window.api.core.request
 window.api.core.request=(id,r)=>['library.collections','library.tracks','library.metadata'].includes(r.name)?db(r.name,r.payload).then(value=>({ok:true,value})):other(id,r)
 const filter=ref(null)
 const app=createApp({render:()=>h(SongList,{category:'folders',hasPlayer:false,filter:filter.value,transitionName:'none',onSelectView:(_c,f)=>filter.value=f})});app.use(pinia);app.mount('#app')
}start().catch(e=>window.fixtureError=e.stack)
`
  )
  const { build } = await import(pathToFileURL(req.resolve('vite')))
  const vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')))).default
  await build({
    root: ref,
    configFile: false,
    logLevel: 'error',
    plugins: [vue()],
    resolve: {
      alias: {
        '@renderer': root,
        vue: req.resolve('vue/dist/vue.esm-bundler.js'),
        pinia: path.join(path.dirname(req.resolve('pinia/package.json')), 'dist/pinia.mjs')
      }
    },
    define: { 'process.env.NODE_ENV': '"production"', 'process.env': '{}' },
    build: {
      emptyOutDir: true,
      outDir: path.join(out, 'bundle'),
      lib: { entry, formats: ['iife'], name: 'Folders', fileName: 'folder' }
    }
  })
  const service = path.join(out, 'service.mts')
  fs.writeFileSync(
    service,
    `export {LibraryDatabase} from ${JSON.stringify(path.join(ref, 'src/main/library/libraryDatabase.ts'))};export {projectCoreTrack} from ${JSON.stringify(path.join(ref, 'src/core/projections.ts'))}`
  )
  req('esbuild').buildSync({
    entryPoints: [service],
    bundle: true,
    platform: 'node',
    format: 'cjs',
    target: 'es2022',
    external: ['electron', 'node:*'],
    define: {
      'import.meta.url': JSON.stringify(pathToFileURL(path.join(out, 'source-service.cjs')).href)
    },
    outfile: path.join(out, 'source-service.cjs')
  })
  const files = fs.readdirSync(path.join(out, 'bundle'))
  fs.writeFileSync(
    path.join(out, 'index.html'),
    `<!doctype html><html data-theme=dark><meta charset=utf-8><link rel=stylesheet href="bundle/${files.find((f) => f.endsWith('.css'))}"><style>html,body,#app{height:100%;margin:0}body{background:var(--te-bg-base,#171819)}#app{display:flex;flex-direction:column;margin-top:40px;height:calc(100% - 40px)}</style><div id=app></div><script>window.folderWire=(n,p)=>require('electron').ipcRenderer.invoke('folder-read',n,p)</script><script src="bundle/${files.find((f) => f.endsWith('.js'))}"></script></html>`
  )
  fs.writeFileSync(path.join(out, 'capture.cjs'), '(' + capture.toString() + ')()')
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', path.join(out, 'capture.cjs')], {
    cwd: out,
    windowsHide: true,
    stdio: 'inherit',
    env,
    timeout: 90000
  })
}
function capture() {
  const { app, BrowserWindow, ipcMain } = require('electron'),
    fs = require('node:fs'),
    path = require('node:path'),
    assert = require('node:assert/strict')
  const { LibraryDatabase, projectCoreTrack } = require('./source-service.cjs')
  app.setPath('userData', fs.mkdtempSync(path.join(__dirname, 'source-profile-')))
  app.commandLine.appendSwitch('force-device-scale-factor', '1')
  app.commandLine.appendSwitch('disable-renderer-backgrounding')
  app
    .whenReady()
    .then(async () => {
      const db = new LibraryDatabase(':memory:'),
        root = 'D:/FolderFixture/Collection',
        folders = [root, root + '/100%_Live/Set']
      const tracks = [
        ['a', '100%_Live/Set', 'Glass Sonata'],
        ['b', '100%_Live', 'Arrival'],
        ['c', '100XXLive', 'Interlude'],
        ['d', '100%_Live/Set', 'Finale']
      ].map(([id, d, title]) => ({
        id,
        title,
        artist: 'Atlas Quartet',
        album: 'Night Sessions',
        format: 'WAV',
        duration: 12,
        source: 'local',
        fileName: id + '.wav',
        filePath: root + '/' + d + '/' + id + '.wav',
        dir: root + '/' + d,
        sampleRate: 48000,
        bitDepth: 16,
        size: 2304044,
        cover: null
      }))
      db.replaceDocument({ version: 2, revision: 1, tracks, folders, exclusions: [] })
      ipcMain.handle('folder-read', (_e, n, p) => {
        if (n === 'fixture') return { tracks, folders }
        if (n === 'library.metadata')
          return { revision: 1, trackCount: tracks.length, folders, exclusions: [] }
        if (n === 'library.collections') return db.queryCollections(p.kind, p.query)
        if (n === 'library.tracks') {
          const page = db.queryTracks(p)
          return { ...page, tracks: page.tracks.map((t) => projectCoreTrack(t)) }
        }
        throw Error(n)
      })
      const win = new BrowserWindow({
        width: 1264,
        height: 727,
        show: false,
        frame: false,
        focusable: false,
        skipTaskbar: true,
        webPreferences: {
          offscreen: true,
          backgroundThrottling: false,
          nodeIntegration: true,
          contextIsolation: false
        }
      })
      const js = (s) => win.webContents.executeJavaScript(s),
        sleep = (ms) => new Promise((r) => setTimeout(r, ms))
      const wait = async (s) => {
        for (let i = 0; i < 100; i++) {
          if (await js(s)) return
          await sleep(90)
        }
        throw Error(s + ' / ' + (await js('window.fixtureError || document.body.innerText')))
      }
      const snap = async (n) => {
        await sleep(300)
        assert(!win.isVisible() && !win.isFocused())
        fs.writeFileSync(
          path.join(__dirname, 'electron-' + n + '.png'),
          (await win.webContents.capturePage()).toPNG()
        )
        fs.writeFileSync(
          path.join(__dirname, 'source-' + n + '.json'),
          JSON.stringify(
            await js(
              "({text:document.querySelector('.song-list').innerText,cards:[...document.querySelectorAll('.folder-card')].map(e=>({name:e.querySelector('.playlist-name').innerText,count:e.querySelector('.playlist-count').innerText,bounds:e.getBoundingClientRect().toJSON()}))})"
            ),
            null,
            2
          )
        )
      }
      await win.loadFile(path.join(__dirname, 'index.html'))
      await wait("document.querySelectorAll('.folder-card').length===4")
      await snap('grid')
      await js(
        "[...document.querySelectorAll('.folder-card')].find(e=>e.querySelector('.playlist-name').innerText==='100%_live').click()"
      )
      await wait(
        "document.body.innerText.includes('Glass Sonata')&&document.body.innerText.includes('Arrival')"
      )
      await snap('detail')
      assert(!(await js("document.querySelector('.song-list').innerText")).includes('Interlude'))
      await win.reload()
      await wait("document.querySelectorAll('.folder-card').length===4")
      await js(
        "(()=>{const i=document.querySelector('.search-input');i.value='Glass';i.dispatchEvent(new Event('input',{bubbles:true}))})()"
      )
      await wait("document.querySelectorAll('.folder-card').length===3")
      await snap('search')
      db.close()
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
