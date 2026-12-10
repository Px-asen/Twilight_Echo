import { spawnSync } from 'node:child_process'
import crypto from 'node:crypto'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import http from 'node:http'
import https from 'node:https'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import tls from 'node:tls'
import { killProcessTree } from '../../lib/gpui-driver.mjs'
import {
  createChromecastTlsServer,
  createDlnaServer,
  createFtpServer,
  createSshProbeServer,
  createWebDavServer,
  decodeCastMessage,
  encodeCastMessage,
  loopbackEnv
} from '../../lib/loopback.mjs'

const REMOTE_TEST_CJS = fileURLToPath(new URL('../../../../resources/remote/remote.test.cjs', import.meta.url))
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

function readZonesAudit(gpui) {
  const path = gpui.auditPath.replace(/\.json$/i, '.zones.json')
  if (!existsSync(path)) return null
  try {
    return JSON.parse(readFileSync(path, 'utf8'))
  } catch {
    return null
  }
}

function httpReq(port, method, path, { headers = {}, body = null } = {}) {
  return new Promise((resolve, reject) => {
    const payload =
      body === null ? null : Buffer.from(typeof body === 'string' ? body : JSON.stringify(body), 'utf8')
    const reqHeaders = { ...headers }
    if (payload !== null && !Object.keys(reqHeaders).some((k) => k.toLowerCase() === 'content-length')) {
      reqHeaders['Content-Length'] = String(payload.length)
    }
    const req = http.request(
      { hostname: '127.0.0.1', port, path, method, headers: reqHeaders },
      (res) => {
        const chunks = []
        res.on('data', (c) => chunks.push(c))
        res.on('end', () => {
          const buf = Buffer.concat(chunks)
          const text = buf.toString('utf8')
          let json = null
          try {
            json = JSON.parse(text)
          } catch {}
          resolve({ status: res.statusCode, headers: res.headers, buf, text, json })
        })
      }
    )
    req.on('error', reject)
    if (payload !== null) req.write(payload)
    req.end()
  })
}

function httpsReq(port, method, path, { headers = {}, body = null } = {}) {
  return new Promise((resolve, reject) => {
    const payload =
      body === null ? null : Buffer.from(typeof body === 'string' ? body : JSON.stringify(body), 'utf8')
    const reqHeaders = { ...headers }
    if (payload !== null && !Object.keys(reqHeaders).some((k) => k.toLowerCase() === 'content-length')) {
      reqHeaders['Content-Length'] = String(payload.length)
    }
    const req = https.request(
      { hostname: '127.0.0.1', port, path, method, headers: reqHeaders, rejectUnauthorized: false },
      (res) => {
        const chunks = []
        res.on('data', (c) => chunks.push(c))
        res.on('end', () => {
          const buf = Buffer.concat(chunks)
          const text = buf.toString('utf8')
          let json = null
          try {
            json = JSON.parse(text)
          } catch {}
          resolve({ status: res.statusCode, headers: res.headers, buf, text, json })
        })
      }
    )
    req.on('error', reject)
    if (payload !== null) req.write(payload)
    req.end()
  })
}

function readSseEvent(port, path, token, timeoutMs = 6000) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      req.destroy()
      reject(new Error(`Timed out waiting for SSE event on ${path}`))
    }, timeoutMs)

    const req = http.request(
      {
        hostname: '127.0.0.1',
        port,
        path,
        method: 'GET',
        headers: {
          Authorization: `Bearer ${token}`,
          Accept: 'text/event-stream'
        }
      },
      (res) => {
        let buf = ''
        res.on('data', (chunk) => {
          buf += chunk.toString('utf8')
          if (buf.includes('\n\n') || buf.includes('\r\n\r\n')) {
            clearTimeout(timer)
            req.destroy()
            resolve({
              status: res.statusCode,
              contentType: res.headers['content-type'] || '',
              raw: buf
            })
          }
        })
        res.on('error', (err) => {
          clearTimeout(timer)
          reject(err)
        })
      }
    )
    req.on('error', (err) => {
      clearTimeout(timer)
      reject(err)
    })
    req.end()
  })
}

async function startRemoteServer(ctx, withTrack = false) {
  const workDir = ctx.allocateDir('f19-server')
  const musicDir = join(workDir, 'music')
  if (withTrack) {
    ctx.fixtures.writeTaggedWavFixture(join(musicDir, 'Remote Beat.wav'), {
      title: 'Remote Beat',
      artist: 'Remote Artist',
      album: 'Remote Album',
      seconds: 3
    })
  }
  const dataDir = join(workDir, 'server-data')
  const server = await ctx.gpui.startServer({
    dataDir,
    libraryDirs: withTrack ? [musicDir] : []
  })
  const onRes = server.cli('remote-on')
  ctx.assert.equal(onRes.status, 0, `remote-on failed: ${onRes.stderr}`)
  const statusRes = server.cli('remote-status')
  ctx.assert.equal(statusRes.status, 0, `remote-status failed: ${statusRes.stderr}`)
  const st = statusRes.json
  ctx.assert.equal(st?.running, true)
  ctx.assert.ok(Number.isFinite(st?.port) && st.port > 0, 'Expected valid remote port')
  ctx.assert.ok(typeof st?.pin === 'string' && st.pin.length === 6, 'Expected 6-digit PIN')
  return { server, dataDir, port: st.port, pin: st.pin, status: st }
}

async function pairWithPin(ctx, port, pin) {
  const res = await httpReq(port, 'POST', '/api/pair', {
    headers: { 'Content-Type': 'application/json' },
    body: { pin }
  })
  ctx.assert.equal(res.status, 200, `PIN pair failed: ${res.text}`)
  ctx.assert.ok(typeof res.json?.token === 'string' && res.json.token.length >= 16, 'Expected bearer token')
  return res.json.token
}

async function openZonesPage(gpui) {
  const ui = gpui.readUi()
  if (ui?.tool === 'Zones' || ui?.page === 'zones') return
  await gpui.clickElement('tb-zones')
  await gpui.waitUntil(
    () => gpui.readUi()?.tool === 'Zones' || gpui.readUi()?.page === 'zones',
    'ZonesPage opened'
  )
  await gpui.waitForElement('zone-compose', 15000)
}

async function openNetworkPage(gpui) {
  const ui = gpui.readUi()
  if (ui?.page === 'network') return
  if (!ui?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'SideMenu opened')
  }
  if (!gpui.readUi()?.elements?.['nav-child-network']) {
    await gpui.clickElement('nav-group-streaming')
    await gpui.waitForElement('nav-child-network', 10000)
  }
  await gpui.clickElement('nav-child-network')
  await gpui.waitUntil(() => gpui.readUi()?.page === 'network', 'NetworkPage opened')
  if (gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
  }
}

async function clearAndType(gpui, elementId, value) {
  await gpui.waitForElement(elementId, 10000)
  await gpui.clickElement(elementId)
  await gpui.hotkey('Ctrl+A', { foreground: false }).catch(() => {})
  for (let i = 0; i < 32; i += 1) await gpui.pressKey('backspace')
  await gpui.typeText(String(value))
}

async function fillAndSaveNetworkProfile(gpui, { protoIndex, name, host, port, rootPath = '/', authIndex = 0, username = '', password = '' }) {
  const addBtn = gpui.readUi()?.elements?.['net-top-add'] ? 'net-top-add' : 'net-empty-add'
  await gpui.waitForElement(addBtn, 10000)
  await gpui.clickElement(addBtn)
  await gpui.waitForElement(`net-proto-${protoIndex}`, 10000)
  await gpui.clickElement(`net-proto-${protoIndex}`)

  await clearAndType(gpui, 'net-in-name', name)
  await clearAndType(gpui, 'net-in-host', host)
  if (port != null) {
    await clearAndType(gpui, 'net-in-port', String(port))
  }
  if (rootPath) {
    await clearAndType(gpui, 'net-in-root', rootPath)
  }
  await gpui.waitForElement(`net-auth-${authIndex}`, 10000)
  await gpui.clickElement(`net-auth-${authIndex}`)
  if (authIndex > 0 && username) {
    await clearAndType(gpui, 'net-in-user', username)
  }
  if (authIndex === 1 && password) {
    await clearAndType(gpui, 'net-in-pass', password)
  }
  await gpui.waitForElement('net-save', 10000)
  await gpui.clickElement('net-save')
}

async function exerciseChromecastTlsHandshake(port) {
  return new Promise((resolve, reject) => {
    const sock = tls.connect({ host: '127.0.0.1', port, rejectUnauthorized: false }, () => {
      const sendMsg = (msg) => {
        const body = encodeCastMessage(msg)
        const frame = Buffer.alloc(4 + body.length)
        frame.writeUInt32BE(body.length, 0)
        body.copy(frame, 4)
        sock.write(frame)
      }
      sendMsg({
        sourceId: 'sender-0',
        destinationId: 'receiver-0',
        namespace: 'urn:x-cast:com.google.cast.receiver',
        payloadUtf8: JSON.stringify({ type: 'LAUNCH', requestId: 1, appId: 'CC1AD845' })
      })
      sendMsg({
        sourceId: 'sender-0',
        destinationId: 'receiver-0',
        namespace: 'urn:x-cast:com.google.cast.tp.heartbeat',
        payloadUtf8: JSON.stringify({ type: 'PING' })
      })
    })
    let rx = Buffer.alloc(0)
    const responses = []
    sock.on('data', (chunk) => {
      rx = Buffer.concat([rx, chunk])
      while (rx.length >= 4) {
        const len = rx.readUInt32BE(0)
        if (rx.length < 4 + len) break
        const decoded = decodeCastMessage(rx.subarray(4, 4 + len))
        rx = rx.subarray(4 + len)
        responses.push({ ...decoded, payload: JSON.parse(decoded.payloadUtf8 || '{}') })
      }
      if (responses.some((r) => r.payload?.type === 'RECEIVER_STATUS') && responses.some((r) => r.payload?.type === 'PONG')) {
        sock.end()
        resolve(responses)
      }
    })
    sock.on('error', reject)
  })
}

export function registerTests(suite) {
  suite.test({
    id: 'F19-T1-01',
    feature: 'F19',
    tier: 1,
    targets: ['server'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['server', 'cli', 'lifecycle', 'backup', 'service-plan'],
    title: 'twilight-server init -> start -> health -> status -> backup -> restore -> stop -> service-plan SCM plan',
    timeoutMs: 60000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f19-t1-01')
      const dataDir = join(workDir, 'server-data')
      const musicDir = join(workDir, 'music')
      mkdirSync(musicDir, { recursive: true })

      const server = await ctx.gpui.startServer({ dataDir, libraryDirs: [musicDir], timeoutMs: 25000 })
      const descriptor = JSON.parse(readFileSync(join(dataDir, 'server.json'), 'utf8'))
      ctx.assert.equal(descriptor.version, 1)
      ctx.assert.ok(descriptor.id)
      ctx.assert.equal(server.status.phase, 'ready')
      ctx.assert.ok(existsSync(join(dataDir, 'server.lock')))

      const health = server.health()
      ctx.assert.equal(health.status, 0)
      ctx.assert.equal(health.json?.ready, true)

      const status = server.cli('status')
      ctx.assert.equal(status.status, 0)
      ctx.assert.equal(status.json?.phase, 'ready')

      await server.stop()
      ctx.assert.ok(!existsSync(join(dataDir, 'server.lock')), 'server.lock must be removed after stop')
      ctx.assert.ok(!existsSync(join(dataDir, 'server-run.json')), 'server-run.json must be removed after stop')

      const snapDir = join(workDir, 'snap')
      const bkpRes = ctx.gpui.runServerCli(['backup', '--data', dataDir, '--to', snapDir])
      ctx.assert.equal(bkpRes.status, 0, `backup failed: ${bkpRes.stderr}`)
      ctx.assert.equal(bkpRes.json?.format, 'twilight-server-snapshot')

      const restoredDir = join(workDir, 'srv-restored')
      const rstRes = ctx.gpui.runServerCli(['restore', '--from', snapDir, '--to', restoredDir])
      ctx.assert.equal(rstRes.status, 0, `restore failed: ${rstRes.stderr}`)
      ctx.assert.ok(existsSync(join(restoredDir, 'server.json')))

      const planRes = ctx.gpui.runServerCli([
        'service-plan',
        '--data',
        restoredDir,
        '--action',
        'plan',
        '--grant-profile-access'
      ])
      ctx.assert.equal(planRes.status, 0, `service-plan failed: ${planRes.stderr}`)
      ctx.assert.ok(
        planRes.json && JSON.stringify(planRes.json).includes('LocalService'),
        `Expected Windows SCM service plan with LocalService ACL grant, got: ${planRes.stdout}`
      )
    }
  })

  suite.test({
    id: 'F19-T1-02',
    feature: 'F19',
    tier: 1,
    targets: ['gpui', 'server'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['remote', 'pairing', 'protocolVersion', 'tls', 'approval-v2'],
    title: 'LAN Remote /api/status advertises protocolVersion=1 & zones===true/capabilities and pairs via 6-digit PIN + TLS approval-v2',
    timeoutMs: 90000,
    async run(ctx) {
      const { server, port, pin } = await startRemoteServer(ctx, true)

      const statusRes = await httpReq(port, 'GET', '/api/status')
      ctx.assert.equal(statusRes.status, 200)
      ctx.assert.equal(statusRes.json?.requiresPairing, true)
      ctx.assert.equal(statusRes.json?.protocolVersion, 1, 'Expected protocolVersion === 1 in /api/status')
      ctx.assert.deepStrictEqual(statusRes.json?.protocolVersions, { min: 1, max: 1 })
      ctx.assert.equal(statusRes.json?.coreBridgeVersion, 1)
      ctx.assert.strictEqual(statusRes.json?.zones, true, 'Expected zones === true boolean in /api/status')
      ctx.assert.ok(statusRes.json?.capabilities, 'Expected capabilities object in /api/status')

      const indexRes = await httpReq(port, 'GET', '/')
      ctx.assert.equal(indexRes.status, 200)
      ctx.assert.includes(indexRes.text.toLowerCase(), '<html')
      ctx.assert.equal((await httpReq(port, 'GET', '/remote.css')).status, 200)
      ctx.assert.equal((await httpReq(port, 'GET', '/remote.js')).status, 200)

      const pinToken = await pairWithPin(ctx, port, pin)
      ctx.assert.equal(
        (await httpReq(port, 'GET', '/api/state', { headers: { Authorization: `Bearer ${pinToken}` } })).status,
        200
      )

      // Raw TLS + approval-v2 flow
      await new Promise((resolve, reject) => {
        const sock = tls.connect({ host: '127.0.0.1', port, rejectUnauthorized: false }, () => {
          const cert = sock.getPeerCertificate()
          sock.end()
          if (!cert?.fingerprint256) reject(new Error('Expected TLS cert'))
          else resolve()
        })
        sock.on('error', reject)
      })

      const nonce = crypto.randomBytes(24).toString('base64url')
      const commitment = crypto.createHash('sha256').update(nonce).digest('base64url')
      const reqRes = await httpsReq(port, 'POST', '/api/pair/requests', {
        headers: { 'Content-Type': 'application/json' },
        body: { deviceName: 'E2E Approval-v2 Phone', commitment }
      })
      ctx.assert.equal(reqRes.status, 202)
      const { requestId, claimSecret } = reqRes.json
      const revealRes = await httpsReq(port, 'POST', '/api/pair/reveal', {
        headers: { 'Content-Type': 'application/json' },
        body: { requestId, claimSecret, nonce }
      })
      ctx.assert.equal(revealRes.status, 200)
      const pending = server.cli('remote-status').json?.pairingRequests?.find((r) => r.id === requestId)
      ctx.assert.ok(pending?.verificationCode)
      ctx.assert.equal(server.cli('allow-pairing', ['--id', requestId, '--code', pending.verificationCode]).status, 0)

      const claimRes = await httpsReq(port, 'POST', '/api/pair/claim', {
        headers: { 'Content-Type': 'application/json' },
        body: { requestId, claimSecret }
      })
      ctx.assert.equal(claimRes.status, 200)
      ctx.assert.equal(claimRes.json?.state, 'approved')
      ctx.assert.ok(typeof claimRes.json?.token === 'string' && claimRes.json.token.length >= 16)
    }
  })

  suite.test({
    id: 'F19-T1-03',
    feature: 'F19',
    tier: 1,
    targets: ['server', 'gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['remote', 'core-rpc', 'browse-queue', 'http-206', 'sse', 'strict'],
    title: 'Strict POST /api/core/rpc + GET /api/browse?view=queue + media.resolve -> HTTP 206 and SSE core_state',
    timeoutMs: 90000,
    async run(ctx) {
      const { port, pin } = await startRemoteServer(ctx, true)
      const token = await pairWithPin(ctx, port, pin)
      const auth = { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' }

      const browseRes = await httpReq(port, 'GET', '/api/browse?view=library&offset=0&limit=20', {
        headers: { Authorization: `Bearer ${token}` }
      })
      ctx.assert.equal(browseRes.status, 200)
      const tracks = browseRes.json?.items || browseRes.json?.tracks || []
      ctx.assert.ok(tracks.length >= 1, 'Expected at least 1 scanned track in /api/browse')
      const trackId = tracks[0].id

      const queueBrowseRes = await httpReq(port, 'GET', '/api/browse?view=queue&offset=0&limit=50', {
        headers: { Authorization: `Bearer ${token}` }
      })
      ctx.assert.equal(queueBrowseRes.status, 200)
      ctx.assert.ok(Array.isArray(queueBrowseRes.json?.items), 'Expected items array in /api/browse?view=queue')
      ctx.assert.equal(typeof queueBrowseRes.json?.total, 'number')
      ctx.assert.equal(typeof queueBrowseRes.json?.revision, 'number')

      const rpcQueueRes = await httpReq(port, 'POST', '/api/core/rpc', {
        headers: auth,
        body: { protocolVersion: 1, requestId: 'e2e-rpc-q', name: 'queue.page', payload: { offset: 0, limit: 50 } }
      })
      ctx.assert.equal(
        rpcQueueRes.status,
        200,
        `Strict POST /api/core/rpc queue.page must return HTTP 200, got ${rpcQueueRes.status}: ${rpcQueueRes.text}`
      )
      ctx.assert.equal(rpcQueueRes.json?.ok, true)

      const resolveRes = await httpReq(port, 'POST', '/api/core/rpc', {
        headers: auth,
        body: { protocolVersion: 1, requestId: 'e2e-rpc-media', name: 'media.resolve', payload: { trackId } }
      })
      ctx.assert.equal(resolveRes.status, 200, `media.resolve failed: ${resolveRes.text}`)
      const mediaPath = resolveRes.json?.result?.url || resolveRes.json?.data?.url
      ctx.assert.ok(
        typeof mediaPath === 'string' && mediaPath.includes('/media/'),
        `Expected /media/{token} URL, got ${JSON.stringify(resolveRes.json)}`
      )

      const pathname = mediaPath.startsWith('http') ? new URL(mediaPath).pathname : mediaPath
      const rangeRes = await httpReq(port, 'GET', pathname, {
        headers: { Authorization: `Bearer ${token}`, Range: 'bytes=0-63' }
      })
      ctx.assert.equal(rangeRes.status, 206, `Expected HTTP 206 Partial Content on /media/{token}, got ${rangeRes.status}`)
      ctx.assert.equal(rangeRes.buf.length, 64)
      ctx.assert.match(String(rangeRes.headers['content-range'] || ''), /^bytes 0-63\/\d+/)

      const sse = await readSseEvent(port, '/api/events', token)
      ctx.assert.equal(sse.status, 200)
      ctx.assert.includes(sse.contentType, 'text/event-stream')
      ctx.assert.includes(sse.raw, 'event: state')
    }
  })

  suite.test({
    id: 'F19-T1-04',
    feature: 'F19',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['zones', 'sync-group', 'automix', 'nas', 'webdav', 'ftp', 'dlna', 'chromecast'],
    title: 'Wire loopback WebDAV/FTP/DLNA/Chromecast-TLS and exercise ZonesPage SyncGroupAutoMix + dissolve cleanly',
    timeoutMs: 120000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f19-t1-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'ZoneSeed.wav'), {
        title: 'Zone Seed Track',
        artist: 'Zone Artist',
        album: 'Zone Album',
        seconds: 4
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const dav = await createWebDavServer(ctx, { username: 'dav', password: 'pw' })
      const ftp = await createFtpServer(ctx, { username: 'ftpuser', password: 'ftppass' })
      const dlna = await createDlnaServer(ctx)
      const cast = await createChromecastTlsServer(ctx)

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: loopbackEnv()
      })

      // 1. Seed active local zone queue by playing a track
      await gpui.waitUntil(() => (gpui.readUi()?.libraryCount ?? 0) >= 1, 'library track scanned', 30000)
      await gpui.clickElement('tb-menu')
      await gpui.clickElement('nav-group-local-library')
      await gpui.clickElement('nav-child-allSongs')
      await gpui.waitUntil(() => gpui.readUi()?.page === 'allSongs', 'allSongs opened')
      if (gpui.readUi()?.menuOpen) await gpui.clickElement('tb-menu')
      await gpui.waitForElement('sl-row-0', 10000)
      await gpui.clickElement('sl-row-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Local zone playing', 15000)

      // 2. Test NetworkPage loopback WebDAV, FTP, and DLNA profiles
      await openNetworkPage(gpui)
      await fillAndSaveNetworkProfile(gpui, {
        protoIndex: 0,
        name: 'Loopback WebDAV',
        host: '127.0.0.1',
        port: dav.port,
        rootPath: '/Music',
        authIndex: 1,
        username: 'dav',
        password: 'pw'
      })
      await gpui.waitForElement('net-test-0', 10000)
      await gpui.clickElement('net-test-0')
      await gpui.waitUntil(
        () => dav.requests.some((r) => r.method === 'PROPFIND' || r.method === 'OPTIONS'),
        'WebDAV loopback hit',
        15000
      )
      await gpui.waitForElement('net-browse-0', 10000)
      await gpui.clickElement('net-browse-0')
      await gpui.waitUntil(() => dav.requests.filter((r) => r.method === 'PROPFIND').length >= 1, 'WebDAV browsed', 10000)
      await gpui.waitForElement('net-leave-browse', 10000)
      await gpui.clickElement('net-leave-browse')
      await gpui.waitForElement('net-del-0', 10000)
      await gpui.clickElement('net-del-0')
      await gpui.waitForElement('net-confirm-commit', 10000)
      await gpui.clickElement('net-confirm-commit')

      await fillAndSaveNetworkProfile(gpui, {
        protoIndex: 1,
        name: 'Loopback FTP',
        host: '127.0.0.1',
        port: ftp.port,
        rootPath: '/',
        authIndex: 1,
        username: 'ftpuser',
        password: 'ftppass'
      })
      await gpui.waitForElement('net-test-0', 10000)
      await gpui.clickElement('net-test-0')
      await gpui.waitUntil(() => ftp.commands.some((c) => c.cmd === 'USER'), 'FTP loopback hit', 15000)
      await gpui.clickElement('net-del-0')
      await gpui.waitForElement('net-confirm-commit', 10000)
      await gpui.clickElement('net-confirm-commit')

      await fillAndSaveNetworkProfile(gpui, {
        protoIndex: 6,
        name: 'Loopback DLNA',
        host: dlna.deviceUrl,
        port: dlna.port,
        rootPath: '/',
        authIndex: 0
      })
      await gpui.waitForElement('net-test-0', 10000)
      await gpui.clickElement('net-test-0')
      await gpui.waitUntil(
        () => dlna.requests.some((r) => r.pathname === '/device.xml' || r.pathname === '/ctl/ContentDir'),
        'DLNA loopback hit',
        15000
      )

      // 3. Exercise ZonesPage: Bridge host, Create zone, Compose SyncGroup, AutoMix Natural, Dissolve, Cast Scan
      await openZonesPage(gpui)
      await gpui.waitForElement('zone-host-switch', 10000)
      await gpui.clickElement('zone-host-switch')
      await gpui.waitForElement('br-inv-rev', 15000)
      ctx.assert.equal(readZonesAudit(gpui)?.bridgeHost?.hosting, true)

      await gpui.waitForElement('zone-create-white', 10000)
      await gpui.clickElement('zone-create-white')
      await clearAndType(gpui, 'zone-dlg-create-name', 'Living Room Zone')
      await gpui.clickElement('zone-dlg-submit')
      await gpui.waitUntil(
        () => (readZonesAudit(gpui)?.zones || []).length >= 2,
        'Second zone created in audit.zones.json',
        15000
      )

      await gpui.waitForElement('zone-compose', 10000)
      await gpui.clickElement('zone-compose')
      await gpui.waitForElement('zone-dlg-comp-member-0', 10000)
      await gpui.clickElement('zone-dlg-comp-member-0')
      await gpui.waitForElement('zone-dlg-comp-member-1', 10000)
      await gpui.clickElement('zone-dlg-comp-member-1')
      await clearAndType(gpui, 'zone-dlg-comp-name', 'Living Room Sync')
      await gpui.clickElement('zone-dlg-submit')

      await gpui.waitForElement('grp-automix-natural', 15000)
      await gpui.clickElement('grp-automix-natural')
      await gpui.waitUntil(() => {
        const gd = Object.values(readZonesAudit(gpui)?.groupDetails || {})[0]
        return gd?.automixMode === 'natural'
      }, 'SyncGroupAutoMix switched to natural', 10000)

      await gpui.waitForElement('zone-dissolve-open-btn', 10000)
      await gpui.clickElement('zone-dissolve-open-btn')
      await gpui.waitForElement('zone-dlg-submit', 10000)
      await gpui.clickElement('zone-dlg-submit')
      await gpui.waitUntil(
        () => (readZonesAudit(gpui)?.syncGroups || []).length === 0 && !gpui.readUi()?.elements?.['zone-dissolve-open-btn'],
        'SyncGroup dissolved cleanly',
        15000
      )

      await gpui.waitForElement('zone-cast-scan', 10000)
      await gpui.clickElement('zone-cast-scan')

      const castReplies = await exerciseChromecastTlsHandshake(cast.port)
      ctx.assert.ok(castReplies.some((r) => r.payload?.type === 'RECEIVER_STATUS'))
      ctx.assert.ok(castReplies.some((r) => r.payload?.type === 'PONG'))
    }
  })

  suite.test({
    id: 'F19-T1-05',
    feature: 'F19',
    tier: 1,
    targets: ['server'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['server', 'upgrade', 'rollback', 'cli'],
    title: 'twilight-server upgrade -> upgrade-status -> rollback transactional receipt lifecycle in isolated --work dir',
    timeoutMs: 60000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f19-t1-05')
      const dataDir = join(workDir, 'srv-data')
      const server = await ctx.gpui.startServer({ dataDir })
      await server.stop()

      const appFrom = join(workDir, 'app-v1')
      const appTo = join(workDir, 'app-v2')
      const upgradeWork = join(workDir, 'upgrade-work')
      mkdirSync(appFrom, { recursive: true })
      mkdirSync(appTo, { recursive: true })
      writeFileSync(join(appFrom, 'version.txt'), '1.0.0', 'utf8')
      writeFileSync(join(appTo, 'version.txt'), '2.0.0', 'utf8')

      const upgPrev = ctx.gpui.runServerCli([
        'upgrade', '--from', appFrom, '--to', appTo, '--data', dataDir, '--work', upgradeWork
      ])
      ctx.assert.equal(upgPrev.status, 0, `upgrade preview failed: ${upgPrev.stderr}`)
      ctx.assert.equal(upgPrev.json?.phase, 'prepared')

      const upgApply = ctx.gpui.runServerCli([
        'upgrade', '--from', appFrom, '--to', appTo, '--data', dataDir, '--work', upgradeWork, '--apply'
      ])
      ctx.assert.equal(upgApply.status, 0, `upgrade --apply failed: ${upgApply.stderr}`)
      ctx.assert.equal(upgApply.json?.phase, 'active')

      const upgStatus = ctx.gpui.runServerCli(['upgrade-status', '--work', upgradeWork])
      ctx.assert.equal(upgStatus.status, 0)
      ctx.assert.equal(upgStatus.json?.format, 'twilight-server-upgrade')
      ctx.assert.equal(upgStatus.json?.phase, 'active')

      const rbApply = ctx.gpui.runServerCli(['rollback', '--work', upgradeWork, '--apply'])
      ctx.assert.equal(rbApply.status, 0, `rollback --apply failed: ${rbApply.stderr}`)
    }
  })

  suite.test({
    id: 'F19-T2-01',
    feature: 'F19',
    tier: 2,
    targets: ['server'],
    gate: 'RUNNABLE_NOW (Reference/SelfCheck)',
    tags: ['remote', 'reference-suite', 'security', 'pin', 'rate-limit'],
    title: 'Run the bundled remote client tests and check the server PIN rate limit',
    timeoutMs: 60000,
    async run(ctx) {
      ctx.assert.ok(existsSync(REMOTE_TEST_CJS), `Missing unmodified remote reference test: ${REMOTE_TEST_CJS}`)
      const refRun = spawnSync(process.execPath, ['--test', REMOTE_TEST_CJS], {
        encoding: 'utf8',
        windowsHide: true,
        timeout: 30000
      })
      ctx.assert.equal(
        refRun.status,
        0,
        `Unmodified remote.test.cjs failed (exit ${refRun.status}):\n${refRun.stdout}\n${refRun.stderr}`
      )

      const { port, pin } = await startRemoteServer(ctx)
      const unauth = await httpReq(port, 'GET', '/api/state')
      ctx.assert.equal(unauth.status, 401)

      const wrongPin = pin === '000000' ? '111111' : '000000'
      let locked = false
      for (let i = 0; i < 12; i += 1) {
        const res = await httpReq(port, 'POST', '/api/pair', {
          headers: { 'Content-Type': 'application/json' },
          body: { pin: wrongPin }
        })
        ctx.assert.ok([401, 429].includes(res.status))
        if (res.status === 429 || /too_many/i.test(String(res.json?.error || ''))) {
          locked = true
          break
        }
      }
      ctx.assert.ok(locked, 'Expected rate-limit lockout after repeated wrong PIN attempts')
    }
  })

  suite.test({
    id: 'F19-T2-02',
    feature: 'F19',
    tier: 2,
    targets: ['server', 'gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['remote', 'core-rpc', 'protocolVersion', 'sync-group', 'arm-nack', 'negative'],
    title: 'Core RPC unsupported protocolVersion/limit returns error and SyncGroup with unready peer refuses/aborts arm without stuck Playing state',
    timeoutMs: 90000,
    async run(ctx) {
      const { port, pin } = await startRemoteServer(ctx, true)
      const token = await pairWithPin(ctx, port, pin)
      const headers = { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' }

      const badProto = await httpReq(port, 'POST', '/api/core/rpc', {
        headers,
        body: { protocolVersion: 99, requestId: 'bad-proto-99', name: 'queue.page', payload: { offset: 0, limit: 10 } }
      })
      ctx.assert.ok(
        badProto.status >= 400 &&
          (badProto.json?.code === 'UNSUPPORTED_PROTOCOL' || badProto.json?.error === 'UNSUPPORTED_PROTOCOL'),
        `Expected UNSUPPORTED_PROTOCOL error for protocolVersion=99, got ${badProto.status}: ${badProto.text}`
      )

      const hugeLimit = await httpReq(port, 'POST', '/api/core/rpc', {
        headers,
        body: { protocolVersion: 1, requestId: 'huge-limit', name: 'queue.page', payload: { offset: 0, limit: 500 } }
      })
      ctx.assert.ok(hugeLimit.status >= 400, `Expected rejection for queue.page limit=500 (>200), got ${hugeLimit.status}`)

      // Verify SyncGroup with an unready/offline member cannot enter Playing state (arm NACK / abort)
      const workDir = ctx.allocateDir('f19-t2-02-sync')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'NackSeed.wav'), {
        title: 'Nack Seed',
        artist: 'Sync Artist',
        seconds: 3
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui.waitUntil(() => (gpui.readUi()?.libraryCount ?? 0) >= 1, 'track scanned', 30000)
      await gpui.clickElement('tb-menu')
      await gpui.clickElement('nav-group-local-library')
      await gpui.clickElement('nav-child-allSongs')
      await gpui.waitUntil(() => gpui.readUi()?.page === 'allSongs', 'allSongs opened')
      if (gpui.readUi()?.menuOpen) await gpui.clickElement('tb-menu')
      await gpui.waitForElement('sl-row-0', 10000)
      await gpui.clickElement('sl-row-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'local track loaded', 15000)

      await openZonesPage(gpui)
      await gpui.clickElement('zone-create-white')
      await clearAndType(gpui, 'zone-dlg-create-name', 'Unready Peer')
      await gpui.clickElement('zone-dlg-submit')
      await gpui.waitUntil(() => (readZonesAudit(gpui)?.zones || []).length >= 2, 'unready peer zone created')

      await gpui.clickElement('zone-compose')
      await gpui.waitForElement('zone-dlg-comp-member-0', 10000)
      await gpui.clickElement('zone-dlg-comp-member-0')
      await gpui.clickElement('zone-dlg-comp-member-1')
      await clearAndType(gpui, 'zone-dlg-comp-name', 'Nack Guard Group')
      await gpui.clickElement('zone-dlg-submit')
      await gpui.waitForElement('grp-pp-0', 15000)
      await gpui.clickElement('grp-pp-0')
      await sleep(500)

      const zonesAudit = readZonesAudit(gpui)
      const grp = (zonesAudit?.syncGroups || [])[0]
      ctx.assert.ok(grp, 'Expected composed SyncGroup in audit.zones.json')
      ctx.assert.equal(grp.playing, false, 'SyncGroup with unready peer must not enter Playing state')
      ctx.assert.notEqual(grp.phase, 'playing')
    }
  })

  suite.test({
    id: 'F19-T2-03',
    feature: 'F19',
    tier: 2,
    targets: ['server', 'gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['remote', 'queue-revision', 'conflict', '409'],
    title: 'Stale queueRevision on /api/command or /api/core/rpc returns HTTP 409 queue_changed without replaying stale mutation',
    timeoutMs: 60000,
    async run(ctx) {
      const { port, pin } = await startRemoteServer(ctx, true)
      const token = await pairWithPin(ctx, port, pin)
      const headers = { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' }

      const staleCmd = await httpReq(port, 'POST', '/api/command', {
        headers,
        body: { action: 'removeQueue', index: 0, queueRevision: 999999 }
      })
      ctx.assert.equal(
        staleCmd.status,
        409,
        `Expected HTTP 409 queue_changed for stale queueRevision, got ${staleCmd.status}: ${staleCmd.text}`
      )
      ctx.assert.equal(staleCmd.json?.error, 'queue_changed')

      const staleRpc = await httpReq(port, 'POST', '/api/core/rpc', {
        headers,
        body: {
          protocolVersion: 1,
          requestId: 'stale-rev-rpc',
          name: 'queue.remove',
          payload: { index: 0, queueRevision: 999999 }
        }
      })
      ctx.assert.equal(staleRpc.status, 409, `Expected HTTP 409 on stale queue.remove RPC, got ${staleRpc.status}`)
      ctx.assert.equal(staleRpc.json?.error, 'queue_changed')
    }
  })

  suite.test({
    id: 'F19-T2-04',
    feature: 'F19',
    tier: 2,
    targets: ['server', 'gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['remote', 'security', 'media-token', 'sftp', 'known-hosts', 'ftps'],
    title: 'Invalid /media/{token}, remote-off mediaOnly, SFTP known_hosts mismatch, and untrusted FTPS cert fail closed',
    timeoutMs: 90000,
    async run(ctx) {
      const { server, port } = await startRemoteServer(ctx)

      const badMedia = await httpReq(port, 'GET', '/media/nonexistent-token')
      ctx.assert.equal(badMedia.status, 404)
      ctx.assert.equal(badMedia.json?.error, 'media_token_invalid')

      const travMedia = await httpReq(port, 'GET', '/media/..%2F..%2Fsettings.json')
      ctx.assert.ok([400, 403, 404].includes(travMedia.status))

      const offRes = server.cli('remote-off')
      ctx.assert.equal(offRes.status, 0)
      const st = await httpReq(port, 'GET', '/api/status')
      ctx.assert.equal(st.status, 404)
      ctx.assert.equal(st.json?.error, 'media_only')

      // SFTP unknown/mismatched known_hosts & FTPS self-signed cert fail closed before credentials
      const workDir = ctx.allocateDir('f19-t2-04-nas')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { softwareVolume: 0 })

      const fakeHome = join(workDir, 'fake-home')
      mkdirSync(join(fakeHome, '.ssh'), { recursive: true })
      writeFileSync(
        join(fakeHome, '.ssh', 'known_hosts'),
        '127.0.0.1 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMismatchedKnownHostsFixtureKey000000000000\n',
        'utf8'
      )

      const ssh = await createSshProbeServer(ctx)
      const ftps = await createFtpServer(ctx, { tls: true, username: 'ftpsuser', password: 'secret-ftps-password' })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: loopbackEnv({ USERPROFILE: fakeHome, HOME: fakeHome })
      })

      await openNetworkPage(gpui)
      await fillAndSaveNetworkProfile(gpui, {
        protoIndex: 3,
        name: 'Loopback SFTP',
        host: '127.0.0.1',
        port: ssh.port,
        rootPath: '/',
        authIndex: 1,
        username: 'sftpuser',
        password: 'never-sent-password'
      })
      await gpui.waitForElement('net-test-0', 10000)
      await gpui.clickElement('net-test-0')
      await gpui.waitUntil(() => Boolean(gpui.readUi()?.network?.error), 'SFTP rejected before auth', 15000)
      ctx.assert.ok(ssh.connections.length >= 1, 'Expected SFTP handshake probe connection')

      await gpui.clickElement('net-del-0')
      await gpui.waitForElement('net-confirm-commit', 10000)
      await gpui.clickElement('net-confirm-commit')

      await fillAndSaveNetworkProfile(gpui, {
        protoIndex: 2,
        name: 'Loopback FTPS Untrusted',
        host: '127.0.0.1',
        port: ftps.port,
        rootPath: '/',
        authIndex: 1,
        username: 'ftpsuser',
        password: 'secret-ftps-password'
      })
      await gpui.waitForElement('net-test-0', 10000)
      await gpui.clickElement('net-test-0')
      await gpui.waitUntil(() => Boolean(gpui.readUi()?.network?.error), 'Untrusted FTPS cert rejected', 15000)
      ctx.assert.equal(
        ftps.commands.some((c) => c.cmd === 'PASS'),
        false,
        'Untrusted self-signed FTPS server must reject TLS before sending PASS credentials'
      )
    }
  })

  suite.test({
    id: 'F19-T2-05',
    feature: 'F19',
    tier: 2,
    targets: ['server'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['server', 'lock', 'unlock', 'negative'],
    title: 'Double-starting on locked --data fails; unlock refuses live PID and cleans stale lock after abnormal exit',
    timeoutMs: 60000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f19-t2-05')
      const dataDir = join(workDir, 'srv-lock')
      const server = await ctx.gpui.startServer({ dataDir })

      const second = ctx.gpui.runServerCli(['start', '--data', dataDir])
      ctx.assert.notEqual(second.status, 0)
      ctx.assert.match(second.stderr, /locked/i)

      const liveUnlock = server.cli('unlock')
      ctx.assert.notEqual(liveUnlock.status, 0)
      ctx.assert.match(liveUnlock.stderr, /alive/i)

      const deadPid = server.pid
      killProcessTree(deadPid)
      await sleep(300)
      ctx.assert.ok(existsSync(join(dataDir, 'server.lock')))

      const unlockRes = ctx.gpui.runServerCli(['unlock', '--data', dataDir])
      ctx.assert.equal(unlockRes.status, 0)
      ctx.assert.equal(unlockRes.json?.unlocked, true)
      ctx.assert.equal(unlockRes.json?.stalePid, deadPid)
      ctx.assert.ok(!existsSync(join(dataDir, 'server.lock')))
    }
  })
}
