'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { createRequire } = require('node:module')
const { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')

async function main() {
  const [reference, native, output] = process.argv.slice(2).map(p => path.resolve(p))
  fs.mkdirSync(output, { recursive: true })
  const req = createRequire(path.join(reference, 'package.json'))
  fs.copyFileSync(path.join(native, 'fixture.json'), path.join(output, 'fixture.json'))
  const entry = path.join(output, 'entry.mjs')
  fs.writeFileSync(entry, `
import {createApp,h,ref,nextTick} from 'vue'
import {createPinia,setActivePinia} from 'pinia'
import SongList from '@renderer/components/SongList.vue'
import {installMusicCoreFixture} from '@renderer/components/musicCore.fixture.mjs'
import '@renderer/assets/base.css'
import '@renderer/assets/primeicons.css'
import '@renderer/assets/icon-fonts.ts'
async function boot(){
 const pinia=createPinia();setActivePinia(pinia)
 const db=(name,payload)=>window.collectionWire(name,payload)
 const tracks=await db('fixture',{})
 window.api={library:{getStorageMode:async()=>'sqlite',onChanged:()=>()=>{}},data:{loadPlaybackBookmarks:async()=>null},providers:{list:async()=>[]}}
 await installMusicCoreFixture({localTracks:tracks,revision:1,authoritative:[],recentTracks:[]})
 const other=window.api.core.request
 window.api.core.request=(id,r)=>['library.collections','library.tracks','library.metadata'].includes(r.name)?db(r.name,r.payload).then(value=>({ok:true,value})):other(id,r)
 const category=ref('albums'),filter=ref(null)
 window.collectionRoute=async(c)=>{category.value=c;filter.value=null;await nextTick()}
 window.collectionOpened=[]
 const app=createApp({render:()=>h(SongList,{category:category.value,filter:filter.value,hasPlayer:false,transitionName:'none',onSelectView:(c,f)=>{window.collectionOpened.push({category:c,filter:f});category.value=c;filter.value=f}})})
 app.use(pinia);app.config.errorHandler=e=>window.fixtureError=e.stack;app.mount('#app')
}boot().catch(e=>window.fixtureError=e.stack)
`)
  const { build } = await import(pathToFileURL(req.resolve('vite')))
  const vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')))).default
  await build({ root: reference, configFile: false, logLevel: 'error', plugins: [vue()],
    resolve: { alias: { '@renderer': path.join(reference, 'src/renderer/src'), vue: req.resolve('vue/dist/vue.esm-bundler.js'), pinia: path.join(path.dirname(req.resolve('pinia/package.json')), 'dist/pinia.mjs') } },
    define: { 'process.env.NODE_ENV': '"production"', 'process.env': '{}' },
    build: { outDir: path.join(output, 'bundle'), emptyOutDir: true, lib: { entry, formats: ['iife'], name: 'Collections', fileName: 'collections' } } })
  const service = path.join(output, 'service.mts')
  fs.writeFileSync(service, `export {LibraryDatabase} from ${JSON.stringify(path.join(reference, 'src/main/library/libraryDatabase.ts'))};export {projectCoreTrack} from ${JSON.stringify(path.join(reference, 'src/core/projections.ts'))}`)
  req('esbuild').buildSync({ entryPoints: [service], bundle: true, platform: 'node', format: 'cjs', target: 'es2022', external: ['electron', 'node:*'], outfile: path.join(output, 'service.cjs'), define: { 'import.meta.url': JSON.stringify(pathToFileURL(path.join(output, 'service.cjs')).href) } })
  const files = fs.readdirSync(path.join(output, 'bundle'))
  fs.writeFileSync(path.join(output, 'index.html'), `<!doctype html><html data-theme="pureWhite"><meta charset="utf-8"><link rel="stylesheet" href="bundle/${files.find(f => f.endsWith('.css'))}"><style>html,body,#app{height:100%;margin:0}body{background:var(--te-bg-base)}#app{height:calc(100% - 40px);margin-top:40px;display:flex;flex-direction:column}.song-list{height:100%;padding-top:20px}</style><div id="app"></div><script>window.collectionWire=(n,p)=>require('electron').ipcRenderer.invoke('collection-read',n,p)</script><script src="bundle/${files.find(f => f.endsWith('.js'))}"></script></html>`)
  fs.writeFileSync(path.join(output, 'capture.cjs'), '(' + capture.toString() + ')()')
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs')], { cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 120000 })
}
function capture() {
  const { app, BrowserWindow, ipcMain } = require('electron')
  const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict')
  const { LibraryDatabase, projectCoreTrack } = require('./service.cjs')
  app.setPath('userData', fs.mkdtempSync(path.join(__dirname, 'profile-')))
  app.commandLine.appendSwitch('force-device-scale-factor', '1')
  app.commandLine.appendSwitch('disable-renderer-backgrounding')
  app.whenReady().then(async () => {
    const db = new LibraryDatabase(':memory:')
    const tracks = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixture.json'), 'utf8')).map(t => ({ ...t, cover: 'data:image/png;base64,' + fs.readFileSync(t.cover).toString('base64') }))
    db.replaceDocument({ version: 2, revision: 1, tracks, folders: [], exclusions: [] })
    ipcMain.handle('collection-read', (_e, name, p) => {
      if (name === 'fixture') return tracks
      if (name === 'library.metadata') return { revision: 1, trackCount: tracks.length, folders: [], exclusions: [] }
      if (name === 'library.collections') return db.queryCollections(p.kind, p.query)
      if (name === 'library.tracks') { const page = db.queryTracks(p); return { ...page, tracks: page.tracks.map(t => projectCoreTrack(t)) } }
      throw Error(name)
    })
    const w = new BrowserWindow({ width: 1264, height: 727, show: false, focusable: false, frame: false, skipTaskbar: true, webPreferences: { offscreen: true, backgroundThrottling: false, nodeIntegration: true, contextIsolation: false } })
    w.webContents.debugger.attach('1.3')
    const key = async (key, code, vk, text) => {
      for (const type of ['keyDown', 'keyUp']) await w.webContents.debugger.sendCommand('Input.dispatchKeyEvent', { type, key, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, ...(type === 'keyDown' ? { text, unmodifiedText: text } : {}) })
    }
    const js = code => w.webContents.executeJavaScript(code), sleep = ms => new Promise(r => setTimeout(r, ms))
    const wait = async code => { for (let i = 0; i < 100; i++) { if (await js(code)) return; await sleep(50) } throw Error(code + ' / ' + await js('window.fixtureError || document.body.innerText')) }
    const shot = async name => {
      await sleep(250); assert(!w.isVisible() && !w.isFocused())
      const state = await js(`({surface:{color:getComputedStyle(document.querySelector('.song-list')).backgroundColor,image:getComputedStyle(document.querySelector('.song-list')).backgroundImage,library:getComputedStyle(document.documentElement).getPropertyValue('--te-library-bg')},text:document.body.innerText,opened:window.collectionOpened,preferences:localStorage.getItem('twilight-echo:library-collection-view:v1'),scroll:document.querySelector('.song-list').scrollTop,cards:[...document.querySelectorAll('.local-album-card,.artist-card')].map(e=>({text:e.innerText,index:e.dataset.collectionIndex,bounds:e.getBoundingClientRect().toJSON()}))})`)
      assert(state.cards.length < 100, 'original grid lost virtualization')
      fs.writeFileSync(path.join(__dirname, `electron-${name}.png`), (await w.webContents.capturePage()).toPNG())
      fs.writeFileSync(path.join(__dirname, `electron-${name}.json`), JSON.stringify(state, null, 2))
    }
    const route = async (category, total) => { await js(`window.collectionRoute(${JSON.stringify(category)})`); await wait(`document.body.innerText.includes(${JSON.stringify('共 ' + total)}) && document.querySelector(${JSON.stringify(category === 'albums' ? '.local-album-card' : '.artist-card')})`) }
    const setGenre = async value => { await js(`(()=>{const e=document.querySelector('input[aria-label="按流派筛选"]');e.value=${JSON.stringify(value)};e.dispatchEvent(new Event('input',{bubbles:true}))})()`); await sleep(650) }
    await w.loadFile(path.join(__dirname, 'index.html'))
    await wait("document.querySelectorAll('.local-album-card').length>0")
    await shot('albums-wide')
    await js("[...document.querySelectorAll('.az-index button')].find(e=>e.textContent.trim()==='M').click()")
    await sleep(400); await shot('albums-letter-m')
    assert(await js("document.querySelector('.song-list').scrollTop>1000"))
    assert(await js("(()=>{const e=document.querySelector('.local-album-card[data-collection-index=\"192\"]');e.focus();return document.activeElement===e})()"))
    await key('Enter', 'Enter', 13, '\r')
    await wait('window.collectionOpened.length===1'); await shot('album-enter')
    await route('albums', 416); await setGenre('jazz'); await shot('albums-jazz')
    await js("(()=>{const e=document.querySelector('select[aria-label=\"排序方式\"]');e.value='added-newest';e.dispatchEvent(new Event('change',{bubbles:true}))})()")
    await sleep(600); await shot('albums-added')
    await route('artists', 416); await shot('artists-wide')
    await js("document.querySelector('.artist-card').focus()")
    await key(' ', 'Space', 32, ' ')
    await wait('window.collectionOpened.length===2'); await shot('artist-space')
    w.setSize(820, 720); await route('albums', 208); await shot('albums-narrow')
    await route('artists', 416); await shot('artists-narrow')
    await setGenre('does-not-exist'); await shot('artists-empty'); await setGenre('')
    const reads = []
    for (const kind of ['albums', 'artists']) for (const sort of ['name-asc', 'name-desc', 'added-newest', 'added-oldest']) for (const genre of ['', 'jazz', 'Rock', 'does-not-exist']) {
      const query = { sort: sort.startsWith('added-') ? 'addedAt' : 'title', direction: ['name-desc', 'added-newest'].includes(sort) ? 'desc' : 'asc', collectionGenre: genre, genreSeparators: ';', limit: 1000 }
      const page = db.queryCollections(kind, query)
      while (page.items.length < page.total) {
        const next = db.queryCollections(kind, { ...query, offset: page.items.length })
        assert(next.items.length > 0)
        page.items.push(...next.items)
      }
      reads.push({ kind, sort, genre, total: page.total, names: page.items.map(i => i.name), counts: page.items.map(i => i.trackCount) })
    }
    fs.writeFileSync(path.join(__dirname, 'query-readback.json'), JSON.stringify(reads, null, 2))
    db.close(); w.destroy(); app.quit()
  }).catch(e => { console.error(e); app.exit(1) })
}
main().catch(e => { console.error(e); process.exitCode = 1 })
