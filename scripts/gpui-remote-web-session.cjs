'use strict'
// Exercise the unchanged original remote in a sandboxed, hidden Chromium renderer.
// Run: node scripts/gpui-remote-web-session.cjs ORIGINAL SOURCE_BINARY NEW_OUTPUT_DIR
const fs = require('node:fs'),
  path = require('node:path'),
  { createRequire } = require('node:module'),
  { spawn, spawnSync } = require('node:child_process'),
  readline = require('node:readline'),
  assert = require('node:assert/strict')
const delay = (n) => new Promise((r) => setTimeout(r, n))
async function main() {
  const [source, binary, out] = process.argv.slice(-3).map((p) => path.resolve(p))
  if (!process.versions.electron) {
    fs.mkdirSync(out, { recursive: false })
    const req = createRequire(path.join(source, 'package.json'))
    const r = spawnSync(req('electron'), ['--no-sandbox', __filename, source, binary, out], {
      stdio: 'inherit',
      windowsHide: true,
      env: { ...process.env, NO_PROXY: 'localhost,127.0.0.1' }
    })
    if (r.error) throw r.error
    process.exitCode = r.status ?? 1
    return
  }
  fs.writeFileSync(path.join(out, 'stage.txt'), 'electron bootstrap')
  const { app, BrowserWindow, session } = require('electron')
  app.setPath('userData', path.join(out, 'browser-profile'))
  app.on('window-all-closed', () => {})
  app.disableHardwareAcceleration()
  app.commandLine.appendSwitch('disable-background-networking')
  await app.whenReady()
  let child,
    lines,
    w,
    base
  const results = [],
    http = [],
    errors = [],
    capture = process.env.TWILIGHT_REMOTE_CAPTURE === '1'
  let frameNumber = 0
  let finalError
  async function next() {
    const record = await lines.next()
    if (record.done) throw Error('fixture terminated')
    return JSON.parse(record.value)
  }
  async function command(c) {
    child.stdin.write(c + '\n')
    return await next()
  }
  async function start(mode) {
    fs.writeFileSync(path.join(out, 'stage.txt'), 'starting isolated server / ' + mode)
    child = spawn(
      binary,
      [path.join(out, 'native-profile'), path.join(source, 'resources/remote'), mode],
      { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] }
    )
    child.stderr.on('data', (b) => process.stderr.write(b))
    lines = readline.createInterface({ input: child.stdout })[Symbol.asyncIterator]()
    return await next()
  }
  async function stop() {
    if (!child || child.exitCode !== null) return
    const e = new Promise((r) => child.once('exit', r))
    child.stdin.end('quit\n')
    const n = await e
    assert.equal(n, 0)
  }
  const js = (s) => w.webContents.executeJavaScript(s)
  async function until(s, tag, time = 5500) {
    const end = Date.now() + time
    while (Date.now() < end) {
      try {
        if (await js(s)) return
      } catch {}
      await delay(80)
    }
    const last = await js(
      "({paired:document.body.classList.contains('paired'),status:document.querySelector('#status-text')?.textContent,toast:document.querySelector('#toast')?.textContent,title:document.querySelector('#title')?.textContent,rows:[...document.querySelectorAll('.track-main')].map(x=>x.getAttribute('aria-label')),empty:document.querySelector('#empty-title')?.textContent,error:document.querySelector('#pair-error')?.textContent})"
    )
    throw Error(tag + ': ' + JSON.stringify(last))
  }
  async function click(sel, i = 0) {
    await js('document.querySelectorAll(' + JSON.stringify(sel) + ')[' + i + '].click()')
  }
  async function step(name, exec) {
    fs.writeFileSync(path.join(out, 'stage.txt'), name)
    try {
      const facts = await exec()
      results.push({ name, status: 'pass', facts })
      if (capture && w && !w.isDestroyed()) {
        assert(!w.isVisible() && !w.isFocused())
        const image = await w.webContents.capturePage(undefined, { stayHidden: true })
        fs.writeFileSync(
          path.join(out, 'remote-state-' + String(++frameNumber).padStart(2, '0') + '.png'),
          image.toPNG()
        )
      }
      fs.writeFileSync(path.join(out, 'observed.json'), JSON.stringify(results, null, 2))
      return facts
    } catch (e) {
      results.push({ name, status: 'fail', error: e.message })
      throw e
    }
  }
  const paired = "document.body.classList.contains('paired')",
    settled = "!document.querySelector('#btn-play').disabled",
    rows = (n) => "document.querySelectorAll('.track-main').length===" + n
  const tab = async (name) => {
    await click('button[data-view="' + name + '"]')
  }
  async function pair(pin) {
    await js(
      'document.querySelector("#pin-input").value=' +
        JSON.stringify(pin) +
        ';document.querySelector("#pin-input").dispatchEvent(new Event("input",{bubbles:true}));document.querySelector("#pair-form").requestSubmit()'
    )
    await until(paired, 'pair')
  }
  async function act(sel, expect, name, i = 0) {
    await click(sel, i)
    await until(expect, name)
    await delay(200)
  }
  async function direct(url, token, payload) {
    const r = await fetch(base + url, {
      method: payload ? 'POST' : 'GET',
      headers: {
        ...(token ? { Authorization: 'Bearer ' + token } : {}),
        'content-type': 'application/json'
      },
      body: payload ? JSON.stringify(payload) : undefined
    })
    return { status: r.status, body: await r.json() }
  }
  async function mobile(pathname, token, payload, expectedFingerprint) {
    const https = require('node:https')
    return new Promise((resolve, reject) => {
      const u = new URL(base)
      const req = https.request(
        {
          hostname: '127.0.0.1',
          port: u.port,
          path: pathname,
          method: payload ? 'POST' : 'GET',
          agent: false,
          rejectUnauthorized: false,
          headers: {
            ...(token ? { Authorization: 'Bearer ' + token } : {}),
            'content-type': 'application/json'
          }
        },
        (r) => {
          let b = ''
          r.setEncoding('utf8')
          r.on('data', (s) => (b += s))
          r.on('end', () => {
            try {
              resolve({ status: r.statusCode, body: JSON.parse(b) })
            } catch (e) {
              reject(e)
            }
          })
        }
      )
      req.on('error', reject)
      req.on('socket', (socket) =>
        socket.once('secureConnect', () => {
          try {
            assert.equal(
              socket.getPeerCertificate().fingerprint256.replaceAll(':', '').toLowerCase(),
              expectedFingerprint.replaceAll(':', '').toLowerCase()
            )
            req.end(payload ? JSON.stringify(payload) : undefined)
          } catch (e) {
            req.destroy(e)
          }
        })
      )
      req.setTimeout(4500, () => req.destroy(Error('pairing timeout')))
    })
  }
  const state = () =>
    js(
      "({title:document.querySelector('#title').textContent,queue:document.querySelector('#queue-count').textContent,state:document.querySelector('#playback-label').textContent,volume:document.querySelector('#volume-value').textContent,mode:document.querySelector('#play-mode').value,status:document.querySelector('#status-text').textContent})"
    )
  try {
    let host = await start('new')
    assert.equal(host.engine.actual, 'bridge-pcm')
    base = 'http://127.0.0.1:' + host.port
    const defaultPort = host.port
    await step(
      'direct bearer browse before requesting the web app; duplicate occurrences, stale views, legacy raw IDs',
      async () => {
        const token = (await direct('/api/pair', null, { pin: host.pin })).body.token
        assert(token)
        const api = async (path, payload) => direct(path, token, payload)
        const browse = (view, extra = '') => api('/api/browse?view=' + view + extra)
        const cmd = (a, id) => api('/api/command', { action: a, id })
        const catalog = (await browse('playlists')).body.items
        const pl = catalog.find((p) => p.title === 'Echo Occurrences')
        assert(pl.id.startsWith('remote-view:') && pl.playlistId === 'fixture-echoes')
        const tracks = (await browse('playlists', '&playlistId=' + encodeURIComponent(pl.id))).body
          .items
        assert.deepEqual(
          tracks.map((t) => t.recordingId),
          ['studio-a', 'studio-b', 'studio-a']
        )
        assert.equal(new Set(tracks.map((t) => t.id)).size, 3)
        assert.equal((await cmd('playTrack', tracks[2].id)).status, 200)
        const st = (await api('/api/state')).body
        assert.equal(st.queueLength, 3)
        assert.equal(st.queueIndex, 2)
        assert.equal(st.title, 'Studio 1')
        assert(st.coverUrl.startsWith('data:image/png;base64,'))
        assert(!st.coverUrl.includes('fixture.png'))
        const q = (await browse('queue')).body
        assert.deepEqual(
          q.items.map((i) => i.index),
          [0, 1, 2]
        )
        assert.notEqual(q.items[0].id, q.items[2].id)
        await command('edit-repeat')
        const stale = await cmd('playTrack', tracks[0].id)
        assert.equal(stale.status, 409)
        assert.equal(stale.body.error, 'playlist_changed')
        assert.equal((await cmd('playTrack', 'studio-b')).status, 200)
        const legacy = (await api('/api/state')).body
        assert.equal(legacy.queueLength, 1)
        assert.equal(legacy.title, 'Studio 2')
        const oldQueue = await api('/api/command', {
          action: 'removeQueue',
          index: 0,
          revision: q.revision
        })
        assert.equal(oldQueue.status, 409)
        assert.equal((await api('/api/state')).body.title, 'Studio 2')
        const found = (await browse('library', '&query=' + encodeURIComponent('Studio 3'))).body
          .items
        assert.equal(found.length, 1)
        assert.equal((await cmd('playTrack', found[0].id)).status, 200)
        assert.equal((await api('/api/state')).body.queueLength, 1)
        await command('deep-queue')
        const deep = (await browse('queue', '&query=' + encodeURIComponent('Studio 3'))).body
        assert.equal(deep.total, 1)
        assert.equal(deep.items[0].index, 1202)
        host = await command('rotate')
        assert.equal(host.paired, false)
        const nextToken = (await direct('/api/pair', null, { pin: host.pin })).body.token
        const expired = await direct('/api/command', nextToken, {
          action: 'playTrack',
          id: found[0].id
        })
        assert.equal(expired.status, 404)
        return {
          selectedIndex: st.queueIndex,
          selected: st.title,
          stableIds: tracks.map((t) => t.recordingId),
          differentOccurrenceIds: true,
          stale: stale.body.error,
          replacedQueue: oldQueue.body.error,
          unknownAfterRotation: expired.status,
          legacyQueue: legacy.queueLength,
          deepQueueMatch: deep.items[0].index,
          artwork: 'cached PNG as bounded data URI'
        }
      }
    )
    const crypt = require('node:crypto')
    let deviceToken,
      fp = host.fingerprint
    await step(
      'device approval v2 over pinned TLS: approving only after matching two-sided code',
      async () => {
        const flow = async (allow) => {
          const nonce = crypt.randomBytes(32).toString('base64url')
          const t = (
            await mobile(
              '/api/pair/requests',
              null,
              {
                deviceName: 'Fixture Phone',
                commitment: crypt.createHash('sha256').update(nonce).digest('base64url')
              },
              fp
            )
          ).body
          assert(t.requestId && t.claimSecret)
          assert.equal((await command('status')).pending.length, 0)
          const proof = { requestId: t.requestId, claimSecret: t.claimSecret }
          assert.equal(
            (await mobile('/api/pair/reveal', null, { ...proof, nonce }, fp)).status,
            200
          )
          const code = String(
            crypt
              .createHash('sha256')
              .update('twilight-pair-v2|' + fp.toLowerCase() + '|' + nonce + '|' + t.serverNonce)
              .digest()
              .readUInt32BE(0) % 1000000
          ).padStart(6, '0')
          const pend = (await command('status')).pending
          assert.equal(pend[0].verificationCode, code)
          await command(allow ? 'approve' : 'reject')
          return await mobile('/api/pair/claim', null, proof, fp)
        }
        const denied = await flow(false)
        assert(!denied.body.token)
        const allowed = await flow(true)
        deviceToken = allowed.body.token
        assert(deviceToken)
        assert.equal((await mobile('/api/state', deviceToken, null, fp)).status, 200)
        const durable = await command('status')
        assert.equal(durable.trusted[0].name, 'Fixture Phone')
        await stop()
        host = await start('resume')
        assert.equal(host.fingerprint, fp)
        assert.equal((await mobile('/api/state', deviceToken, null, fp)).status, 200)
        await command('revoke-device')
        assert.equal((await mobile('/api/state', deviceToken, null, fp)).status, 401)
        return { matchingCode: true, denied: 'no token', afterRestart: 'trusted', afterRevoke: 401 }
      }
    )
    const sess = session.fromPartition('persist:isolated-remote-client')
    sess.webRequest.onBeforeRequest((d, cb) => {
      const u = new URL(d.url)
      cb({ cancel: u.protocol !== 'data:' && u.origin !== base })
    })
    sess.webRequest.onCompleted((d) => {
      const u = new URL(d.url)
      if (u.origin === base) http.push({ method: d.method, path: u.pathname, status: d.statusCode })
    })
    w = new BrowserWindow({
      show: false,
      focusable: false,
      skipTaskbar: true,
      width: 1200,
      height: 800,
      webPreferences: {
        session: sess,
        offscreen: true,
        backgroundThrottling: false,
        sandbox: true,
        contextIsolation: true,
        nodeIntegration: false
      }
    })
    w.webContents.setAudioMuted(true)
    w.webContents.on('console-message', (_, m) => {
      if (typeof m === 'object' && m.level === 'error')
        errors.push(m.message.replace(/token=[^ &]+/g, 'token=[redacted]'))
    })
    await w.loadURL(base)
    await step('original resources and loopback-only listener', async () => {
      assert.equal(w.isVisible(), false)
      assert.equal(w.isFocused(), false)
      for (const n of ['index.html', 'remote.js', 'remote.css']) {
        const wire = await js('fetch(' + JSON.stringify('/' + n) + ').then(r=>r.text())')
        assert.equal(wire, fs.readFileSync(path.join(source, 'resources/remote', n), 'utf8'))
      }
      return { discovery: host.discovery, bridge: host.engine.actual }
    })
    await step('pair original web client and browse local library', async () => {
      await pair(host.pin)
      await until(rows(3), 'library')
      const desktop = await command('status')
      assert(desktop.paired && desktop.trusted.length === 0)
      return { web: await state(), settingsShowsPinPaired: true }
    })
    await step('open playlist and select its middle track', async () => {
      await tab('playlists')
      await until(
        '!!document.querySelector(\'.playlist-row button[aria-label*="Studio Set"]\')',
        'playlists'
      )
      await click('.playlist-row button[aria-label*="Studio Set"]')
      await until(rows(3), 'playlist detail')
      await act(
        '.track-main',
        "document.querySelector('#title').textContent==='Studio 2'",
        'playTrack',
        1
      )
      await until(
        "document.querySelector('#tab-queue-count').textContent==='3'",
        'playlist context'
      )
      await until(
        "!!document.querySelector('#cover').getAttribute('src')?.startsWith('data:image/') || !!document.querySelector('#cover img')?.getAttribute('src')?.startsWith('data:image/')",
        'cover rendered'
      )
      return await state()
    })
    await step('enqueue from library and browse queue', async () => {
      await tab('library')
      await until(rows(3), 'library tab')
      await act(
        '.track-action',
        "document.querySelector('#tab-queue-count').textContent==='4'",
        'enqueue',
        2
      )
      await tab('queue')
      await until(rows(4), 'queue tab')
      return await state()
    })
    await step('local transport change reaches web through events', async () => {
      await command('local-next')
      await until("document.querySelector('#title').textContent==='Studio 3'", 'SSE local next')
      return await state()
    })
    await step('remote jump, pause, seek and volume', async () => {
      await delay(600)
      await act('.track-main', "document.querySelector('#title').textContent==='Studio 1'", 'jump')
      await until(settled, 'controls')
      await act(
        '#btn-play',
        "document.querySelector('#playback-label').textContent.includes('暂停')",
        'pause'
      )
      await js(
        "const v=document.querySelector('#volume');v.value='37';v.dispatchEvent(new Event('change',{bubbles:true}))"
      )
      await until("document.querySelector('#volume-value').textContent==='37%'", 'volume')
      await js(
        "const seekInput=document.querySelector('#seek');seekInput.value='375';seekInput.dispatchEvent(new Event('change',{bubbles:true}))"
      )
      await until("document.querySelector('#pos').textContent==='0:12'", 'seek')
      return await state()
    })
    await step('remove queue entry with its revision', async () => {
      await act(
        '.track-action',
        "document.querySelector('#tab-queue-count').textContent==='3'",
        'remove',
        1
      )
      return await state()
    })
    await step('network interruption and native EventSource reconnection', async () => {
      const dbg = w.webContents.debugger
      dbg.attach('1.3')
      try {
        await dbg.sendCommand('Network.enable')
        await dbg.sendCommand('Network.emulateNetworkConditions', {
          offline: true,
          latency: 0,
          downloadThroughput: 0,
          uploadThroughput: 0
        })
        await until("!document.querySelector('#status-chip').classList.contains('ok')", 'offline')
        await dbg.sendCommand('Network.emulateNetworkConditions', {
          offline: false,
          latency: 0,
          downloadThroughput: -1,
          uploadThroughput: -1
        })
        await until(
          "document.querySelector('#status-chip').classList.contains('ok') && document.body.classList.contains('paired')",
          'reconnected',
          12000
        )
        return await state()
      } finally {
        dbg.detach()
      }
    })
    await step('reopen client with stored session', async () => {
      await w.reload()
      await until(paired, 'reload paired')
      return await state()
    })
    await step('PIN rotation revokes current session and new PIN can pair', async () => {
      const rotated = await command('rotate')
      await until('!' + paired, 'rotate revoked', 8000)
      await pair(rotated.pin)
      return await state()
    })
    await step('stop releases port; disabled persists across clean process restart', async () => {
      const disabled = await command('disable')
      assert(!disabled.running && !disabled.confirmed)
      await stop()
      const resumed = await start('resume')
      assert(!resumed.running && !resumed.confirmed)
      const enabled = await command('enable')
      assert.equal(enabled.port, defaultPort)
      await w.loadURL(base)
      await until('!' + paired, 'prior browser auth invalid')
      await pair(enabled.pin)
      return { disabledRestart: resumed.running, reEnabled: enabled.running }
    })
    await step('enabled persists across restart; stale web session may re-pair', async () => {
      await stop()
      const resumed = await start('resume')
      assert(resumed.running && resumed.confirmed && resumed.port === defaultPort)
      await w.loadURL(base)
      await until('!' + paired, 'session after restart')
      await pair(resumed.pin)
      return {
        portRetained: resumed.port === defaultPort,
        running: resumed.running,
        engine: resumed.engine.actual
      }
    })
  } catch (e) {
    finalError = e
    fs.writeFileSync(path.join(out, 'observed.json'), JSON.stringify(results, null, 2))
  } finally {
    if (w) w.destroy()
    await stop().catch((e) => (finalError ??= e))
    fs.writeFileSync(
      path.join(out, 'receipt.json'),
      JSON.stringify({ results, http, errors }, null, 2)
    )
  }
  if (finalError) throw finalError
  app.exit(0)
}
main().catch((e) => {
  console.error(e.message)
  process.exitCode = 1
  if (process.versions.electron) require('electron').app.exit(1)
})
