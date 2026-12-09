'use strict'
// Source component + production SQLite coordinator, utility-process scanner and real fixture WAVs.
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
  const { build } = await import(pathToFileURL(req.resolve('vite'))),
    vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')))).default
  await build({
    configFile: false,
    root: ref,
    logLevel: 'error',
    plugins: [
      {
        name: 'original-import-ports',
        enforce: 'pre',
        resolveId(id, importer) {
          if (!importer?.replaceAll('\\', '/').split('?')[0].endsWith('/ImportDialog.vue')) return
          return {
            '../stores/useMusicStore': '\0music',
            '../stores/useSettingsStore': '\0settings',
            '../stores/coreConnection.ts': '\0core'
          }[id]
        },
        load(id) {
          return {
            '\0music': 'export const useMusicStore=()=>window.auditMusic',
            '\0settings': 'export const useSettingsStore=()=>window.auditSettings',
            '\0core': 'export const useCoreConnection=()=>window.auditCore'
          }[id]
        }
      },
      vue()
    ],
    resolve: { alias: { '@renderer': root, vue: req.resolve('vue/dist/vue.esm-bundler.js') } },
    define: { 'process.env.NODE_ENV': '"production"' },
    build: {
      outDir: path.join(out, 'bundle'),
      emptyOutDir: true,
      lib: {
        entry: path.join(__dirname, 'fixtures/gpui-local-import.mjs'),
        formats: ['iife'],
        name: 'Import',
        fileName: 'app'
      }
    }
  })
  const modules = {
    LibraryDatabase: 'libraryDatabase',
    LibraryDatabaseScanCoordinator: 'libraryDatabaseScanCoordinator',
    LocalLibraryScanServiceClient: 'libraryScanServiceClient'
  }
  fs.writeFileSync(
    path.join(out, 'original.mts'),
    Object.entries(modules)
      .map(
        ([type, file]) =>
          'export {' +
          type +
          '} from ' +
          JSON.stringify(path.join(ref, 'src/main/library', file + '.ts'))
      )
      .join(';') +
      ';export {CoreScanService} from ' +
      JSON.stringify(path.join(ref, 'src/core/library/scanService.ts'))
  )
  req('esbuild').buildSync({
    entryPoints: [path.join(out, 'original.mts')],
    bundle: true,
    platform: 'node',
    target: 'es2022',
    format: 'cjs',
    external: ['electron', 'node:*'],
    define: {
      'import.meta.url': JSON.stringify(pathToFileURL(path.join(out, 'service.cjs')).href)
    },
    outfile: path.join(out, 'service.cjs')
  })
  const files = fs.readdirSync(path.join(out, 'bundle'))
  fs.writeFileSync(
    path.join(out, 'index.html'),
    `<!doctype html><html data-theme="dark"><meta charset="utf-8"><link rel=stylesheet href="bundle/${files.find((f) => f.endsWith('.css'))}"><style>html,body{margin:0;background:#181818;color:#eee}.modal-overlay,.import-dialog{animation:none!important;transition:none!important}</style><div id="app"></div><script src="bundle/${files.find((f) => f.endsWith('.js'))}"></script></html>`
  )
  fs.writeFileSync(
    path.join(out, 'preload.cjs'),
    "const {contextBridge,ipcRenderer}=require('electron');contextBridge.exposeInMainWorld('importPort',{call:(n,p)=>ipcRenderer.invoke('import-action',n,p),onStatus:fn=>ipcRenderer.on('import-status',(_e,s)=>fn(s))})"
  )
  fs.writeFileSync(
    path.join(out, 'capture.cjs'),
    '(' + capture.toString() + ')(' + JSON.stringify(ref) + ')'
  )
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', path.join(out, 'capture.cjs')], {
    env,
    windowsHide: true,
    stdio: 'inherit',
    timeout: 100000
  })
}
function capture(ref) {
  const { app, BrowserWindow, ipcMain } = require('electron'),
    fs = require('node:fs'),
    path = require('node:path'),
    assert = require('node:assert/strict'),
    s = require('./service.cjs')
  const profile = fs.mkdtempSync(path.join(__dirname, 'isolated-source-'))
  app.setPath('userData', profile)
  app.commandLine.appendSwitch('force-device-scale-factor', '1')
  app.commandLine.appendSwitch('disable-renderer-backgrounding')
  app
    .whenReady()
    .then(async () => {
      const win = new BrowserWindow({
        show: false,
        frame: false,
        useContentSize: true,
        width: 1264,
        height: 727,
        webPreferences: {
          sandbox: true,
          contextIsolation: true,
          offscreen: true,
          backgroundThrottling: false,
          preload: path.join(__dirname, 'preload.cjs')
        }
      })
      win.webContents.setAudioMuted(true)
      const library = path.join(__dirname, '../library'),
        roots = ['Selected', 'Skipped', 'Retained'].map((n) => path.join(library, n)),
        [sel, skip, known] = roots
      for (const [i, file] of ['Daybreak', 'Do not import', 'Old root'].entries()) {
        fs.mkdirSync(roots[i], { recursive: true })
        const b = Buffer.alloc(192044)
        b.write('RIFF')
        b.writeUInt32LE(b.length - 8, 4)
        b.write('WAVEfmt ', 8)
        b.writeUInt32LE(16, 16)
        b.writeUInt16LE(1, 20)
        b.writeUInt16LE(2, 22)
        b.writeUInt32LE(48000, 24)
        b.writeUInt32LE(192000, 28)
        b.writeUInt16LE(4, 32)
        b.writeUInt16LE(16, 34)
        b.write('data', 36)
        b.writeUInt32LE(b.length - 44, 40)
        fs.writeFileSync(path.join(roots[i], file + '.wav'), b)
      }
      const file = path.join(profile, 'library.sqlite'),
        db = new s.LibraryDatabase(file),
        adapter = new Proxy(
          {},
          {
            get:
              (_o, k) =>
              (...args) =>
                Promise.resolve().then(() => db[k](...args))
          }
        ),
        scanner = new s.LocalLibraryScanServiceClient({
          electron: require('electron'),
          serviceEntry: path.join(ref, 'out/main/libraryScanService.js')
        })
      const settingsFile = path.join(profile, 'fixture-settings.json')
      let settings = {
        libraryFolders: [],
        musicIdentification: {
          setup: 'pending',
          newImports: false,
          sources: ['musicbrainz', 'vocadb', 'theaudiodb', 'discogs', 'platform.ncm']
        }
      }
      function patch(p) {
        settings = { ...settings, ...p }
        fs.writeFileSync(settingsFile, JSON.stringify(settings))
        return settings
      }
      patch({})
      let release,
        barrier,
        fail = false
      const coordinator = new s.LibraryDatabaseScanCoordinator({
        database: adapter,
        coverCacheDir: path.join(profile, 'covers'),
        scanner: {
          async scanDatabase(...args) {
            if (fail) throw Error('扫描进程中断')
            if (barrier) await barrier
            return scanner.scanDatabase(...args)
          },
          pause: (id) => scanner.pause(id),
          resume: (id) => scanner.resume(id)
        }
      })
      coordinator.on('status', (v) => win.webContents.send('import-status', v))
      const scopes = [],
        backgroundErrors = []
      let publications = 0
      const service = new s.CoreScanService({
        database: adapter,
        scanner,
        coordinator,
        authorizeDirectory: async (p) => {
          const key = fs.realpathSync(p)
          assert(roots.includes(key), 'outside isolated picker fixture')
          return key
        },
        changed: () => {
          publications++
        },
        failed: (error) => {
          backgroundErrors.push(String(error))
        }
      })
      await service.initialize()
      const auth = fs.realpathSync(library)
      db.updateConfiguration({ folders: [auth], exclusions: [] })
      ipcMain.handle('import-action', (_e, n, p) => {
        if (n === 'patch') return patch(p)
        if (n === 'scan') {
          assert.equal(p.reason, 'import')
          scopes.push(p.directories)
          return service.start({ mode: 'full', roots: p.directories, restoreExcluded: true })
        }
        if (n === 'pause') return service.pause(coordinator.getStatus().jobId)
        if (n === 'resume') return service.resume(coordinator.getStatus().jobId)
        if (n === 'cancel') return service.cancel(coordinator.getStatus().jobId)
        throw Error(n)
      })
      const sleep = (ms) => new Promise((r) => setTimeout(r, ms)),
        js = (t) => win.webContents.executeJavaScript(t),
        wait = async (pred) => {
          for (let i = 0; i < 100; i++) {
            if (await pred()) return
            await sleep(50)
          }
          throw Error('condition timed out')
        },
        action = async (code) => {
          await js(code)
          await sleep(160)
        },
        click = (code) =>
          action(
            `(()=>{const el=(${code});if(!el||el.disabled)throw Error('control disabled/missing');el.scrollIntoView({block:'nearest',behavior:'instant'});el.click()})()`
          ),
        button = (name) =>
          `Array.from(document.querySelectorAll('button')).find(n=>n.textContent.trim()===${JSON.stringify(name)})`,
        pick = async (p) => {
          await js('window.importFixture.setPick(' + JSON.stringify(p) + ')')
          await click(button('添加文件夹'))
        },
        close = () => click("document.querySelector('.btn-close')"),
        open = () => action('window.importFixture.open()')
      const snap = async (name) => {
        assert(!win.isVisible() && !win.isFocused())
        const data = await js('window.importFixture.info()')
        data.tracks = db.queryTracks({}).tracks.map((t) => t.fileName)
        data.scopes = scopes
        fs.writeFileSync(
          path.join(__dirname, 'source-' + name + '.json'),
          JSON.stringify(data, null, 2)
        )
        fs.writeFileSync(
          path.join(__dirname, 'electron-' + name + '.png'),
          (await win.webContents.capturePage()).toPNG()
        )
        return data
      }
      await win.loadFile(path.join(__dirname, 'index.html'))
      await wait(() => js('!!window.importFixture'))
      await sleep(350)
      await snap('empty')
      await pick(sel)
      assert.equal((await snap('draft')).display.length, 1)
      await close()
      await open()
      let c = await snap('cancelled')
      assert.deepEqual([c.settings.libraryFolders, c.tracks, scopes], [[], [], []])
      await close()
      patch({
        libraryFolders: [known],
        musicIdentification: {
          setup: 'declined',
          newImports: false,
          sources: ['musicbrainz', 'vocadb', 'theaudiodb', 'discogs', 'platform.ncm']
        }
      })
      await js('window.importFixture.setSettings(' + JSON.stringify(settings) + ')')
      await open()
      await click("document.querySelector('.import-metadata input')")
      const meta = await snap('metadata-draft')
      assert(!meta.settings.musicIdentification.newImports)
      await close()
      await open()
      assert(!(await js("document.querySelector('.import-metadata input').checked")))
      await pick(sel)
      await pick(skip)
      await click("document.querySelectorAll('.folder-item input')[0]")
      await click("document.querySelectorAll('.folder-item input')[2]")
      assert.equal((await snap('ready')).selected.length, 1)
      barrier = new Promise((r) => (release = r))
      await click(button('检查并导入所选文件夹'))
      await wait(() => coordinator.getStatus()?.state === 'running')
      await snap('running')
      await close()
      await open()
      const openJob = await snap('reopened-running')
      assert(openJob.text.includes('Discogs') && openJob.scroll.height > openJob.scroll.viewport)
      await action(
        "document.querySelector('.dialog-content').scrollBy({top:240,behavior:'instant'})"
      )
      const down = await snap('scrolled-running')
      assert(down.scroll.top > 12)
      assert.equal(down.controls.at(-1).bounds[1], openJob.controls.at(-1).bounds[1])
      await click(button('暂停'))
      await wait(() => coordinator.getStatus()?.state === 'paused')
      assert.equal((await snap('paused')).scan.state, 'paused')
      await click(button('继续扫描'))
      release()
      await wait(
        () =>
          coordinator.getStatus()?.state === 'completed' && settings.libraryFolders.includes(sel)
      )
      assert.deepEqual((await snap('completed')).tracks, ['Daybreak.wav'])
      await close()
      await open()
      assert.equal((await snap('reopened')).display.length, 2)
      const missing = fs.mkdtempSync(path.join(library, 'Unavailable-'))
      await pick(missing)
      fs.rmdirSync(missing)
      await click(button('检查并导入所选文件夹'))
      await wait(() => js("!!document.querySelector('[role=alert]')"))
      const rejected = await snap('failed')
      assert.deepEqual(rejected.tracks, ['Daybreak.wav'])
      assert(!settings.libraryFolders.includes(missing))
      await close()
      await open()
      await click("document.querySelectorAll('.folder-item input')[0]")
      fail = true
      await click(button('检查并导入所选文件夹'))
      await wait(() => coordinator.getStatus()?.state === 'failed')
      const error = await snap('worker-failed')
      assert(error.text.includes('扫描进程中断'))
      assert.deepEqual(error.tracks, ['Daybreak.wav'])
      fail = false
      await click(button('继续扫描'))
      await wait(() => coordinator.getStatus()?.state === 'completed')
      const retry = await snap('retried')
      assert.equal(retry.scan.jobId, error.scan.jobId)
      assert.deepEqual(retry.tracks, ['Daybreak.wav'])
      scanner.destroy()
      db.close()
      const verify = new s.LibraryDatabase(file)
      assert.deepEqual(
        verify.queryTracks({}).tracks.map((t) => t.fileName),
        ['Daybreak.wav']
      )
      verify.close()
      fs.writeFileSync(
        path.join(__dirname, 'result.json'),
        JSON.stringify(
          {
            passed: true,
            publications,
            backgroundErrors,
            profile,
            scopes,
            settings,
            worker: path.join(ref, 'out/main/libraryScanService.js'),
            failure: 'Injected scan worker failure after successful commit',
            scope:
              'Original ImportDialog; settings/policy/picker fixture ports; real original CoreScanService first ACK, SQLite coordinator and metadata utility process. Isolated filesystem parent preauthorized in scan DB (not a watched or selected root).'
          },
          null,
          2
        )
      )
      win.destroy()
      app.exit(0)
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
