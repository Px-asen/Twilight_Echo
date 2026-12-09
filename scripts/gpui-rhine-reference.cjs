'use strict'
// Hidden real Electron/WebGL captures of the unchanged, pinned Rhine Lab bundle.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { createRequire } = require('node:module')
const { execFileSync } = require('node:child_process')
const fixture = require('./fixtures/rhine-reference-host.cjs')
if (!process.versions.electron) {
  const [source, pkg, out, mode = 'all'] = process.argv.slice(2)
  if (!source || !pkg || !out) throw Error('Usage: node scripts/gpui-rhine-reference.cjs <electron-source> <fixed-package> <new-output> [all|natural|supplemental|remaining|thousand|reader|transport|developer|handoff|overview-night]')
  const args = [source, pkg, out].map(p => path.resolve(p))
  fs.mkdirSync(args[2], { recursive: false })
  const req = createRequire(path.join(args[0], 'package.json'))
  execFileSync(req('electron'), ['--no-sandbox', __filename, ...args, mode], { windowsHide: true, timeout: 900000, stdio: 'inherit' })
} else {
  const { app, BrowserWindow, session } = require('electron')
  const [, pkg, out, mode] = process.argv.slice(-4)
  const origin = 'http://127.0.0.1:3199'
  const dist = path.join(pkg, 'dist')
  const fixtures = path.join(out, 'fixtures')
  const sleep = ms => new Promise(resolve => setTimeout(resolve, ms))
  const results = [], requests = [], windows = new Set()
  let currentConfig
  app.setPath('userData', path.join(out, 'profile'))
  app.on('window-all-closed', () => {})
  app.commandLine.appendSwitch('force-device-scale-factor', '1')
  app.commandLine.appendSwitch('autoplay-policy', 'no-user-gesture-required')
  app.commandLine.appendSwitch('disable-http-cache')
  app.whenReady().then(async () => {
    const manifest = JSON.parse(fs.readFileSync(path.join(pkg, 'plugin.json'), 'utf8'))
    assert.equal(manifest.id, 'com.twilightecho.experience.rhine-lab')
    assert.equal(manifest.version, '0.2.9')
    fixture.writeFixtures(fixtures)
    const mime = name => ({ html: 'text/html; charset=utf-8', js: 'text/javascript', css: 'text/css', json: 'application/json', svg: 'image/svg+xml', png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', woff2: 'font/woff2', glb: 'model/gltf-binary', ogg: 'audio/ogg' }[name.split('.').at(-1)] || 'application/octet-stream')
    session.defaultSession.protocol.handle('http', async req => {
      const url = new URL(req.url)
      requests.push({ path: url.pathname, stage: 'requested' })
      if (url.origin !== origin) { requests.push({ path: req.url, status: 'external-blocked' }); return new Response(null, { status: 403 }) }
      if (url.pathname === '/host') {
        try { return new Response(fixture.html(currentConfig), { headers: { 'Content-Type': mime('x.html') } }) }
        catch (error) { console.error('HOST RESPONSE', error); throw error }
      }
      const base = url.pathname.startsWith('/fixtures/') ? fixtures : dist
      const rel = decodeURIComponent(url.pathname.slice(base === fixtures ? '/fixtures/'.length : 1))
      const file = path.resolve(base, rel || 'index.html')
      if (!file.startsWith(path.resolve(base) + path.sep) || !fs.existsSync(file) || !fs.statSync(file).isFile()) {
        requests.push({ path: url.pathname, status: 404 }); return new Response(null, { status: 404 })
      }
      requests.push({ path: url.pathname, status: 200, size: fs.statSync(file).size })
      return new Response(req.method === 'HEAD' ? null : fs.readFileSync(file), { headers: { 'Content-Type': mime(file) } })
    })
    session.defaultSession.protocol.handle('https', () => new Response(null, { status: 403 }))

    function readState() {
      const q = selector => document.querySelector(selector)
      const box = selector => { const n = q(selector); if (!n) return null; const r = n.getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height, hidden: n.hidden, inert: n.inert, text: n.textContent.slice(0, 220) } }
      const attrs = selector => Object.fromEntries([...(q(selector)?.attributes || [])].map(a => [a.name, a.value]))
      return {
        at: performance.now(), viewport: [innerWidth, innerHeight], visibility: document.visibilityState,
        loading: attrs('.rhine-loading'), loadingStatus: q('.opening-status')?.textContent,
        stage: attrs('#stage'), boot: attrs('.music-boot-overlay'), scene: attrs('#three-scene'),
        presentation: window.rhineMusic?.presentation, stats: window.rhineMusic?.stats(), lyrics: window.rhineMusic?.lyrics(),
        selected: window.rhineMusic?.selectedAlbum?.id, albumCount: window.rhineMusic?.library?.albums?.length,
        libraryRevision: window.rhineMusic?.library?.revision,
        canvas: [...document.querySelectorAll('canvas')].map(c => ({ width: c.width, height: c.height, label: c.getAttribute('aria-label') })),
        boxes: Object.fromEntries(['#three-scene', '#music-browse', '#music-detail', '#music-lyrics', '.lyrics-viewport', '.lyric-row.current', '.lyrics-time', '.lyrics-sync-status', '.lyrics-follow', '.lyrics-translation', '#music-overview', '.theme-switch'].map(s => [s, box(s)]))
      }
    }
    async function openCase(name, config = {}, size = [1440, 960]) {
      const dir = path.join(out, name); fs.mkdirSync(dir)
      currentConfig = { library: fixture.library(config.count || 12), ...config }
      const w = new BrowserWindow({ show: false, focusable: false, skipTaskbar: true, frame: false, width: size[0], height: size[1], useContentSize: true,
        webPreferences: { offscreen: true, sandbox: true, contextIsolation: true, backgroundThrottling: false } })
      windows.add(w); w.webContents.setAudioMuted(true)
      const errors = []
      w.webContents.on('console-message', event => { if (event.level === 'error') errors.push(event.message) })
      w.webContents.on('render-process-gone', (_, details) => { errors.push('render-process-gone: ' + JSON.stringify(details)) })
      await w.loadURL(origin + '/host')
      const guest = () => w.webContents.mainFrame.frames.find(f => f.url.startsWith(origin + '/index.html'))
      const js = code => guest().executeJavaScript(code)
      const parent = code => w.webContents.executeJavaScript(code)
      const state = () => js(`(${readState.toString()})()`)
      async function until(expr, timeout = 90000) {
        const start = Date.now()
        while (Date.now() - start < timeout) { if (await js(expr).catch(() => false)) return; await sleep(100) }
        fs.writeFileSync(path.join(dir, 'timeout.json'), JSON.stringify(await state(), null, 2))
        throw Error(`${name}: timed out: ${expr}`)
      }
      async function shot(label) {
        assert.equal(w.isVisible(), false); assert.equal(w.isFocused(), false)
        const observation = await state()
        fs.writeFileSync(path.join(dir, `${label}.json`), JSON.stringify(observation, null, 2))
        fs.writeFileSync(path.join(dir, `${label}.png`), (await w.webContents.capturePage(undefined, { stayHidden: true })).toPNG())
        console.log(JSON.stringify({ case: name, shot: label, albumCount: observation.albumCount, phase: observation.presentation?.phase, boot: observation.stage['data-music-boot'] }))
        return observation
      }
      async function click(selector) { await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e)throw Error('Missing control');e.click()})()`) }
      async function key(selector, value) { await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});e.focus();e.dispatchEvent(new KeyboardEvent('keydown',{key:${JSON.stringify(value)},bubbles:true,cancelable:true}))})()`) }
      async function ready() { await until('window.rhineMusic?.stats()?.loaded && window.rhineMusic.presentation.archiveReady && document.querySelector(".rhine-loading").hidden && document.querySelector("#stage").dataset.musicBoot==="done"'); await sleep(500) }
      async function finish(extra = {}) {
        const host = await parent('reference.snapshot()'), final = await state()
        const record = { name, size, passed: true, ...extra, final, host, errors }
        fs.writeFileSync(path.join(dir, 'result.json'), JSON.stringify(record, null, 2))
        results.push({ name, passed: true, shots: fs.readdirSync(dir).filter(f => f.endsWith('.png')).length, errors, ...extra })
        w.destroy(); windows.delete(w)
      }
      await until('!!document.querySelector(".rhine-loading")')
      return { w, js, parent, state, shot, until, click, key, ready, finish }
    }

    // Delay only the host's library reply while the unchanged film plays. This also
    // captures the slow-ready state without shader compilation swallowing film frames.
    if (mode === 'handoff' || mode === 'overview-night') { await require('./fixtures/rhine-handoff-reference.cjs')(openCase, sleep, out, mode) }
    if (mode === 'reader') {
      await require('./fixtures/rhine-reader-reference.cjs')(openCase, sleep)
    }
    if (mode === 'transport') {
      await require('./fixtures/rhine-transport-reference.cjs')(openCase, sleep)
    }
    if (mode === 'settings') {
      await require('./fixtures/rhine-settings-reference.cjs')(openCase, sleep)
    }
    if (mode === 'demo') {
      await require('./fixtures/rhine-demo-reference.cjs')(openCase, sleep)
    }
    if (mode === 'optics') {
      await require('./fixtures/rhine-optics-reference.cjs')(openCase, sleep, out)
    }
    if (mode === 'album-layout') {
      await require('./fixtures/rhine-album-layout-reference.cjs')(openCase, sleep, out)
    }
    if (mode === 'album-content') {
      await require('./fixtures/rhine-album-content-reference.cjs')(openCase, sleep, out)
    }
    if (mode === 'titles') {
      await require('./fixtures/rhine-title-reference.cjs')(openCase, sleep, out)
    }
    if (mode === 'titles-trace') {
      await require('./fixtures/rhine-title-trace.cjs')(openCase, sleep, out)
    }
    if (mode === 'titles-fresh') {
      await require('./fixtures/rhine-title-fresh.cjs')(openCase, sleep, out)
    }
    if (mode === 'motion' || mode === 'motion-followup') {
      await require('./fixtures/rhine-motion-reference.cjs')(openCase, sleep, out, mode === 'motion-followup')
    }
    const visualFollowup = { 'visual-finish': false, 'visual-finish-followup': true, 'visual-finish-large': 'large', 'visual-controls': 'controls', 'visual-fonts': 'fonts', 'shelf-settled': 'settled', 'shelf-settled-wide': 'settled-wide' }
    const visualMode = Object.hasOwn(visualFollowup, mode)
    if (visualMode) {
      await require('./fixtures/rhine-visual-finish-reference.cjs')(openCase, sleep, out, visualFollowup[mode])
    }
    if (mode === 'locate' || mode === 'locate-tail' || mode === 'locate-key') {
      await require('./fixtures/rhine-locate-reference.cjs')(openCase, sleep, out, mode === 'locate-tail', mode === 'locate-key')
    }
    if (mode === 'developer') {
      await require('./fixtures/rhine-developer-reference.cjs')(openCase, sleep)
    }
    if (!visualMode && !['supplemental', 'remaining', 'thousand', 'reader', 'transport', 'developer', 'settings', 'demo', 'optics', 'album-layout', 'album-content', 'titles', 'titles-trace', 'titles-fresh', 'motion', 'motion-followup', 'locate', 'locate-tail', 'locate-key', 'handoff', 'overview-night'].includes(mode)) {
    const natural = await openCase('natural-day', { holdLibrary: true })
    const started = Date.now()
    for (const [label, time] of [['opening-access', 3200], ['opening-logo', 5100], ['opening-application', 9000], ['opening-scan', 15500], ['opening-welcome', 19200]]) {
      await sleep(Math.max(0, time - (Date.now() - started)))
      const s = await natural.shot(label)
      assert.equal(s.stage.inert, '')
      assert.equal(s.loading.hidden, undefined)
    }
    await natural.until('document.querySelector(".rhine-loading").dataset.state==="waiting"')
    await natural.shot('opening-complete-waiting')
    await natural.parent('reference.release()')
    await natural.until('document.querySelector(".rhine-loading").hidden')
    await natural.shot('shelf-entry-start')
    await sleep(1800); await natural.shot('shelf-entry-middle')
    await natural.ready(); const day = await natural.shot('shelf-day')
    assert.equal(day.albumCount, 12); assert.equal(day.canvas.length, 1)
    await natural.click('[data-action="open"]')
    await sleep(650); await natural.shot('detail-extraction')
    await natural.until('window.rhineMusic.presentation.phase==="detail" && document.querySelector("#music-detail").dataset.transition==="open"')
    await sleep(3000)
    await natural.shot('detail-day')
    await natural.click('#open-lyrics')
    await natural.until('document.querySelector("#music-lyrics").dataset.transition==="open" && window.rhineMusic.lyrics().rendered>0')
    await sleep(500); await natural.shot('lyrics-day')
    await natural.click('[data-action="close-lyrics"]')
    await natural.until('window.rhineMusic.presentation.content==="album" && window.rhineMusic.presentation.phase==="detail"')
    await natural.click('[data-action="back"]'); await natural.until('window.rhineMusic.presentation.phase==="archive" && window.rhineMusic.presentation.archiveReady')
    await natural.click('[data-action="overview"]'); await sleep(1600); await natural.shot('overview-day')
    await natural.click('.overview-return'); await natural.until('window.rhineMusic.presentation.archiveReady')
    await natural.click('.theme-switch button[data-theme="night"]'); await sleep(1800); await natural.shot('shelf-night')
    await natural.click('[data-action="open"]'); await natural.until('window.rhineMusic.presentation.phase==="detail"'); await sleep(3000); await natural.shot('detail-night')
    await natural.click('#open-lyrics'); await natural.until('document.querySelector("#music-lyrics").dataset.transition==="open" && window.rhineMusic.lyrics().rendered>0'); await sleep(500); await natural.shot('lyrics-night')
    await natural.finish({ elapsedMs: Date.now() - started, libraryReplyHeldUntilNaturalFilmCompleted: true })
    }
    if (!visualMode && !['natural', 'reader', 'transport', 'developer', 'settings', 'demo', 'optics', 'album-layout', 'album-content', 'titles', 'titles-trace', 'titles-fresh', 'motion', 'motion-followup', 'locate', 'locate-tail', 'locate-key', 'handoff', 'overview-night'].includes(mode)) {
      if (!['remaining', 'thousand'].includes(mode)) {
      const skip = await openCase('skip-waiting', { holdLibrary: true })
      await skip.key('.rhine-loading', 'Enter'); await sleep(500)
      const wait = await skip.shot('waiting-after-skip')
      assert.equal(wait.loading['data-state'], 'waiting'); assert.equal(wait.stage.inert, '')
      await skip.parent('reference.release()'); await skip.ready(); await skip.shot('shelf-after-ready'); await skip.finish({ earlySkipRespectedReady: true })
      }

      if (mode !== 'thousand') {
      const failure = await openCase('loading-failure', { failBootstrap: true })
      await failure.until('document.querySelector(".rhine-loading").dataset.state==="error"')
      await failure.shot('error'); assert.equal(await failure.js('document.querySelector(".opening-retry").hidden'), false)
      await failure.parent('reference.setFailure(false)'); await failure.click('.opening-retry')
      await failure.until('document.querySelector(".rhine-loading").dataset.state==="playing"')
      await failure.key('.rhine-loading', 'Enter'); await failure.ready(); await failure.shot('retry-ready'); await failure.finish({ retryViaOriginalButton: true })

      const night = await openCase('night-portrait', { theme: 'night' }, [390, 844])
      await night.key('.rhine-loading', 'Enter'); await night.ready(); await night.shot('shelf-night-portrait')
      await night.click('#open-lyrics'); await night.until('document.querySelector("#music-lyrics").dataset.transition==="open" && window.rhineMusic.lyrics().rendered>0'); await sleep(500)
      await night.shot('lyrics-night-portrait'); await night.finish()
      }

      const thousand = await openCase('thousand-night', { count: 1000, theme: 'night', revisionRace: true, arrayMode: 'realistic' })
      await thousand.key('.rhine-loading', 'Enter'); await thousand.ready()
      const s = await thousand.shot('shelf-thousand-night')
      assert.equal(s.albumCount, 1000); assert.equal(s.libraryRevision, 2)
      const pages = await thousand.parent('reference.calls.filter(c=>c.method==="music.library").map(c=>c.page)')
      assert.ok(pages.some(p => p.offset === 0 && p.revision === 1)); assert.ok(pages.some(p => p.offset === 0 && p.revision === 2)); assert.ok(pages.some(p => p.offset === 900 && p.albums === 100))
      await thousand.click('[data-action="overview"]'); await sleep(1600); await thousand.shot('overview-thousand-night')
      await thousand.finish({ consistentRevision: 2, paging: pages })
    }
    fs.writeFileSync(path.join(out, 'requests.json'), JSON.stringify(requests, null, 2))
    fs.writeFileSync(path.join(out, 'result.json'), JSON.stringify({ passed: true, package: { id: manifest.id, version: manifest.version, path: pkg }, mode, results }, null, 2))
    app.quit()
  }).catch(error => {
    console.error(error.stack)
    fs.writeFileSync(path.join(out, 'failure.json'), JSON.stringify({ error: error.stack, results, requests }, null, 2))
    for (const w of windows) if (!w.isDestroyed()) w.destroy()
    app.exit(1)
  })
}
