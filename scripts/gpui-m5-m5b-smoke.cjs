'use strict'
// M5b Live E2E Smoke Gate (F20 Zones, Sync Groups, Audio Bridge & Casting +
// F21 LAN Remote Control Web App & Server Compatibility, including E2E-M4 P4).
// STRICT INVARIANTS:
//   - SILENT AUDIO ONLY: all generated WAVs are all-zero PCM (amplitude: 0, freqHz: 0),
//     softwareVolume: 0, volumeCeiling: 0.
//   - NON-INTRUSIVE DESKTOP: TWILIGHT_CAPTURE_KEEP_POINTER=1, capture_client.exe
//     (PrintWindow + PostMessageW + SW_SHOWNOACTIVATE), zero foreground/cursor hijacking,
//     all child processes & servers cleaned up in `finally`.

const fs = require('node:fs')
const path = require('node:path')
const http = require('node:http')
const https = require('node:https')
const net = require('node:net')
const crypto = require('node:crypto')
const assert = require('node:assert/strict')
const { spawn, execFileSync } = require('node:child_process')
const { once } = require('node:events')

const root = path.resolve(__dirname, '..')
const out = path.resolve(
  process.argv[2] ?? path.join(root, '.cache/m5b-smoke', String(Date.now()))
)
assert(!fs.existsSync(out), `use a fresh output directory: ${out}`)

const profile = path.join(out, 'profile')
const dataDir = path.join(profile, 'data')
const musicDir = path.join(out, 'music')
const auditPath = path.join(profile, 'audit.json')
const sessionPath = path.join(profile, 'audit.session.json')
const zonesAuditPath = path.join(profile, 'audit.zones.json')
fs.mkdirSync(dataDir, { recursive: true })
fs.mkdirSync(musicDir, { recursive: true })

const exe =
  process.env.TWILIGHT_GPUI_EXECUTABLE ||
  path.join(root, 'target/release/twilight-echo-gpui.exe')
const helper = path.join(root, 'target/debug/examples/capture_client.exe')

function createSilentWavBuffer(sampleRate = 44100, durationMs = 1500) {
  const channels = 2
  const bitsPerSample = 16
  const numFrames = Math.max(1, Math.floor((sampleRate * durationMs) / 1000))
  const dataBytes = numFrames * channels * (bitsPerSample / 8)
  const buf = Buffer.alloc(44 + dataBytes, 0) // amplitude: 0, freqHz: 0 (strictly silent PCM)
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

async function allocateLoopbackPort() {
  const srv = net.createServer()
  srv.listen(0, '127.0.0.1')
  await once(srv, 'listening')
  const port = srv.address().port
  await new Promise((resolve) => srv.close(resolve))
  return port
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

function httpRequest({ protocol = 'http', port, method = 'GET', reqPath = '/', headers = {}, body = null }) {
  return new Promise((resolve, reject) => {
    const mod = protocol === 'https' ? https : http
    const payload = body == null ? null : Buffer.from(typeof body === 'string' ? body : JSON.stringify(body), 'utf8')
    const reqHeaders = { Host: `127.0.0.1:${port}`, ...headers }
    if (payload) {
      reqHeaders['Content-Type'] = reqHeaders['Content-Type'] || 'application/json'
      reqHeaders['Content-Length'] = payload.length
    }
    const req = mod.request(
      {
        hostname: '127.0.0.1',
        port,
        path: reqPath,
        method,
        headers: reqHeaders,
        agent: false,
        rejectUnauthorized: false
      },
      (res) => {
        const chunks = []
        res.on('data', (c) => chunks.push(c))
        res.on('end', () => {
          const text = Buffer.concat(chunks).toString('utf8')
          let json = null
          try {
            json = JSON.parse(text)
          } catch {}
          resolve({ status: res.statusCode, headers: res.headers, text, json })
        })
      }
    )
    req.setTimeout(8000, () => req.destroy(new Error(`HTTP timeout on ${method} ${reqPath}`)))
    req.on('error', reject)
    if (payload) req.write(payload)
    req.end()
  })
}

function openSseStream({ protocol = 'http', port, reqPath }) {
  const mod = protocol === 'https' ? https : http
  let buffer = ''
  let closed = false
  let status = 0
  let respHeaders = {}
  const waiters = []

  const notify = () => {
    for (let i = waiters.length - 1; i >= 0; i--) {
      const w = waiters[i]
      if (w.predicate({ buffer, closed, status, respHeaders })) {
        waiters.splice(i, 1)
        clearTimeout(w.timer)
        w.resolve({ buffer, closed, status, respHeaders })
      }
    }
  }

  const req = mod.request(
    {
      hostname: '127.0.0.1',
      port,
      path: reqPath,
      method: 'GET',
      headers: { Accept: 'text/event-stream', Host: `127.0.0.1:${port}` },
      agent: false,
      rejectUnauthorized: false
    },
    (res) => {
      status = res.statusCode || 0
      respHeaders = res.headers || {}
      res.setEncoding('utf8')
      res.on('data', (chunk) => {
        buffer += chunk
        notify()
      })
      res.on('end', () => {
        closed = true
        notify()
      })
      res.on('close', () => {
        closed = true
        notify()
      })
      notify()
    }
  )
  req.on('error', () => {
    closed = true
    notify()
  })
  req.end()

  return {
    waitFor(predicate, label, timeoutMs = 10000) {
      if (predicate({ buffer, closed, status, respHeaders })) {
        return Promise.resolve({ buffer, closed, status, respHeaders })
      }
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => {
          reject(new Error(`SSE timed out waiting for ${label}; status=${status} closed=${closed} buf=${buffer.slice(-300)}`))
        }, timeoutMs)
        waiters.push({ predicate, resolve, timer })
      })
    },
    close() {
      try {
        req.destroy()
      } catch {}
    },
    snapshot() {
      return { buffer, closed, status, respHeaders }
    }
  }
}

async function main() {
  const env = {
    ...process.env,
    TWILIGHT_GPUI_TEST_ZONE_OUTPUT: "memory",
    TWILIGHT_GPUI_TEST_LOOPBACK: "1",
    TWILIGHT_GPUI_PROFILE: profile,
    TWILIGHT_GPUI_AUDIT_STATE: auditPath,
    TWILIGHT_CAPTURE_KEEP_POINTER: '1'
  }
  const call = (...args) =>
    execFileSync(helper, args.map(String), {
      encoding: 'utf8',
      windowsHide: true,
      env,
      timeout: 15000
    })

  let child = null
  let win = null
  let lastUi = null
  let lastZones = null
  const activeSse = []

  const ui = () => {
    try {
      const s = JSON.parse(fs.readFileSync(auditPath, 'utf8'))
      if (s.pid === child?.pid) lastUi = s
    } catch {}
    return lastUi?.pid === child?.pid ? lastUi : null
  }

  const zonesUi = () => {
    try {
      const s = JSON.parse(fs.readFileSync(zonesAuditPath, 'utf8'))
      lastZones = s
    } catch {}
    return lastZones
  }

  const wait = async (fn, label, timeoutMs = 30000) => {
    const end = Date.now() + timeoutMs
    while (Date.now() < end) {
      if (child?.exitCode != null) throw new Error(`app exited (${child.exitCode}) during ${label}`)
      const v = await fn()
      if (v) return v
      await sleep(120)
    }
    throw new Error(`timed out: ${label}`)
  }

  const snap = (name) => {
    const target = path.join(out, name)
    call(win.hwnd, win.pid ?? child.pid, win.width, win.height, target)
    return target
  }

  const click = async (id, { inDialog = false, maxScrolls = 8 } = {}) => {
    let scrolls = 0
    while (true) {
      let prev = null
      let stable = 0
      const r = await wait(() => {
        const box = ui()?.elements?.[id]?.find((b) => b[2] > 0 && b[3] > 0)
        if (!box) return false
        const s = JSON.stringify(box)
        stable = s === prev ? stable + 1 : 0
        prev = s
        return stable >= 1 && box
      }, `element ${id}`)
      const x = Math.round(((r[0] + r[2] / 2) * win.dpi) / 96)
      const y = Math.round(((r[1] + r[3] / 2) * win.dpi) / 96)
      const topGuard = Math.round((46 * win.dpi) / 96)
      const bottomGuard = win.height - Math.round((100 * win.dpi) / 96)
      if (!inDialog && (y > bottomGuard || y < topGuard) && scrolls < maxScrolls) {
        scrolls++
        call(
          '--scroll',
          win.hwnd,
          child.pid,
          Math.round(win.width * 0.55),
          Math.round(win.height * 0.50),
          y > win.height / 2 ? -520 : 520
        )
        await sleep(220)
        continue
      }
      if (inDialog && id !== 'zone-dlg-submit' && id !== 'zone-dlg-cancel' && scrolls < maxScrolls) {
        const footerBox = ui()?.elements?.['zone-dlg-cancel']?.find((b) => b[2] > 0 && b[3] > 0)
        const footerTopPx = footerBox ? Math.round((footerBox[1] * win.dpi) / 96) - 12 : bottomGuard
        const dialogTopPx = Math.round((160 * win.dpi) / 96)
        if (y > footerTopPx || y < dialogTopPx) {
          scrolls++
          call(
            '--scroll',
            win.hwnd,
            child.pid,
            Math.round(win.width * 0.50),
            Math.round(win.height * 0.42),
            y > footerTopPx ? -360 : 360
          )
          await sleep(200)
          continue
        }
      }
      call('--client-click', win.hwnd, child.pid, x, y)
      await sleep(160)
      return
    }
  }

  const scrollPageTop = async () => {
    for (let i = 0; i < 6; i++) {
      call(
        '--scroll',
        win.hwnd,
        child.pid,
        Math.round(win.width * 0.55),
        Math.round(win.height * 0.50),
        900
      )
      await sleep(80)
    }
    await sleep(150)
  }

  const typeText = async (text) => {
    call('--text', win.hwnd, child.pid, text)
    await sleep(140)
  }

  const typeInto = async (id, text, opts = {}) => {
    await click(id, opts)
    await typeText(text)
  }

  const closeApp = async () => {
    if (!child || child.exitCode !== null) return
    const done = once(child, 'exit')
    try {
      call('--close', win.hwnd, child.pid)
    } catch {}
    let timer
    try {
      await Promise.race([
        done,
        new Promise((_, reject) => {
          timer = setTimeout(() => reject(new Error('app did not quit cleanly')), 12000)
        })
      ])
    } finally {
      clearTimeout(timer)
    }
  }

  try {
    // Seed 2 silent all-zero WAV files + isolated silent settings.json
    fs.writeFileSync(path.join(musicDir, '01-silent-horizon.wav'), createSilentWavBuffer(44100, 1500))
    fs.writeFileSync(path.join(musicDir, '02-nocturne-zero.wav'), createSilentWavBuffer(48000, 1600))
    const remotePort = await allocateLoopbackPort()
    fs.writeFileSync(
      path.join(dataDir, 'settings.json'),
      JSON.stringify({
        language: 'zh-CN',
        theme: 'dark',
        watchLibrary: false,
        libraryFolders: [musicDir],
        onboardingCompleted: true,
        closeWindowBehavior: 'quit',
        softwareVolume: 0,
        audioDeviceProfiles: { activeProfileId: 'default', volumeCeiling: 0, profiles: [] },
        musicIdentification: { newImports: false, history: false, setup: 'declined' },
        remoteControlEnabled: false,
        remoteControlNativeOptIn: false,
        remoteControlPort: remotePort,
        smtcEnabled: false,
        launchAtLogin: false,
        navigationPages: {
          version: 1,
          order: ['local-home', 'allSongs', 'search', 'radio', 'network'],
          hidden: []
        }
      })
    )

    const logFd = fs.openSync(path.join(out, 'gpui.log'), 'w')
    child = spawn(exe, [], {
      cwd: path.dirname(exe),
      stdio: ['ignore', logFd, logFd],
      windowsHide: false,
      env
    })
    fs.closeSync(logFd)

    win = await wait(
      () =>
        JSON.parse(call('--list', child.pid)).find(
          (w) => w.visible && w.title === 'Twilight Echo' && w.width > 500
        ),
      'GPUI window'
    )
    const width = Math.round((1280 * win.dpi) / 96)
    const height = Math.round((860 * win.dpi) / 96)
    call('--prepare-only', win.hwnd, child.pid, width, height)
    win = await wait(
      () =>
        JSON.parse(call('--list', child.pid)).find(
          (w) => w.visible && w.title === 'Twilight Echo' && w.width > 500
        ),
      'GPUI window resized'
    )

    await wait(() => {
      try {
        return JSON.parse(fs.readFileSync(sessionPath, 'utf8')).ready && ui()?.pid === child.pid
      } catch {
        return false
      }
    }, 'GPUI runtime ready')

    // Scan our 2 silent all-zero WAV files into the isolated SQLite library
    await click('tb-settings')
    await click('settings-nav-library')
    await wait(() => ui()?.tool === 'Settings' && ui()?.settingsSection === 'library', 'Library settings open')
    if (!ui()?.diagnosticsOpen) await click('settings-scan-toggle')
    await click('settings-scan-library')
    await wait(
      () => ui()?.scan?.state === 'completed' && (ui()?.libraryCount ?? 0) >= 2,
      'Silent library scanned (2 tracks)'
    )

    // 1. Open Zones page & inspect initial local zone + real signal path
    await click('tb-zones')
    await wait(() => ui()?.tool === 'Zones' && zonesUi()?.ready === true, 'Zones page ready')
    const initZones = zonesUi()
    assert(initZones.zones.length >= 1, 'local zone missing')
    const localDetail = initZones.zoneDetails?.local
    assert(localDetail?.signalPath?.nodes?.length >= 3, 'real signal path nodes missing')
    assert.notEqual(localDetail.signalPath.verdictLabel, '转换状态未知', 'legacy unknown verdict still shown')
    assert.equal(localDetail.peerUriConfigured, false, 'unbridged local must have peerUriConfigured === false')
    assert.equal(localDetail.adaptiveSupported, false, 'unbridged local must have adaptiveSupported === false (B3)')
    const shots = {}
    shots.initial = snap('01-zones-initial.png')

    // 2. Start Extended Audio Bridge Host + reveal & copy invitation URI
    await click('zone-host-switch')
    const hostOn = await wait(
      () => {
        const z = zonesUi()
        return z?.bridgeHost?.hosting && z.bridgeHost.invitationUri?.startsWith('twilight-bridge://') ? z : null
      },
      'Bridge host started'
    )
    const invitationUri = hostOn.bridgeHost.invitationUri
    await click('br-inv-rev')
    await wait(() => zonesUi()?.bridgeHost?.invitationRevealed === true, 'Bridge invitation revealed')
    await click('br-inv-cp')
    await wait(() => zonesUi()?.notice?.includes('已复制'), 'Bridge invitation copied notice')
    shots.bridgeHost = snap('02-bridge-host-running.png')

    // 3. Dialog #1: ZoneCreateDialog -> Create "书房" connected directly to loopback Bridge Host
    await scrollPageTop()
    await click('zone-create-white')
    await wait(() => zonesUi()?.activeDialog?.kind === 'create', 'Create dialog open')
    await click('zone-dlg-chip-0', { inDialog: true }) // "书房"
    await typeInto('zone-dlg-create-inv', invitationUri, { inDialog: true })
    shots.dialogCreate = snap('03-dialog-create-zone.png')
    await click('zone-dlg-submit', { inDialog: true })
    const afterStudy = await wait(
      () => {
        const z = zonesUi()
        return !z?.activeDialog && z?.zones?.some((item) => item.name === '书房' && item.connected) ? z : null
      },
      '书房 created and connected'
    )
    const studyZone = afterStudy.zones.find((item) => item.name === '书房')
    assert(studyZone, '书房 zone missing')

    // 4. Dialog #1 -> #2: Create-then-connect failure fallback -> ZoneConnectDialog -> recover via zone-connect-open-btn
    const badUri =
      'twilight-bridge://127.0.0.1:1?token=0123456789abcdef0123456789abcdef0123456789abcdef&fp=c47e19b0aabbccddeeff00112233445566778899aabbccddeeff001122335f31'
    await click('zone-create-white')
    await wait(() => zonesUi()?.activeDialog?.kind === 'create', 'Create dialog open (客厅)')
    await click('zone-dlg-chip-0', { inDialog: true }) // "客厅" (书房 already taken & filtered out)
    await typeInto('zone-dlg-create-inv', badUri, { inDialog: true })
    await click('zone-dlg-submit', { inDialog: true })
    await wait(
      () => zonesUi()?.activeDialog?.kind === 'connect' && Boolean(zonesUi()?.activeDialog?.error),
      'Create-then-connect fallback into Connect dialog'
    )
    const fallbackErr = String(zonesUi()?.activeDialog?.error || '')
    assert(!fallbackErr.includes('state conflict:'), `raw technical prefix leaked in fallback error: ${fallbackErr}`)
    assert(!fallbackErr.includes('io error:'), `raw io error prefix leaked in fallback error: ${fallbackErr}`)
    shots.dialogConnectFallback = snap('04-dialog-connect-fallback.png')
    await click('zone-dlg-cancel', { inDialog: true })
    await wait(() => !zonesUi()?.activeDialog, 'Fallback Connect dialog closed')
    const livingIdxInit = zonesUi().zones.findIndex((item) => item.name === '客厅')
    assert(livingIdxInit >= 0, '客厅 should exist after create-then-connect fallback')
    await scrollPageTop()
    await click(`zone-card-${livingIdxInit}`)
    await click('zone-connect-open-btn')
    await wait(() => zonesUi()?.activeDialog?.kind === 'connect', 'Connect dialog opened from zone header')
    await typeInto('zone-dlg-connect-in', invitationUri, { inDialog: true })
    await click('zone-dlg-submit', { inDialog: true })
    const afterLiving = await wait(
      () => {
        const z = zonesUi()
        return !z?.activeDialog && z?.zones?.some((item) => item.name === '客厅' && item.connected) ? z : null
      },
      '客厅 connected via Connect dialog'
    )
    const livingZone = afterLiving.zones.find((item) => item.name === '客厅')
    assert(livingZone, '客厅 zone missing')

    // B1 Security assertion: zones-sessions.json on disk MUST contain ZERO bearer tokens / token= / peerUri
    const zonesSessionsPath = path.join(dataDir, 'zones-sessions.json')
    const zonesSessionsDisk = fs.readFileSync(zonesSessionsPath, 'utf8')
    assert(zonesSessionsDisk.includes('书房') && zonesSessionsDisk.includes('客厅'), 'zones-sessions.json missing zones')
    assert(!zonesSessionsDisk.includes('token='), 'B1 violation: zones-sessions.json leaked token=')
    assert(!zonesSessionsDisk.includes('peerUri'), 'B1 violation: zones-sessions.json serialized peerUri')
    const bridgeBearerMatch = invitationUri.match(/[?&]token=([^&]+)/)
    assert(bridgeBearerMatch && bridgeBearerMatch[1], 'failed to parse bridge invitation token')
    assert(
      !zonesSessionsDisk.includes(bridgeBearerMatch[1]),
      'B1 violation: zones-sessions.json leaked plaintext bridge bearer token'
    )

    // 5. Select "书房", load library queue + toggle EQ DSP + verify signal path
    const studyIdx = afterLiving.zones.findIndex((item) => item.id === studyZone.id)
    await scrollPageTop()
    await click(`zone-card-${studyIdx}`)
    await wait(() => zonesUi()?.selectedZoneId === studyZone.id, '书房 selected')
    await click('zone-queue-load-btn')
    await wait(
      () => (zonesUi()?.zoneDetails?.[studyZone.id]?.queueTotal ?? 0) >= 2,
      '书房 queue loaded from silent library'
    )
    await click('zone-dsp-eq')
    await wait(
      () => zonesUi()?.zoneDetails?.[studyZone.id]?.dsp?.eqEnabled === true,
      '书房 EQ enabled'
    )
    const studyPath = zonesUi().zoneDetails[studyZone.id].signalPath
    assert(studyPath.nodes.some((n) => n.id === 'dsp' && n.value.includes('EQ')), 'EQ reflected in signal path')
    shots.zoneDetail = snap('05-zone-detail-signal-path.png')

    // 6. Dialog #4: ZoneHandoffDialog ("书房" -> "客厅")
    await scrollPageTop()
    await click('zone-handoff-btn')
    await wait(() => zonesUi()?.activeDialog?.kind === 'handoff', 'Handoff dialog open')
    const handoffTargets = zonesUi().zones.filter((z) => z.id !== studyZone.id)
    const livingTargetIdx = handoffTargets.findIndex((z) => z.id === livingZone.id)
    assert(livingTargetIdx >= 0, '客厅 handoff target missing')
    await click(`zone-dlg-handoff-target-${livingTargetIdx}`, { inDialog: true })
    shots.dialogHandoff = snap('06-dialog-handoff.png')
    await click('zone-dlg-submit', { inDialog: true })
    await wait(
      () => !zonesUi()?.activeDialog && (zonesUi()?.zoneDetails?.[livingZone.id]?.queueTotal ?? 0) >= 2,
      'Handoff copied queue to 客厅'
    )

    // 7. Dialog #5: SyncGroupComposerDialog -> create "双房同步" with 书房 + 客厅
    await scrollPageTop()
    await click('zone-compose')
    await wait(() => zonesUi()?.activeDialog?.kind === 'composeGroup', 'Compose group dialog open')
    const ungrouped = zonesUi().zones.filter((z) => !z.groupId)
    const desired = new Set([studyZone.id, livingZone.id])
    for (let i = 0; i < ungrouped.length; i++) {
      const zid = ungrouped[i].id
      const curMembers =
        zonesUi().activeDialog.selected_member_ids ||
        zonesUi().activeDialog.selectedMemberIds ||
        []
      const isSelected = curMembers.includes(zid)
      if (isSelected !== desired.has(zid)) {
        await click(`zone-dlg-comp-member-${i}`, { inDialog: true })
        await sleep(80)
      }
    }
    await typeInto('zone-dlg-comp-name', '双房同步', { inDialog: true })
    // Scroll dialog body back to top so 07-dialog-compose-group.png clearly shows
    // unbridged local's amber "需要输出桥" badge AND pinned unclipped footer buttons!
    for (let i = 0; i < 4; i++) {
      call('--scroll', win.hwnd, child.pid, Math.round(win.width * 0.50), Math.round(win.height * 0.42), 500)
      await sleep(70)
    }
    await sleep(140)
    shots.dialogComposeGroup = snap('07-dialog-compose-group.png')
    await click('zone-dlg-submit', { inDialog: true })
    const afterGroup = await wait(
      () => (!zonesUi()?.activeDialog && (zonesUi()?.syncGroups?.length ?? 0) === 1 ? zonesUi() : null),
      'SyncGroup created'
    )
    const group = afterGroup.syncGroups[0]
    assert.equal(group.name, '双房同步')
    const syncGroupsDisk = fs.readFileSync(path.join(dataDir, 'audio-sync-groups.json'), 'utf8')
    assert(syncGroupsDisk.includes('双房同步'), 'audio-sync-groups.json missing persisted group')

    // 3-mode AutoMix (off -> natural -> dj)
    await click('grp-automix-natural')
    await wait(() => zonesUi()?.groupDetails?.[group.id]?.automixMode === 'natural', 'AutoMix natural')
    await click('grp-automix-dj')
    await wait(() => zonesUi()?.groupDetails?.[group.id]?.automixMode === 'dj', 'AutoMix dj')
    shots.syncGroupActive = snap('08-sync-group-active.png')

    // 8. Dialog #6 (SyncGroupDissolveDialog) & Dialog #3 (ZoneRemoveDialog)
    await scrollPageTop()
    await click('zone-dissolve-open-btn')
    await wait(() => zonesUi()?.activeDialog?.kind === 'dissolveGroup', 'Dissolve group dialog open')
    shots.dialogDissolveGroup = snap('09-dialog-dissolve-group.png')
    await click('zone-dlg-submit', { inDialog: true })
    await wait(() => !zonesUi()?.activeDialog && zonesUi()?.syncGroups?.length === 0, 'SyncGroup dissolved')

    const livingIdxNow = zonesUi().zones.findIndex((z) => z.id === livingZone.id)
    await scrollPageTop()
    await click(`zone-card-${livingIdxNow}`)
    await wait(() => zonesUi()?.selectedZoneId === livingZone.id, '客厅 selected for remove')
    await click('zone-remove-open-btn')
    await wait(() => zonesUi()?.activeDialog?.kind === 'remove', 'Remove dialog open')
    shots.dialogRemoveZone = snap('10-dialog-remove-zone.png')
    await click('zone-dlg-submit', { inDialog: true })
    await wait(
      () => !zonesUi()?.activeDialog && !zonesUi()?.zones?.some((z) => z.id === livingZone.id),
      '客厅 removed'
    )

    // 9. Cast discovery scan + F21 LAN Remote Control start + live HTTP/SSE/TLS protocol probes
    await click('zone-cast-scan')
    await wait(() => !zonesUi()?.castScanning && zonesUi()?.notice?.includes('已扫描投送设备'), 'Cast scan completed')

    await click('remote-en-sw')
    const remoteUp = await wait(
      () => (zonesUi()?.remote?.running && zonesUi()?.remote?.pin ? zonesUi() : null),
      'LAN Remote started'
    )
    const pin1 = remoteUp.remote.pin
    assert.equal(remoteUp.remote.port, remotePort)
    assert(remoteUp.remote.urls.length >= 1, 'Remote URLs should be populated')
    assert(remoteUp.remote.qrDataUri?.startsWith('data:image/'), 'Remote QR data URI should be populated')
    shots.remoteRunning = snap('11-remote-control-running.png')

    // 9a. Static Web App routes (P4 fix) + CORS headers
    const rIdx = await httpRequest({
      port: remotePort,
      reqPath: '/',
      headers: { Origin: `http://127.0.0.1:${remotePort}` }
    })
    assert.equal(rIdx.status, 200, 'GET / failed')
    assert(String(rIdx.headers['content-type']).includes('text/html'))
    assert(String(rIdx.headers['cache-control']).includes('no-cache'))
    assert(rIdx.headers['access-control-allow-origin'], 'CORS header missing on static /')
    assert(rIdx.text.includes('remote.js'))

    const rJs = await httpRequest({ port: remotePort, reqPath: '/remote.js' })
    assert.equal(rJs.status, 200, 'GET /remote.js failed')
    assert(String(rJs.headers['content-type']).includes('application/javascript'))
    assert(rJs.text.includes('too_many_pair_attempts'))

    const rCss = await httpRequest({ port: remotePort, reqPath: '/remote.css' })
    assert.equal(rCss.status, 200, 'GET /remote.css failed')
    assert(String(rCss.headers['content-type']).includes('text/css'))

    // 9b. GET /api/status completeness + B5 TLS approval-v2 verification
    const rStatus = await httpRequest({ port: remotePort, reqPath: '/api/status' })
    assert.equal(rStatus.status, 200)
    assert.equal(rStatus.json.tls, true, 'remote server must expose TLS')
    assert.equal(rStatus.json.pairingMode, 'approval-v2', 'remote server must use approval-v2')
    assert.equal(rStatus.json.protocolVersion, 1)
    assert.equal(rStatus.json.coreBridgeVersion, 1)
    assert.equal(rStatus.json.zones, true)
    assert(Array.isArray(rStatus.json.capabilities?.queries))
    assert(Array.isArray(rStatus.json.capabilities?.commands))

    // 9c. PIN Pair + Browser SSE + Browse schemas + playMode "single" + 409 queue_changed + Canonical RPC
    const rPair = await httpRequest({
      port: remotePort,
      method: 'POST',
      reqPath: '/api/pair',
      body: { pin: pin1 }
    })
    assert.equal(rPair.status, 200)
    const webToken = rPair.json.token
    assert(webToken, 'PIN pair token missing')

    const webSse = openSseStream({
      protocol: 'http',
      port: remotePort,
      reqPath: `/api/events?token=${encodeURIComponent(webToken)}`
    })
    activeSse.push(webSse)
    await webSse.waitFor((s) => s.buffer.includes('event: state'), 'initial web SSE state')

    const rLib = await httpRequest({
      port: remotePort,
      reqPath: '/api/browse?view=library&offset=0&limit=10',
      headers: { Authorization: `Bearer ${webToken}` }
    })
    assert.equal(rLib.status, 200)
    assert(rLib.json.total >= 2, `expected >= 2 silent library tracks, got ${rLib.json.total}`)
    const firstTrackId = rLib.json.items[0].id

    const rPlay = await httpRequest({
      port: remotePort,
      method: 'POST',
      reqPath: '/api/command',
      headers: { Authorization: `Bearer ${webToken}` },
      body: { action: 'playTrack', id: firstTrackId }
    })
    assert.equal(rPlay.status, 200)

    const rMode = await httpRequest({
      port: remotePort,
      method: 'POST',
      reqPath: '/api/command',
      headers: { Authorization: `Bearer ${webToken}` },
      body: { action: 'setPlayMode', mode: 'single' }
    })
    assert.equal(rMode.status, 200)

    const rState = await httpRequest({
      port: remotePort,
      reqPath: '/api/state',
      headers: { Authorization: `Bearer ${webToken}` }
    })
    assert.equal(rState.status, 200)
    assert.equal(rState.json.playMode, 'single')

    const rCas = await httpRequest({
      port: remotePort,
      method: 'POST',
      reqPath: '/api/command',
      headers: { Authorization: `Bearer ${webToken}` },
      body: { action: 'jumpQueue', index: 0, revision: 999999 }
    })
    assert.equal(rCas.status, 409)
    assert.equal(rCas.json.error, 'queue_changed')

    const rQueue = await httpRequest({
      port: remotePort,
      reqPath: '/api/browse?view=queue&offset=0&limit=10',
      headers: { Authorization: `Bearer ${webToken}` }
    })
    assert.equal(rQueue.status, 200)
    assert(typeof rQueue.json.revision === 'number')
    assert(rQueue.json.items.length >= 1)
    assert(typeof rQueue.json.items[0].index === 'number')

    const rRpc = await httpRequest({
      port: remotePort,
      method: 'POST',
      reqPath: '/api/core/rpc',
      headers: { Authorization: `Bearer ${webToken}` },
      body: { requestId: 'm5b-rpc-1', name: 'core.getSnapshot', args: [] }
    })
    assert.equal(rRpc.status, 200)
    assert.equal(rRpc.json.ok, true)
    assert.equal(rRpc.json.requestId, 'm5b-rpc-1')
    assert(Array.isArray(rRpc.json.result.zones.zones))

    // B4: Advertised `zones.queue.page` & TLS-gated `providers.session`
    const rRpcZoneQueue = await httpRequest({
      port: remotePort,
      method: 'POST',
      reqPath: '/api/core/rpc',
      headers: { Authorization: `Bearer ${webToken}` },
      body: {
        requestId: 'm5b-rpc-zqp',
        name: 'zones.queue.page',
        params: { zoneId: studyZone.id, offset: 0, limit: 10 }
      }
    })
    assert.equal(rRpcZoneQueue.status, 200)
    assert.equal(rRpcZoneQueue.json.ok, true)
    assert(rRpcZoneQueue.json.result.total >= 2, 'zones.queue.page should return studyZone queue')
    assert(Array.isArray(rRpcZoneQueue.json.result.items))

    const rProvPlain = await httpRequest({
      protocol: 'http',
      port: remotePort,
      method: 'POST',
      reqPath: '/api/core/rpc',
      headers: { Authorization: `Bearer ${webToken}` },
      body: { requestId: 'm5b-rpc-prov-plain', name: 'providers.session', params: {} }
    })
    assert.equal(rProvPlain.status, 401, 'plaintext providers.session must fail with 401')
    assert.equal(rProvPlain.json?.error, 'tls_required')

    const rProvTls = await httpRequest({
      protocol: 'https',
      port: remotePort,
      method: 'POST',
      reqPath: '/api/core/rpc',
      headers: { Authorization: `Bearer ${webToken}` },
      body: { requestId: 'm5b-rpc-prov-tls', name: 'providers.session', params: {} }
    })
    assert.equal(rProvTls.status, 200, 'TLS providers.session must succeed')
    assert.equal(rProvTls.json?.ok, true)
    assert(Array.isArray(rProvTls.json?.result?.providers))
    assert(!rProvTls.text.toLowerCase().includes('cookie'), 'providers.session must never leak cookies')
    assert(!rProvTls.text.toLowerCase().includes('token'), 'providers.session must never leak tokens')

    // 9d. TLS approval-v2 commit-reveal pairing -> UI Allow -> Device SSE -> UI Revoke drops Device SSE
    const nonce = 'm5b-device-nonce-0001'
    const commitment = crypto.createHash('sha256').update(nonce).digest('base64url')
    const rDevReq = await httpRequest({
      protocol: 'https',
      port: remotePort,
      method: 'POST',
      reqPath: '/api/pair/requests',
      body: { deviceName: 'M5b Smoke Phone', commitment }
    })
    assert.equal(rDevReq.status, 202)
    const { requestId, claimSecret } = rDevReq.json

    const rDevRev = await httpRequest({
      protocol: 'https',
      port: remotePort,
      method: 'POST',
      reqPath: '/api/pair/reveal',
      body: { requestId, claimSecret, nonce }
    })
    assert.equal(rDevRev.status, 200)
    assert.equal(rDevRev.json.state, 'pending')

    await click('rem-ref')
    const pendingState = await wait(
      () => zonesUi()?.remote?.pairingRequests?.find((r) => r.id === requestId),
      'Pending TLS pairing request shown in GPUI'
    )
    assert(pendingState.verificationCode, 'GPUI desktop verification code missing')
    shots.remoteApproval = snap('12-remote-pairing-approval.png')

    await click('rem-allow-0')
    await wait(
      () => zonesUi()?.remote?.trustedDevices?.some((d) => d.name === 'M5b Smoke Phone'),
      'Trusted device added after UI Allow'
    )
    const rClaim = await httpRequest({
      protocol: 'https',
      port: remotePort,
      method: 'POST',
      reqPath: '/api/pair/claim',
      body: { requestId, claimSecret }
    })
    assert.equal(rClaim.status, 200)
    const devToken = rClaim.json.token
    assert(devToken, 'device token missing')

    const devSse = openSseStream({
      protocol: 'https',
      port: remotePort,
      reqPath: `/api/core/events?token=${encodeURIComponent(devToken)}`
    })
    activeSse.push(devSse)
    await devSse.waitFor((s) => s.buffer.includes('event: state'), 'initial device SSE state')

    // Revoke device via GPUI UI -> device SSE MUST immediately receive paired:false and close!
    await click('rem-rev-0')
    await devSse.waitFor(
      (s) => s.buffer.includes('event: auth') && s.buffer.includes('"paired":false') && s.closed,
      'Device SSE revoked and closed immediately'
    )

    // 9e. Rotate PIN via GPUI UI -> browser SSE MUST immediately receive paired:false and close!
    await click('rem-rot-pin')
    await webSse.waitFor(
      (s) => s.buffer.includes('event: auth') && s.buffer.includes('"paired":false') && s.closed,
      'Web SSE revoked and closed immediately on PIN rotate'
    )
    await wait(
      () =>
        zonesUi()?.remote?.pin &&
        zonesUi().remote.pin !== pin1 &&
        zonesUi().remote.clientCount === 0,
      'PIN rotated and 0 clients connected in UI'
    )
    shots.remoteAfterRotate = snap('13-remote-after-rotate.png')

    // Stop playback (silent) & close cleanly
    await closeApp()

    const report = {
      passed: true,
      silentAudioEnforced: true,
      nonIntrusiveDesktopEnforced: true,
      remotePort,
      zonesCreated: ['书房', '客厅'],
      syncGroupPersisted: true,
      allSixDialogsVerified: true,
      p4StaticRoutesVerified: true,
      tlsApprovalV2AndSseRevocationVerified: true,
      screenshots: shots
    }
    fs.writeFileSync(path.join(out, 'result.json'), JSON.stringify(report, null, 2))
    console.log(JSON.stringify(report, null, 2))
  } catch (err) {
    fs.writeFileSync(
      path.join(out, 'failure.json'),
      JSON.stringify(
        {
          error: String(err?.stack || err),
          ui: { page: ui()?.page, tool: ui()?.tool, dialog: ui()?.dialog },
          zones: zonesUi(),
          controls: Object.keys(ui()?.elements ?? {})
        },
        null,
        2
      )
    )
    throw err
  } finally {
    for (const s of activeSse) s.close()
    if (child && child.exitCode === null) {
      try {
        await closeApp()
      } catch {
        try {
          child.kill()
        } catch {}
      }
    }
  }
}

main().catch((err) => {
  console.error(err)
  process.exitCode = 1
})
