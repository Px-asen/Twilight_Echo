'use strict'

/**
 * Paired Electron vs GPUI live visual & audit parity capture for Milestone M1c
 * (F9 Metadata Enrichment & Identity Review Inbox, F10 Library Maintenance & Inbox,
 *  F11 Playlist Lifecycle / Repair & Recent Playback).
 *
 * Strict runtime guarantees:
 *  - 100% silent audio only: all WAV fixtures use `amplitude: 0, freqHz: 0`,
 *    `softwareVolume: 0`, Electron `--mute-audio` + `webContents.setAudioMuted(true)`.
 *  - 100% non-intrusive desktop: `TWILIGHT_CAPTURE_KEEP_POINTER=1`, `showInactive()`,
 *    `PrintWindow` via `capture_client.exe`, `PostMessageW` (`--client-click`),
 *    ZERO `SetForegroundWindow` / `SetCursorPos` / `SendInput`.
 *  - Strict PID-scoped LIFO cleanup in `finally`.
 *
 * NOTE: Live execution is serialized by the orchestrator's Live-Capture Baton.
 */

const { spawn, spawnSync, execFileSync } = require('node:child_process')
const {
  existsSync,
  mkdirSync,
  rmSync,
  readFileSync,
  writeFileSync,
  statSync,
  openSync,
  closeSync,
  cpSync
} = require('node:fs')
const { resolve, join, delimiter } = require('node:path')
const { pathToFileURL } = require('node:url')
const { DatabaseSync } = require('node:sqlite')
const { PNG } = require('pngjs')
const { CdpClient, evaluate } = require('./theme-visual-regression.cjs')

const sleep = (ms) => new Promise((done) => setTimeout(done, ms))

const REQUIRED_AUDIT_ELEMENTS = [
  'playlist-repair-open',
  'catalog-tools-trigger',
  'catalog-tools-音乐库整理',
  'playlist-repair-close',
  'playlist-repair-folder-input',
  'playlist-repair-pick-folder',
  'playlist-repair-run',
  'rec-search-input',
  'rec-filter-pill',
  'rec-platform-pill',
  'rec-clear-history',
  'tc-auto-enrichment-new',
  'tc-auto-enrichment-history',
  'tc-identity-inbox-toggle',
  'identity-review-inbox-kind-all',
  'identity-review-inbox-unresolved',
  'library-inbox-dialog',
  'library-inbox-tab-all',
  'library-inbox-filter-pending'
]

function makeFixtureCoverPng(palettePair) {
  const png = new PNG({ width: 64, height: 64 })
  for (let y = 0; y < 64; y++) {
    for (let x = 0; x < 64; x++) {
      const fg = Math.hypot(x - 32, y - 32) < 20
      const rgb = fg ? palettePair[1] : palettePair[0]
      png.data.set([rgb[0], rgb[1], rgb[2], 255], (y * 64 + x) * 4)
    }
  }
  return PNG.sync.write(png)
}

function buildM1cFixture(referenceRoot, fixtureDir, writeWavFixture) {
  const musicDir = join(fixtureDir, 'fixture-music')
  const folderStudio = join(musicDir, 'FolderStudio')
  const folderRelocated = join(fixtureDir, 'fixture-relocated')
  const legacyDir = join(fixtureDir, 'fixture-legacy')
  const electronProfDir = join(fixtureDir, 'electron-profile')
  mkdirSync(folderStudio, { recursive: true })
  mkdirSync(folderRelocated, { recursive: true })
  mkdirSync(legacyDir, { recursive: true })
  mkdirSync(electronProfDir, { recursive: true })

  const coverPng = makeFixtureCoverPng([
    [32, 44, 78],
    [136, 198, 246]
  ])
  for (const prof of [legacyDir, electronProfDir]) {
    const cacheDir = join(prof, 'music-cache', 'cover-cache')
    mkdirSync(cacheDir, { recursive: true })
    writeFileSync(join(cacheDir, 'm1c-studio.png'), coverPng)
  }
  writeFileSync(join(folderStudio, 'cover.png'), coverPng)

  // Strictly zero-amplitude silent PCM WAVs (`amplitude: 0, freqHz: 0`).
  const trackSpecs = [
    {
      id: 'm1c:track:0',
      folder: folderStudio,
      fileName: '01-aurora-silent.wav',
      title: 'Aurora Signal',
      artist: 'Harbor Synth',
      album: 'Glass Horizon',
      genre: 'Ambient',
      year: 2024,
      trackNumber: 1,
      cover: 'cover://m1c-studio.png',
      sampleRate: 96000,
      bitDepth: 24
    },
    {
      id: 'm1c:track:1',
      folder: folderStudio,
      fileName: '02-midnight-silent.wav',
      title: 'Midnight Echo',
      artist: 'Harbor Synth',
      album: 'Glass Horizon',
      genre: 'Electronic',
      year: 2024,
      trackNumber: 2,
      cover: 'cover://m1c-studio.png',
      sampleRate: 48000,
      bitDepth: 16
    },
    {
      id: 'm1c:track:2',
      folder: folderStudio,
      fileName: '03-untagged-silent.wav',
      title: '03-untagged-silent',
      artist: 'Unknown Artist',
      album: 'Unknown Album',
      genre: '',
      year: null,
      trackNumber: null,
      cover: null,
      sampleRate: 44100,
      bitDepth: 16
    }
  ]

  const tracks = trackSpecs.map((spec) => {
    const filePath = join(spec.folder, spec.fileName)
    writeWavFixture(filePath, {
      sampleRate: spec.sampleRate,
      bitsPerSample: spec.bitDepth,
      channels: 2,
      seconds: 2,
      amplitude: 0,
      freqHz: 0
    })
    return {
      id: spec.id,
      title: spec.title,
      artist: spec.artist,
      albumArtist: spec.artist,
      album: spec.album,
      genre: spec.genre,
      year: spec.year,
      trackNumber: spec.trackNumber,
      fileName: spec.fileName,
      filePath,
      dir: spec.folder,
      format: 'WAVE',
      duration: 2,
      size: statSync(filePath).size,
      sampleRate: spec.sampleRate,
      bitDepth: spec.bitDepth,
      cover: spec.cover,
      source: 'local',
      lyrics: null
    }
  })

  // Relocated silent WAV used as target folder for Playlist Repair preview.
  const relocatedWav = join(folderRelocated, '04-relocated-silent.wav')
  writeWavFixture(relocatedWav, {
    sampleRate: 44100,
    bitsPerSample: 16,
    channels: 2,
    seconds: 2,
    amplitude: 0,
    freqHz: 0
  })

  const manifestPath = join(fixtureDir, 'm1c-fixture-manifest.json')
  writeFileSync(
    manifestPath,
    JSON.stringify({ tracks, folders: [folderStudio], exclusions: [] }, null, 2)
  )

  execFileSync(
    process.execPath,
    [
      '--experimental-transform-types',
      '--import',
      './scripts/register-renderer-aliases.mjs',
      '-e',
      `const fs=require('node:fs'),path=require('node:path'),{pathToFileURL}=require('node:url');
      (async()=>{
        const {LibraryDatabase}=await import(pathToFileURL(path.join(process.argv[1],'src/main/library/libraryDatabase.ts')).href);
        const manifest=JSON.parse(fs.readFileSync(process.argv[2],'utf8'));
        const legacySqlite=path.join(process.argv[3],'fixture-legacy','music-library.sqlite');
        const db=new LibraryDatabase(legacySqlite);
        try{
          db.replaceDocument({version:2,revision:1,tracks:manifest.tracks,folders:manifest.folders,exclusions:manifest.exclusions});
          while(db.catalogStatus().localPending) db.catalogAdvance(200);
        }finally{db.close()}
        fs.copyFileSync(legacySqlite,path.join(process.argv[3],'electron-profile','music-library.sqlite'));
      })().catch(e=>{console.error(e);process.exit(1)})`,
      referenceRoot,
      manifestPath,
      fixtureDir
    ],
    { cwd: referenceRoot, windowsHide: true }
  )

  return { musicDir, folderStudio, folderRelocated, legacyDir, tracks }
}

async function main() {
  const root = resolve(__dirname, '..')
  const referenceRoot = resolve(process.env.TWILIGHT_REFERENCE_ROOT || 'D:/Project/Twilight_Echo')
  const output = resolve(
    process.argv[2] || join(root, '.cache/parity/m1c', `run-${Date.now()}`)
  )
  mkdirSync(output, { recursive: true })

  // Dynamically import ESM fixture & driver helpers from tests/e2e/lib/.
  const fixturesMod = await import(pathToFileURL(join(root, 'tests/e2e/lib/fixtures.mjs')).href)
  const { writeWavFixture, buildSettingsPayload, writeJsonNoBom } = fixturesMod

  const capture = join(root, 'target/debug/examples/capture_client.exe')
  const nativeExe = resolve(
    process.env.TWILIGHT_GPUI_EXECUTABLE || join(root, 'target/release/twilight-echo-gpui.exe')
  )
  const electronExe = join(referenceRoot, 'node_modules/electron/dist/electron.exe')
  for (const bin of [capture, nativeExe, electronExe]) {
    if (!existsSync(bin)) {
      throw new Error(`Required executable missing: ${bin}`)
    }
  }

  const fixtureDir = join(output, 'fixture')
  rmSync(fixtureDir, { recursive: true, force: true })
  mkdirSync(fixtureDir, { recursive: true })
  const fixture = buildM1cFixture(referenceRoot, fixtureDir, writeWavFixture)

  const env = {
    ...process.env,
    TWILIGHT_CAPTURE_KEEP_POINTER: '1',
    PATH: [join(root, 'target/debug'), process.env.PATH].join(delimiter)
  }
  delete env.ELECTRON_RUN_AS_NODE
  delete env.ELECTRON_RENDERER_URL

  const elevated =
    process.platform === 'win32' &&
    spawnSync('net', ['session'], { stdio: 'ignore', windowsHide: true }).status === 0

  const activeChildren = []
  const trackChild = (child) => {
    activeChildren.push(child)
    return child
  }
  const cleanupChildren = async () => {
    for (const child of [...activeChildren].reverse()) {
      if (child.exitCode === null && child.pid) {
        try {
          if (process.platform === 'win32') {
            spawnSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], {
              stdio: 'ignore',
              windowsHide: true
            })
          } else {
            child.kill('SIGKILL')
          }
        } catch {}
      }
    }
    activeChildren.length = 0
  }

  const until = async (fn, label, timeout = 45000) => {
    const deadline = Date.now() + timeout
    while (Date.now() < deadline) {
      const val = await fn()
      if (val) return val
      await sleep(200)
    }
    throw new Error(`Timed out waiting for: ${label}`)
  }

  const findWindow = (child) =>
    until(async () => {
      if (child.exitCode !== null) {
        throw new Error(`Process ${child.pid} exited unexpectedly (${child.exitCode})`)
      }
      const windows = JSON.parse(
        execFileSync(capture, ['--list', String(child.pid)], {
          env,
          encoding: 'utf8',
          windowsHide: true
        })
      )
      return windows.find(
        (w) => /^Twilight\s?Echo(?: GPUI)?$/i.test(w.title) && w.width > 500 && w.height > 400
      )
    }, `window for pid ${child.pid}`)

  const captureShot = (win, outPng, prepare = false, width = 1280, height = 840) => {
    const physW = Math.round((width * (win.dpi || 96)) / 96)
    const physH = Math.round((height * (win.dpi || 96)) / 96)
    const args = [win.hwnd, String(win.pid), String(physW), String(physH), outPng]
    if (prepare) args.push('--prepare')
    return JSON.parse(
      execFileSync(capture, args, { env, encoding: 'utf8', windowsHide: true, timeout: 15000 })
    )
  }

  const elementCenter = (win, state, elementId) => {
    const rects = state?.elements?.[elementId]
    if (!rects || !rects.length) {
      throw new Error(`Missing audit element '${elementId}'`)
    }
    const valid = rects.filter((r) => r[2] > 0 && r[3] > 0)
    const list = valid.length ? valid : rects
    const minX = Math.min(...list.map((r) => r[0]))
    const minY = Math.min(...list.map((r) => r[1]))
    const maxX = Math.max(...list.map((r) => r[0] + r[2]))
    const maxY = Math.max(...list.map((r) => r[1] + r[3]))
    const scale = (win.dpi || 96) / 96
    return {
      cx: Math.round(((minX + maxX) * 0.5) * scale),
      cy: Math.round(((minY + maxY) * 0.5) * scale)
    }
  }

  const clickNativeElement = (win, state, elementId) => {
    const { cx, cy } = elementCenter(win, state, elementId)
    execFileSync(
      capture,
      ['--client-click', win.hwnd, String(win.pid), String(cx), String(cy)],
      { env, windowsHide: true, timeout: 10000 }
    )
  }

  const observedElements = {}
  const recordAuditElements = (state) => {
    if (!state?.elements) return
    for (const id of REQUIRED_AUDIT_ELEMENTS) {
      const rects = state.elements[id]
      if (Array.isArray(rects) && rects.some((r) => r[2] > 0 && r[3] > 0)) {
        observedElements[id] = true
      }
    }
  }

  const navigateGpuiSidebar = async (pair, childId, itemId) => {
    let st = pair.readAudit()
    if (!st?.menuOpen && st?.elements?.['tb-menu']) {
      clickNativeElement(pair.natWin, st, 'tb-menu')
      st = await until(() => {
        const s = pair.readAudit()
        return s?.menuOpen &&
          (s?.elements?.[childId] ||
            s?.elements?.[itemId] ||
            s?.elements?.['nav-group-local-library'])
          ? s
          : null
      }, `gpui sidebar open for ${childId}`, 8000)
    }
    if (
      !st?.elements?.[childId] &&
      !st?.elements?.[itemId] &&
      st?.elements?.['nav-group-local-library']
    ) {
      clickNativeElement(pair.natWin, st, 'nav-group-local-library')
      st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.[childId] || s?.elements?.[itemId] ? s : null
      }, `gpui local-library group expanded for ${childId}`, 8000)
    }
    if (st?.elements?.[childId]) {
      clickNativeElement(pair.natWin, st, childId)
    } else if (st?.elements?.[itemId]) {
      clickNativeElement(pair.natWin, st, itemId)
    } else {
      throw new Error(`Neither ${childId} nor ${itemId} found in GPUI sidebar`)
    }
    await sleep(600)
    const after = pair.readAudit()
    if (after?.menuOpen && after?.elements?.['tb-menu']) {
      clickNativeElement(pair.natWin, after, 'tb-menu')
      await sleep(300)
    }
    return pair.readAudit()
  }

  const navigateElectronPage = async (cdp, pageId, fallbackPattern) => {
    const clickedById = await evaluate(
      cdp,
      `(()=>{
        const menu=document.querySelector('.menu-btn');
        if(menu && menu.getAttribute('aria-expanded')!=='true') menu.click();
        const el=document.querySelector('[data-page-id=${JSON.stringify(pageId)}]');
        if(el){el.click();return true;}
        return false;
      })()`
    )
    if (clickedById) return true
    return evaluate(
      cdp,
      `(()=>{
        const rx=new RegExp(${JSON.stringify(fallbackPattern)});
        const el=Array.from(document.querySelectorAll('button,a,[role="menuitem"],[role="tab"],.nav-item,.sidebar-item'))
          .find(n=>rx.test((n.textContent||'').trim())&&n.offsetParent!==null);
        if(el){el.click();return true;}
        return false;
      })()`
    )
  }

  const clickElectronText = async (cdp, patternSource) =>
    evaluate(
      cdp,
      `(()=>{
        const rx=new RegExp(${JSON.stringify(patternSource)});
        const el=Array.from(document.querySelectorAll('button,a,[role="menuitem"],[role="tab"]'))
          .find(n=>rx.test((n.textContent||'').trim())&&n.offsetParent!==null);
        if(el){el.click();return true;}
        return false;
      })()`
    )

  const launchPair = async (tag) => {
    const runDir = join(output, tag)
    rmSync(runDir, { recursive: true, force: true })
    const refProf = join(runDir, 'electron-profile')
    const natProf = join(runDir, 'gpui-profile')
    mkdirSync(refProf, { recursive: true })
    mkdirSync(join(natProf, 'data'), { recursive: true })
    cpSync(join(fixtureDir, 'electron-profile'), refProf, { recursive: true })

    const settings = buildSettingsPayload(
      {
        theme: 'dark',
        activeTheme: { kind: 'builtin', id: 'builtin:twilight-echo-default' },
        libraryFolders: [fixture.folderStudio],
        softwareVolume: 0,
        navigationPages: {
          version: 1,
          order: [
            'local-home',
            'search',
            'allSongs',
            'albums',
            'artists',
            'playlists',
            'folders',
            'genres',
            'analytics',
            'recent',
            'streaming-home',
            'discover',
            'library',
            'cloud',
            'zones',
            'plugins'
          ],
          hidden: ['radio', 'network']
        }
      },
      { includeHiddenPages: false }
    )
    writeJsonNoBom(join(refProf, 'settings.json'), settings)
    writeJsonNoBom(join(natProf, 'data', 'settings.json'), settings)

    const refArgs = [
      referenceRoot,
      '--mute-audio',
      '--inspect=127.0.0.1:0',
      '--remote-debugging-port=0',
      '--remote-debugging-address=127.0.0.1'
    ]
    if (elevated || process.env.DSH_SESSION_ID) refArgs.push('--no-sandbox')
    const refLog = openSync(join(runDir, 'electron.log'), 'w')
    const refProc = trackChild(
      spawn(electronExe, refArgs, {
        cwd: referenceRoot,
        env: {
          ...env,
          TWILIGHT_DEV_USER_DATA_DIR: refProf,
          TWILIGHT_LOG_DIRECTORY: join(runDir, 'reference-logs')
        },
        windowsHide: false,
        stdio: ['ignore', refLog, refLog]
      })
    )
    closeSync(refLog)

    const mainWs = await until(
      () =>
        readFileSync(join(runDir, 'electron.log'), 'utf8').match(
          /Debugger listening on (ws:\/\/127\.0\.0\.1:\d+\/[^\s]+)/
        )?.[1],
      `${tag} electron inspector`
    )
    const mainCdp = new CdpClient(mainWs)
    await mainCdp.connect()
    const portFile = join(refProf, 'DevToolsActivePort')
    const port = await until(
      () => existsSync(portFile) && Number(readFileSync(portFile, 'utf8').split('\n')[0]),
      `${tag} electron cdp port`
    )
    const target = await until(async () => {
      const pages = await (
        await fetch(`http://127.0.0.1:${port}/json/list`, { signal: AbortSignal.timeout(4000) })
      ).json()
      return pages.find((p) => p.type === 'page' && p.url.includes('/out/renderer/index.html'))
    }, `${tag} electron renderer target`)
    const cdp = new CdpClient(target.webSocketDebuggerUrl)
    await cdp.connect()
    await cdp.send('Page.enable')
    await until(
      async () => (await evaluate(cdp, 'document.body?.innerText || ""')).length > 20,
      `${tag} electron body text`
    )
    const refWin = await findWindow(refProc)
    await evaluate(
      mainCdp,
      `(()=>{const {BrowserWindow}=process.mainModule.require('electron');const w=BrowserWindow.getAllWindows().find(w=>w.getTitle()==='Twilight Echo');if(w){w.webContents.setAudioMuted(true);w.webContents.setBackgroundThrottling(false);w.showInactive();}return !!w;})()`
    )

    const auditFile = join(natProf, 'audit-state.json')
    const natLog = openSync(join(runDir, 'gpui.log'), 'w')
    const natProc = trackChild(
      spawn(nativeExe, [], {
        cwd: root,
        env: {
          ...env,
          TWILIGHT_GPUI_PROFILE: natProf,
          TWILIGHT_GPUI_TEST_LEGACY_PROFILE: fixture.legacyDir,
          TWILIGHT_GPUI_VISUAL_DATE: `${new Date().toISOString().slice(0, 10)}T14:00:00+08:00`,
          TWILIGHT_GPUI_VISUAL_FRAME_SECONDS: '0',
          TWILIGHT_GPUI_AUDIT_STATE: auditFile
        },
        windowsHide: false,
        stdio: ['ignore', natLog, natLog]
      })
    )
    closeSync(natLog)
    const natWin = await findWindow(natProc)
    const readAudit = () => {
      try {
        return JSON.parse(readFileSync(auditFile, 'utf8'))
      } catch {
        return null
      }
    }
    await until(() => {
      const st = readAudit()
      return st?.pid === natProc.pid && !st?.homeEmpty
    }, `${tag} gpui initial state`)

    return {
      runDir,
      refProf,
      natProf,
      refProc,
      natProc,
      refWin,
      natWin,
      cdp,
      mainCdp,
      readAudit,
      closePair: async () => {
        try {
          execFileSync(capture, ['--close', natWin.hwnd, String(natProc.pid)], {
            env,
            windowsHide: true,
            timeout: 5000
          })
        } catch {}
        try {
          cdp.close()
        } catch {}
        try {
          mainCdp.close()
        } catch {}
        await cleanupChildren()
      }
    }
  }

  const report = {
    milestone: 'M1c',
    output,
    scenes: {},
    auditElements: {},
    sqliteChecks: null
  }

  try {
    const pair = await launchPair('m1c-maintenance')
    try {
      const captureScene = async (name, prepare = false) => {
        await sleep(900)
        const refPng = join(output, `${name}-electron.png`)
        const natPng = join(output, `${name}-gpui.png`)
        const refCap = captureShot(pair.refWin, refPng, prepare)
        const natCap = captureShot(pair.natWin, natPng, prepare)
        report.scenes[name] = {
          electron: refPng,
          gpui: natPng,
          pointerStable:
            refCap?.pointer?.x === natCap?.pointer?.x &&
            refCap?.pointer?.y === natCap?.pointer?.y
        }
      }

      const nativeHit = async (id) => {
        const state = await until(() => {const s=pair.readAudit();return s?.elements?.[id] ? s : null}, 'native '+id, 12000)
        recordAuditElements(state)
        clickNativeElement(pair.natWin,state,id)
      }
      const nativeInbox = async () => {
        await navigateGpuiSidebar(pair,'nav-child-allSongs','nav-item-allSongs')
        await nativeHit('catalog-tools-trigger')
        await nativeHit('catalog-tools-音乐库整理')
      }
      // Scene 1: the application shelf has the three original creation/import controls.
      await navigateElectronPage(pair.cdp, 'playlists', '歌单')
      await navigateGpuiSidebar(pair, 'nav-child-playlists', 'nav-item-playlists')
      let st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['pl-new-btn'] && s?.elements?.['pl-new-agg-btn'] && s?.elements?.['pl-import-ext-btn'] ? s : null
      }, 'gpui playlists shelf', 12000)
      recordAuditElements(st)
      await captureScene('01-playlists-shelf', true)

      // Scene 2: the manual playlist contains Electron's folder-repair entry;
      // GPUI's additional cross-playlist workbench lives under library tools.
      await evaluate(pair.cdp, `(()=>{const card=Array.from(document.querySelectorAll('.playlist-card')).find(e=>e.querySelector('.card-kind')?.textContent.trim()==='应用');card?.querySelector('.card-open')?.click();return !!card})()`)
      await nativeInbox()
      await nativeHit('library-inbox-tools')
      await nativeHit('playlist-repair-open')
      st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['playlist-repair-close'] &&
          s?.elements?.['playlist-repair-folder-input']
          ? s
          : null
      }, 'gpui inline playlist repair panel', 10000)
      recordAuditElements(st)
      await captureScene('02-playlists-repair-panel')

      // Close inline repair panel before moving to Recent Playback
      if (st?.elements?.['playlist-repair-close']) {
        clickNativeElement(pair.natWin, st, 'playlist-repair-close')
        await sleep(350)
      }

      // Scene 3: 03-recent-playback (verify rec-search-input, rec-filter-pill, rec-platform-pill, rec-clear-history)
      await navigateElectronPage(pair.cdp, 'recent', '最近播放')
      await navigateGpuiSidebar(pair, 'nav-child-recent', 'nav-item-recent')
      st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['rec-search-input'] &&
          s?.elements?.['rec-filter-pill'] &&
          s?.elements?.['rec-platform-pill'] &&
          s?.elements?.['rec-clear-history']
          ? s
          : null
      }, 'gpui recent playback toolbar', 12000)
      recordAuditElements(st)
      await captureScene('03-recent-playback')

      // Scene 4: 04-task-center-f9 (click tb-notifications; verify tc-auto-enrichment-* & tc-identity-inbox-toggle)
      await evaluate(
        pair.cdp,
        `(()=>{
          const btn=document.querySelector('button:has(.pi-bell),[aria-label*="任务"],[aria-label*="通知"],[title*="任务"],[title*="通知"],.notification-btn,.task-center-btn');
          if(btn){btn.click();return true;}
          return false;
        })()`
      )
      st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['tb-notifications'] ? s : null
      }, 'gpui tb-notifications button', 10000)
      clickNativeElement(pair.natWin, st, 'tb-notifications')
      st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['tc-auto-enrichment-new'] &&
          s?.elements?.['tc-auto-enrichment-history'] &&
          s?.elements?.['tc-identity-inbox-toggle']
          ? s
          : null
      }, 'gpui task center F9 scheduler & identity toggle', 10000)
      recordAuditElements(st)
      await captureScene('04-task-center-f9')

      // Scene 5: 05-identity-review-inbox (click tc-identity-inbox-toggle)
      await clickElectronText(pair.cdp, '身份复核|身份核对|收件箱')
      clickNativeElement(pair.natWin, st, 'tc-identity-inbox-toggle')
      st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['identity-review-inbox-kind-all'] &&
          s?.elements?.['identity-review-inbox-unresolved']
          ? s
          : null
      }, 'gpui identity review inbox view', 10000)
      recordAuditElements(st)
      await captureScene('05-identity-review-inbox')

      // Close Task Center popup before opening Library Inbox dialog
      if (st?.elements?.['tc-close']) {
        clickNativeElement(pair.natWin, st, 'tc-close')
        await sleep(350)
      }
      await evaluate(
        pair.cdp,
        `(()=>{document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}));})()`
      )

      // Scene 6: 06-library-inbox-dialog (open Electron LibraryInboxDialog via allSongs -> 库管理 -> 音乐库整理; GPUI via the same catalog tools)
      await navigateElectronPage(pair.cdp, 'allSongs', '所有歌曲')
      await sleep(500)
      await clickElectronText(pair.cdp, '库管理')
      await sleep(350)
      await clickElectronText(pair.cdp, '音乐库整理|暂存箱')
      await nativeInbox()
      st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['library-inbox-dialog'] ||
          s?.elements?.['library-inbox-tab-all'] ||
          s?.elements?.['library-inbox-filter-pending']
          ? s
          : null
      }, 'gpui LibraryInbox dialog', 10000)
      recordAuditElements(st)
      await captureScene('06-library-inbox-dialog')

      // Close Library Inbox dialog cleanly
      if (st?.elements?.['dlg-cancel']) {
        clickNativeElement(pair.natWin, st, 'dlg-cancel')
        await sleep(300)
      }

      // Inspect GPUI SQLite state for report verification
      const sqlitePath = join(pair.natProf, 'data', 'twilight.sqlite')
      if (existsSync(sqlitePath)) {
        const sqlDb = new DatabaseSync(sqlitePath, { readOnly: true })
        try {
          const tracksCount = sqlDb.prepare('SELECT COUNT(*) AS cnt FROM tracks').get().cnt
          const playlistsCount = sqlDb.prepare('SELECT COUNT(*) AS cnt FROM playlists').get().cnt
          const inboxDecisionsCount = sqlDb
            .prepare('SELECT COUNT(*) AS cnt FROM library_inbox_decisions')
            .get().cnt
          const recentStatsCount = sqlDb
            .prepare('SELECT COUNT(*) AS cnt FROM listening_track_stats')
            .get().cnt
          report.sqliteChecks = {
            sqlitePath,
            tracksCount,
            playlistsCount,
            inboxDecisionsCount,
            recentStatsCount
          }
        } finally {
          sqlDb.close()
        }
      }
    } finally {
      await pair.closePair()
    }
  } finally {
    await cleanupChildren()
  }

  for (const id of REQUIRED_AUDIT_ELEMENTS) {
    report.auditElements[id] = Boolean(observedElements[id])
  }

  writeFileSync(join(output, 'report.json'), JSON.stringify(report, null, 2))
  console.log(JSON.stringify(report, null, 2))
}

main().catch((err) => {
  console.error(err)
  process.exitCode = 1
})
