'use strict'
// Offscreen Electron mounts the original Vue component and queries the original SQLite graph.
// Only the renderer/host transport is replaced; both search scopes and relation counts come from SQL.
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process'),
  { createRequire } = require('node:module'),
  { pathToFileURL } = require('node:url')
const { stageDefaultTheme, applyDefaultTheme } = require('./gpui-settings-source-theme.cjs')
const personal = () =>
  process.env.TWILIGHT_GPUI_PERSONAL_PEOPLE_PROBE
    ? require('./gpui-people-personal-reference.cjs')
    : null
const performance = !!process.env.TWILIGHT_GPUI_PERFORMANCE_PROBE
async function prepare(ref, out) {
  const req = createRequire(path.join(ref, 'package.json')),
    root = path.join(ref, 'src/renderer/src'),
    mod = path.join(ref, 'src/main/library/libraryDatabaseExploration.ts')
  fs.mkdirSync(out, { recursive: true })
  const original = fs.readFileSync(
    path.join(ref, 'src/main/library/libraryDatabaseExploration.test.ts'),
    'utf8'
  )
  const setup = original.match(
    /sql\.exec\(`(PRAGMA foreign_keys=ON;CREATE TABLE catalog_state[\s\S]+?)`\)/
  )
  assert(setup, 'reference SQLite fixture changed')
  fs.writeFileSync(path.join(out, 'test-schema.sql'), setup[1])
  const esbuild = require('esbuild')
  await (
    personal() || (performance ? require('./gpui-people-personal-reference.cjs') : null)
  )?.prepare({ ref, out, req, esbuild })
  esbuild.buildSync({
    entryPoints: [mod],
    bundle: true,
    platform: 'node',
    format: 'cjs',
    outfile: path.join(out, 'source-reader.cjs')
  })
  const entry = path.join(out, 'panel.ts'),
    bundle = path.join(out, 'bundle')
  fs.writeFileSync(
    entry,
    `
 import '@renderer/assets/main.css';import {createApp,h,ref} from 'vue';
 import Search from '@renderer/components/music-exploration/MusicExplorationSearch.vue';
 window.startPeople=()=>{document.documentElement.dataset.theme='dark';const text=ref('Nocturne');createApp({render:()=>h(Search,{query:text.value})}).mount('#app');}`
  )
  const { build } = await import(pathToFileURL(req.resolve('vite')).href),
    vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')).href)).default
  await build({
    configFile: false,
    logLevel: 'error',
    root: ref,
    plugins: [
      {
        name: 'actual-source-db-transport',
        enforce: 'pre',
        resolveId(id) {
          if (id.endsWith('stores/coreConnection.ts')) return '\0statsTransport'
        },
        load(id) {
          if (id === '\0statsTransport')
            return `import {ref} from 'vue';const state=ref({epoch:'reference',explorationRevision:1,pluginsRevision:1,catalogRevision:1,libraryRevision:1,entityMetadataRevision:1});
 window.refreshPeople=()=>state.value.explorationRevision++;export const useCoreConnection=()=>({state,query:async(op,q)=>{const response=await window.people.read(op,q);if(response?.__sourceError)throw Object.assign(Error(response.__sourceError),{code:response.code});return response},command:async(op,q)=>{const response=await window.people.read(op,q);if(response?.__sourceError)throw Object.assign(Error(response.__sourceError),{code:response.code});return response}})`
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
    build: {
      outDir: bundle,
      emptyOutDir: false,
      minify: false,
      lib: { entry, formats: ['iife'], name: 'PeopleFixture', fileName: 'people' }
    }
  })
  const files = fs.readdirSync(bundle)
  fs.writeFileSync(
    path.join(out, 'index.html'),
    '<!doctype html><html><head><meta charset="utf-8"><link rel="stylesheet" href="bundle/' +
      files.find((x) => x.endsWith('.css')) +
      '"><style>body{overflow:auto}#app{padding:32px 48px;width:100%;box-sizing:border-box}</style></head><body><div id="app"></div><script>window.process={env:{}}</script><script src="bundle/' +
      files.find((x) => x.endsWith('.iife.js')) +
      '"></script></body></html>'
  )
  stageDefaultTheme(ref, out)
  fs.writeFileSync(
    path.join(out, 'preload.cjs'),
    "const {contextBridge,ipcRenderer}=require('electron');contextBridge.exposeInMainWorld('people',{read:(op,q)=>ipcRenderer.invoke('graph:read',op,q)})"
  )
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', __filename, out], {
    stdio: 'inherit',
    env,
    windowsHide: true,
    timeout: 90000
  })
}
async function capture(out) {
  const { app, ipcMain, BrowserWindow } = require('electron'),
    { DatabaseSync } = require('node:sqlite')
  app.setPath('userData', path.join(out, 'profile'))
  app.commandLine.appendSwitch('force-device-scale-factor', '1')
  const { EXPLORATION_SCHEMA_SQL, LibraryDatabaseExploration } = require(
    path.join(out, 'source-reader.cjs')
  )
  const disk = performance ? fs.mkdtempSync(path.join(out, 'sqlite-')) : null,
    dbFile = disk ? path.join(disk, 'graph.db') : ':memory:'
  const sql = new DatabaseSync(dbFile)
  sql.exec(fs.readFileSync(path.join(out, 'test-schema.sql'), 'utf8'))
  sql.exec(EXPLORATION_SCHEMA_SQL)
  sql.exec(
    "INSERT INTO tracks VALUES('noct-track');INSERT INTO catalog_sources VALUES('noct-source','local','noct-track','noct-rec',NULL);"
  )
  sql.exec(fs.readFileSync(path.join(__dirname, 'fixtures/people-search.sql'), 'utf8'))
  sql.exec(
    "INSERT INTO catalog_entities VALUES('noct-perf','performance','Nocturne 00','','manual');INSERT INTO music_exploration_refs VALUES('twilight','performance','manual','noct-perf','noct-perf');INSERT INTO music_exploration_sets VALUES('perf-set','noct-perf','twilight','manual-performance',1,0,'manual');INSERT INTO music_exploration_relations VALUES('perf-work','perf-set','noct-work','noct-perf','work_performance',0,'{}'),('perf-rec','perf-set','noct-perf','noct-rec','performance_recording',0,'{}');"
  )
  const reader = new LibraryDatabaseExploration({
    sql,
    contentRevision: () => 1,
    metadataRevision: () => 1,
    transaction: (fn) => {
      if (sql.isTransaction) return fn()
      sql.exec('BEGIN IMMEDIATE')
      try {
        const v = fn()
        sql.exec('COMMIT')
        return v
      } catch (e) {
        sql.exec('ROLLBACK')
        throw e
      }
    }
  })
  const personalTransport = await (
    personal() || (performance ? require('./gpui-people-personal-reference.cjs') : null)
  )?.connect({ out, sql, reader })
  const seen = {}
  await app.whenReady()
  const win = new BrowserWindow({
    width: 1264,
    height: 727,
    frame: false,
    useContentSize: true,
    show: false,
    focusable: false,
    skipTaskbar: true,
    webPreferences: {
      offscreen: true,
      backgroundThrottling: false,
      preload: path.join(out, 'preload.cjs')
    }
  })
  ipcMain.handle('graph:read', (event, op, q) => {
    assert.equal(event.sender, win.webContents)
    if (personalTransport) {
      const r = personalTransport(op, q)
      if (r !== undefined) return r
    }
    const method = {
      'exploration.performance.save': 'performanceSave',
      'exploration.performance.delete': 'performanceDelete',
      'exploration.query': 'query',
      'exploration.detail': 'detail',
      'exploration.relations': 'relations',
      'exploration.participation': 'participation'
    }[op]
    assert(method, op)
    try {
      const r = reader[method](q)
      seen[op] = r
      return r
    } catch (e) {
      return { __sourceError: e.message, code: e.code }
    }
  })
  const wc = win.webContents,
    js = async (s) => {
      try {
        return await wc.executeJavaScript(s)
      } catch (e) {
        throw Error(s + ': ' + e.message)
      }
    }
  wc.on('console-message', (e) => {
    if (e.level === 'error') console.error(e.message)
  })
  wc.setAudioMuted(true)
  await win.loadFile(path.join(out, 'index.html'))
  await js('startPeople()')
  await js(applyDefaultTheme(out))
  const delay = (n) => new Promise((r) => setTimeout(r, n)),
    wait = async (cb) => {
      for (let i = 0; i < 150; i++) {
        if (await cb()) return
        await delay(30)
      }
      throw Error('State did not settle: ' + (await js('document.body.innerText')))
    }
  const b = (t) =>
    js(
      '[...document.querySelectorAll("button")].find(e=>e.innerText.trim()===' +
        JSON.stringify(t) +
        ').click()'
    )
  async function snap(n) {
    await delay(120)
    assert(!win.isVisible() && !win.isFocused())
    fs.writeFileSync(path.join(out, 'electron-' + n + '.png'), (await wc.capturePage()).toPNG())
    fs.writeFileSync(
      path.join(out, 'electron-' + n + '.json'),
      JSON.stringify(
        {
          page: seen['exploration.query'],
          detail: seen['exploration.detail'],
          text: await js('document.body.innerText'),
          rect: await js(
            "document.querySelector('.exploration-search').getBoundingClientRect().toJSON()"
          )
        },
        null,
        2
      )
    )
  }
  if (personal() || performance) {
    const run = personal() || require('./gpui-performance-reference.cjs')
    const key = async (selector, keyCode, modifiers = []) => {
      assert(!win.isVisible() && !win.isFocused())
      if (!wc.debugger.isAttached()) {
        wc.debugger.attach('1.3')
        await wc.debugger.sendCommand('Emulation.setFocusEmulationEnabled', { enabled: true })
      }
      await js(`document.querySelector(${JSON.stringify(selector)}).focus()`)
      wc.sendInputEvent({ type: 'keyDown', keyCode, modifiers })
      if (!modifiers.length && ['Enter', 'Space'].includes(keyCode)) {
        wc.sendInputEvent({ type: 'char', keyCode: keyCode === 'Enter' ? '\r' : ' ' })
      }
      wc.sendInputEvent({ type: 'keyUp', keyCode, modifiers })
      await delay(60)
      assert(!win.isVisible() && !win.isFocused())
    }
    await run.exercise({ out, sql, dbFile, reader, js, b, wait, snap, seen, key })
    win.destroy()
    sql.close()
    app.quit()
    return
  }
  await wait(() => seen['exploration.query']?.total === 13)
  await snap('library')
  await b('下一页')
  await wait(() => seen['exploration.query'].offset === 10)
  await snap('next')
  await js(
    "const select=document.querySelector('select');select.value='catalog';select.dispatchEvent(new Event('change',{bubbles:true}))"
  )
  await wait(() => seen['exploration.query'].total === 15)
  await snap('catalog')
  await js(
    "Array.from(document.querySelectorAll('.exploration-search > ul button')).find(e=>e.innerText.includes('演绎')).click()"
  )
  await wait(() => seen['exploration.relations']?.total > 0)
  await snap('performance')
  await b('收起详情')
  sql.exec('UPDATE music_exploration_state SET revision=revision+1')
  await b('下一页')
  await wait(() => js("document.body.innerText.includes('变化')"))
  await snap('stale')
  await b('重新读取')
  await wait(() => js("!!document.querySelector('.exploration-search > ul')"))
  sql
    .prepare(
      "UPDATE music_exploration_relations SET payload=json_set(payload,'$.usage',json(?)) WHERE id='noct-written'"
    )
    .run(JSON.stringify({ display: true, cache: true, expiresAt: Date.now() + 900 }))
  sql.exec('UPDATE music_exploration_state SET revision=revision+1')
  await js('refreshPeople()')
  await wait(() => js("document.body.innerText.includes('资料缓存已到期')"))
  await snap('expired')
  await b('重新读取')
  await wait(() => js("!!document.querySelector('.exploration-search > ul')"))
  await snap('retried')
  win.destroy()
  sql.close()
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
