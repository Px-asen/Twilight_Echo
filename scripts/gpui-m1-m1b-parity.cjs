'use strict'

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
const { DatabaseSync } = require('node:sqlite')
const { PNG } = require('pngjs')
const { CdpClient, evaluate } = require('./theme-visual-regression.cjs')

const sleep = (ms) => new Promise((done) => setTimeout(done, ms))

const REQUIRED_AUDIT_ELEMENTS = [
  'sl-sort-pill',
  'sl-select-all',
  'sl-row-0-rating-step-7',
  'music-tags-create',
  'music-tags-assign',
  'music-tags-filter-0',
  'focus-add-rule',
  'focus-play',
  'focus-preset-name',
  'focus-preset-save',
  'sl-exploration-open',
  'genres-new-btn',
  'genre-workspace-hierarchy',
  'genre-workspace-override-parent',
  'genre-workspace-map',
  'ti-tab-credits',
  'track-credits-panel'
]

function riffChunk(id, contents) {
  const dst = Buffer.alloc(8 + contents.length + (contents.length & 1))
  dst.write(id, 0, 4, 'ascii')
  dst.writeUInt32LE(contents.length, 4)
  contents.copy(dst, 8)
  return dst
}

/**
 * Write a valid RIFF PCM WAV containing strictly zero-amplitude silence
 * (`amplitude = 0`, `freqHz = 0`). Optional RIFF LIST/INFO tags are omitted for untagged tracks.
 */
function writeSilentWav(filePath, infoTags = null, sampleRate = 44100, bitDepth = 16, seconds = 2) {
  const channels = 2
  const blockAlign = channels * (bitDepth / 8)
  const byteRate = sampleRate * blockAlign
  const fmt = Buffer.alloc(16)
  fmt.writeUInt16LE(1, 0) // PCM
  fmt.writeUInt16LE(channels, 2)
  fmt.writeUInt32LE(sampleRate, 4)
  fmt.writeUInt32LE(byteRate, 8)
  fmt.writeUInt16LE(blockAlign, 12)
  fmt.writeUInt16LE(bitDepth, 14)

  const parts = [Buffer.from('WAVE'), riffChunk('fmt ', fmt)]
  if (infoTags && Object.keys(infoTags).length > 0) {
    const infoChunks = Object.entries(infoTags).map(([id, text]) =>
      riffChunk(id, Buffer.from(`${text}\0`, 'utf8'))
    )
    parts.push(riffChunk('LIST', Buffer.concat([Buffer.from('INFO'), ...infoChunks])))
  }
  const dataBytes = sampleRate * blockAlign * seconds
  parts.push(riffChunk('data', Buffer.alloc(dataBytes, 0)))
  writeFileSync(filePath, riffChunk('RIFF', Buffer.concat(parts)))
}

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

function buildMultiFolderFixture(referenceRoot, fixtureDir) {
  const musicDir = join(fixtureDir, 'fixture-music')
  const folderRock = join(musicDir, 'FolderRock')
  const folderJazz = join(musicDir, 'FolderJazz')
  const legacyDir = join(fixtureDir, 'fixture-legacy')
  const electronProfDir = join(fixtureDir, 'electron-profile')
  mkdirSync(folderRock, { recursive: true })
  mkdirSync(folderJazz, { recursive: true })
  mkdirSync(legacyDir, { recursive: true })
  mkdirSync(electronProfDir, { recursive: true })

  const covers = [
    [
      [42, 48, 86],
      [238, 128, 168]
    ],
    [
      [34, 66, 72],
      [226, 188, 108]
    ]
  ]
  for (const prof of [legacyDir, electronProfDir]) {
    const cacheDir = join(prof, 'music-cache', 'cover-cache')
    mkdirSync(cacheDir, { recursive: true })
    writeFileSync(join(cacheDir, 'm1b-rock.png'), makeFixtureCoverPng(covers[0]))
    writeFileSync(join(cacheDir, 'm1b-jazz.png'), makeFixtureCoverPng(covers[1]))
  }
  writeFileSync(join(folderRock, 'cover.png'), makeFixtureCoverPng(covers[0]))
  writeFileSync(join(folderJazz, 'cover.png'), makeFixtureCoverPng(covers[1]))

  const specs = [
    {
      id: 'm1b:track:0',
      folder: folderRock,
      fileName: '01-neon-drive.wav',
      title: 'Aurora Synth',
      artist: 'Neon Horizon',
      album: 'Chrome Nights',
      genre: 'Synthwave',
      year: 2023,
      trackNumber: 1,
      cover: 'cover://m1b-rock.png',
      sampleRate: 48000,
      bitDepth: 24,
      tagged: true
    },
    {
      id: 'm1b:track:1',
      folder: folderRock,
      fileName: '02-circuit-pulse.wav',
      title: 'Circuit Pulse',
      artist: 'Neon Horizon',
      album: 'Chrome Nights',
      genre: 'Electronic',
      year: 2023,
      trackNumber: 2,
      cover: 'cover://m1b-rock.png',
      sampleRate: 48000,
      bitDepth: 24,
      tagged: true
    },
    {
      id: 'm1b:track:2',
      folder: folderRock,
      fileName: '03-granite-anthem.wav',
      title: 'Granite Anthem',
      artist: 'Iron Harbor',
      album: 'Echo Foundry',
      genre: 'Rock',
      year: 2021,
      trackNumber: 1,
      cover: 'cover://m1b-rock.png',
      sampleRate: 44100,
      bitDepth: 16,
      tagged: true
    },
    {
      id: 'm1b:track:3',
      folder: folderJazz,
      fileName: '04-midnight-velvet.wav',
      title: 'Midnight Velvet',
      artist: 'Blue Lantern Quartet',
      album: 'Harbor After Hours',
      genre: 'Jazz',
      year: 2020,
      trackNumber: 1,
      cover: 'cover://m1b-jazz.png',
      sampleRate: 44100,
      bitDepth: 16,
      tagged: true
    },
    {
      id: 'm1b:track:4',
      folder: folderJazz,
      fileName: '05-untagged-demo.wav',
      title: '05-untagged-demo',
      artist: 'Unknown Artist',
      album: 'Unknown Album',
      genre: '',
      year: null,
      trackNumber: null,
      cover: null,
      sampleRate: 44100,
      bitDepth: 16,
      tagged: false
    },
    {
      id: 'm1b:track:5',
      folder: folderJazz,
      fileName: '06-exclusion-demo.wav',
      title: 'Zzz Exclusion Demo',
      artist: 'Demo Artist',
      album: 'Demo Album',
      genre: 'Jazz',
      year: 2022,
      trackNumber: 2,
      cover: 'cover://m1b-jazz.png',
      sampleRate: 44100,
      bitDepth: 16,
      tagged: true
    }
  ]

  const tracks = specs.map((spec) => {
    const filePath = join(spec.folder, spec.fileName)
    const infoTags = spec.tagged
      ? {
          INAM: spec.title,
          IART: spec.artist,
          IPRD: spec.album,
          IGNR: spec.genre,
          ITRK: String(spec.trackNumber || 1)
        }
      : null
    writeSilentWav(filePath, infoTags, spec.sampleRate, spec.bitDepth, 2)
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

  // Create an excluded silent WAV so ImportDialog exclusions drawer displays live data.
  const excludedPath = join(folderJazz, '99-excluded-draft.wav')
  writeSilentWav(excludedPath, null, 44100, 16, 1)

  const manifestPath = join(fixtureDir, 'm1b-fixture-manifest.json')
  writeFileSync(
    manifestPath,
    JSON.stringify(
      {
        tracks,
        folders: [folderRock, folderJazz],
        exclusions: [
          {
            filePath: excludedPath,
            excludedAt: Date.now(),
            title: '99-excluded-draft',
            artist: 'Unknown Artist'
          }
        ]
      },
      null,
      2
    )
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

  return { musicDir, folderRock, folderJazz, legacyDir, excludedPath }
}

async function main() {
  const root = resolve(__dirname, '..')
  const referenceRoot = resolve(process.env.TWILIGHT_REFERENCE_ROOT || 'D:/Project/Twilight_Echo')
  const output = resolve(
    process.argv[2] || join(root, '.cache/parity/m1b', `run-${Date.now()}`)
  )
  mkdirSync(output, { recursive: true })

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
  const fixture = buildMultiFolderFixture(referenceRoot, fixtureDir)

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
    const [x, y, w, h] = rects.find((r) => r[2] > 0 && r[3] > 0) || rects[0]
    const scale = (win.dpi || 96) / 96
    return {
      cx: Math.round((x + w * 0.5) * scale),
      cy: Math.round((y + h * 0.5) * scale)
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

  const clickElectronText = async (cdp, patternSource) =>
    evaluate(
      cdp,
      `(()=>{const rx=new RegExp(${JSON.stringify(patternSource)});const el=Array.from(document.querySelectorAll('button,a,[role="menuitem"],[role="tab"],.nav-item,.sidebar-item')).find(n=>rx.test((n.textContent||'').trim())&&n.offsetParent!==null);if(el){el.click();return true;}return false;})()`
    )

  const launchPair = async (tag) => {
    const runDir = join(output, tag)
    rmSync(runDir, { recursive: true, force: true })
    const refProf = join(runDir, 'electron-profile')
    const natProf = join(runDir, 'gpui-profile')
    mkdirSync(refProf, { recursive: true })
    mkdirSync(join(natProf, 'data'), { recursive: true })
    cpSync(join(fixtureDir, 'electron-profile'), refProf, { recursive: true })

    const settings = {
      onboardingCompleted: true,
      musicIdentification: { setup: 'declined', newImports: false, history: false },
      language: 'zh-CN',
      theme: 'dark',
      activeTheme: { kind: 'builtin', id: 'builtin:twilight-echo-default' },
      homePageMode: 'local',
      startupHomePage: 'local',
      libraryFolders: [fixture.folderRock, fixture.folderJazz],
      watchLibrary: false,
      windowTransparency: false,
      launchAtLogin: false,
      smtcEnabled: false,
      remoteControlEnabled: false,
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
    }
    writeFileSync(join(refProf, 'settings.json'), JSON.stringify(settings, null, 2))
    writeFileSync(join(natProf, 'data/settings.json'), JSON.stringify(settings, null, 2))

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
    output,
    scenes: {},
    auditElements: {},
    sqliteChecks: null
  }

  try {
    const pair = await launchPair('m1b-curation')
    try {
      const captureScene = async (name, prepare = false) => {
        await sleep(900)
        const refPng = join(output, `${name}-electron.png`)
        const natPng = join(output, `${name}-gpui.png`)
        captureShot(pair.refWin, refPng, prepare)
        captureShot(pair.natWin, natPng, prepare)
        report.scenes[name] = { electron: refPng, gpui: natPng }
      }

      // 1. songlist-all
      await clickElectronText(pair.cdp, '所有歌曲|全部歌曲')
      await navigateGpuiSidebar(pair, 'nav-child-allSongs', 'nav-item-allSongs')
      let st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['sl-row-0'] ? s : null
      }, 'gpui songlist rows', 12000)
      recordAuditElements(st)
      await captureScene('songlist-all', true)

      // Re-read audit state AFTER `--prepare` resized the window to 1280x840, then click half-star step 7 on row 0.
      await sleep(250)
      st = pair.readAudit()
      if (st?.elements?.['sl-row-0-rating-step-7']) {
        clickNativeElement(pair.natWin, st, 'sl-row-0-rating-step-7')
        await sleep(600)
      }

      // 2. folders-grid
      await clickElectronText(pair.cdp, '文件夹')
      await navigateGpuiSidebar(pair, 'nav-child-folders', 'nav-item-folders')
      st = pair.readAudit()
      recordAuditElements(st)
      await captureScene('folders-grid')

      // Return to SongList to launch Focus, Tags, and Exploration panels.
      await clickElectronText(pair.cdp, '所有歌曲|全部歌曲')
      await navigateGpuiSidebar(pair, 'nav-child-allSongs', 'nav-item-allSongs')
      st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['sl-toggle-focus'] ? s : null
      }, 'gpui songlist toolbar', 10000)
      recordAuditElements(st)

      // 3. focus-panel
      await clickElectronText(pair.cdp, '展开 Focus|聚焦|Focus')
      clickNativeElement(pair.natWin, st, 'sl-toggle-focus')
      st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['focus-clear'] ? s : null
      }, 'gpui focus panel expanded', 10000)
      clickNativeElement(pair.natWin, st, 'focus-add-rule')
      await sleep(300)
      st = pair.readAudit()
      if (st?.elements?.['focus-preset-name'] && st?.elements?.['focus-preset-save']) {
        clickNativeElement(pair.natWin, st, 'focus-preset-name')
        await sleep(150)
        typeNativeText(pair.natWin, 'Night Drive')
        await sleep(200)
        clickNativeElement(pair.natWin, pair.readAudit(), 'focus-preset-save')
        await sleep(400)
      }
      st = pair.readAudit()
      recordAuditElements(st)
      await captureScene('focus-panel')

      // Clear Focus filter so all 5 library rows reappear for subsequent scenes.
      if (st?.elements?.['focus-clear']) {
        clickNativeElement(pair.natWin, st, 'focus-clear')
        await until(() => {
          const s = pair.readAudit()
          return s?.elements?.['sl-row-0'] ? s : null
        }, 'gpui songlist rows restored after focus clear', 8000)
      }

      // 4. tags-panel (click sl-manage-tags -> create colored 'Late Night' tag)
      st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['sl-manage-tags'] ? s : null
      }, 'gpui songlist for tags', 10000)
      await clickElectronText(pair.cdp, '管理标签|个人标签')
      clickNativeElement(pair.natWin, st, 'sl-manage-tags')
      st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['music-tags-create-input'] ? s : null
      }, 'gpui tags panel expanded', 10000)
      if (st?.elements?.['music-tags-create-color-4']) {
        clickNativeElement(pair.natWin, st, 'music-tags-create-color-4')
        await sleep(150)
      }
      clickNativeElement(pair.natWin, pair.readAudit(), 'music-tags-create-input')
      await sleep(150)
      typeNativeText(pair.natWin, 'Late Night')
      await sleep(200)
      const stSubmit = pair.readAudit()
      if (stSubmit?.elements?.['music-tags-create-submit']) {
        clickNativeElement(pair.natWin, stSubmit, 'music-tags-create-submit')
        await sleep(500)
      }
      st = pair.readAudit()
      recordAuditElements(st)
      await captureScene('tags-panel')

      // 5. exploration-panel
      // In Electron SongList.vue, <MusicExplorationSearch> mounts when `.search-input` has a query.
      st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['sl-exploration-open'] ? s : null
      }, 'gpui songlist for exploration', 10000)
      recordAuditElements(st)
      await evaluate(
        pair.cdp,
        `(()=>{const input=document.querySelector('.table-view .search-input, .search-input');if(!input)return false;const setter=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value')?.set;if(setter)setter.call(input,'Neon Horizon');else input.value='Neon Horizon';input.dispatchEvent(new Event('input',{bubbles:true}));return true;})()`
      )
      await sleep(800)
      await evaluate(
        pair.cdp,
        `(()=>{const btn=document.querySelector('.exploration-search ul li button');if(btn){btn.click();return true;}return false;})()`
      )
      clickNativeElement(pair.natWin, st, 'sl-exploration-open')
      st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['exploration-search'] ? s : null
      }, 'gpui exploration panel', 10000)
      if (st?.elements?.['exploration-item-0']) {
        clickNativeElement(pair.natWin, st, 'exploration-item-0')
        await sleep(450)
      }
      st = pair.readAudit()
      recordAuditElements(st)
      await captureScene('exploration-panel')

      // Clear Electron's search input so all library rows reappear for subsequent scenes.
      await evaluate(
        pair.cdp,
        `(()=>{const clearBtn=document.querySelector('.search-clear');if(clearBtn){clearBtn.click();return true;}const input=document.querySelector('.table-view .search-input, .search-input');if(!input)return false;const setter=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value')?.set;if(setter)setter.call(input,'');else input.value='';input.dispatchEvent(new Event('input',{bubbles:true}));return true;})()`
      )
      await sleep(350)

      // 6. genres-workspace
      await clickElectronText(pair.cdp, '流派')
      await sleep(400)
      await evaluate(
        pair.cdp,
        `(()=>{const btn=document.querySelector('.genre-workspace-toggle');if(btn&&btn.getAttribute('aria-expanded')!=='true'){btn.click();return true;}return false;})()`
      )
      await navigateGpuiSidebar(pair, 'nav-child-genres', 'nav-item-genres')
      st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['genres-new-btn'] || s?.elements?.['genre-workspace-hierarchy']
          ? s
          : null
      }, 'gpui genres workspace', 10000)
      recordAuditElements(st)
      await captureScene('genres-workspace')

      // 7. track-info-overview
      // Electron opens TrackInfoDialog via left-click on `button.track-title.metadata-link`.
      // GPUI opens TrackInfoDialog via right-click on sl-row-1 ('Aurora Synth') -> library-context-item-8.
      await clickElectronText(pair.cdp, '所有歌曲|全部歌曲')
      await sleep(500)
      await navigateGpuiSidebar(pair, 'nav-child-allSongs', 'nav-item-allSongs')
      st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['sl-row-1'] || s?.elements?.['sl-row-0'] ? s : null
      }, 'gpui songlist for track-info', 10000)
      const targetRowId = st?.elements?.['sl-row-1'] ? 'sl-row-1' : 'sl-row-0'

      await evaluate(
        pair.cdp,
        `(()=>{const btns=Array.from(document.querySelectorAll('button.track-title.metadata-link'));const target=btns.find(b=>/Aurora Synth/i.test((b.textContent||'').trim()))||btns[1]||btns[0];if(!target)return false;target.click();return true;})()`
      )
      await sleep(400)

      rightClickNativeElement(pair.natWin, st, targetRowId)
      const stMenu = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['library-context-item-8'] ? s : null
      }, 'gpui context menu index 8 (track-info)', 8000)
      clickNativeElement(pair.natWin, stMenu, 'library-context-item-8')
      st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['ti-tab-credits'] || s?.elements?.['ti-tab-overview'] ? s : null
      }, 'gpui track-info overview', 10000)
      recordAuditElements(st)
      await captureScene('track-info-overview')

      // 8. track-info-credits (click Credits tab on both Electron & GPUI + add a live Composer credit)
      await evaluate(
        pair.cdp,
        `(()=>{const tabs=Array.from(document.querySelectorAll('.track-info-tabs [role="tab"], [role="tab"]'));const tab=tabs.find(t=>/参与人员|演职员|演职表|制作人员|Credits/i.test((t.textContent||'').trim()))||tabs[2];if(tab){tab.click();return true;}return false;})()`
      )
      if (st?.elements?.['ti-tab-credits']) {
        clickNativeElement(pair.natWin, st, 'ti-tab-credits')
        st = await until(() => {
          const s = pair.readAudit()
          return s?.elements?.['track-credits-panel'] ? s : null
        }, 'gpui track-info credits panel', 10000)
        if (st?.elements?.['track-credits-person'] && st?.elements?.['track-credits-add']) {
          clickNativeElement(pair.natWin, st, 'track-credits-person')
          await sleep(150)
          typeNativeText(pair.natWin, 'Yoko Kanno')
          await sleep(200)
          clickNativeElement(pair.natWin, pair.readAudit(), 'track-credits-add')
          await sleep(500)
          st = pair.readAudit()
        }
        recordAuditElements(st)
      }
      await captureScene('track-info-credits')

      // Close TrackInfo dialog on both Electron & GPUI
      await evaluate(
        pair.cdp,
        `(()=>{const closeBtn=document.querySelector('button.track-info-close, button[aria-label="关闭歌曲信息"]');if(closeBtn){closeBtn.click();return true;}const btn=Array.from(document.querySelectorAll('button')).find(b=>/^(取消|关闭|Close)$/.test((b.textContent||'').trim())&&b.offsetParent!==null);if(btn){btn.click();return true;}document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}));return false;})()`
      )
      st = pair.readAudit()
      if (st?.elements?.['dlg-cancel']) {
        clickNativeElement(pair.natWin, st, 'dlg-cancel')
        await sleep(400)
      }

      // Exercise GPUI context-menu `remove-from-library` (index 11) on the disposable 6th silent WAV
      // (`sl-row-5` -> 'Zzz Exclusion Demo') BEFORE opening ImportDialog so exclusions drawer renders
      // a live exclusion row (`已从音乐库移除 (1 个排除项)` + '恢复') and SQLite records it.
      st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['sl-row-5'] || s?.elements?.['sl-import-open'] ? s : null
      }, 'gpui songlist after track-info close', 10000)
      if (st?.elements?.['sl-row-5']) {
        rightClickNativeElement(pair.natWin, st, 'sl-row-5')
        const stRemoveMenu = await until(() => {
          const s = pair.readAudit()
          return s?.elements?.['library-context-item-11'] ? s : null
        }, 'gpui context menu index 11 (remove-from-library)', 8000)
        clickNativeElement(pair.natWin, stRemoveMenu, 'library-context-item-11')
        await until(() => {
          const s = pair.readAudit()
          return s && !s?.elements?.['sl-row-5'] && !s?.elements?.['library-context-surface']
            ? s
            : null
        }, 'gpui 6th track removed and refreshed', 10000)
        await sleep(300)
      }

      // 9. import-dialog (open ImportDialog on Electron via SideMenu/Toolbar trigger & GPUI via sl-import-open + exclusions drawer)
      await evaluate(
        pair.cdp,
        `(()=>{const btn=document.querySelector('button[aria-label="导入歌曲"], button[title="导入歌曲"]');if(btn){btn.click();return true;}return false;})()`
      )
      st = await until(() => {
        const s = pair.readAudit()
        return s?.elements?.['sl-import-open'] ? s : null
      }, 'gpui songlist for import dialog', 10000)
      clickNativeElement(pair.natWin, st, 'sl-import-open')
      st = await until(async () => {
        const s = pair.readAudit()
        if (s?.elements?.['import-exclusions-toggle'] || s?.elements?.['import-add-folder']) {
          return s
        }
        // Trigger non-intrusive repaint probe via PrintWindow if modal opened without root tick yet
        captureShot(pair.natWin, join(output, '_probe-import.png'), false)
        const s2 = pair.readAudit()
        return s2?.elements?.['import-exclusions-toggle'] || s2?.elements?.['import-add-folder']
          ? s2
          : null
      }, 'gpui import dialog', 10000)
      rmSync(join(output, '_probe-import.png'), { force: true })
      if (st?.elements?.['import-exclusions-toggle']) {
        clickNativeElement(pair.natWin, st, 'import-exclusions-toggle')
        await sleep(500)
      }
      recordAuditElements(pair.readAudit())
      await captureScene('import-dialog')

      // Verify SQLite persistence in GPUI profile
      const sqlitePath = join(pair.natProf, 'data/twilight.sqlite')
      if (existsSync(sqlitePath)) {
        const sqlDb = new DatabaseSync(sqlitePath, { readOnly: true })
        try {
          const tracksCount = sqlDb.prepare('SELECT COUNT(*) AS cnt FROM tracks').get().cnt
          const ratingsRows = sqlDb
            .prepare('SELECT target_key, steps FROM personal_rating_values')
            .all()
          const tagsRows = sqlDb
            .prepare('SELECT id, display_name, color FROM personal_tags')
            .all()
          const genresCount = sqlDb.prepare('SELECT COUNT(*) AS cnt FROM music_genres').get().cnt
          const exclusionsRows = sqlDb
            .prepare('SELECT path FROM library_exclusions')
            .all()
          const presetsRows = sqlDb
            .prepare('SELECT id, name FROM personal_focus_presets')
            .all()
          const creditsRows = sqlDb
            .prepare('SELECT track_id, role, artist_name FROM track_artist_credits')
            .all()
          report.sqliteChecks = {
            sqlitePath,
            tracksCount,
            ratingsRows,
            tagsRows,
            genresCount,
            exclusionsRows,
            presetsRows,
            creditsRows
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

  writeFileSync(join(output, 'm1b-parity-report.json'), JSON.stringify(report, null, 2))
  console.log(JSON.stringify(report, null, 2))
}

main().catch((err) => {
  console.error(err)
  process.exitCode = 1
})
