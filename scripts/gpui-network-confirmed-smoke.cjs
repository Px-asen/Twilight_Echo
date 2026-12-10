'use strict'
// Exercise only our own HWND and profile. The local WebDAV fixture counts actual PROPFINDs.
const fs = require('node:fs'),
  path = require('node:path'),
  http = require('node:http'),
  assert = require('node:assert/strict')
const { spawn, execFileSync } = require('node:child_process'),
  { once } = require('node:events')
const root = path.resolve(__dirname, '..')
const out = path.resolve(
  process.argv[2] ?? path.join(root, '.cache/network-confirmed', String(Date.now()))
)
assert(!fs.existsSync(out), 'use a fresh output directory')
const profile = path.join(out, 'profile'),
  data = path.join(profile, 'data'),
  audit = path.join(profile, 'audit.json')
fs.mkdirSync(data, { recursive: true })
const settingsPath = path.join(data, 'settings.json')
const seed = (remotePort) =>
  fs.writeFileSync(
    settingsPath,
    JSON.stringify({
      language: 'zh-CN',
      theme: 'dark',
      watchLibrary: false,
      libraryFolders: [],
      onboardingCompleted: true,
      closeWindowBehavior: 'quit',
      remoteControlEnabled: false,
      remoteControlNativeOptIn: false,
      remoteControlPort: remotePort,
      smtcEnabled: false,
      launchAtLogin: false,
      navigationPages: { version: 1, order: ['local-home', 'search', 'network'], hidden: [] }
    })
  )
const exe =
  process.env.TWILIGHT_GPUI_EXECUTABLE || path.join(root, 'target/release/twilight-echo-gpui.exe')
const helper = path.join(root, 'target/debug/examples/capture_client.exe')
const env = {
  ...process.env,
  TWILIGHT_GPUI_PROFILE: profile,
  TWILIGHT_GPUI_TEST_LOOPBACK: '1',
  TWILIGHT_GPUI_AUDIT_STATE: audit,
  TWILIGHT_CAPTURE_KEEP_POINTER: '1'
}
const call = (...args) =>
  execFileSync(helper, args.map(String), {
    encoding: 'utf8',
    windowsHide: true,
    env,
    timeout: 15000
  })
let child,
  win,
  last,
  up = false,
  probes = 0
const fixture = http.createServer((req, res) => {
  if (req.method !== 'PROPFIND') {
    res.writeHead(405).end()
    return
  }
  probes++
  req.resume()
  if (!up) {
    res.writeHead(503).end('offline')
    return
  }
  res
    .writeHead(207, { 'Content-Type': 'application/xml' })
    .end(
      '<D:multistatus xmlns:D="DAV:"><D:response><D:href>/</D:href><D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop></D:propstat></D:response></D:multistatus>'
    )
})
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
// The socket belongs to this test only. An attempted start must leave its existing owner intact.
const reservation = http.createServer((_req, res) =>
  res.writeHead(418, { Connection: 'close' }).end()
)
const listen = async (server) => {
  server.listen(0, '127.0.0.1')
  await once(server, 'listening')
  return server.address().port
}
const release = (server) =>
  new Promise((resolve, reject) => server.close((e) => (e ? reject(e) : resolve())))
function readPolicy() {
  const s = JSON.parse(fs.readFileSync(settingsPath, 'utf8'))
  return {
    enabled: s.remoteControlEnabled,
    nativeOptIn: s.remoteControlNativeOptIn,
    port: s.remoteControlPort
  }
}
function requestState(port) {
  return new Promise((resolve, reject) => {
    const req = http.get(
      { hostname: '127.0.0.1', port, path: '/api/state', agent: false },
      (res) => {
        res.resume()
        res.once('end', () => resolve({ status: res.statusCode }))
      }
    )
    req.setTimeout(3000, () => req.destroy(Error('loopback probe timed out')))
    req.on('error', (e) => (e.code === 'ECONNREFUSED' ? resolve({ error: e.code }) : reject(e)))
  })
}
// Read only loopback TCP listeners at our fixture port and UDP endpoints of our own app PID.
function sockets(port) {
  const list = (protocol) =>
    execFileSync('netstat.exe', ['-a', '-n', '-o', '-p', protocol], {
      encoding: 'utf8',
      windowsHide: true,
      timeout: 10000
    })
      .split(/\r?\n/)
      .map((line) => line.trim().split(/\s+/))
      .filter((fields) => fields[0] === protocol && Number(fields.at(-1)) === child.pid)
  const tcp = list('TCP')
    .filter(([, local, peer]) => local.endsWith(':' + port) && peer.endsWith(':0'))
    .map(([, local]) => local)
  const udp = list('UDP').map(([, local]) => local)
  return { tcp, udp, mdns5353: udp.filter((local) => local.endsWith(':5353')) }
}
async function openZones() {
  await click('tb-zones')
  await wait(() => ui()?.tool === 'Zones', 'zones page')
}
const ui = () => {
  try {
    let s = JSON.parse(fs.readFileSync(audit, 'utf8'))
    if (s.pid === child?.pid) last = s
  } catch {}
  return last?.pid === child?.pid ? last : null
}
async function wait(fn, label) {
  const end = Date.now() + 30000
  while (Date.now() < end) {
    if (child?.exitCode != null) throw Error('app exited during ' + label)
    const v = fn()
    if (v) return v
    await sleep(100)
  }
  throw Error('timed out: ' + label)
}
async function click(id) {
  let prev,
    stable = 0
  const r = await wait(() => {
    const box = ui()?.elements?.[id]?.find((b) => b[2] > 0 && b[3] > 0)
    if (!box) return false
    const s = JSON.stringify(box)
    stable = s === prev ? stable + 1 : 0
    prev = s
    return stable >= 1 && box
  }, id)
  const x = Math.round(((r[0] + r[2] / 2) * win.dpi) / 96),
    y = Math.round(((r[1] + r[3] / 2) * win.dpi) / 96)
  if (y > win.height - (105 * win.dpi) / 96 || y < (42 * win.dpi) / 96) {
    call(
      '--scroll',
      win.hwnd,
      child.pid,
      Math.round(win.width * 0.68),
      Math.round(win.height * 0.58),
      y > win.height / 2 ? -480 : 480
    )
    await sleep(220)
    const next = ui()?.elements?.[id]?.[0]
    if (next && Math.abs(next[1] - r[1]) >= 1) return click(id)
  }
  call('--client-click', win.hwnd, child.pid, x, y)
  await sleep(120)
}
const type = (s) => call('--text', win.hwnd, child.pid, s)
async function launch(log) {
  const fd = fs.openSync(path.join(out, log), 'w')
  child = spawn(exe, [], {
    cwd: path.dirname(exe),
    stdio: ['ignore', fd, fd],
    windowsHide: false,
    env
  })
  fs.closeSync(fd)
  win = await wait(
    () =>
      JSON.parse(call('--list', child.pid)).find(
        (w) => w.visible && w.title === 'Twilight Echo' && w.width > 500
      ),
    'window'
  )
  await wait(() => {
    try {
      return (
        JSON.parse(fs.readFileSync(path.join(profile, 'audit.session.json'), 'utf8')).ready &&
        ui()?.pid === child.pid
      )
    } catch {
      return false
    }
  }, 'ready')
  call('--client-hotkey', win.hwnd, child.pid, 'Ctrl+K')
  await wait(() => ui()?.dialog === '命令面板', 'palette')
  await click('cmd-search')
  type('>网络源')
  await wait(
    () => ui()?.commandPalette?.rows?.some((r) => r.id === 'page:network' && !r.disabled),
    'network route'
  )
  call('--key', win.hwnd, child.pid, 'enter')
  await wait(() => ui()?.page === 'network' && ui().network.loading === false, 'network page')
}
async function close() {
  if (!child || child.exitCode !== null) return
  const done = once(child, 'exit')
  call('--close', win.hwnd, child.pid)
  let timer
  try {
    await Promise.race([
      done,
      new Promise((_, reject) => {
        timer = setTimeout(() => reject(Error('isolated app did not quit')), 15000)
      })
    ])
  } finally {
    clearTimeout(timer)
  }
}
async function main() {
  try {
    const port = await listen(fixture)
    const remotePort = await listen(reservation)
    seed(remotePort)
    await launch('first.log')
    await click('net-top-add')
    await wait(() => ui().network.formOpen, 'open form')
    await click('net-in-name')
    type('Desk Fixture')
    await click('net-in-host')
    type('http://127.0.0.1:' + port)
    await click('net-save')
    await wait(
      () => !ui().network.formOpen && ui().network.profiles.length === 1 && !ui().network.loading,
      'saved without a successful connection'
    )
    assert.equal(probes, 0)
    let p = ui().network.profiles[0]
    assert.equal(p.name, 'Desk Fixture')
    assert.equal(p.connected, false)
    assert.equal(p.latencyMs, null)
    const id = p.id
    await click('net-test-0')
    await wait(() => !ui().network.loading && ui().network.profiles[0].lastError, 'failed probe')
    assert.equal(ui().network.profiles[0].connected, false)
    assert(probes > 0)
    up = true
    await click('net-test-0')
    await wait(
      () => !ui().network.loading && ui().network.profiles[0].connected,
      'confirmed success'
    )
    p = ui().network.profiles[0]
    assert(Number.isInteger(p.latencyMs))
    assert.equal(p.lastError, null)
    call(win.hwnd, child.pid, win.width, win.height, path.join(out, 'network-confirmed.png'))
    const totalProbes = probes
    await openZones()
    const failedPolicy = { enabled: false, nativeOptIn: false, port: remotePort },
      enabledPolicy = { enabled: true, nativeOptIn: true, port: remotePort }
    assert.equal(ui().remoteRunning, false)
    assert.deepEqual(readPolicy(), failedPolicy)
    const baseline = sockets(remotePort)
    assert.deepEqual(baseline.tcp, [])
    await click('remote-en-sw')
    // TLS material is created in this NEW isolated profile by the start action, before bind().
    await wait(() => fs.existsSync(path.join(data, 'remote-tls.json')), 'remote start attempted')
    await sleep(450)
    const occupiedResponse = await requestState(remotePort),
      occupied = sockets(remotePort),
      policyAfterBindError = readPolicy()
    assert.equal(occupiedResponse.status, 418)
    assert.equal(ui().remoteRunning, false)
    assert.deepEqual(occupied.tcp, [])
    assert.deepEqual(policyAfterBindError, failedPolicy)
    call(win.hwnd, child.pid, win.width, win.height, path.join(out, 'remote-bind-failed.png'))
    await release(reservation)
    await click('remote-en-sw')
    await wait(() => ui()?.remoteRunning === true, 'remote started after port was released')
    const runningPolicy = readPolicy(),
      started = sockets(remotePort),
      rejected = await requestState(remotePort)
    assert.deepEqual(runningPolicy, enabledPolicy)
    assert.deepEqual(started.tcp, ['127.0.0.1:' + remotePort])
    assert([401, 403].includes(rejected.status), 'unpaired state request was not rejected')
    assert.deepEqual(
      started.mdns5353,
      baseline.mdns5353,
      'enabling the isolated listener opened an unreported mDNS socket'
    )
    await close()
    await launch('restart.log')
    const restored = ui().network.profiles[0]
    assert.equal(restored.id, id)
    assert.equal(restored.port, port)
    assert.equal(restored.connected, false)
    assert.equal(restored.latencyMs, null)
    assert.equal(probes, totalProbes)
    await click('net-del-0')
    await wait(() => !ui().network.loading && ui().network.profiles.length === 0, 'deleted')
    await openZones()
    await wait(() => ui()?.remoteRunning === true, 'restored remote consent and listener')
    const afterRestart = sockets(remotePort),
      restoredResponse = await requestState(remotePort)
    assert.deepEqual(afterRestart.tcp, started.tcp)
    assert([401, 403].includes(restoredResponse.status))
    await click('remote-en-sw')
    await wait(() => ui()?.remoteRunning === false, 'remote stopped')
    const stopped = sockets(remotePort),
      stoppedResponse = await requestState(remotePort),
      stoppedPolicy = readPolicy()
    assert.deepEqual(stoppedPolicy, failedPolicy)
    assert.deepEqual(stopped.tcp, [])
    assert.equal(stoppedResponse.error, 'ECONNREFUSED')
    await close()
    fs.writeFileSync(
      path.join(out, 'result.json'),
      JSON.stringify(
        {
          passed: true,
          offlineSave: true,
          probes,
          offlineFailure: true,
          retryLatencyMs: p.latencyMs,
          restartProfiles: true,
          noStaleConnection: true,
          delete: true,
          remote: {
            baseline,
            bindFailure: {
              reservedPort: remotePort,
              occupiedResponse,
              sockets: occupied,
              policyAfterBindError,
              screenshot: 'remote-bind-failed.png'
            },
            started: { sockets: started, unauthenticated: rejected, policy: runningPolicy },
            restored: { sockets: afterRestart, unauthenticated: restoredResponse },
            stopped: { sockets: stopped, response: stoppedResponse, policy: stoppedPolicy }
          }
        },
        null,
        2
      )
    )
  } catch (e) {
    fs.writeFileSync(
      path.join(out, 'failure.json'),
      JSON.stringify(
        {
          error: String(e),
          page: ui()?.page,
          dialog: ui()?.dialog,
          tool: ui()?.tool,
          remoteRunning: ui()?.remoteRunning,
          remoteSwitch: ui()?.elements?.['remote-en-sw'],
          network: ui()?.network,
          controls: Object.keys(ui()?.elements ?? {})
        },
        null,
        2
      )
    )
    throw e
  } finally {
    if (child?.exitCode === null) {
      try {
        await close()
      } catch {
        child.kill()
      }
    }
    if (reservation.listening) await release(reservation)
    if (fixture.listening) await release(fixture)
  }
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
