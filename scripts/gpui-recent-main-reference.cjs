'use strict'
// Mount the reference project's own RecentTrackLocator fixture (unmodified Vue components,
// stores and 405-row paged IPC fixture). Capture only the hidden Electron webContents.
const fs = require('node:fs'),
  path = require('node:path'),
  { createRequire } = require('node:module'),
  { pathToFileURL } = require('node:url'),
  { execFileSync } = require('node:child_process')
async function run() {
  const [ref, out] = process.argv.slice(2).map((p) => path.resolve(p))
  fs.mkdirSync(out, { recursive: true })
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
        name: 'original-fixture-ports',
        enforce: 'pre',
        resolveId(s) {
          for (const [k, v] of [
            ['coreConnection', 'Core'],
            ['useSettingsStore', 'Settings'],
            ['usePlayerStore', 'Player']
          ])
            if (new RegExp('(?:^|/)' + k + '(?:\\.ts)?$').test(s)) return '\0' + v
        },
        load(s) {
          return {
            '\0Core': 'export const useCoreConnection=()=>window.locateCore',
            '\0Settings': 'export const useSettingsStore=()=>window.locateSettings',
            '\0Player': 'export const usePlayerStore=()=>window.locatePlayer'
          }[s]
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
      lib: {
        entry: path.join(root, 'components/navigation/recentTrackLocator.fixture.mjs'),
        formats: ['iife'],
        name: 'RecentProof',
        fileName: 'recent'
      }
    }
  })
  const files = fs.readdirSync(path.join(out, 'bundle'))
  fs.writeFileSync(
    path.join(out, 'index.html'),
    '<!doctype html><html data-theme="pureWhite" data-te-motion="off"><head><meta charset="utf-8">' +
      files
        .filter((f) => f.endsWith('.css'))
        .map((f) => '<link rel="stylesheet" href="bundle/' + f + '">')
        .join('') +
      '<style>body{margin:0}#app{height:100vh}</style></head><body><div id="app"></div><script src="bundle/' +
      files.find((f) => f.endsWith('.js')) +
      '"></script></body></html>'
  )
  fs.writeFileSync(path.join(out, 'capture.cjs'), '(' + capture.toString() + ')()')
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', path.join(out, 'capture.cjs'), out], {
    env,
    windowsHide: true,
    stdio: 'inherit',
    timeout: 75000
  })
}
async function capture() {
  const { app, BrowserWindow } = require('electron'),
    fs = require('node:fs'),
    path = require('node:path')
  const out = process.argv.at(-1)
  app.setPath('userData', path.join(out, 'electron-profile'))
  app.commandLine.appendSwitch('disable-background-networking')
  await app.whenReady()
  const w = new BrowserWindow({
    width: 1264,
    height: 687,
    useContentSize: true,
    show: false,
    webPreferences: { offscreen: true, backgroundThrottling: false }
  })
  w.webContents.session.webRequest.onBeforeRequest((request, cb) =>
    cb({ cancel: /^https?:/.test(request.url) })
  )
  const js = (s) => w.webContents.executeJavaScript(s),
    sleep = (n) => new Promise((r) => setTimeout(r, n))
  const wait = async (s) => {
    for (let i = 0; i < 130; i++) {
      if (await js(s)) return
      await sleep(50)
    }
    throw Error('reference: ' + s + ' :: ' + (await js('document.body.innerText.slice(0,700)')))
  }
  const snap = async (n) => {
    if (w.isVisible() || w.isFocused()) throw Error('window not hidden')
    await wait(
      'document.querySelector(".track-row") && !document.querySelector("[aria-label=刷新歌曲]")?.disabled'
    )
    await sleep(550)
    const r = {
      title: await js('document.querySelector(".recent-source-trigger").textContent.trim()'),
      stats: await js('document.querySelector(".view-stats").textContent.trim()'),
      options: await js(
        '[...document.querySelectorAll(".recent-source-option")].map(e=>e.textContent.trim())'
      ),
      first: await js('document.querySelector(".track-row")?.innerText')
    }
    fs.writeFileSync(path.join(out, 'electron-' + n + '.json'), JSON.stringify(r, null, 2))
    const frame = await new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(Error('hidden paint timeout: ' + n)), 4000)
      w.webContents.once('paint', (_, dirty, img) => {
        clearTimeout(timer)
        resolve(img)
      })
      w.webContents.invalidate()
    })
    fs.writeFileSync(path.join(out, 'electron-' + n + '.png'), frame.toPNG())
  }
  try {
    await w.loadURL(require('node:url').pathToFileURL(path.join(out, 'index.html')).href)
    await wait(
      'document.querySelector(".view-stats")?.textContent.includes("405") && document.querySelector(".track-row")'
    )
    await snap('all')
    await js('document.querySelector(".recent-source-trigger").click()')
    await wait('document.querySelectorAll(".recent-source-option").length===3')
    await snap('sources')
    await js(
      'document.querySelectorAll(".recent-source-option")[2].dispatchEvent(new MouseEvent("mousedown",{bubbles:true,cancelable:true}))'
    )
    await wait(
      'document.querySelector(".view-stats")?.textContent.includes("202") && !document.querySelector(".recent-source-menu")'
    )
    await snap('provider')
    await js('document.querySelector(".library-filter-trigger").click()')
    await wait('!!document.querySelector(".library-filter-panel")')
    await snap('filters')
    const filters = await js(
      '[...document.querySelectorAll(".library-filter-panel select")].map(e=>({value:e.value,label:e.selectedOptions[0]?.textContent.trim()}))'
    )
    await js('document.querySelector(".library-filter-trigger").click()')
    await js('document.querySelector(".recent-source-trigger").click()')
    await wait('document.querySelectorAll(".recent-source-option").length===3')
    await js(
      'document.querySelectorAll(".recent-source-option")[1].dispatchEvent(new MouseEvent("mousedown",{bubbles:true,cancelable:true}))'
    )
    await wait('document.querySelector(".view-stats")?.textContent.includes("405")')
    const checks = await js('window.runRecentLocatorChecks()')
    await wait(
      '[...document.querySelectorAll(".te-scroll-companion")].some(e=>e.dataset.teScrollTopVisible==="true")'
    )
    await js(
      '[...document.querySelectorAll(".te-scroll-companion")].find(e=>e.dataset.teScrollTopVisible==="true").click()'
    )
    await wait(
      `document.querySelector('.track-row[aria-current="true"]')?.textContent.includes('339')`
    )
    await snap('located')
    fs.writeFileSync(
      path.join(out, 'original-interactions.json'),
      JSON.stringify({ checks, filters }, null, 2)
    )
    app.exit(0)
  } catch (e) {
    console.error(e)
    app.exit(1)
  }
}
run().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
