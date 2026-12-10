'use strict'
// M5d End-to-End Live Smoke Verification Script for `twilight-server.exe` (F29 + E2E-M4 P4 / T4-04)
// STRICT INVARIANTS:
//   - SILENT AUDIO ONLY: Every WAV fixture is all-zero PCM (amplitude: 0, freqHz: 0), softwareVolume: 0,
//     and daemon runs in `--bridge-only` mode (never opens speaker hardware).
//   - NON-INTRUSIVE DESKTOP: `windowsHide: true`, zero foreground/cursor hijacking, strict `finally`
//     teardown killing any spawned `twilight-server.exe` processes.
//   - ZERO STUBS: Exercises real release `twilight-server.exe` binary across all M5d surfaces:
//     init, service-plan, service --console --start-timeout-ms --stop-timeout-ms, status, health,
//     state.snapshot, zones.*, groups.*, library.scan, DPAPI credentials, P4 LAN Remote web app
//     (GET /, /remote.css, /remote.js byte-identical, /api/status, /api/pair, /api/browse, /api/command,
//     /api/state, /api/events SSE, /api/core/rpc), headless DSP (parameters, import, vst3-scan,
//     library, .tedsp export/import, edit, remove), headless plugins (UI reject, provider install,
//     CAS disable/enable/uninstall), stop --force, backup/restore, export-migration,
//     migrate --options (personal backup into real SQLite), live-candidate upgrade/rollback/unlock.

const fs = require('node:fs')
const path = require('node:path')
const http = require('node:http')
const assert = require('node:assert/strict')
const { spawn, execFileSync } = require('node:child_process')

const root = path.resolve(__dirname, '..')
const serverExe = path.resolve(
  process.env.TWILIGHT_SERVER_EXECUTABLE || path.join(root, 'target/release/twilight-server.exe')
)
const remoteResDir = path.join(root, 'resources/remote')
const out = path.resolve(
  process.argv[2] ?? path.join(root, '.cache/m5d-smoke', `run-${Date.now()}`)
)
fs.mkdirSync(out, { recursive: true })

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

// --- Pure-JS CRC-32 + Stored-ZIP builder for `.tep` test fixtures ---
const CRC_TABLE = (() => {
  const t = new Uint32Array(256)
  for (let i = 0; i < 256; i++) {
    let c = i
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1
    t[i] = c >>> 0
  }
  return t
})()

function crc32(buf) {
  let c = 0xffffffff
  for (let i = 0; i < buf.length; i++) c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8)
  return (c ^ 0xffffffff) >>> 0
}

function buildStoredZip(entries) {
  const locals = []
  const centrals = []
  let offset = 0
  for (const [name, data] of entries) {
    const nameBuf = Buffer.from(name, 'utf8')
    const body = Buffer.isBuffer(data) ? data : Buffer.from(data)
    const crc = crc32(body)
    const lh = Buffer.alloc(30)
    lh.writeUInt32LE(0x04034b50, 0)
    lh.writeUInt16LE(20, 4)
    lh.writeUInt16LE(0x0800, 6)
    lh.writeUInt16LE(0, 8)
    lh.writeUInt32LE(crc, 14)
    lh.writeUInt32LE(body.length, 18)
    lh.writeUInt32LE(body.length, 22)
    lh.writeUInt16LE(nameBuf.length, 26)
    lh.writeUInt16LE(0, 28)
    locals.push(lh, nameBuf, body)

    const ch = Buffer.alloc(46)
    ch.writeUInt32LE(0x02014b50, 0)
    ch.writeUInt16LE(20, 4)
    ch.writeUInt16LE(20, 6)
    ch.writeUInt16LE(0x0800, 8)
    ch.writeUInt16LE(0, 10)
    ch.writeUInt32LE(crc, 16)
    ch.writeUInt32LE(body.length, 20)
    ch.writeUInt32LE(body.length, 24)
    ch.writeUInt16LE(nameBuf.length, 28)
    ch.writeUInt32LE(offset, 42)
    centrals.push(ch, nameBuf)

    offset += lh.length + nameBuf.length + body.length
  }
  const centralBuf = Buffer.concat(centrals)
  const eocd = Buffer.alloc(22)
  eocd.writeUInt32LE(0x06054b50, 0)
  eocd.writeUInt16LE(entries.length, 8)
  eocd.writeUInt16LE(entries.length, 10)
  eocd.writeUInt32LE(centralBuf.length, 12)
  eocd.writeUInt32LE(offset, 16)
  return Buffer.concat([...locals, centralBuf, eocd])
}

function buildTestTep(id, name, types, enginesRange) {
  const manifest = JSON.stringify(
    {
      id,
      name,
      version: '1.0.0',
      license: 'MIT',
      description: 'M5d smoke test plugin',
      author: 'Twilight Smoke',
      apiVersion: 3,
      type: types,
      engines: { twilightEcho: enginesRange },
      main: 'index.js',
      permissions: []
    },
    null,
    2
  )
  const entryJs = 'module.exports = { activate() {}, deactivate() {} };\n'
  return buildStoredZip([
    ['plugin.json', Buffer.from(manifest, 'utf8')],
    ['index.js', Buffer.from(entryJs, 'utf8')]
  ])
}

function createSilentWavBuffer(sampleRate = 44100, durationMs = 1500) {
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

function runCli(args, { allowError = false, timeout = 30000 } = {}) {
  try {
    const stdout = execFileSync(serverExe, args.map(String), {
      encoding: 'utf8',
      windowsHide: true,
      timeout,
      stdio: ['ignore', 'pipe', 'pipe']
    })
    const trimmed = stdout.trim()
    return {
      ok: true,
      stdout: trimmed,
      json: trimmed.startsWith('{') || trimmed.startsWith('[') ? JSON.parse(trimmed) : null
    }
  } catch (err) {
    if (allowError) {
      return {
        ok: false,
        status: err.status,
        stdout: String(err.stdout || '').trim(),
        stderr: String(err.stderr || '').trim()
      }
    }
    throw new Error(
      `twilight-server ${args.join(' ')} failed (exit ${err.status}):\nSTDOUT: ${err.stdout}\nSTDERR: ${err.stderr}`
    )
  }
}

function httpRequest({ port, method = 'GET', reqPath = '/', token = null, jsonBody = null }) {
  return new Promise((resolve, reject) => {
    const bodyBuf = jsonBody !== null ? Buffer.from(JSON.stringify(jsonBody), 'utf8') : null
    const headers = { Host: `127.0.0.1:${port}`, Connection: 'close' }
    if (token) headers.Authorization = `Bearer ${token}`
    if (bodyBuf) {
      headers['Content-Type'] = 'application/json'
      headers['Content-Length'] = bodyBuf.length
    }
    const req = http.request({ hostname: '127.0.0.1', port, method, path: reqPath, headers }, (res) => {
      const chunks = []
      res.on('data', (c) => chunks.push(c))
      res.on('end', () => {
        const buf = Buffer.concat(chunks)
        let parsed = null
        try {
          parsed = JSON.parse(buf.toString('utf8'))
        } catch {
          // non-JSON asset
        }
        resolve({ status: res.statusCode, headers: res.headers, body: buf, json: parsed })
      })
    })
    req.setTimeout(10000, () => req.destroy(new Error(`HTTP timeout ${method} ${reqPath}`)))
    req.on('error', reject)
    if (bodyBuf) req.write(bodyBuf)
    req.end()
  })
}

function readFirstSseEvent(port, token) {
  return new Promise((resolve, reject) => {
    const req = http.request(
      {
        hostname: '127.0.0.1',
        port,
        method: 'GET',
        path: '/api/events',
        headers: { Authorization: `Bearer ${token}`, Accept: 'text/event-stream' }
      },
      (res) => {
        if (res.statusCode !== 200) {
          req.destroy()
          return reject(new Error(`SSE status ${res.statusCode}`))
        }
        let acc = ''
        res.on('data', (chunk) => {
          acc += chunk.toString('utf8')
          if (acc.includes('\n\n')) {
            req.destroy()
            resolve({ status: res.statusCode, contentType: res.headers['content-type'], sample: acc })
          }
        })
      }
    )
    req.setTimeout(8000, () => {
      req.destroy()
      reject(new Error('SSE timeout waiting for initial state frame'))
    })
    req.on('error', (err) => {
      if (err.code === 'ECONNRESET') return
      reject(err)
    })
    req.end()
  })
}

async function main() {
  assert(fs.existsSync(serverExe), `Missing release binary: ${serverExe}`)
  const children = []
  const report = {
    startedAt: new Date().toISOString(),
    serverExe,
    outDir: out,
    checks: {}
  }

  const record = (name, details) => {
    report.checks[name] = { pass: true, ...details }
    console.log(`[m5d-smoke] PASS ${name}`)
  }

  try {
    // 1. Prepare isolated fixtures (strictly silent all-zero WAVs!)
    const dataDir = path.join(out, 'server-data')
    const musicDir = path.join(out, 'music')
    const vst3Dir = path.join(out, 'vst3-root')
    fs.mkdirSync(musicDir, { recursive: true })
    fs.mkdirSync(path.join(vst3Dir, 'TwilightSmokeFx.vst3', 'Contents', 'x86_64-win'), {
      recursive: true
    })
    fs.writeFileSync(path.join(musicDir, '01-Silent-Morning.wav'), createSilentWavBuffer(44100, 1500))
    fs.writeFileSync(path.join(musicDir, '02-Silent-Dusk.wav'), createSilentWavBuffer(44100, 2000))
    const irPath = path.join(out, 'smoke-room-ir.wav')
    fs.writeFileSync(irPath, createSilentWavBuffer(44100, 40))
    fs.writeFileSync(
      path.join(vst3Dir, 'TwilightSmokeFx.vst3', 'Contents', 'x86_64-win', 'TwilightSmokeFx.vst3'),
      Buffer.from('TWILIGHT-SMOKE-SYNTHETIC-VST3')
    )

    // 2. CLI `init` + `service-plan`
    const initRes = runCli(['init', '--data', dataDir, '--library', musicDir])
    assert.equal(initRes.json.version, 1)
    assert(fs.existsSync(path.join(dataDir, 'server.json')))
    record('init', { profileId: initRes.json.id })

    const planRes = runCli(['service-plan', '--data', dataDir])
    assert.equal(planRes.json.account, 'NT AUTHORITY\\LocalService')
    assert.equal(planRes.json.changesApplied, false)
    assert.equal(planRes.json.aclIsolation.protectedDacl, true)
    assert(planRes.json.binaryPath.includes('--bridge-only'))
    record('service-plan', { account: planRes.json.account })

    // 3. Start real headless console service daemon
    const daemon = spawn(
      serverExe,
      [
        'service',
        '--console',
        '--bridge-only',
        '--start-timeout-ms',
        '30000',
        '--stop-timeout-ms',
        '15000',
        '--data',
        dataDir
      ],
      { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] }
    )
    children.push(daemon)
    let daemonStdout = ''
    let daemonStderr = ''
    daemon.stdout.on('data', (d) => {
      daemonStdout += d.toString('utf8')
    })
    daemon.stderr.on('data', (d) => {
      daemonStderr += d.toString('utf8')
    })

    const deadline = Date.now() + 15000
    while (!daemonStdout.includes('STATE RUNNING') || !fs.existsSync(path.join(dataDir, 'server-run.json'))) {
      if (daemon.exitCode !== null) {
        throw new Error(`Daemon exited early (${daemon.exitCode}): ${daemonStderr}`)
      }
      if (Date.now() > deadline) throw new Error('Timed out waiting for STATE RUNNING')
      await sleep(50)
    }
    const runDoc = JSON.parse(fs.readFileSync(path.join(dataDir, 'server-run.json'), 'utf8'))
    assert.equal(runDoc.token.length, 64)
    assert(runDoc.address.startsWith('\\\\.\\pipe\\twilight-server-'))
    record('daemon-start', { pid: daemon.pid, pipe: runDoc.address })

    // 4. Status, Health, Core RPCs, Library Scan & DPAPI Credentials
    const statusRes = runCli(['status', '--data', dataDir])
    assert.equal(statusRes.json.phase, 'ready')
    assert.equal(statusRes.json.bridgeOnly, true)
    const epoch = statusRes.json.epoch

    const healthRes = runCli(['health', '--data', dataDir])
    assert.equal(healthRes.json.phase, 'ready')

    const callRpc = (name, payload = {}) => {
      const reqFile = path.join(out, `rpc-${name.replace(/[^a-z0-9]/gi, '_')}-${Date.now()}.json`)
      fs.writeFileSync(
        reqFile,
        JSON.stringify({ kind: 'command', name, payload, epoch, requestId: `smoke-${name}` })
      )
      return runCli(['rpc', '--data', dataDir, '--request', reqFile]).json
    }

    const snap = callRpc('state.snapshot')
    assert.equal(snap.phase, 'ready')
    assert(Array.isArray(snap.zones.zones))
    assert(Array.isArray(snap.groups.groups))

    const zState = callRpc('zones.state')
    assert.equal(zState.selectedOutputId, 'bridge')
    assert.equal(zState.connected, false)

    const scanRes = callRpc('library.scan', { roots: [musicDir], full: true })
    assert(scanRes.tracksUpserted >= 2, `expected >=2 silent tracks scanned, got ${JSON.stringify(scanRes)}`)

    const credScope = `plugin-settings:${dataDir}${path.sep}smoke/token`
    const enc = callRpc('credentials.protect', { scope: credScope, value: { secret: 'zero-leak-42' } })
    assert.equal(enc.backend, 'windows-dpapi')
    assert(!JSON.stringify(enc).includes('zero-leak-42'), 'DPAPI envelope must not leak plaintext secret')
    const dec = callRpc('credentials.unprotect', { scope: credScope, value: enc })
    assert.equal(dec.secret, 'zero-leak-42')
    record('admin-ipc-and-dpapi', { tracksUpserted: scanRes.tracksUpserted, dpapiBackend: enc.backend })

    // 5. E2E-M4 `P4` (`T4-04`) Live LAN Remote verification over loopback HTTP + SSE!
    const remOn = runCli(['remote-on', '--data', dataDir]).json
    assert.equal(remOn.enabled, true)
    const remStatus = runCli(['remote-status', '--data', dataDir]).json
    assert.equal(remStatus.enabled, true)
    const port = remStatus.port
    const pin = remStatus.pin
    assert(port > 0 && typeof pin === 'string' && pin.length === 6)

    const getRoot = await httpRequest({ port, reqPath: '/' })
    assert.equal(getRoot.status, 200)
    assert(
      getRoot.body.equals(fs.readFileSync(path.join(remoteResDir, 'index.html'))),
      'GET / must match resources/remote/index.html byte-for-byte'
    )
    const getCss = await httpRequest({ port, reqPath: '/remote.css' })
    assert.equal(getCss.status, 200)
    assert(getCss.body.equals(fs.readFileSync(path.join(remoteResDir, 'remote.css'))))
    const getJs = await httpRequest({ port, reqPath: '/remote.js' })
    assert.equal(getJs.status, 200)
    assert(getJs.body.equals(fs.readFileSync(path.join(remoteResDir, 'remote.js'))))

    const apiStatus = await httpRequest({ port, reqPath: '/api/status' })
    assert.equal(apiStatus.status, 200)
    assert.equal(apiStatus.json.app, 'Twilight Echo')
    assert.equal(apiStatus.json.coreBridge, true)

    const pairRes = await httpRequest({
      port,
      method: 'POST',
      reqPath: '/api/pair',
      jsonBody: { pin, deviceName: 'M5d-Smoke-Client' }
    })
    assert.equal(pairRes.status, 200)
    const bearer = pairRes.json.token
    assert(typeof bearer === 'string' && bearer.length > 16)

    const browseLib = await httpRequest({
      port,
      reqPath: '/api/browse?view=library&limit=20',
      token: bearer
    })
    assert.equal(browseLib.status, 200)
    assert(browseLib.json.items.length >= 2, 'remote /api/browse?view=library must list silent tracks')
    const trackId = browseLib.json.items[0].id

    for (const view of ['playlists', 'queue']) {
      const br = await httpRequest({ port, reqPath: `/api/browse?view=${view}&limit=20`, token: bearer })
      assert.equal(br.status, 200, `/api/browse?view=${view} returned ${br.status}`)
    }

    const cmdMode = await httpRequest({
      port,
      method: 'POST',
      reqPath: '/api/command',
      token: bearer,
      jsonBody: { action: 'setPlayMode', mode: 'single' }
    })
    assert.equal(cmdMode.status, 200)

    const cmdPlay = await httpRequest({
      port,
      method: 'POST',
      reqPath: '/api/command',
      token: bearer,
      jsonBody: { action: 'playTrack', id: trackId }
    })
    assert.equal(cmdPlay.status, 200)

    const apiState = await httpRequest({ port, reqPath: '/api/state', token: bearer })
    assert.equal(apiState.status, 200)
    assert.equal(apiState.json.playMode, 'single')
    assert.equal(apiState.json.trackId, trackId)

    const sse = await readFirstSseEvent(port, bearer)
    assert(sse.sample.includes('event: state'), 'SSE stream must emit initial state event')

    const remRpc = await httpRequest({
      port,
      method: 'POST',
      reqPath: '/api/core/rpc',
      token: bearer,
      jsonBody: {
        kind: 'query',
        name: 'zones.dsp.parameters',
        payload: { zoneId: 'local' },
        epoch,
        requestId: 'smoke-rem-rpc'
      }
    })
    assert.equal(remRpc.status, 200)
    assert(remRpc.json.result.total >= 5)

    const remPlgBlock = await httpRequest({
      port,
      method: 'POST',
      reqPath: '/api/core/rpc',
      token: bearer,
      jsonBody: {
        kind: 'command',
        name: 'plugins.management.upload.begin',
        payload: { fileName: 'blocked.tep', byteSize: 64 },
        epoch,
        requestId: 'smoke-rem-block'
      }
    })
    assert(remPlgBlock.status === 401 || remPlgBlock.status === 403)

    const remOff = runCli(['remote-off', '--data', dataDir]).json
    assert.equal(remOff.enabled, false)
    record('p4-lan-remote-live-http-sse', {
      port,
      tracksBrowsed: browseLib.json.items.length,
      playMode: apiState.json.playMode,
      sseVerified: true
    })

    // 6. Headless DSP: parameters, asset import, vst3-scan, library, .tedsp export/import, edit, remove
    const dspParams = runCli(['dsp-parameters', '--data', dataDir]).json
    assert(dspParams.total >= 5)

    const dspImported = runCli(['dsp-import', '--data', dataDir, '--from', irPath]).json
    assert(dspImported.id)

    const vst3Scanned = runCli(['vst3-scan', '--data', dataDir, '--asset-root', vst3Dir]).json
    assert(vst3Scanned.scanned >= 1)

    const dspLib = runCli(['dsp-library', '--data', dataDir]).json
    assert(dspLib.totalAssets >= 1)
    assert(dspLib.totalPlugins >= 1)
    assert(dspLib.vst3Plugins.some((p) => p.name.includes('TwilightSmokeFx')))

    const tedspOut = path.join(out, 'smoke-studio.tedsp')
    const dspExported = runCli([
      'dsp-profile-export',
      '--data',
      dataDir,
      '--to',
      tedspOut,
      '--name',
      'Smoke Studio'
    ]).json
    assert(dspExported.byteSize > 100 && fs.existsSync(tedspOut))

    const dspProfPrev = runCli(['dsp-profile-import', '--data', dataDir, '--from', tedspOut]).json
    assert.equal(dspProfPrev.applied, false)
    assert.equal(dspProfPrev.preview.issues.length, 0)

    const dspProfApply = runCli([
      'dsp-profile-import',
      '--data',
      dataDir,
      '--from',
      tedspOut,
      '--apply'
    ]).json
    assert.equal(dspProfApply.applied, true)

    const dspEditFile = path.join(out, 'dsp-edit.json')
    fs.writeFileSync(
      dspEditFile,
      JSON.stringify({ kind: 'edit', eqEnabled: true, crossfeedEnabled: true, preampDb: -1.0 })
    )
    const dspEdited = runCli(['dsp-edit', '--data', dataDir, '--request', dspEditFile]).json
    assert.equal(dspEdited.audioProcessing.eqEnabled, true)

    runCli(['dsp-remove', '--data', dataDir, '--id', dspImported.id])
    record('headless-dsp-vst3-tedsp', {
      paramTotal: dspParams.total,
      vst3Plugins: dspLib.totalPlugins,
      tedspBytes: dspExported.byteSize
    })

    // 7. Headless Plugins: reject UI `.tep`, install/disable/enable/uninstall `provider` `.tep`
    const uiTepPath = path.join(out, 'ui-widget.tep')
    const provTepPath = path.join(out, 'smoke-provider.tep')
    fs.writeFileSync(uiTepPath, buildTestTep('com.smoke.uiwidget', 'UI Widget', ['ui'], '>=1.0.0'))
    fs.writeFileSync(
      provTepPath,
      buildTestTep('com.smoke.headlessprovider', 'Smoke Provider', ['provider'], '>=1.0.0')
    )

    const plgInitial = runCli(['plugins', '--data', dataDir]).json
    assert.equal(plgInitial.canManage, true)

    const uiAttempt = runCli(['plugin-install', '--data', dataDir, '--from', uiTepPath, '--apply']).json
    assert.equal(uiAttempt.applied, false)
    assert(uiAttempt.preview.issues.length > 0, 'UI plugin must be blocked with headless issues')

    const provInstall = runCli(['plugin-install', '--data', dataDir, '--from', provTepPath, '--apply']).json
    assert.equal(provInstall.applied, true)
    assert.equal(provInstall.result.id, 'com.smoke.headlessprovider')

    const disabled = runCli(['plugin-disable', '--data', dataDir, '--id', 'com.smoke.headlessprovider']).json
    assert.equal(disabled.enabled, false)
    const enabled = runCli(['plugin-enable', '--data', dataDir, '--id', 'com.smoke.headlessprovider']).json
    assert.equal(enabled.enabled, true)
    const uninstalled = runCli([
      'plugin-uninstall',
      '--data',
      dataDir,
      '--id',
      'com.smoke.headlessprovider',
      '--apply',
      '--remove-data'
    ]).json
    assert.equal(uninstalled.uninstalled, true)
    record('headless-plugin-policy-and-cas', {
      uiBlockedIssues: uiAttempt.preview.issues.length,
      providerLifecycle: 'install->disable->enable->uninstall'
    })

    // 8. Stop daemon (`stop --force`) & verify clean exit + service log + zero lock/run
    runCli(['stop', '--force', '--data', dataDir])
    const exitDeadline = Date.now() + 10000
    while (daemon.exitCode === null) {
      if (Date.now() > exitDeadline) throw new Error('Daemon did not exit after stop --force')
      await sleep(40)
    }
    assert.equal(daemon.exitCode, 0)
    const svcLog = fs.readFileSync(path.join(dataDir, 'server-service.log'), 'utf8')
    assert(svcLog.includes('STATE RUNNING') && svcLog.includes('STATE STOPPED'))
    assert(!fs.existsSync(path.join(dataDir, 'server.lock')))
    assert(!fs.existsSync(path.join(dataDir, 'server-run.json')))
    record('stop-force-and-service-log', { exitCode: daemon.exitCode })

    // 9. Backup, Restore, Export-Migration, Migrate --options (Personal Backup into SQLite)
    const snapDir = path.join(out, 'backup-snap')
    const restoredDir = path.join(out, 'restored-data')
    const bkp = runCli(['backup', '--data', dataDir, '--to', snapDir]).json
    assert(bkp.files.length > 0)
    const rst = runCli(['restore', '--from', snapDir, '--to', restoredDir]).json
    assert.equal(rst.profileId, bkp.profileId)

    const bundleDir = path.join(out, 'exported-bundle')
    const expMig = runCli(['export-migration', '--from', dataDir, '--to', bundleDir, '--stopped']).json
    assert(fs.existsSync(path.join(bundleDir, 'personal.json')))
    assert(fs.existsSync(path.join(bundleDir, 'local', 'profile.tedsp')))
    assert(fs.existsSync(path.join(bundleDir, 'zones')))
    assert(fs.existsSync(path.join(bundleDir, 'groups')))

    const personalFile = path.join(out, 'personal-backup.json')
    const extraSettings = path.join(out, 'extra-settings.json')
    fs.writeFileSync(extraSettings, JSON.stringify({ softwareVolume: 0, crossfeedEnabled: true }))
    fs.writeFileSync(
      personalFile,
      JSON.stringify({
        format: 'twilight-echo-personal-backup',
        version: 2,
        data: {
          settings: { softwareVolume: 0, eqEnabled: true },
          library: {
            folders: [musicDir],
            tracks: [
              {
                id: 'trk-smoke-1',
                path: path.join(musicDir, '01-Silent-Morning.wav'),
                title: 'Silent Morning',
                artist: 'Smoke Artist',
                album: 'Silent Suite',
                duration: 1.5,
                format: 'wav'
              }
            ]
          },
          playlists: [{ id: 'pl-smoke-1', name: 'Quiet Room', trackIds: ['trk-smoke-1'] }],
          music: {
            ratings: [{ targetId: 'trk-smoke-1', rating: 5 }],
            preferences: [{ targetId: 'trk-smoke-1', state: 'like' }],
            tags: {
              items: [{ id: 't1', name: 'Calm' }],
              assignments: [{ tagId: 't1', targetId: 'trk-smoke-1' }]
            }
          }
        }
      })
    )
    const migratedDir = path.join(out, 'migrated-personal')
    const migRes = runCli([
      'migrate',
      '--from',
      personalFile,
      '--data',
      migratedDir,
      '--library',
      musicDir,
      '--settings',
      extraSettings,
      '--impulse',
      irPath,
      '--options',
      JSON.stringify({
        includeSettings: true,
        includeLibrary: true,
        includePlaylists: true,
        includeRatings: true,
        includePreferences: true,
        includeTags: true
      }),
      '--apply'
    ]).json
    assert.equal(migRes.applied, true)
    assert.equal(migRes.mode, 'personal-backup')
    assert(migRes.counts.tracks >= 1 && migRes.counts.playlists >= 1 && migRes.counts.ratings >= 1)
    assert(fs.existsSync(path.join(migratedDir, 'server-migration.json')))
    assert(fs.existsSync(path.join(migratedDir, 'music-library.sqlite')))
    record('backup-restore-export-and-migrate', {
      exportedStores: expMig.stores.length,
      migratedCounts: migRes.counts
    })

    // 10. Transactional Upgrade (with REAL live candidate release binary probe!) -> Rollback -> Unlock
    const appV1 = path.join(out, 'app-v1')
    const appV2 = path.join(out, 'app-v2')
    const workDir = path.join(out, 'upgrade-work')
    fs.mkdirSync(appV1, { recursive: true })
    fs.mkdirSync(appV2, { recursive: true })
    const releaseDir = path.dirname(serverExe)
    const runtimeFiles = [
      path.basename(serverExe),
      ...fs.readdirSync(releaseDir).filter((f) => f.toLowerCase().endsWith('.dll'))
    ]
    for (const file of runtimeFiles) {
      fs.copyFileSync(path.join(releaseDir, file), path.join(appV1, file))
      fs.copyFileSync(path.join(releaseDir, file), path.join(appV2, file))
    }
    fs.writeFileSync(path.join(appV1, 'package.json'), JSON.stringify({ version: '0.1.0' }))
    fs.writeFileSync(path.join(appV2, 'package.json'), JSON.stringify({ version: '0.2.0' }))
    fs.writeFileSync(
      path.join(appV2, 'server-package.json'),
      JSON.stringify({
        format: 'twilight-server-package',
        version: 1,
        platform: 'win32',
        arch: 'x64',
        applicationVersion: '0.2.0',
        binary: 'twilight-server.exe'
      })
    )

    const upRes = runCli(
      ['upgrade', '--from', appV1, '--to', appV2, '--data', dataDir, '--work', workDir, '--apply'],
      { timeout: 60000 }
    ).json
    assert.equal(upRes.phase, 'active')
    const upSt = runCli(['upgrade-status', '--work', workDir]).json
    assert.equal(upSt.phase, 'active')

    const rbRes = runCli(['rollback', '--work', workDir, '--apply'], { timeout: 60000 }).json
    assert.equal(rbRes.phase, 'rolled-back')

    // Verify upgrade-unlock clears stale upgrade.lock + stale server.lock
    fs.writeFileSync(path.join(workDir, 'upgrade.lock'), JSON.stringify({ pid: 999999994 }))
    fs.writeFileSync(path.join(rbRes.target.data, 'server.lock'), JSON.stringify({ pid: 999999993 }))
    runCli(['upgrade-unlock', '--work', workDir])
    assert(!fs.existsSync(path.join(workDir, 'upgrade.lock')))
    assert(!fs.existsSync(path.join(rbRes.target.data, 'server.lock')))

    // Verify standalone unlock clears stale profile lock
    fs.writeFileSync(path.join(dataDir, 'server.lock'), JSON.stringify({ pid: 999999992 }))
    const unlocked = runCli(['unlock', '--data', dataDir]).json
    assert.equal(unlocked.unlocked, true)
    assert.equal(unlocked.stalePid, 999999992)
    record('upgrade-live-probe-rollback-unlock', {
      upgradedTo: upRes.target.applicationVersion,
      rollbackPhase: rbRes.phase
    })

    report.finishedAt = new Date().toISOString()
    report.passed = true
    fs.writeFileSync(path.join(out, 'report.json'), JSON.stringify(report, null, 2))
    console.log(`[m5d-smoke] ALL CHECKS PASSED -> ${path.join(out, 'report.json')}`)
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
  console.error('[m5d-smoke] FAILED:', err)
  process.exit(1)
})
