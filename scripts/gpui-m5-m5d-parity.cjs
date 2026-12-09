'use strict'
// M5d Parity & Live LAN Remote Web App Multimodal Evidence Script (`twilight-server.exe` vs `d:\Project\Twilight_Echo`)
// Verifies:
//   1. CLI subcommand parity against Electron `src/main/server/entry.ts`
//   2. Byte-identical LAN Remote static assets (`index.html`, `remote.css`, `remote.js`) served live
//      by `target/release/twilight-server.exe` vs `d:\Project\Twilight_Echo\resources\remote\*` (E2E-M4 P4 / T4-04)
//   3. Live Electron BrowserWindow rendering & interaction against `twilight-server.exe`'s HTTP/SSE API:
//      - 01-server-remote-pairing.png        (6-digit PIN pairing screen)
//      - 02-server-remote-now-playing.png    (Paired room, track playing, playMode = "single")
//      - 03-server-remote-browse-library.png (Library tab showing live scanned silent tracks)
//      - 04-server-remote-browse-queue.png   (Queue tab showing active server playback queue)
// STRICT INVARIANTS:
//   - SILENT AUDIO ONLY: all WAVs are strictly all-zero PCM (amplitude: 0, freqHz: 0), server in
//     `--bridge-only` mode, Electron with `--mute-audio` + `webContents.setAudioMuted(true)`.
//   - NON-INTRUSIVE DESKTOP: `TWILIGHT_CAPTURE_KEEP_POINTER=1`, Electron `showInactive()` +
//     `focusable: false` + `webContents.capturePage()`, zero `SetForegroundWindow` / `SetCursorPos` /
//     `SendInput`, complete child process teardown in `finally`.

const fs = require('node:fs')
const path = require('node:path')
const http = require('node:http')
const assert = require('node:assert/strict')
const { spawn, execFileSync } = require('node:child_process')

const root = path.resolve(__dirname, '..')
const referenceRoot = path.resolve(process.env.TWILIGHT_REFERENCE_ROOT || 'D:/Project/Twilight_Echo')
const serverExe = path.resolve(
  process.env.TWILIGHT_SERVER_EXECUTABLE || path.join(root, 'target/release/twilight-server.exe')
)
const electronExe = path.join(referenceRoot, 'node_modules/electron/dist/electron.exe')
const refRemoteDir = path.join(referenceRoot, 'resources/remote')
const out = path.resolve(
  process.argv[2] ?? path.join(root, '.cache/m5d-parity', `run-${Date.now()}`)
)
fs.mkdirSync(out, { recursive: true })

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

function createSilentWavBuffer(sampleRate = 44100, durationMs = 2000) {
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

function runCli(args, { timeout = 30000 } = {}) {
  const stdout = execFileSync(serverExe, args.map(String), {
    encoding: 'utf8',
    windowsHide: true,
    timeout,
    stdio: ['ignore', 'pipe', 'pipe']
  }).trim()
  return {
    stdout,
    json: stdout.startsWith('{') || stdout.startsWith('[') ? JSON.parse(stdout) : null
  }
}

function httpGetRaw(port, reqPath) {
  return new Promise((resolve, reject) => {
    const req = http.request(
      { hostname: '127.0.0.1', port, method: 'GET', path: reqPath, headers: { Connection: 'close' } },
      (res) => {
        const chunks = []
        res.on('data', (c) => chunks.push(c))
        res.on('end', () => resolve({ status: res.statusCode, body: Buffer.concat(chunks) }))
      }
    )
    req.setTimeout(10000, () => req.destroy(new Error(`HTTP timeout GET ${reqPath}`)))
    req.on('error', reject)
    req.end()
  })
}

async function main() {
  assert(fs.existsSync(serverExe), `Missing release binary: ${serverExe}`)
  assert(fs.existsSync(electronExe), `Missing reference Electron binary: ${electronExe}`)
  assert(fs.existsSync(refRemoteDir), `Missing reference remote assets dir: ${refRemoteDir}`)

  const children = []
  const report = {
    startedAt: new Date().toISOString(),
    serverExe,
    referenceRoot,
    outDir: out,
    cliParity: {},
    remoteAssetParity: {},
    screenshots: [],
    domAssertions: {}
  }

  try {
    // 1. CLI subcommand parity against Electron `src/main/server/entry.ts`
    const helpText = runCli(['--help']).stdout
    const expectedSubcommands = [
      'init',
      'run',
      'service',
      'service-plan',
      'status',
      'health',
      'stop',
      'unlock',
      'backup',
      'restore',
      'migrate',
      'export-migration',
      'upgrade',
      'rollback',
      'upgrade-status',
      'upgrade-recover',
      'upgrade-unlock',
      'remote-on',
      'remote-off',
      'remote-status',
      'allow-pairing',
      'dsp-library',
      'dsp-import',
      'dsp-remove',
      'dsp-edit',
      'vst3-scan',
      'dsp-profile-import',
      'dsp-profile-export',
      'dsp-parameters',
      'plugins',
      'plugin-install',
      'plugin-enable',
      'plugin-disable',
      'plugin-uninstall',
      'rpc'
    ]
    const missingCmds = expectedSubcommands.filter(
      (cmd) => !new RegExp(`\\b${cmd.replace(/-/g, '\\-')}\\b`).test(helpText)
    )
    assert.deepEqual(missingCmds, [], `Missing CLI subcommands vs Electron: ${missingCmds.join(', ')}`)
    report.cliParity = { verifiedCount: expectedSubcommands.length, missing: [] }
    console.log(`[m5d-parity] PASS CLI parity (${expectedSubcommands.length} subcommands)`)

    // 2. Seed isolated profile with 3 strictly silent all-zero WAV fixtures & start live server
    const dataDir = path.join(out, 'server-data')
    const musicDir = path.join(out, 'music')
    fs.mkdirSync(musicDir, { recursive: true })
    fs.writeFileSync(path.join(musicDir, '01-Moonlight-Study.wav'), createSilentWavBuffer(44100, 1800))
    fs.writeFileSync(path.join(musicDir, '02-Evening-Prelude.wav'), createSilentWavBuffer(44100, 2100))
    fs.writeFileSync(path.join(musicDir, '03-Quiet-Horizon.wav'), createSilentWavBuffer(44100, 2400))

    runCli(['init', '--data', dataDir, '--library', musicDir])

    const daemon = spawn(
      serverExe,
      ['service', '--console', '--bridge-only', '--data', dataDir],
      { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] }
    )
    children.push(daemon)
    let daemonOut = ''
    let daemonErr = ''
    daemon.stdout.on('data', (d) => {
      daemonOut += d.toString('utf8')
    })
    daemon.stderr.on('data', (d) => {
      daemonErr += d.toString('utf8')
    })

    const deadline = Date.now() + 15000
    while (!daemonOut.includes('STATE RUNNING') || !fs.existsSync(path.join(dataDir, 'server-run.json'))) {
      if (daemon.exitCode !== null) throw new Error(`Server exited early: ${daemonErr}`)
      if (Date.now() > deadline) throw new Error('Timed out waiting for twilight-server STATE RUNNING')
      await sleep(50)
    }

    const status = runCli(['status', '--data', dataDir]).json
    const epoch = status.epoch
    const scanReqFile = path.join(out, 'scan-req.json')
    fs.writeFileSync(
      scanReqFile,
      JSON.stringify({
        kind: 'command',
        name: 'library.scan',
        payload: { roots: [musicDir], full: true },
        epoch,
        requestId: 'parity-scan'
      })
    )
    const scanRes = runCli(['rpc', '--data', dataDir, '--request', scanReqFile]).json
    assert(scanRes.tracksUpserted >= 3, `expected >=3 silent tracks scanned, got ${JSON.stringify(scanRes)}`)

    runCli(['remote-on', '--data', dataDir])
    const remStatus = runCli(['remote-status', '--data', dataDir]).json
    const port = remStatus.port
    const pin = remStatus.pin
    assert(port > 0 && typeof pin === 'string' && pin.length === 6)

    // 3. Verify live HTTP assets served by `twilight-server.exe` are byte-identical to Electron reference!
    for (const [reqPath, fileName] of [
      ['/', 'index.html'],
      ['/remote.css', 'remote.css'],
      ['/remote.js', 'remote.js']
    ]) {
      const live = await httpGetRaw(port, reqPath)
      assert.equal(live.status, 200, `GET ${reqPath} returned ${live.status}`)
      const refBytes = fs.readFileSync(path.join(refRemoteDir, fileName))
      assert(
        live.body.equals(refBytes),
        `Live ${reqPath} (${live.body.length} B) differs from Electron reference ${fileName} (${refBytes.length} B)`
      )
      report.remoteAssetParity[reqPath] = { status: 200, bytes: live.body.length, byteIdentical: true }
    }
    console.log('[m5d-parity] PASS LAN Remote static assets byte-identical to Electron reference')

    // 4. Launch isolated, muted, non-intrusive Electron BrowserWindow against LIVE twilight-server.exe!
    const driverResultPath = path.join(out, 'electron-driver-result.json')
    const driverScriptPath = path.join(out, 'electron-driver.cjs')
    const userDataDir = path.join(out, 'electron-userdata')
    fs.mkdirSync(userDataDir, { recursive: true })

    const driverCode = `'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { app, BrowserWindow } = require('electron')

const targetUrl = process.env.M5D_REMOTE_URL
const pin = process.env.M5D_REMOTE_PIN
const outDir = process.env.M5D_OUT_DIR
const resultPath = process.env.M5D_RESULT_PATH
const userDataDir = process.env.M5D_USER_DATA

app.setPath('userData', userDataDir)
app.commandLine.appendSwitch('mute-audio')

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

async function capture(win, fileName) {
  await sleep(350)
  const img = await win.webContents.capturePage()
  const png = img.toPNG()
  if (png.length < 4000) throw new Error('Captured PNG unexpectedly small: ' + fileName)
  const dest = path.join(outDir, fileName)
  fs.writeFileSync(dest, png)
  const sz = img.getSize()
  return { file: dest, name: fileName, width: sz.width, height: sz.height, bytes: png.length }
}

async function waitForExpr(win, expr, label, timeoutMs = 15000) {
  const end = Date.now() + timeoutMs
  while (Date.now() < end) {
    const ok = await win.webContents.executeJavaScript(expr)
    if (ok) return ok
    await sleep(120)
  }
  throw new Error('Timed out waiting for: ' + label)
}

app.whenReady().then(async () => {
  const win = new BrowserWindow({
    width: 1200,
    height: 800,
    useContentSize: true,
    show: false,
    focusable: false,
    backgroundColor: '#f5f3ed',
    webPreferences: {
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true
    }
  })
  win.webContents.setAudioMuted(true)
  const screenshots = []
  try {
    await win.loadURL(targetUrl)
    // Non-intrusive: showInactive never steals focus or moves cursor!
    win.showInactive()
    await waitForExpr(
      win,
      'Boolean(document.querySelector("#pair-panel") && !document.querySelector("#pair-panel").hidden && document.querySelector("#pin-input"))',
      'pairing panel visible'
    )
    screenshots.push(await capture(win, '01-server-remote-pairing.png'))

    // Pair using live 6-digit PIN from twilight-server.exe
    await win.webContents.executeJavaScript(\`(() => {
      const inp = document.querySelector('#pin-input')
      inp.value = \${JSON.stringify(pin)}
      inp.dispatchEvent(new Event('input', { bubbles: true }))
      document.querySelector('#pair-form').requestSubmit()
      return true
    })()\`)

    await waitForExpr(
      win,
      'Boolean(document.querySelector("#session-panel") && !document.querySelector("#session-panel").hidden)',
      'session panel visible after PIN pairing'
    )
    await waitForExpr(
      win,
      'document.querySelectorAll("#track-list [role=listitem], #track-list .track-row, #track-list button").length >= 3',
      'library tracks rendered in #track-list'
    )

    // 3. Screenshot 03: Library view with 3 scanned silent tracks
    screenshots.push(await capture(win, '03-server-remote-browse-library.png'))

    // Click first track to trigger real POST /api/command playTrack + switch playMode to "single"
    await win.webContents.executeJavaScript(\`(() => {
      const playBtn = document.querySelector('#track-list .track-main, #track-list .track-row button, #track-list button')
      if (!playBtn) throw new Error('no track button found in #track-list')
      playBtn.click()
      return true
    })()\`)
    await waitForExpr(
      win,
      '(() => { const t = (document.querySelector("#title")?.textContent || "").trim(); return t.length > 0 && t !== "挑一首喜欢的歌"; })()',
      'now playing title populated via /api/command + SSE'
    )

    await win.webContents.executeJavaScript(\`(() => {
      const sel = document.querySelector('#play-mode')
      sel.value = 'single'
      sel.dispatchEvent(new Event('change', { bubbles: true }))
      return true
    })()\`)
    await waitForExpr(
      win,
      'document.querySelector("#play-mode")?.value === "single"',
      'playMode single applied'
    )

    // 2. Screenshot 02: Now Playing live state with track active + playMode = single
    screenshots.push(await capture(win, '02-server-remote-now-playing.png'))

    // Click Queue tab -> trigger live GET /api/browse?view=queue
    await win.webContents.executeJavaScript(\`(() => {
      const tab = document.querySelector('.browse-tab[data-view="queue"]')
      if (!tab) throw new Error('queue tab missing')
      tab.click()
      return true
    })()\`)
    await waitForExpr(
      win,
      'Boolean(document.querySelector(".browse-tab[data-view=\\"queue\\"].active") && !document.querySelector("#list-loading")?.offsetParent)',
      'queue tab active and loaded'
    )
    // 4. Screenshot 04: Queue view
    screenshots.push(await capture(win, '04-server-remote-browse-queue.png'))

    const domAssertions = await win.webContents.executeJavaScript(\`(() => ({
      title: (document.querySelector('#title')?.textContent || '').trim(),
      playMode: document.querySelector('#play-mode')?.value || '',
      queueCount: (document.querySelector('#queue-count')?.textContent || '').trim(),
      pairErrorHidden: Boolean(document.querySelector('#pair-error')?.hidden),
      browseErrorHidden: Boolean(document.querySelector('#browse-error')?.hidden),
      listLabel: (document.querySelector('#list-label')?.textContent || '').trim(),
      resultCount: (document.querySelector('#result-count')?.textContent || '').trim(),
      renderedRows: document.querySelectorAll('#track-list > *').length
    }))()\`)

    fs.writeFileSync(resultPath, JSON.stringify({ ok: true, screenshots, domAssertions }, null, 2))
  } catch (err) {
    fs.writeFileSync(resultPath, JSON.stringify({ ok: false, error: String(err && err.stack || err) }, null, 2))
    process.exitCode = 1
  } finally {
    win.destroy()
    app.quit()
  }
})
`
    fs.writeFileSync(driverScriptPath, driverCode, 'utf8')

    const electronEnv = {
      ...process.env,
      TWILIGHT_CAPTURE_KEEP_POINTER: '1',
      M5D_REMOTE_URL: `http://127.0.0.1:${port}/`,
      M5D_REMOTE_PIN: pin,
      M5D_OUT_DIR: out,
      M5D_RESULT_PATH: driverResultPath,
      M5D_USER_DATA: userDataDir
    }
    delete electronEnv.ELECTRON_RUN_AS_NODE
    delete electronEnv.ELECTRON_RENDERER_URL

    const electronChild = spawn(
      electronExe,
      ['--mute-audio', driverScriptPath],
      { env: electronEnv, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] }
    )
    children.push(electronChild)

    let eErr = ''
    electronChild.stderr.on('data', (d) => {
      eErr += d.toString('utf8')
    })

    const eExit = await new Promise((resolve, reject) => {
      const t = setTimeout(() => {
        try {
          electronChild.kill('SIGKILL')
        } catch {}
        reject(new Error('Electron visual driver timed out (45s)'))
      }, 45000)
      electronChild.on('exit', (code) => {
        clearTimeout(t)
        resolve(code)
      })
    })

    assert(fs.existsSync(driverResultPath), `Electron driver wrote no result (exit ${eExit}): ${eErr}`)
    const driverRes = JSON.parse(fs.readFileSync(driverResultPath, 'utf8'))
    assert.equal(driverRes.ok, true, `Electron driver error: ${driverRes.error || eErr}`)
    assert.equal(driverRes.domAssertions.pairErrorHidden, true)
    assert.equal(driverRes.domAssertions.browseErrorHidden, true)
    assert.equal(driverRes.domAssertions.playMode, 'single')
    assert(driverRes.domAssertions.title.length > 0)
    assert(driverRes.domAssertions.renderedRows >= 1)

    report.screenshots = driverRes.screenshots
    report.domAssertions = driverRes.domAssertions

    // Stop daemon cleanly
    runCli(['stop', '--data', dataDir])
    const stopDeadline = Date.now() + 10000
    while (daemon.exitCode === null) {
      if (Date.now() > stopDeadline) throw new Error('twilight-server did not exit cleanly')
      await sleep(40)
    }
    assert.equal(daemon.exitCode, 0)

    report.finishedAt = new Date().toISOString()
    report.passed = true
    fs.writeFileSync(path.join(out, 'report.json'), JSON.stringify(report, null, 2))
    console.log(`[m5d-parity] ALL CHECKS & 4 SCREENSHOTS PASSED -> ${out}`)
    for (const shot of report.screenshots) {
      console.log(`  - ${shot.name}: ${shot.width}x${shot.height} (${shot.bytes} B) -> ${shot.file}`)
    }
  } finally {
    for (const child of children) {
      if (child.exitCode === null) {
        try {
          child.kill('SIGKILL')
        } catch {
          // already exited
        }
      }
    }
  }
}

main().catch((err) => {
  console.error('[m5d-parity] FAILED:', err)
  process.exit(1)
})
