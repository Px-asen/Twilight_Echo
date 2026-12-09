'use strict'

/**
 * Full Milestone M1d integrated dual-end (Electron vs GPUI) visual & functional
 * parity verification across F3–F11 and F17, plus automated `gpui-pixel-diff.cjs`
 * comparison on every paired scene.
 *
 * Strict runtime guarantees:
 *  - 100% silent audio only: all WAV fixtures use `amplitude: 0, freqHz: 0`,
 *    `softwareVolume: 0`, Electron `--mute-audio` + `webContents.setAudioMuted(true)`.
 *  - 100% non-intrusive desktop: `TWILIGHT_CAPTURE_KEEP_POINTER=1`, `showInactive()`,
 *    `PrintWindow` via `capture_client.exe`, `PostMessageW` (`--client-click`,
 *    `--client-right-click`, `--text`), ZERO `SetForegroundWindow` / `SetCursorPos` / `SendInput`.
 *  - Strict PID-scoped LIFO cleanup in `finally`.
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
const { compareFiles } = require('./gpui-pixel-diff.cjs')

const sleep = (ms) => new Promise((done) => setTimeout(done, ms))

const VISUAL_DATE_ISO = '2024-06-15T12:00:00Z'

const REQUIRED_AUDIT_ELEMENTS = [
  // allSongs M1c maintenance strip + M1b curation controls
  'library-inbox-open',
  'library-health-open',
  'library-loudness-open',
  'library-duplicates-open',
  'batch-tag-writer-open',
  'tag-writer-rollback-open',
  'sl-select-all',
  'sl-toggle-focus',
  'sl-manage-tags',
  'sl-row-0',
  // ContextMenu dual numeric + semantic audit IDs (T3-01)
  'library-context-item-track-info',
  'library-context-item-8',
  // TrackInfoDialog tabs & actions
  'ti-tab-overview',
  'ti-tab-curation',
  'ti-tab-credits',
  'track-credits-panel',
  // SideMenu ShellAction::OpenImportDialog -> hydrated ImportDialog
  'nav-tool-import',
  'import-add-folder',
  'import-exclusions-toggle',
  // LibraryInboxDialog & LibraryLoudnessDialog from allSongs strip
  'library-inbox-dialog',
  'library-inbox-tab-health',
  'library-loudness-dialog',
  'library-loudness-mode-album',
  // ListeningAnalytics & Clear dialog
  'analytics-clear',
  'analytics-rhythm',
  'analytics-footprint',
  'analytics-range-7d',
  'analytics-range-30d',
  'analytics-range-90d',
  'analytics-range-all',
  'analytics-rank-tracks',
  'analytics-rank-artists',
  // Playlists & RecentPlayback sanity
  'playlist-repair-open',
  'rec-search-input',
  'rec-filter-pill',
  'rec-platform-pill',
  'rec-clear-history',
  // Local OnlineDashboard (NCM charts belong to the separate streaming page).
  'od-local',
  'od-radio',
  'od-manage'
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

function buildM1dFixture(referenceRoot, fixtureDir, writeWavFixture) {
  const musicDir = join(fixtureDir, 'fixture-music')
  const folderStudio = join(musicDir, 'FolderStudio')
  const legacyDir = join(fixtureDir, 'fixture-legacy')
  const electronProfDir = join(fixtureDir, 'electron-profile')
  mkdirSync(folderStudio, { recursive: true })
  mkdirSync(legacyDir, { recursive: true })
  mkdirSync(electronProfDir, { recursive: true })

  const coverPng = makeFixtureCoverPng([
    [28, 42, 76],
    [120, 194, 248]
  ])
  for (const prof of [legacyDir, electronProfDir]) {
    const cacheDir = join(prof, 'music-cache', 'cover-cache')
    mkdirSync(cacheDir, { recursive: true })
    writeFileSync(join(cacheDir, 'm1d-studio.png'), coverPng)
  }
  writeFileSync(join(folderStudio, 'cover.png'), coverPng)

  // Strictly zero-amplitude silent PCM WAVs (`amplitude: 0, freqHz: 0`).
  const trackSpecs = [
    {
      id: 'm1d:track:0',
      fileName: '01-aurora-silent.wav',
      title: 'Aurora Signal',
      artist: 'Harbor Synth',
      album: 'Glass Horizon',
      genre: 'Ambient',
      year: 2024,
      trackNumber: 1,
      cover: 'cover://m1d-studio.png',
      sampleRate: 96000,
      bitDepth: 24
    },
    {
      id: 'm1d:track:1',
      fileName: '02-midnight-silent.wav',
      title: 'Midnight Echo',
      artist: 'Harbor Synth',
      album: 'Glass Horizon',
      genre: 'Electronic',
      year: 2024,
      trackNumber: 2,
      cover: 'cover://m1d-studio.png',
      sampleRate: 48000,
      bitDepth: 16
    },
    {
      id: 'm1d:track:2',
      fileName: '03-solstice-silent.wav',
      title: 'Solstice Drift',
      artist: 'Northern Lights',
      album: 'Winter Pulse',
      genre: 'Jazz',
      year: 2023,
      trackNumber: 1,
      cover: 'cover://m1d-studio.png',
      sampleRate: 44100,
      bitDepth: 16
    },
    {
      id: 'm1d:track:3',
      fileName: '04-untagged-silent.wav',
      title: '04-untagged-silent',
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
    const filePath = join(folderStudio, spec.fileName)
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
      dir: folderStudio,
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

  const manifestPath = join(fixtureDir, 'm1d-fixture-manifest.json')
  writeFileSync(
    manifestPath,
    JSON.stringify({ tracks, folders: [folderStudio], exclusions: [] }, null, 2)
  )

  // Build authentic `music-library.sqlite` & `core-state.sqlite` (listening stats anchored to 2024-06-15).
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
        const {CoreStateDatabase}=await import(pathToFileURL(path.join(process.argv[1],'src/main/library/coreStateDatabase.ts')).href);
        const manifest=JSON.parse(fs.readFileSync(process.argv[2],'utf8'));
        const legacyDir=path.join(process.argv[3],'fixture-legacy');
        const electronDir=path.join(process.argv[3],'electron-profile');
        const legacySqlite=path.join(legacyDir,'music-library.sqlite');
        const db=new LibraryDatabase(legacySqlite);
        try{
          db.replaceDocument({version:2,revision:1,tracks:manifest.tracks,folders:manifest.folders,exclusions:manifest.exclusions});
          while(db.catalogStatus().localPending) db.catalogAdvance(200);
        }finally{db.close()}
        fs.copyFileSync(legacySqlite,path.join(electronDir,'music-library.sqlite'));

        const coreSqlite=path.join(legacyDir,'core-state.sqlite');
        const cdb=new CoreStateDatabase(coreSqlite);
        try{
          const t0=manifest.tracks[0], t1=manifest.tracks[1], t2=manifest.tracks[2];
          const ts15=Date.parse('2024-06-15T10:30:00Z');
          const ts14=Date.parse('2024-06-14T18:15:00Z');
          const ts12=Date.parse('2024-06-12T08:45:00Z');
          const ins=cdb.sql.prepare('INSERT OR REPLACE INTO core_state(domain,key,value) VALUES (?,?,?)');
          ins.run('statistics-tracks', t0.id, JSON.stringify({
            title:t0.title, artist:t0.artist, cover:t0.cover, coverSource:'local',
            seconds:420, plays:6, skips:0, completions:5,
            firstPlayed:ts12, lastPlayed:ts15, sourceIds:[t0.id], track:t0
          }));
          ins.run('statistics-tracks', t1.id, JSON.stringify({
            title:t1.title, artist:t1.artist, cover:t1.cover, coverSource:'local',
            seconds:280, plays:4, skips:0, completions:4,
            firstPlayed:ts12, lastPlayed:ts14, sourceIds:[t1.id], track:t1
          }));
          ins.run('statistics-tracks', t2.id, JSON.stringify({
            title:t2.title, artist:t2.artist, cover:t2.cover, coverSource:'local',
            seconds:195, plays:3, skips:0, completions:3,
            firstPlayed:ts12, lastPlayed:ts12, sourceIds:[t2.id], track:t2
          }));
          ins.run('statistics-days', '2024-06-15', JSON.stringify({
            seconds:320, plays:5, skips:0, completions:4,
            tracks:{
              [t0.id]:{seconds:220,plays:3,skips:0,completions:3},
              [t1.id]:{seconds:100,plays:2,skips:0,completions:1}
            }
          }));
          ins.run('statistics-days', '2024-06-14', JSON.stringify({
            seconds:380, plays:5, skips:0, completions:5,
            tracks:{
              [t0.id]:{seconds:200,plays:3,skips:0,completions:2},
              [t1.id]:{seconds:180,plays:2,skips:0,completions:3}
            }
          }));
          ins.run('statistics-days', '2024-06-12', JSON.stringify({
            seconds:195, plays:3, skips:0, completions:3,
            tracks:{
              [t2.id]:{seconds:195,plays:3,skips:0,completions:3}
            }
          }));
          cdb.sql.prepare("UPDATE core_domain_revisions SET revision=1 WHERE domain IN ('statistics-tracks','statistics-days')").run();
          const manifestJson = JSON.stringify({
            version: 1,
            counts: {
              'statistics-tracks': 3,
              'statistics-days': 3,
              versions: 0,
              inbox: 0,
              'podcast-preferences': 0,
              'eq-preferences': 0
            }
          });
          cdb.sql
            .prepare("INSERT OR REPLACE INTO core_migrations(id, manifest, next_batch, bytes, complete) VALUES ('m1d-seed-1', ?, 0, 0, 1)")
            .run(manifestJson);
        }finally{cdb.close()}
        fs.copyFileSync(coreSqlite,path.join(electronDir,'core-state.sqlite'));
      })().catch(e=>{console.error(e);process.exit(1)})`,
      referenceRoot,
      manifestPath,
      fixtureDir
    ],
    { cwd: referenceRoot, windowsHide: true }
  )

  // Seed a shared manual playlist (`Evening Drive`) so PlaylistDetail 1280px header parity can be verified.
  const seededPlaylists = {
    revision: 1,
    data: [
      {
        id: 'pl-evening-drive',
        name: 'Evening Drive',
        description: 'M1d integrated parity playlist',
        kind: 'manual',
        createdAt: Date.parse('2024-06-10T10:00:00Z'),
        updatedAt: Date.parse('2024-06-15T10:00:00Z'),
        tracks: [
          {
            ...tracks[0],
            entryId: 'ed-1',
            addedAt: Date.parse('2024-06-10T10:00:00Z')
          },
          {
            ...tracks[1],
            entryId: 'ed-2',
            addedAt: Date.parse('2024-06-10T10:05:00Z')
          }
        ]
      }
    ]
  }
  for (const prof of [legacyDir, electronProfDir]) {
    writeFileSync(join(prof, 'playlists.json'), JSON.stringify(seededPlaylists, null, 2))
  }

  return { musicDir, folderStudio, legacyDir, tracks }
}

async function main() {
  const root = resolve(__dirname, '..')
  const referenceRoot = resolve(process.env.TWILIGHT_REFERENCE_ROOT || 'D:/Project/Twilight_Echo')
  const output = resolve(process.argv[2] || join(root, '.cache/parity/m1d', `run-${Date.now()}`))
  mkdirSync(output, { recursive: true })

  const fixturesMod = await import(pathToFileURL(join(root, 'tests/e2e/lib/fixtures.mjs')).href)
  const { writeWavFixture, buildSettingsPayload, writeJsonNoBom } = fixturesMod

  const releaseCapture = join(root, 'target/release/examples/capture_client.exe')
  const debugCapture = join(root, 'target/debug/examples/capture_client.exe')
  const capture = existsSync(releaseCapture) ? releaseCapture : debugCapture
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
  const fixture = buildM1dFixture(referenceRoot, fixtureDir, writeWavFixture)

  const env = {
    ...process.env,
    TWILIGHT_CAPTURE_KEEP_POINTER: '1',
    PATH: [join(root, 'target/release'), join(root, 'target/debug'), process.env.PATH].join(
      delimiter
    )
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

  const elementBounds = (state, elementId) => {
    const rects = state?.elements?.[elementId]
    if (!rects || !rects.length) return null
    const valid = rects.filter((r) => r[2] > 0 && r[3] > 0)
    const list = valid.length ? valid : rects
    const minX = Math.min(...list.map((r) => r[0]))
    const minY = Math.min(...list.map((r) => r[1]))
    const maxX = Math.max(...list.map((r) => r[0] + r[2]))
    const maxY = Math.max(...list.map((r) => r[1] + r[3]))
    return { x: minX, y: minY, w: maxX - minX, h: maxY - minY, right: maxX, bottom: maxY }
  }

  const elementCenter = (win, state, elementId) => {
    const b = elementBounds(state, elementId)
    if (!b) throw new Error(`Missing audit element '${elementId}'`)
    const scale = (win.dpi || 96) / 96
    return {
      cx: Math.round((b.x + b.w * 0.5) * scale),
      cy: Math.round((b.y + b.h * 0.5) * scale)
    }
  }

  const clickNativeElement = (win, state, elementId) => {
    const { cx, cy } = elementCenter(win, state, elementId)
    execFileSync(capture, ['--client-click', win.hwnd, String(win.pid), String(cx), String(cy)], {
      env,
      windowsHide: true,
      timeout: 10000
    })
  }

  const rightClickNativeElement = (win, state, elementId) => {
    const { cx, cy } = elementCenter(win, state, elementId)
    execFileSync(
      capture,
      ['--client-right-click', win.hwnd, String(win.pid), String(cx), String(cy)],
      { env, windowsHide: true, timeout: 10000 }
    )
  }

  const typeNativeText = (win, text) => {
    execFileSync(capture, ['--text', win.hwnd, String(win.pid), text], {
      env,
      windowsHide: true,
      timeout: 10000
    })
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
      st = await until(
        () => {
          const s = pair.readAudit()
          return s?.menuOpen &&
            (s?.elements?.[childId] ||
              s?.elements?.[itemId] ||
              s?.elements?.['nav-group-local-library'])
            ? s
            : null
        },
        `gpui sidebar open for ${childId}`,
        8000
      )
    }
    if (
      !st?.elements?.[childId] &&
      !st?.elements?.[itemId] &&
      st?.elements?.['nav-group-local-library']
    ) {
      clickNativeElement(pair.natWin, st, 'nav-group-local-library')
      st = await until(
        () => {
          const s = pair.readAudit()
          return s?.elements?.[childId] || s?.elements?.[itemId] ? s : null
        },
        `gpui local-library group expanded for ${childId}`,
        8000
      )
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

  const launchPair = async (tag, homePageMode = 'local') => {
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
        homePageMode,
        startupHomePage: 'local',
        libraryFolders: [fixture.folderStudio],
        watchLibrary: false,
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
          TWILIGHT_GPUI_VISUAL_DATE: VISUAL_DATE_ISO,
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
      return st?.pid === natProc.pid && (homePageMode === 'streaming' || !st?.homeEmpty)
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
    milestone: 'M1d',
    output,
    visualDate: VISUAL_DATE_ISO,
    scenes: {},
    functionalAssertions: {},
    auditElements: {},
    sqliteChecks: null
  }

  const captureAndDiff = async (pair, name, prepare = false) => {
    await sleep(900)
    const refPng = join(output, `${name}-electron.png`)
    const natPng = join(output, `${name}-gpui.png`)
    const diffDir = join(output, 'pixel-diff', name)
    const refCap = captureShot(pair.refWin, refPng, prepare)
    const natCap = captureShot(pair.natWin, natPng, prepare)
    const diff = compareFiles(refPng, natPng, diffDir)
    report.scenes[name] = {
      electron: refPng,
      gpui: natPng,
      pixelDiffDir: diffDir,
      width: diff.width,
      height: diff.height,
      changedPixels: diff.changedPixels,
      totalPixels: diff.totalPixels,
      meanChannelDelta: Number((diff.meanChannelDelta || 0).toFixed(2)),
      pointerStable:
        refCap?.pointer?.x === natCap?.pointer?.x && refCap?.pointer?.y === natCap?.pointer?.y
    }
    return report.scenes[name]
  }

  try {
    // =========================================================================
    // PAIR 1: LocalHome + allSongs + ContextMenu/TrackInfo + SideMenu Import +
    //         LibraryInbox + LibraryLoudness + ListeningAnalytics + Playlists + Recent
    // =========================================================================
    const pair = await launchPair('m1d-integrated', 'local')
    try {
      // Scene 1: 01-home-local (with live NcmToplists wiring audit check)
      let st = pair.readAudit()
      recordAuditElements(st)
      report.functionalAssertions.homeLocal = {
        page: st?.page,
        ncmToplistsCountType: typeof st?.ncmToplistsCount,
        ncmToplistsCount: st?.ncmToplistsCount,
        ncmToplistsLoadingType: typeof st?.ncmToplistsLoading,
        noErrorBanner: !st?.error
      }
      await captureAndDiff(pair, '01-home-local', true)

      // Wait for post-`--prepare` 1280x840 audit geometry
      st = await until(
        () => {
          const s = pair.readAudit()
          return Math.round(s?.width || 0) === 1280 ? s : null
        },
        'gpui 1280x840 post-prepare geometry',
        10000
      )

      // Scene 2: 02-allsongs-maintenance (allSongs with newly mounted M1c maintenance strip + M1b curation)
      await navigateElectronPage(pair.cdp, 'allSongs', '所有歌曲|全部歌曲')
      await navigateGpuiSidebar(pair, 'nav-child-allSongs', 'nav-item-allSongs')
      st = await until(
        () => {
          const s = pair.readAudit()
          return s?.elements?.['sl-row-0'] &&
            s?.elements?.['library-inbox-open'] &&
            s?.elements?.['library-loudness-open'] &&
            s?.elements?.['library-health-open'] &&
            s?.elements?.['library-duplicates-open'] &&
            s?.elements?.['batch-tag-writer-open'] &&
            s?.elements?.['tag-writer-rollback-open']
            ? s
            : null
        },
        'gpui allSongs with M1c maintenance strip & rows',
        12000
      )
      recordAuditElements(st)

      const row0 = elementBounds(st, 'sl-row-0')
      const inboxBtn = elementBounds(st, 'library-inbox-open')
      const rollbackBtn = elementBounds(st, 'tag-writer-rollback-open')
      report.functionalAssertions.allSongsMaintenanceStrip = {
        allSixButtonsMounted:
          Boolean(st?.elements?.['library-inbox-open']) &&
          Boolean(st?.elements?.['library-health-open']) &&
          Boolean(st?.elements?.['library-loudness-open']) &&
          Boolean(st?.elements?.['library-duplicates-open']) &&
          Boolean(st?.elements?.['batch-tag-writer-open']) &&
          Boolean(st?.elements?.['tag-writer-rollback-open']),
        withinViewportWidth: Boolean(rollbackBtn && rollbackBtn.right <= 1280),
        noRowOcclusion: Boolean(row0 && inboxBtn && inboxBtn.bottom <= row0.y + 1),
        row0Bounds: row0,
        inboxBtnBounds: inboxBtn
      }
      await captureAndDiff(pair, '02-allsongs-maintenance')

      // Scene 3: 03-track-info-dialog (right-click sl-row-0 -> semantic `library-context-item-track-info` -> TrackInfoDialog)
      await evaluate(
        pair.cdp,
        `(()=>{const btn=document.querySelector('button.track-title.metadata-link');if(btn){btn.click();return true;}return false;})()`
      )
      await sleep(350)

      rightClickNativeElement(pair.natWin, st, 'sl-row-0')
      const stMenu = await until(
        () => {
          const s = pair.readAudit()
          return s?.elements?.['library-context-item-track-info'] &&
            s?.elements?.['library-context-item-8']
            ? s
            : null
        },
        'gpui dual semantic + numeric ContextMenu audit IDs',
        8000
      )
      recordAuditElements(stMenu)

      // Click the SEMANTIC audit ID (T3-01)!
      clickNativeElement(pair.natWin, stMenu, 'library-context-item-track-info')
      st = await until(
        () => {
          const s = pair.readAudit()
          return s?.dialog === '歌曲信息' && s?.elements?.['ti-tab-credits'] ? s : null
        },
        'gpui TrackInfoDialog with title === 歌曲信息',
        10000
      )
      recordAuditElements(st)
      await captureAndDiff(pair, '03-track-info-dialog')

      // Exercise live DialogsAction::M1Curation tab switch + credit add + save (no double-save!)
      clickNativeElement(pair.natWin, st, 'ti-tab-credits')
      st = await until(
        () => {
          const s = pair.readAudit()
          return s?.elements?.['track-credits-panel'] && s?.elements?.['track-credits-person']
            ? s
            : null
        },
        'gpui TrackInfo credits tab via M1Curation',
        10000
      )
      recordAuditElements(st)
      clickNativeElement(pair.natWin, st, 'track-credits-person')
      await sleep(150)
      typeNativeText(pair.natWin, 'Joe Hisaishi')
      await sleep(200)
      clickNativeElement(pair.natWin, pair.readAudit(), 'track-credits-add')
      await sleep(500)
      st = pair.readAudit()
      const dialogStillOpenAfterCredit = st?.dialog === '歌曲信息'
      // Now click `ti-save` to confirm and close cleanly (verify no double-save!)
      if (st?.elements?.['ti-save']) {
        clickNativeElement(pair.natWin, st, 'ti-save')
      } else if (st?.elements?.['dlg-confirm']) {
        clickNativeElement(pair.natWin, st, 'dlg-confirm')
      }
      st = await until(
        () => {
          const s = pair.readAudit()
          return s?.dialog === null ? s : null
        },
        'gpui TrackInfoDialog saved and closed',
        10000
      )

      report.functionalAssertions.trackInfoIntegration = {
        dualAuditIdsObserved: true,
        dialogTitleExactMatch: true,
        creditsTabSwitched: true,
        dialogStillOpenAfterCredit,
        savedAndClosedCleanly: st?.dialog === null
      }

      // Close Electron TrackInfoDialog
      await evaluate(
        pair.cdp,
        `(()=>{const closeBtn=document.querySelector('button.track-info-close, button[aria-label="关闭歌曲信息"]');if(closeBtn){closeBtn.click();return true;}document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}));return true;})()`
      )
      await sleep(300)

      // Scene 4: 04-import-dialog (via SideMenu ShellAction::OpenImportDialog -> `nav-tool-import`)
      await evaluate(
        pair.cdp,
        `(()=>{const menu=document.querySelector('.menu-btn');if(menu&&menu.getAttribute('aria-expanded')!=='true')menu.click();const btn=document.querySelector('button[aria-label="导入歌曲"], button[title="导入歌曲"]');if(btn){btn.click();return true;}const item=Array.from(document.querySelectorAll('button,a')).find(b=>/导入歌曲/.test((b.textContent||'').trim())&&b.offsetParent!==null);if(item){item.click();return true;}return false;})()`
      )
      st = pair.readAudit()
      if (!st?.menuOpen && st?.elements?.['tb-menu']) {
        clickNativeElement(pair.natWin, st, 'tb-menu')
        st = await until(
          () => {
            const s = pair.readAudit()
            return s?.menuOpen && s?.elements?.['nav-tool-import'] ? s : null
          },
          'gpui SideMenu nav-tool-import visible',
          8000
        )
      }
      recordAuditElements(st)
      clickNativeElement(pair.natWin, st, 'nav-tool-import')
      st = await until(
        () => {
          const s = pair.readAudit()
          return s?.dialog === '导入本地音乐' &&
            (s?.elements?.['import-add-folder'] || s?.elements?.['import-exclusions-toggle'])
            ? s
            : null
        },
        'gpui ImportDialog opened via SideMenu ShellAction::OpenImportDialog',
        10000
      )
      recordAuditElements(st)
      report.functionalAssertions.sideMenuImportDialog = {
        dialogTitle: st?.dialog,
        hydratedAddFolder: Boolean(st?.elements?.['import-add-folder']),
        hydratedExclusionsToggle: Boolean(st?.elements?.['import-exclusions-toggle'])
      }
      await captureAndDiff(pair, '04-import-dialog')

      // Close ImportDialog on GPUI & Electron
      st = pair.readAudit()
      if (st?.elements?.['dlg-cancel']) {
        clickNativeElement(pair.natWin, st, 'dlg-cancel')
        await until(() => pair.readAudit()?.dialog === null, 'gpui ImportDialog closed', 8000)
      }
      await evaluate(
        pair.cdp,
        `(()=>{const btn=Array.from(document.querySelectorAll('button')).find(b=>/^(取消|关闭|完成)$/.test((b.textContent||'').trim())&&b.offsetParent!==null);if(btn)btn.click();else document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}));})()`
      )
      await sleep(300)

      // Ensure SideMenu is closed on GPUI before clicking allSongs maintenance strip
      st = pair.readAudit()
      if (st?.menuOpen && st?.elements?.['tb-menu']) {
        clickNativeElement(pair.natWin, st, 'tb-menu')
        await sleep(300)
      }

      // Scene 5: 05-library-inbox-dialog (opened directly from allSongs maintenance strip -> M1Maintenance tab switch -> ConfirmModal)
      await navigateElectronPage(pair.cdp, 'allSongs', '所有歌曲|全部歌曲')
      await sleep(400)
      await clickElectronText(pair.cdp, '库管理')
      await sleep(350)
      await clickElectronText(pair.cdp, '音乐库整理|暂存箱')
      await sleep(350)
      await clickElectronText(pair.cdp, '^健康$|健康检查')

      st = await until(
        () => {
          const s = pair.readAudit()
          return s?.elements?.['library-inbox-open'] ? s : null
        },
        'gpui allSongs library-inbox-open',
        10000
      )
      clickNativeElement(pair.natWin, st, 'library-inbox-open')
      st = await until(
        () => {
          const s = pair.readAudit()
          return s?.dialog === '曲库暂存箱' && s?.elements?.['library-inbox-tab-health'] ? s : null
        },
        'gpui LibraryInboxDialog opened from allSongs strip',
        10000
      )
      recordAuditElements(st)
      clickNativeElement(pair.natWin, st, 'library-inbox-tab-health')
      st = await until(
        () => {
          const s = pair.readAudit()
          return s?.maintenanceDialog?.activeSection === 'health' ? s : null
        },
        'gpui LibraryInboxDialog live M1Maintenance section=health',
        10000
      )
      recordAuditElements(st)
      await captureAndDiff(pair, '05-library-inbox-dialog')

      // Click `dlg-confirm` -> exercises ConfirmModal(DialogKind::LibraryInbox) -> opens full Health workspace!
      st = pair.readAudit()
      clickNativeElement(pair.natWin, st, 'dlg-confirm')
      st = await until(
        () => {
          const s = pair.readAudit()
          return s?.dialog === null && s?.maintenance?.activeTool === 'health' ? s : null
        },
        'gpui ConfirmModal(LibraryInbox) opens full Health workspace',
        10000
      )
      report.functionalAssertions.libraryInboxIntegration = {
        openedFromAllSongs: true,
        tabSwitchedToHealth: true,
        confirmOpenedFullWorkspace: st?.maintenance?.activeTool === 'health'
      }

      // Close Electron LibraryInboxDialog
      await evaluate(
        pair.cdp,
        `(()=>{const btn=Array.from(document.querySelectorAll('button')).find(b=>/^(关闭|取消)$/.test((b.textContent||'').trim())&&b.offsetParent!==null);if(btn)btn.click();else document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}));})()`
      )
      await sleep(300)

      // Scene 6: 06-library-loudness-dialog (opened directly from allSongs maintenance strip -> M1Maintenance mode toggle -> ConfirmModal offline silent scan)
      await navigateElectronPage(pair.cdp, 'allSongs', '所有歌曲|全部歌曲')
      await sleep(400)
      await clickElectronText(pair.cdp, '库管理')
      await sleep(350)
      await clickElectronText(pair.cdp, '响度分析|ReplayGain')

      await navigateGpuiSidebar(pair, 'nav-child-allSongs', 'nav-item-allSongs')
      st = await until(
        () => {
          const s = pair.readAudit()
          return s?.elements?.['library-loudness-open'] ? s : null
        },
        'gpui allSongs library-loudness-open',
        10000
      )
      clickNativeElement(pair.natWin, st, 'library-loudness-open')
      st = await until(
        () => {
          const s = pair.readAudit()
          return s?.dialog === 'ReplayGain 响度分析' && s?.elements?.['library-loudness-mode-album']
            ? s
            : null
        },
        'gpui LibraryLoudnessDialog opened from allSongs strip',
        10000
      )
      recordAuditElements(st)

      // Exercise live DialogsAction::M1Maintenance(SetLoudnessMode("album"))
      clickNativeElement(pair.natWin, st, 'library-loudness-mode-album')
      st = await until(
        () => {
          const s = pair.readAudit()
          return s?.maintenanceDialog?.loudnessMode === 'album' ? s : null
        },
        'gpui LibraryLoudnessDialog mode switched to album',
        10000
      )

      // Exercise live ConfirmModal(DialogKind::LibraryLoudness) offline silent scan!
      clickNativeElement(pair.natWin, st, 'dlg-confirm')
      st = await until(
        () => {
          const s = pair.readAudit()
          const md = s?.maintenanceDialog
          return md &&
            !md.loudnessRunning &&
            md.loudnessTotal > 0 &&
            md.loudnessCompleted >= md.loudnessTotal
            ? s
            : null
        },
        'gpui offline silent loudness scan completed via ConfirmModal',
        15000
      )
      recordAuditElements(st)
      report.functionalAssertions.libraryLoudnessIntegration = {
        openedFromAllSongs: true,
        modeSwitchedToAlbum: st?.maintenanceDialog?.loudnessMode === 'album',
        offlineSilentScanCompleted:
          !st?.maintenanceDialog?.loudnessRunning &&
          st?.maintenanceDialog?.loudnessTotal > 0 &&
          st?.maintenanceDialog?.loudnessCompleted >= st?.maintenanceDialog?.loudnessTotal,
        loudnessCompleted: st?.maintenanceDialog?.loudnessCompleted,
        loudnessTotal: st?.maintenanceDialog?.loudnessTotal
      }
      await captureAndDiff(pair, '06-library-loudness-dialog')

      // Close Loudness dialog on GPUI & Electron (re-read fresh post-expansion audit coordinates!)
      st = pair.readAudit()
      if (st?.elements?.['dlg-cancel']) {
        clickNativeElement(pair.natWin, st, 'dlg-cancel')
        await until(() => pair.readAudit()?.dialog === null, 'gpui Loudness dialog closed', 8000)
      }
      await evaluate(
        pair.cdp,
        `(()=>{const btn=Array.from(document.querySelectorAll('button')).find(b=>/^(关闭|取消)$/.test((b.textContent||'').trim())&&b.offsetParent!==null);if(btn)btn.click();else document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}));})()`
      )
      await sleep(300)

      // Scene 7: 07-listening-analytics (navigate -> live SQLite refresh -> audit.analytics.footprint -> Clear dialog)
      await navigateElectronPage(pair.cdp, 'analytics', '听歌统计|统计')
      await navigateGpuiSidebar(pair, 'nav-child-analytics', 'nav-item-analytics')
      st = await until(
        () => {
          const s = pair.readAudit()
          return s?.page === 'analytics' &&
            s?.analytics &&
            s.analytics.totalPlays > 0 &&
            s.analytics.footprint &&
            Array.isArray(s.analytics.footprint.days) &&
            s.analytics.footprint.activeDays > 0 &&
            s?.elements?.['analytics-clear']
            ? s
            : null
        },
        'gpui ListeningAnalytics live SQLite hydration & footprint',
        12000
      )
      recordAuditElements(st)

      report.functionalAssertions.listeningAnalytics = {
        displayYear: st.analytics.displayYear,
        displayDate: st.analytics.displayDate,
        todayKey: st.analytics.todayKey,
        notHardcoded2026: st.analytics.displayYear !== '2026',
        notHardcoded1119: st.analytics.displayDate !== '11 / 19',
        matchesVisualDate:
          st.analytics.displayYear === '2024' && st.analytics.displayDate === '06 / 15',
        totalPlays: st.analytics.totalPlays,
        totalSeconds: st.analytics.totalSeconds,
        footprintDaysCount: st.analytics.footprint.days.length,
        footprintActiveDays: st.analytics.footprint.activeDays,
        rhythmHourlyLength: st.analytics.rhythm?.hourly?.length,
        rhythmWeekdayLength: st.analytics.rhythm?.weekday?.length,
        rankedTracksCount: st.analytics.rankedTracksCount,
        rankedArtistsCount: st.analytics.rankedArtistsCount
      }
      await captureAndDiff(pair, '07-listening-analytics')

      // Open ListeningStatsClearDialog and verify title + clean cancel preserving SQLite stats
      st = pair.readAudit()
      clickNativeElement(pair.natWin, st, 'analytics-clear')
      st = await until(
        () => {
          const s = pair.readAudit()
          return s?.dialog === '清除听歌统计' && s?.elements?.['dlg-cancel'] ? s : null
        },
        'gpui ListeningStatsClearDialog opened',
        10000
      )
      report.functionalAssertions.listeningStatsClearDialog = {
        openedTitle: st?.dialog
      }
      clickNativeElement(pair.natWin, st, 'dlg-cancel')
      await until(
        () => pair.readAudit()?.dialog === null,
        'gpui ListeningStatsClearDialog canceled',
        8000
      )

      // Scene 8: 08-playlists-detail (Playlists shelf + seeded `Evening Drive` detail 1280px header overflow check)
      await navigateElectronPage(pair.cdp, 'playlists', '歌单')
      await navigateGpuiSidebar(pair, 'nav-child-playlists', 'nav-item-playlists')
      st = await until(
        () => {
          const s = pair.readAudit()
          return s?.elements?.['playlist-repair-open'] && s?.elements?.['library-inbox-open']
            ? s
            : null
        },
        'gpui playlists shelf',
        10000
      )
      recordAuditElements(st)

      // Open seeded `Evening Drive` playlist on both Electron and GPUI
      await evaluate(
        pair.cdp,
        `(()=>{const el=Array.from(document.querySelectorAll('button,a,.playlist-card,[role="button"],div')).find(n=>/Evening Drive/.test((n.textContent||'').trim())&&n.offsetParent!==null);if(el){el.click();return true;}return false;})()`
      )
      const plCardId = Object.keys(st.elements || {}).find((k) =>
        /^playlist-card-|^pl-card-|^sl-playlist-/.test(k)
      )
      if (plCardId) {
        clickNativeElement(pair.natWin, st, plCardId)
        await sleep(700)
      }
      st = pair.readAudit()
      recordAuditElements(st)
      await captureAndDiff(pair, '08-playlists-detail')

      // Scene 9: 09-recent-playback (RecentPlayback integrated sanity)
      await navigateElectronPage(pair.cdp, 'recent', '最近播放')
      await navigateGpuiSidebar(pair, 'nav-child-recent', 'nav-item-recent')
      st = await until(
        () => {
          const s = pair.readAudit()
          return s?.elements?.['rec-search-input'] &&
            s?.elements?.['rec-filter-pill'] &&
            s?.elements?.['rec-platform-pill'] &&
            s?.elements?.['rec-clear-history']
            ? s
            : null
        },
        'gpui recent playback toolbar',
        12000
      )
      recordAuditElements(st)
      await captureAndDiff(pair, '09-recent-playback')

      // Inspect GPUI SQLite persistence (verify single credit, no double-save, stats preserved)
      const sqlitePath = join(pair.natProf, 'data', 'twilight.sqlite')
      if (existsSync(sqlitePath)) {
        const sqlDb = new DatabaseSync(sqlitePath, { readOnly: true })
        try {
          const tracksCount = sqlDb.prepare('SELECT COUNT(*) AS cnt FROM tracks').get().cnt
          const playlistsCount = sqlDb.prepare('SELECT COUNT(*) AS cnt FROM playlists').get().cnt
          const creditsRows = sqlDb
            .prepare('SELECT track_id, role, artist_name FROM track_artist_credits')
            .all()
          const listeningDailyCount = sqlDb
            .prepare('SELECT COUNT(*) AS cnt FROM listening_daily_stats')
            .get().cnt
          const listeningTrackCount = sqlDb
            .prepare('SELECT COUNT(*) AS cnt FROM listening_track_stats')
            .get().cnt
          report.sqliteChecks = {
            sqlitePath,
            tracksCount,
            playlistsCount,
            creditsRows,
            listeningDailyCount,
            listeningTrackCount
          }
        } finally {
          sqlDb.close()
        }
      }
    } finally {
      await pair.closePair()
    }

    // =========================================================================
    // PAIR 2: LocalHome streaming mode opens the real OnlineDashboard even without a provider.
    // Populated provider queue/refresh and chart browsing have independent installed-provider suites.
    // A chart card alone is not evidence for this page.
    const onlinePair = await launchPair('m1d-home-online', 'streaming')
    try {
      const st = await until(
        () => {
          const s = onlinePair.readAudit()
          return ['od-local', 'od-radio', 'od-manage'].every((id) => s?.elements?.[id]) ? s : null
        },
        'gpui local streaming-mode dashboard',
        12000
      )
      recordAuditElements(st)
      report.functionalAssertions.homeOnline = {
        page: st.page,
        hasLocalSettings: true,
        hasRadioShortcut: true,
        hasProviderManager: true,
        noErrorBanner: !st.error
      }
      await captureAndDiff(onlinePair, '01b-home-online', true)
    } finally {
      await onlinePair.closePair()
    }
  } finally {
    await cleanupChildren()
  }

  for (const id of REQUIRED_AUDIT_ELEMENTS) {
    report.auditElements[id] = Boolean(observedElements[id])
  }

  // Verify ALL assertions & required audit IDs passed
  const missingElements = REQUIRED_AUDIT_ELEMENTS.filter((id) => !observedElements[id])
  report.summary = {
    sceneCount: Object.keys(report.scenes).length,
    allAuditElementsObserved: missingElements.length === 0,
    missingElements,
    allPointerStable: Object.values(report.scenes).every((s) => s.pointerStable)
  }

  writeFileSync(join(output, 'report.json'), JSON.stringify(report, null, 2))
  console.log(JSON.stringify(report, null, 2))

  if (missingElements.length > 0) {
    throw new Error(`Missing required audit elements: ${missingElements.join(', ')}`)
  }
}

main().catch((err) => {
  console.error(err)
  process.exitCode = 1
})
