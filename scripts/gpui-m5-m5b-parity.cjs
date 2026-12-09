'use strict'
// M5b Dual-End Live Visual Parity Script (Electron `d:\Project\Twilight_Echo` vs GPUI `twilight-echo-gpui.exe`)
// Captures paired 1200x800 (DPI-scaled) screenshots and computes gpui-pixel-diff.cjs diagnostics for:
//   1. m5b-zones-wall             (F20 Zones wall + selected local zone detail + real Signal Path)
//   2. m5b-dialog-create          (F20 ZoneCreateDialog with "书房" chip selected)
//   3. m5b-zones-multi            (F20 Multi-zone wall after creating "书房" + selected zone detail)
//   4. m5b-dialog-compose-group   (F20 SyncGroupComposerDialog with member readiness & queue picker)
//   5. m5b-bridge-and-remote      (F20/F21 Audio Bridge Host & LAN Remote Control lower cards)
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
  process.argv[2] ?? path.join(root, '.cache/m5b-parity', `run-${Date.now()}`)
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
    fs.writeFileSync(path.join(musicDir, 'parity-silent-01.wav'), createSilentWavBuffer())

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
    const zonesAuditPath = path.join(nativeProfile, 'audit-state.zones.json')
    const gpuiLogFd = fs.openSync(path.join(out, 'gpui.log'), 'w')
    const gpuiChild = spawn(gpuiExe, [], {
      cwd: path.dirname(gpuiExe),
      env: {
        ...env,
        TWILIGHT_GPUI_TEST_ZONE_OUTPUT: "memory",
        TWILIGHT_GPUI_TEST_LOOPBACK: "1",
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
    const readZones = () => {
      try {
        return JSON.parse(fs.readFileSync(zonesAuditPath, 'utf8'))
      } catch {
        return null
      }
    }

    await until(() => {
      try {
        const s = JSON.parse(fs.readFileSync(path.join(nativeProfile, 'audit-state.session.json'), 'utf8'))
        return s.ready && readGpui()?.pid === gpuiChild.pid
      } catch {
        return false
      }
    }, 'GPUI ready')

    call('--prepare-only', refWin.hwnd, refChild.pid, width, height)
    call('--prepare-only', gpuiWin.hwnd, gpuiChild.pid, width, height)

    const clickGpui = async (id, { inDialog = false } = {}) => {
      let scrolls = 0
      while (true) {
        const r = await until(
          () => readGpui()?.elements?.[id]?.find((b) => b[2] > 0 && b[3] > 0),
          `GPUI element ${id}`
        )
        const x = Math.round(((r[0] + r[2] / 2) * gpuiWin.dpi) / 96)
        const y = Math.round(((r[1] + r[3] / 2) * gpuiWin.dpi) / 96)
        if (!inDialog && (y > height - 100 || y < 48) && scrolls < 6) {
          scrolls++
          call('--scroll', gpuiWin.hwnd, gpuiChild.pid, Math.round(width * 0.55), Math.round(height * 0.5), y > height / 2 ? -480 : 480)
          await sleep(220)
          continue
        }
        call('--client-click', gpuiWin.hwnd, gpuiChild.pid, x, y)
        await sleep(180)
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

    // Scene 1: Zones Wall + Selected Local Zone + Real Signal Path
    await evaluate(cdp, `document.querySelector('.zones-btn')?.click()`)
    await until(
      () => evaluate(cdp, `!!document.querySelector('.zones-page') && !document.querySelector('.zones-state')`),
      'Electron Zones ready'
    )
    await clickGpui('tb-zones')
    await until(() => readGpui()?.tool === 'Zones' && readZones()?.ready === true, 'GPUI Zones ready')
    await sleep(400)
    await capturePair('m5b-zones-wall')

    // Scene 2: ZoneCreateDialog with "书房" chip selected
    await evaluate(
      cdp,
      `(()=>{const b=[...document.querySelectorAll('.zones-header-actions button')].find(x=>x.innerText.includes('新建声区'));if(b)b.click();})()`
    )
    await until(
      () => evaluate(cdp, `!!document.querySelector('.zones-dialog-suggestion')`),
      'Electron ZoneCreateDialog open'
    )
    await evaluate(
      cdp,
      `(()=>{const c=[...document.querySelectorAll('.zones-dialog-suggestion')].find(x=>x.innerText.trim()==='书房');if(c)c.click();})()`
    )
    await clickGpui('zone-create-white')
    await until(() => readZones()?.activeDialog?.kind === 'create', 'GPUI ZoneCreateDialog open')
    await clickGpui('zone-dlg-chip-0', { inDialog: true })
    await sleep(300)
    await capturePair('m5b-dialog-create')

    // Scene 3: Multi-zone wall after submitting "书房" on both ends
    await evaluate(cdp, `document.querySelector('.zones-dialog-button--primary')?.click()`)
    await until(
      () => evaluate(cdp, `!document.querySelector('.zones-dialog-suggestion') && document.body.innerText.includes('书房')`),
      'Electron 书房 created'
    )
    await clickGpui('zone-dlg-submit', { inDialog: true })
    await until(
      () => !readZones()?.activeDialog && readZones()?.zones?.some((z) => z.name === '书房'),
      'GPUI 书房 created'
    )
    await sleep(400)
    await capturePair('m5b-zones-multi')

    // Scene 4: SyncGroupComposerDialog open on both ends
    await evaluate(
      cdp,
      `(()=>{const b=[...document.querySelectorAll('.zones-header-actions button')].find(x=>x.innerText.includes('建立同步组'));if(b)b.click();})()`
    )
    await until(
      () => evaluate(cdp, `!!document.querySelector('dialog[open]')`),
      'Electron SyncGroupComposerDialog open'
    )
    await clickGpui('zone-compose')
    await until(() => readZones()?.activeDialog?.kind === 'composeGroup', 'GPUI SyncGroupComposerDialog open')
    await sleep(350)
    await capturePair('m5b-dialog-compose-group')

    // Close dialog & scroll down on both ends for Scene 5: Bridge Host & Remote Control lower cards
    await evaluate(
      cdp,
      `(()=>{const b=document.querySelector('dialog[open] .zones-dialog-close')||[...document.querySelectorAll('dialog[open] .zones-dialog-button')].find(x=>!x.classList.contains('zones-dialog-button--primary'));if(b)b.click();})()`
    )
    await until(() => evaluate(cdp, `!document.querySelector('dialog[open]')`), 'Electron dialog closed')
    await clickGpui('zone-dlg-cancel', { inDialog: true })
    await until(() => !readZones()?.activeDialog, 'GPUI dialog closed')

    await evaluate(
      cdp,
      `(()=>{
        const el = document.querySelector('.zones-page') || document.scrollingElement;
        if (el) el.scrollTop = el.scrollHeight;
      })()`
    )
    for (let i = 0; i < 6; i++) {
      call('--scroll', gpuiWin.hwnd, gpuiChild.pid, Math.round(width * 0.55), Math.round(height * 0.5), -650)
      await sleep(100)
    }
    await sleep(400)
    await capturePair('m5b-bridge-and-remote')

    const report = {
      passed: true,
      referenceCommit: refCommit,
      silentAudioEnforced: true,
      nonIntrusiveDesktopEnforced: true,
      dimensions: { width, height, dpi: refWin.dpi },
      scenes
    }
    fs.writeFileSync(path.join(out, 'report.json'), JSON.stringify(report, null, 2))
    const cards = scenes
      .map(
        (s) => `
      <section style="margin:24px 0;padding:16px;border:1px solid #334155;border-radius:12px;">
        <h2>${s.name} (changed=${(s.changedRatio * 100).toFixed(2)}%, meanDelta=${s.meanChannelDelta})</h2>
        <div style="display:grid;grid-template-columns:1fr 1fr;gap:12px;">
          <figure><figcaption>Electron Reference</figcaption><img src="electron-${s.name}.png" style="width:100%;border:1px solid #475569;"/></figure>
          <figure><figcaption>GPUI Candidate</figcaption><img src="gpui-${s.name}.png" style="width:100%;border:1px solid #475569;"/></figure>
        </div>
      </section>`
      )
      .join('\n')
    fs.writeFileSync(
      path.join(out, 'review.html'),
      `<!doctype html><html><body style="background:#0f172a;color:#e2e8f0;font-family:sans-serif;padding:24px;"><h1>M5b Dual-End Visual Parity</h1>${cards}</body></html>`
    )
    console.log(JSON.stringify(report, null, 2))
  } finally {
    try { cdp?.close() } catch {}
    try { mainCdp?.close() } catch {}
    for (const c of children) {
      if (c && c.exitCode === null) {
        try {
          c.kill()
        } catch {}
      }
    }
  }
}

main().catch((err) => {
  console.error(err)
  process.exitCode = 1
})
