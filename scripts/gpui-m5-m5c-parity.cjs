'use strict'
// M5c Dual-End Live Visual Parity Script (Electron `d:\Project\Twilight_Echo` vs GPUI `twilight-echo-gpui.exe`)
// Captures paired 1200x800 (DPI-scaled) screenshots and computes gpui-pixel-diff.cjs diagnostics for:
//   1. m5c-plugins-installed (F23 Plugin Center — Installed tab with bundled NCM hydrated)
//   2. m5c-plugins-market    (F23 Plugin Center — Discover Market tab with official 11-plugin index)
//   3. m5c-plugins-updates   (F23 Plugin Center — Updates tab)
//   4. m5c-rhine-archive     (F23 Rhine Lab Archive Experience — GPUI 3D platter/provenance vs Electron Rhine Lab listing)
// STRICT INVARIANTS:
//   - SILENT AUDIO ONLY: all WAVs are all-zero PCM (amplitude: 0, freqHz: 0), Electron `--mute-audio` +
//     `setAudioMuted(true)`, GPUI `softwareVolume: 0` + `volumeCeiling: 0`.
//   - NON-INTRUSIVE DESKTOP: TWILIGHT_CAPTURE_KEEP_POINTER=1, Electron `showInactive()`, GPUI & Electron
//     captured via `capture_client.exe` (`SW_SHOWNOACTIVATE` + `PrintWindow-client-fullcontent`),
//     zero `SetForegroundWindow` / `SetCursorPos` / `SendInput`, full teardown in `finally`.

const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { spawn, spawnSync, execFileSync } = require('node:child_process')
const { CdpClient, evaluate } = require('./theme-visual-regression.cjs')
const { compareFiles } = require('./gpui-pixel-diff.cjs')

const root = path.resolve(__dirname, '..')
const referenceRoot = path.resolve(process.env.TWILIGHT_REFERENCE_ROOT || 'D:/Project/Twilight_Echo')
const out = path.resolve(
  process.argv[2] ?? path.join(root, '.cache/m5c-parity', `run-${Date.now()}`)
)
assert(!fs.existsSync(out), `Evidence directory already exists: ${out}`)
fs.mkdirSync(out, { recursive: true })

const referenceProfile = path.join(out, 'electron-profile')
const nativeProfile = path.join(out, 'gpui-profile')
const musicDir = path.join(out, 'music')
fs.mkdirSync(referenceProfile, { recursive: true })
fs.mkdirSync(path.join(nativeProfile, 'data'), { recursive: true })
fs.mkdirSync(musicDir, { recursive: true })

const gpuiExe = path.resolve(
  process.env.TWILIGHT_GPUI_EXECUTABLE || path.join(root, 'target/release/twilight-echo-gpui.exe')
)
const helper = path.join(root, 'target/debug/examples/capture_client.exe')
const electronExe = path.join(referenceRoot, 'node_modules/electron/dist/electron.exe')

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

function createSilentWavBuffer(sampleRate = 44100, durationMs = 1000) {
  const channels = 2
  const bitsPerSample = 16
  const numFrames = Math.max(1, Math.floor((sampleRate * durationMs) / 1000))
  const dataBytes = numFrames * channels * (bitsPerSample / 8)
  const buf = Buffer.alloc(44 + dataBytes, 0) // amplitude: 0, freqHz: 0
  buf.write('RIFF', 0, 'ascii')
  buf.writeUInt32LE(36 + dataBytes, 4)
  buf.write('WAVEfmt ', 8, 'ascii')
  buf.writeUInt32LE(16, 16)
  buf.writeUInt16LE(1, 20)
  buf.writeUInt16LE(channels, 22)
  buf.writeUInt32LE(sampleRate, 24)
  buf.writeUInt32LE(sampleRate * channels * (bitsPerSample / 8), 28)
  buf.writeUInt16LE(channels * (bitsPerSample / 8), 32)
  buf.writeUInt16LE(bitsPerSample, 34)
  buf.write('data', 36, 'ascii')
  buf.writeUInt32LE(dataBytes, 40)
  return buf
}

async function main() {
  const children = []
  let cdp = null
  let mainCdp = null
  const env = {
    ...process.env,
    TWILIGHT_CAPTURE_KEEP_POINTER: '1'
  }
  delete env.ELECTRON_RUN_AS_NODE
  delete env.ELECTRON_RENDERER_URL

  const call = (...args) =>
    execFileSync(helper, args.map(String), {
      env,
      encoding: 'utf8',
      windowsHide: true,
      timeout: 15000
    })

  const bounded = async (op, label, ms = 10000) => {
    let t
    try {
      return await Promise.race([
        op,
        new Promise((_, reject) => {
          t = setTimeout(() => reject(new Error(`Timed out: ${label}`)), ms)
        })
      ])
    } finally {
      clearTimeout(t)
    }
  }

  const until = async (fn, label, timeout = 45000) => {
    const deadline = Date.now() + timeout
    while (Date.now() < deadline) {
      const val = await bounded(Promise.resolve().then(fn), label)
      if (val) return val
      await sleep(180)
    }
    throw new Error(`Timed out: ${label}`)
  }

  const findWindow = (child) =>
    until(() => {
      if (child.exitCode !== null) throw new Error(`PID ${child.pid} exited (${child.exitCode})`)
      const windows = JSON.parse(call('--list', child.pid))
      return windows.find(
        (w) => /^Twilight\s?Echo(?: GPUI)?$/i.test(w.title) && w.width > 500 && w.height > 400
      )
    }, `window for PID ${child.pid}`)

  try {
    const refCommit = execFileSync('git', ['rev-parse', 'HEAD'], {
      cwd: referenceRoot,
      encoding: 'utf8'
    }).trim()
    assert.equal(refCommit, '14834fe4e5ab2e80b83f3ca98cfc0d43e3bab864', 'unexpected reference commit')

    // Strictly silent WAV fixture
    fs.writeFileSync(path.join(musicDir, 'parity-rhine-silent.wav'), createSilentWavBuffer())

    // Pre-seed Rhine Lab manifest in GPUI profile so Rhine Lab Archive scene can open cleanly
    const gpuiRhineDir = path.join(
      nativeProfile,
      'data',
      'plugins',
      'com.twilightecho.experience.rhine-lab',
      '1.0.0'
    )
    fs.mkdirSync(path.join(gpuiRhineDir, 'experience'), { recursive: true })
    fs.writeFileSync(
      path.join(gpuiRhineDir, 'experience', 'index.html'),
      '<!doctype html><html><body>Rhine Lab</body></html>'
    )
    fs.writeFileSync(
      path.join(gpuiRhineDir, 'plugin.json'),
      JSON.stringify({
        id: 'com.twilightecho.experience.rhine-lab',
        name: 'Rhine Lab 物理介质档案馆',
        version: '1.0.0',
        description: '莱茵生命物理介质档案馆体验',
        author: 'Twilight Echo',
        license: 'MIT',
        type: ['ui'],
        engines: { twilightEcho: '>=0.1.0' },
        apiVersion: 4,
        permissions: ['ui:inject', 'player:observe', 'player:control', 'library:read'],
        contributes: {
          experiences: [
            {
              id: 'rhine-archive',
              name: 'Rhine Lab Archive',
              entry: 'experience/index.html',
              bridgeVersion: 2,
              launch: 'page'
            }
          ]
        }
      })
    )

    const commonSettings = {
      onboardingCompleted: true,
      language: 'zh-CN',
      theme: 'dark',
      homePageMode: 'local',
      startupHomePage: 'local',
      softwareVolume: 0,
      audioDeviceProfiles: { activeProfileId: 'default', volumeCeiling: 0, profiles: [] },
      libraryFolders: [musicDir],
      watchLibrary: false,
      windowTransparency: false,
      launchAtLogin: false,
      smtcEnabled: false,
      remoteControlEnabled: false,
      remoteControlNativeOptIn: false,
      closeWindowBehavior: 'quit',
      musicIdentification: { setup: 'declined' },
      navigationPages: {
        version: 1,
        order: ['local-home', 'allSongs', 'search', 'radio', 'network'],
        hidden: []
      }
    }
    fs.writeFileSync(path.join(referenceProfile, 'settings.json'), JSON.stringify(commonSettings))
    fs.writeFileSync(path.join(nativeProfile, 'data/settings.json'), JSON.stringify(commonSettings))

    // Launch Electron (strictly muted & non-intrusive)
    const elevated =
      process.platform === 'win32' &&
      spawnSync('net', ['session'], { stdio: 'ignore', windowsHide: true }).status === 0
    const refArgs = [
      referenceRoot,
      '--mute-audio',
      '--inspect=127.0.0.1:0',
      '--remote-debugging-port=0',
      '--remote-debugging-address=127.0.0.1'
    ]
    if (elevated || process.env.DSH_SESSION_ID) refArgs.push('--no-sandbox')

    const refLogFd = fs.openSync(path.join(out, 'electron.log'), 'w')
    const refChild = spawn(electronExe, refArgs, {
      cwd: referenceRoot,
      env: {
        ...env,
        TWILIGHT_DEV_USER_DATA_DIR: referenceProfile,
        TWILIGHT_LOG_DIRECTORY: path.join(out, 'reference-logs')
      },
      windowsHide: false,
      stdio: ['ignore', refLogFd, refLogFd]
    })
    fs.closeSync(refLogFd)
    children.push(refChild)

    const mainInspectorUrl = await until(
      () =>
        fs
          .readFileSync(path.join(out, 'electron.log'), 'utf8')
          .match(/Debugger listening on (ws:\/\/127\.0\.0\.1:\d+\/[^\s]+)/)?.[1],
      'Electron main inspector'
    )
    mainCdp = new CdpClient(mainInspectorUrl)
    await bounded(mainCdp.connect(), 'Electron main CDP')

    const portFile = path.join(referenceProfile, 'DevToolsActivePort')
    const cdpPort = await until(
      () => fs.existsSync(portFile) && Number(fs.readFileSync(portFile, 'utf8').split('\n')[0]),
      'Electron DevToolsActivePort'
    )
    const pageTarget = await until(async () => {
      const pages = await (
        await fetch(`http://127.0.0.1:${cdpPort}/json/list`, { signal: AbortSignal.timeout(4000) })
      ).json()
      return pages.find((p) => p.type === 'page' && p.url.includes('/out/renderer/index.html'))
    }, 'Electron renderer target')
    cdp = new CdpClient(pageTarget.webSocketDebuggerUrl)
    await bounded(cdp.connect(), 'Electron renderer CDP')
    await cdp.send('Page.enable')
    await until(
      async () => (await evaluate(cdp, 'document.body?.innerText || ""')).length > 40,
      'Electron rendered content'
    )
    await bounded(
      evaluate(
        mainCdp,
        `(()=>{const {BrowserWindow}=process.mainModule.require('electron');
          const w=BrowserWindow.getAllWindows().find(w=>w.getTitle()==='Twilight Echo');
          if(!w)throw new Error('Reference window missing');
          w.webContents.setAudioMuted(true);
          w.webContents.setBackgroundThrottling(false);
          w.showInactive();
          return w.id;})()`
      ),
      'mute & showInactive Electron window'
    )
    const refWin = await findWindow(refChild)

    // Launch GPUI
    const auditPath = path.join(nativeProfile, 'audit-state.json')
    const pluginsAuditPath = path.join(nativeProfile, 'audit-state.plugins.json')
    const gpuiLogFd = fs.openSync(path.join(out, 'gpui.log'), 'w')
    const gpuiChild = spawn(gpuiExe, [], {
      cwd: root,
      env: {
        ...env,
        TWILIGHT_GPUI_PROFILE: nativeProfile,
        TWILIGHT_GPUI_AUDIT_STATE: auditPath,
        TWILIGHT_GPUI_VISUAL_FRAME_SECONDS: '0'
      },
      windowsHide: false,
      stdio: ['ignore', gpuiLogFd, gpuiLogFd]
    })
    fs.closeSync(gpuiLogFd)
    children.push(gpuiChild)

    const gpuiWin = await findWindow(gpuiChild)
    assert.equal(refWin.dpi, gpuiWin.dpi, 'DPI mismatch between Electron and GPUI')
    const width = Math.round((1200 * refWin.dpi) / 96)
    const height = Math.round((800 * refWin.dpi) / 96)

    let lastGpui = null
    const readGpui = () => {
      try {
        const s = JSON.parse(fs.readFileSync(auditPath, 'utf8'))
        if (s.pid === gpuiChild.pid) lastGpui = s
      } catch {}
      return lastGpui?.pid === gpuiChild.pid ? lastGpui : null
    }
    const readPlugins = () => {
      try {
        return JSON.parse(fs.readFileSync(pluginsAuditPath, 'utf8'))
      } catch {
        return null
      }
    }

    await until(() => {
      try {
        const s = JSON.parse(
          fs.readFileSync(path.join(nativeProfile, 'audit-state.session.json'), 'utf8')
        )
        return s.ready && readGpui()?.pid === gpuiChild.pid
      } catch {
        return false
      }
    }, 'GPUI ready')

    call('--prepare-only', refWin.hwnd, refChild.pid, width, height)
    call('--prepare-only', gpuiWin.hwnd, gpuiChild.pid, width, height)

    const clickGpui = async (id) => {
      let scrolls = 0
      while (true) {
        const r = await until(
          () => readGpui()?.elements?.[id]?.find((b) => b[2] > 0 && b[3] > 0),
          `GPUI element ${id}`
        )
        const x = Math.round(((r[0] + r[2] / 2) * gpuiWin.dpi) / 96)
        const y = Math.round(((r[1] + r[3] / 2) * gpuiWin.dpi) / 96)
        if ((y > height - 100 || y < 48) && scrolls < 6) {
          scrolls++
          call(
            '--scroll',
            gpuiWin.hwnd,
            gpuiChild.pid,
            Math.round(width * 0.55),
            Math.round(height * 0.5),
            y > height / 2 ? -480 : 480
          )
          await sleep(220)
          continue
        }
        call('--client-click', gpuiWin.hwnd, gpuiChild.pid, x, y)
        await sleep(200)
        return
      }
    }

    const scenes = []
    const capturePair = async (name) => {
      await evaluate(
        cdp,
        'document.activeElement?.blur();document.getAnimations().filter(a=>Number.isFinite(a.effect.getComputedTiming().endTime)).forEach(a=>a.finish())'
      )
      await sleep(350)
      const refPng = path.join(out, `electron-${name}.png`)
      const candPng = path.join(out, `gpui-${name}.png`)
      call(refWin.hwnd, refChild.pid, width, height, refPng)
      call(gpuiWin.hwnd, gpuiChild.pid, width, height, candPng)
      const diffDir = path.join(out, `diff-${name}`)
      const diff = compareFiles(refPng, candPng, diffDir)
      scenes.push({
        name,
        electronPng: refPng,
        gpuiPng: candPng,
        diffDir,
        changedPixels: diff.changedPixels,
        totalPixels: diff.width * diff.height,
        changedRatio: Number((diff.changedPixels / (diff.width * diff.height)).toFixed(4)),
        meanChannelDelta: Number(diff.meanChannelDelta.toFixed(2))
      })
    }

    // Scan silent WAV in GPUI so Rhine Lab Archive binds to live local track data
    await clickGpui('tb-settings')
    await clickGpui('settings-nav-library')
    await until(
      () => readGpui()?.tool === 'Settings' && readGpui()?.settingsSection === 'library',
      'GPUI Library settings open'
    )
    if (!readGpui()?.diagnosticsOpen) await clickGpui('settings-scan-toggle')
    await clickGpui('settings-scan-library')
    await until(
      () => readGpui()?.scan?.state === 'completed' && (readGpui()?.libraryCount ?? 0) >= 1,
      'GPUI silent track indexed'
    )

    // Scene 1: Plugin Center — Installed tab
    await evaluate(cdp, `document.querySelector('.plugins-btn')?.click()`)
    await until(() => evaluate(cdp, `!!document.querySelector('.plugin-page')`), 'Electron PluginPage ready')
    await clickGpui('tb-plugins')
    await until(
      () => readGpui()?.tool === 'Plugins' && readPlugins()?.hydrated === true,
      'GPUI Plugins hydrated'
    )
    await sleep(400)
    await capturePair('m5c-plugins-installed')

    // Scene 2: Plugin Center — Market (Discover) tab
    await evaluate(cdp, `document.querySelectorAll('.plugin-page .nav-item')[1]?.click()`)
    await sleep(400)
    await clickGpui('plug-tab-1')
    await until(() => readPlugins()?.activeTab === 'Market', 'GPUI Market tab active')
    await sleep(350)
    await capturePair('m5c-plugins-market')

    // Scene 3: Plugin Center — Updates tab
    await evaluate(cdp, `document.querySelectorAll('.plugin-page .nav-item')[2]?.click()`)
    await sleep(350)
    await clickGpui('plug-tab-2')
    await until(() => readPlugins()?.activeTab === 'Updates', 'GPUI Updates tab active')
    await sleep(300)
    await capturePair('m5c-plugins-updates')

    // Scene 4: Rhine Lab Archive Experience (GPUI 3D platter & provenance vs Electron Rhine Lab card in Market)
    await evaluate(cdp, `document.querySelectorAll('.plugin-page .nav-item')[1]?.click()`)
    await sleep(250)
    await evaluate(
      cdp,
      `(()=>{const inp=document.querySelector('.plugin-page input[type="text"], .plugin-page input');
        if(inp){inp.value='Rhine';inp.dispatchEvent(new Event('input',{bubbles:true}));}})()`
    )
    await clickGpui('plug-tab-0')
    await until(() => readPlugins()?.activeTab === 'Installed', 'GPUI Installed tab active')
    const rhineInstalled = readPlugins()?.installed?.find(
      (p) => p.id === 'com.twilightecho.experience.rhine-lab'
    )
    if (!rhineInstalled?.enabled) {
      await clickGpui('plug-sw-com.twilightecho.experience.rhine-lab')
      await until(
        () =>
          readPlugins()?.installed?.find((p) => p.id === 'com.twilightecho.experience.rhine-lab')
            ?.enabled === true,
        'GPUI Rhine Lab enabled'
      )
    }
    await clickGpui('plug-exp-com.twilightecho.experience.rhine-lab')
    await until(() => readGpui()?.page === 'rhine-archive', 'GPUI Rhine Lab Archive open')
    await clickGpui('rhine-all-fetch')
    await until(() => readPlugins()?.rhineArchive?.checkedAt != null, 'GPUI Rhine metadata hydrated')
    await sleep(350)
    await capturePair('m5c-rhine-archive')

    const report = {
      ok: true,
      referenceCommit: refCommit,
      outDir: out,
      dimensions: { width, height, dpi: refWin.dpi },
      scenes
    }
    fs.writeFileSync(path.join(out, 'parity-report.json'), JSON.stringify(report, null, 2))
    console.log(JSON.stringify(report, null, 2))
  } finally {
    try {
      cdp?.close()
    } catch {}
    try {
      mainCdp?.close()
    } catch {}
    for (const ch of children) {
      if (ch && ch.exitCode === null) {
        try {
          ch.kill('SIGKILL')
        } catch {}
      }
    }
  }
}

main().catch((err) => {
  console.error(err?.stack || err)
  process.exit(1)
})
