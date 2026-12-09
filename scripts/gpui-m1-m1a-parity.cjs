'use strict'

const { spawn, spawnSync, execFileSync } = require('node:child_process')
const {
  existsSync,
  mkdirSync,
  rmSync,
  readFileSync,
  writeFileSync,
  openSync,
  closeSync,
  cpSync
} = require('node:fs')
const { resolve, join, delimiter } = require('node:path')
const { DatabaseSync } = require('node:sqlite')
const { CdpClient, evaluate } = require('./theme-visual-regression.cjs')

const sleep = (ms) => new Promise((done) => setTimeout(done, ms))

async function main() {
  const root = resolve(__dirname, '..')
  const referenceRoot = resolve(process.env.TWILIGHT_REFERENCE_ROOT || 'D:/Project/Twilight_Echo')
  const output = resolve(
    process.argv[2] || join(root, '.cache/parity/m1a', `run-${Date.now()}`)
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

  // Generate shared playable fixture WAV library + music-library.sqlite in output/fixture-*
  const fixtureDir = join(output, 'fixture')
  rmSync(fixtureDir, { recursive: true, force: true })
  mkdirSync(fixtureDir, { recursive: true })
  const prevScene = process.env.TWILIGHT_GPUI_PARITY_SCENES
  process.env.TWILIGHT_GPUI_PARITY_SCENES = 'hifi-tools'
  try {
    execFileSync(
      process.execPath,
      [
        '--experimental-transform-types',
        '--import',
        './scripts/register-renderer-aliases.mjs',
        join(root, 'scripts/gpui-search-visual-fixture.cjs'),
        referenceRoot,
        fixtureDir
      ],
      { cwd: referenceRoot, windowsHide: true }
    )
  } finally {
    if (prevScene === undefined) delete process.env.TWILIGHT_GPUI_PARITY_SCENES
    else process.env.TWILIGHT_GPUI_PARITY_SCENES = prevScene
  }
  const musicDir = join(fixtureDir, 'fixture-music')
  const legacyFixtureDir = join(fixtureDir, 'fixture-legacy')

  // Sync actual RIFF fmt PCM sampleRate & bitDepth from generated silent WAVs into fixture SQLite
  // via LibraryDatabase (which registers Electron's SQLite UDFs) so legacy migration starts with
  // the exact same PCM properties Electron reads on startup scan.
  execFileSync(
    process.execPath,
    [
      '--experimental-transform-types',
      '--import',
      './scripts/register-renderer-aliases.mjs',
      '-e',
      `const fs=require('node:fs'),path=require('node:path'),{pathToFileURL}=require('node:url');
      function readWavFmt(fp){try{const b=fs.readFileSync(fp);let o=12;while(o+8<=b.length){const id=b.toString('ascii',o,o+4),sz=b.readUInt32LE(o+4);if(id==='fmt '&&o+24<=b.length)return{sampleRate:b.readUInt32LE(o+12),bitDepth:b.readUInt16LE(o+22)};o+=8+sz+(sz&1)}}catch{}return null}
      (async()=>{
        const {LibraryDatabase}=await import(pathToFileURL(path.join(process.argv[1],'src/main/library/libraryDatabase.ts')).href);
        const leg=path.join(process.argv[2],'fixture-legacy','music-library.sqlite');
        const db=new LibraryDatabase(leg);
        try{
          const rows=db.sql.prepare('SELECT id, payload FROM tracks').all();
          const upd=db.sql.prepare('UPDATE tracks SET sample_rate = ?, bit_depth = ?, payload = ? WHERE id = ?');
          for(const r of rows){const d=JSON.parse(r.payload);const f=d.filePath&&readWavFmt(d.filePath);if(f&&f.sampleRate>0&&f.bitDepth>0){d.sampleRate=f.sampleRate;d.bitDepth=f.bitDepth;upd.run(f.sampleRate,f.bitDepth,JSON.stringify(d),r.id)}}
        }finally{db.close()}
        fs.copyFileSync(leg,path.join(process.argv[2],'electron-profile','music-library.sqlite'));
      })().catch(e=>{console.error(e);process.exit(1)})`,
      referenceRoot,
      fixtureDir
    ],
    { cwd: referenceRoot, windowsHide: true }
  )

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
    for (const child of activeChildren) {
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

  const clickNativeElement = (win, state, elementId) => {
    const rects = state?.elements?.[elementId]
    if (!rects || !rects.length) {
      throw new Error(`Missing audit element '${elementId}'`)
    }
    const [x, y, w, h] = rects.find((r) => r[2] > 0 && r[3] > 0) || rects[0]
    const scale = (win.dpi || 96) / 96
    const cx = Math.round((x + w * 0.5) * scale)
    const cy = Math.round((y + h * 0.5) * scale)
    execFileSync(
      capture,
      ['--client-click', win.hwnd, String(win.pid), String(cx), String(cy)],
      { env, windowsHide: true, timeout: 10000 }
    )
  }

  const launchPair = async (tag, settingsOverride) => {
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
      homePageMode: 'local',
      startupHomePage: 'local',
      libraryFolders: [musicDir],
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
      },
      ...settingsOverride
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
          TWILIGHT_GPUI_TEST_LEGACY_PROFILE: legacyFixtureDir,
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

  const report = { output, variants: {}, analyticsCheck: null }
  try {
    // 1. Capture all 5 Home variants + live Playback -> Analytics -> Clear Dialog
    const homeVariants = [
      {
        tag: 'home-local',
        settings: {
          homePageMode: 'local',
          theme: 'dark',
          activeTheme: { kind: 'builtin', id: 'builtin:twilight-echo-default' }
        }
      },
      {
        tag: 'home-archive',
        settings: {
          homePageMode: 'local',
          theme: 'dark',
          activeTheme: { kind: 'builtin', id: 'builtin:aurora-reference' }
        }
      },
      {
        tag: 'home-night-harbor',
        settings: {
          homePageMode: 'local',
          theme: 'dark',
          activeTheme: { kind: 'builtin', id: 'builtin:obsidian-glass' }
        }
      },
      {
        tag: 'home-sound-field',
        settings: {
          homePageMode: 'local',
          theme: 'pureWhite',
          activeTheme: { kind: 'builtin', id: 'builtin:paper-light' }
        }
      },
      {
        tag: 'home-online',
        settings: {
          homePageMode: 'streaming',
          theme: 'dark',
          activeTheme: { kind: 'builtin', id: 'builtin:twilight-echo-default' }
        }
      }
    ]

    for (const v of homeVariants) {
      const pair = await launchPair(v.tag, v.settings)
      try {
        await sleep(1200)
        const refPng = join(output, `${v.tag}-electron.png`)
        const natPng = join(output, `${v.tag}-gpui.png`)
        captureShot(pair.refWin, refPng, true)
        captureShot(pair.natWin, natPng, true)
        report.variants[v.tag] = { electron: refPng, gpui: natPng }

        // On LocalHome, run live playback >6.5s -> SQLite listening stats -> Analytics & Clear dialog!
        if (v.tag === 'home-local') {
          const stBeforePlay = pair.readAudit()
          if (stBeforePlay?.elements?.['home-hero-play']) {
            clickNativeElement(pair.natWin, stBeforePlay, 'home-hero-play')
          }
          // Trigger Electron playback too for paired live analytics
          await evaluate(
            pair.cdp,
            `(()=>{const btn=document.querySelector('.hero-play-btn, .play-btn, [data-testid="home-hero-play"]') || Array.from(document.querySelectorAll('button')).find(b=>/^(开始收听|播放)$/.test(b.textContent?.trim()||''));if(btn)btn.click();return !!btn;})()`
          )
          await sleep(7500)

          // Verify SQLite has non-zero listening_track_stats and listening_daily_stats rows
          const sqlitePath = join(pair.natProf, 'data/twilight.sqlite')
          const sqlDb = new DatabaseSync(sqlitePath, { readOnly: true })
          try {
            const trackStats = sqlDb
              .prepare('SELECT stat_key, title, plays, seconds FROM listening_track_stats')
              .all()
            const dailyStats = sqlDb
              .prepare('SELECT day_key, stat_key, plays, seconds FROM listening_daily_stats')
              .all()
            const libraryPlayed = sqlDb
              .prepare('SELECT id, play_count, last_played_at FROM tracks WHERE play_count > 0')
              .all()
            report.analyticsCheck = {
              sqlitePath,
              trackStats,
              dailyStats,
              libraryPlayed
            }
          } finally {
            sqlDb.close()
          }

          // Navigate both Electron & GPUI to Listening Analytics
          await evaluate(
            pair.cdp,
            `(()=>{const nav=Array.from(document.querySelectorAll('button,a,[role="menuitem"],.nav-item,.sidebar-item')).find(el=>el.textContent?.includes('统计仪表盘'));if(nav)nav.click();return !!nav;})()`
          )
          let stNav = pair.readAudit()
          if (!stNav?.menuOpen && stNav?.elements?.['tb-menu']) {
            clickNativeElement(pair.natWin, stNav, 'tb-menu')
            stNav = await until(() => {
              const s = pair.readAudit()
              return s?.menuOpen && (s?.elements?.['nav-child-analytics'] || s?.elements?.['nav-item-analytics'] || s?.elements?.['nav-group-local-library']) ? s : null
            }, 'gpui sidebar open', 8000)
          }
          if (!stNav?.elements?.['nav-child-analytics'] && !stNav?.elements?.['nav-item-analytics'] && stNav?.elements?.['nav-group-local-library']) {
            clickNativeElement(pair.natWin, stNav, 'nav-group-local-library')
            stNav = await until(() => {
              const s = pair.readAudit()
              return (s?.elements?.['nav-child-analytics'] || s?.elements?.['nav-item-analytics']) ? s : null
            }, 'gpui local-library group expanded', 8000)
          }
          if (stNav?.elements?.['nav-child-analytics']) {
            clickNativeElement(pair.natWin, stNav, 'nav-child-analytics')
          } else if (stNav?.elements?.['nav-item-analytics']) {
            clickNativeElement(pair.natWin, stNav, 'nav-item-analytics')
          }
          await until(() => pair.readAudit()?.localRoute === 'listeningAnalytics', 'gpui analytics route', 10000)
          const stAfterNav = pair.readAudit()
          if (stAfterNav?.menuOpen && stAfterNav?.elements?.['tb-menu']) {
            clickNativeElement(pair.natWin, stAfterNav, 'tb-menu')
            await sleep(300)
          }
          await sleep(1200)
          const analyticsRefPng = join(output, 'analytics-electron.png')
          const analyticsNatPng = join(output, 'analytics-gpui.png')
          captureShot(pair.refWin, analyticsRefPng, true)
          captureShot(pair.natWin, analyticsNatPng, true)
          report.variants.analytics = { electron: analyticsRefPng, gpui: analyticsNatPng }

          // Open ListeningStatsClear dialog on both
          await evaluate(
            pair.cdp,
            `(()=>{const btn=Array.from(document.querySelectorAll('button')).find(el=>el.textContent?.includes('清除数据'));if(btn)btn.click();return !!btn;})()`
          )
          const stAnalytics = pair.readAudit()
          if (stAnalytics?.elements?.['analytics-clear']) {
            clickNativeElement(pair.natWin, stAnalytics, 'analytics-clear')
            await sleep(800)
          }
          const clearRefPng = join(output, 'analytics-clear-electron.png')
          const clearNatPng = join(output, 'analytics-clear-gpui.png')
          captureShot(pair.refWin, clearRefPng, true)
          captureShot(pair.natWin, clearNatPng, true)
          report.variants.analyticsClear = { electron: clearRefPng, gpui: clearNatPng }
        }
      } finally {
        await pair.closePair()
      }
    }
  } finally {
    await cleanupChildren()
  }

  writeFileSync(join(output, 'm1a-parity-report.json'), JSON.stringify(report, null, 2))
  console.log(JSON.stringify(report, null, 2))
}

main().catch((err) => {
  console.error(err)
  process.exitCode = 1
})
