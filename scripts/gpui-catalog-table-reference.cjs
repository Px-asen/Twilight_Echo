'use strict'
const fs = require('node:fs'),
  path = require('node:path')
async function build(ref, out, removed) {
  const { createRequire } = require('node:module'),
    { pathToFileURL } = require('node:url'),
    { execFileSync } = require('node:child_process')
  const req = createRequire(path.join(ref, 'package.json')),
    root = path.join(ref, 'src/renderer/src')
  const { build } = await import(pathToFileURL(req.resolve('vite'))),
    vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')))).default
  await build({
    root: ref,
    configFile: false,
    logLevel: 'error',
    plugins: [
      {
        name: 'player-boundary',
        enforce: 'pre',
        resolveId(s) {
          if (/\/stores\/usePlayerStore(?:\.ts)?$/.test(s)) return '\0fixture-player'
        },
        load(s) {
          if (s === '\0fixture-player')
            return 'export const usePlayerStore=()=>window.catalogPlayer'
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
      emptyOutDir: false,
      lib: {
        entry: path.join(__dirname, 'fixtures/catalog-table-reference.mjs'),
        formats: ['iife'],
        name: 'OriginalCatalog',
        fileName: 'catalog'
      }
    }
  })
  const svc = path.join(out, 'service.mts')
  fs.writeFileSync(
    svc,
    `export {LibraryDatabase} from ${JSON.stringify(path.join(ref, 'src/main/library/libraryDatabase.ts'))};export {projectCoreTrack} from ${JSON.stringify(path.join(ref, 'src/core/projections.ts'))}`
  )
  req('esbuild').buildSync({
    entryPoints: [svc],
    bundle: true,
    platform: 'node',
    format: 'cjs',
    external: ['electron', 'node:*'],
    define: { 'import.meta.url': JSON.stringify(pathToFileURL(svc).href) },
    outfile: path.join(out, 'service.cjs')
  })
  fs.writeFileSync(
    path.join(out, 'preload.cjs'),
    "const {contextBridge,ipcRenderer}=require('electron');contextBridge.exposeInMainWorld('catalogQuery',(op,q)=>ipcRenderer.invoke('catalog-read',op,q))"
  )
  const files = fs.readdirSync(path.join(out, 'bundle'))
  fs.writeFileSync(
    path.join(out, 'index.html'),
    '<!doctype html><html data-theme="pureWhite" data-te-motion="off"><meta charset="utf-8">' +
      files
        .filter((x) => x.endsWith('.css'))
        .map((x) => '<link rel="stylesheet" href="bundle/' + x + '">')
        .join('') +
      '<style>body{margin:0}#app{height:100vh}</style><body><div id="app"></div><script src="bundle/' +
      files.find((x) => x.endsWith('.js')) +
      '"></script>'
  )
  const env = { ...process.env, TWILIGHT_CATALOG_REMOVED: removed || '' }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', __filename, out], {
    cwd: ref,
    windowsHide: true,
    env,
    timeout: 90000,
    stdio: 'inherit'
  })
}
async function capture(out) {
  const { app, BrowserWindow, ipcMain } = require('electron'),
    assert = require('node:assert/strict')
  app.setPath('userData', path.join(out, 'profile'))
  app.commandLine.appendSwitch('disable-background-networking')
  await app.whenReady()
  const { LibraryDatabase, projectCoreTrack } = require(path.join(out, 'service.cjs')),
    db = new LibraryDatabase(':memory:')
  const tracks = require('./fixtures/catalog-table-tracks.json').map(
    ([id, title, artist, album, sampleRate, bitDepth, duration]) => ({
      id,
      title,
      artist,
      album,
      sampleRate,
      bitDepth,
      duration,
      source: 'local',
      format: 'wav',
      filePath: 'C:/Music/' + id + '.wav',
      fileName: id + '.wav',
      dir: 'C:/Music',
      size: 0,
      cover: null,
      lyrics: null
    })
  )
  const exclusions = process.env.TWILIGHT_CATALOG_REMOVED
    ? JSON.parse(fs.readFileSync(process.env.TWILIGHT_CATALOG_REMOVED, 'utf8'))
    : []
  db.replaceDocument({ version: 2, revision: 1, tracks, folders: ['C:/Music'], exclusions })

  ipcMain.handle('catalog-read', (_, op, q) => {
    if (op === 'tags.list') return db.tagsList(q)
    if (op === 'library.metadata') return db.getMetadata()
    if (op !== 'library.tracks') throw Error(op)
    const p = db.queryTracks(q)
    return { ...p, tracks: p.tracks.map((t) => projectCoreTrack(t)) }
  })
  const w = new BrowserWindow({
    width: 1264,
    height: 727,
    useContentSize: true,
    show: false,
    webPreferences: {
      preload: path.join(out, 'preload.cjs'),
      offscreen: true,
      backgroundThrottling: false
    }
  })
  w.webContents.session.webRequest.onBeforeRequest((q, cb) =>
    cb({ cancel: /^https?:/.test(q.url) })
  )
  const js = (s) => w.webContents.executeJavaScript(s),
    sleep = (ms) => new Promise((r) => setTimeout(r, ms))
  const receipt = {}
  async function snap(name) {
    await sleep(320)
    assert(!w.isVisible() && !w.isFocused())
    receipt[name] = await js(
      `({rows:[...document.querySelectorAll('.track-row')].map(x=>({title:x.querySelector('.track-title')?.textContent.trim(),selected:x.getAttribute('aria-selected'),bounds:x.getBoundingClientRect().toJSON()})),columns:[...document.querySelectorAll('th')].map(x=>x.textContent.trim()),selected:document.querySelector('.selection-count')?.textContent.trim()})`
    )
    fs.writeFileSync(
      path.join(out, 'electron-' + name + '.png'),
      (await w.webContents.capturePage()).toPNG()
    )
  }
  try {
    await w.loadURL(require('node:url').pathToFileURL(path.join(out, 'index.html')).href)
    await js('catalogReady')
    for (let i = 0; i < 50 && !(await js("!!document.querySelector('.track-row')")); i++)
      await sleep(80)
    if (process.env.TWILIGHT_CATALOG_REMOVED) {
      await js("document.querySelector('.library-tools-trigger').click()")
      await js(
        "const b=[...document.querySelectorAll('.library-tools-option')].find(b=>b.textContent.includes('已移除'));b.dispatchEvent(new MouseEvent('mousedown',{bubbles:true}))"
      )
      await snap('removed')
      const rows = await js(
        "Array.from(document.querySelectorAll('.excluded-track-row'),r=>({title:r.querySelector('strong').textContent,filePath:r.querySelector('.excluded-track-path').textContent.trim()}))"
      )
      assert.deepEqual(rows.map((r) => r.filePath).sort(), exclusions.map((r) => r.filePath).sort())
      fs.writeFileSync(path.join(out, 'readback.json'), JSON.stringify(rows, null, 2))
      return
    }
    await snap('table')
    assert(receipt.table.rows.length > 2)
    await js(
      "const r=document.querySelectorAll('.track-row')[1];r.focus();r.dispatchEvent(new KeyboardEvent('keydown',{bubbles:true,key:' '}));"
    )
    await snap('selection')
    assert.equal(receipt.selection.selected, '已选择 1 首')
    await js(
      "document.querySelectorAll('.track-row')[2].dispatchEvent(new MouseEvent('click',{bubbles:true}));"
    )
    await snap('two')
    assert.equal(receipt.two.selected, '已选择 2 首')
    await js(
      "document.querySelector('.selection-btn.ghost').click();document.querySelector('.library-filter-trigger').click()"
    )
    await snap('filters')
    await js(
      "const f=document.querySelector('.library-filter-panel input[type=number]');f.value='44100';f.dispatchEvent(new Event('change',{bubbles:true}));document.querySelector('.library-filter-trigger').click()"
    )
    await snap('filtered')
    assert.equal(receipt.filtered.rows.length, 6)
    fs.writeFileSync(path.join(out, 'readback.json'), JSON.stringify(receipt, null, 2))
  } finally {
    w.destroy()
    app.quit()
  }
}
if (process.versions.electron) {
  capture(path.resolve(process.argv.at(-1))).catch((e) => {
    console.error(e)
    require('electron').app.exit(1)
  })
} else {
  const [ref, out, removed] = process.argv.slice(2).map((p) => path.resolve(p))
  fs.mkdirSync(out, { recursive: true })
  build(ref, out, removed).catch((e) => {
    console.error(e)
    process.exitCode = 1
  })
}
