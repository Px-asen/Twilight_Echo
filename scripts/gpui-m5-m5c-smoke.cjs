'use strict'
// M5c Live E2E Smoke Gate (F23 Plugins, Experiences, Official SDK Parity, Plugin Center,
// Rhine Lab Archive Live Actions, E2E-M4 P3 Auto-Hydration, and P5 Search TrackInfoDialog).
// STRICT INVARIANTS:
//   - SILENT AUDIO ONLY: all generated WAVs are all-zero PCM (amplitude: 0, freqHz: 0),
//     softwareVolume: 0, volumeCeiling: 0.
//   - NON-INTRUSIVE DESKTOP: TWILIGHT_CAPTURE_KEEP_POINTER=1, capture_client.exe
//     (PrintWindow + PostMessageW + SW_SHOWNOACTIVATE), zero foreground/cursor hijacking,
//     all child processes & servers cleaned up in `finally`.

const fs = require('node:fs')
const path = require('node:path')
const http = require('node:http')
const crypto = require('node:crypto')
const assert = require('node:assert/strict')
const { spawn, execFileSync } = require('node:child_process')
const { once } = require('node:events')

const root = path.resolve(__dirname, '..')
const out = path.resolve(
  process.argv[2] ?? path.join(root, '.cache/m5c-smoke', String(Date.now()))
)
assert(!fs.existsSync(out), `use a fresh output directory: ${out}`)

const profile = path.join(out, 'profile')
const dataDir = path.join(profile, 'data')
const musicDir = path.join(out, 'music')
const auditPath = path.join(profile, 'audit.json')
const sessionPath = path.join(profile, 'audit.session.json')
const pluginsAuditPath = path.join(profile, 'audit.plugins.json')
fs.mkdirSync(dataDir, { recursive: true })
fs.mkdirSync(musicDir, { recursive: true })

const exe =
  process.env.TWILIGHT_GPUI_EXECUTABLE ||
  path.join(root, 'target/release/twilight-echo-gpui.exe')
const helper = path.join(root, 'target/debug/examples/capture_client.exe')

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

function createSilentWavBuffer(sampleRate = 44100, durationMs = 1400) {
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

// Standard CRC-32 + uncompressed STORE ZIP builder for `.tep` test packages (zero external deps).
const CRC_TABLE = (() => {
  const t = new Uint32Array(256)
  for (let i = 0; i < 256; i++) {
    let c = i
    for (let k = 0; k < 8; k++) c = (c & 1) !== 0 ? 0xedb88320 ^ (c >>> 1) : c >>> 1
    t[i] = c >>> 0
  }
  return t
})()

function crc32(buf) {
  let c = 0xffffffff
  for (let i = 0; i < buf.length; i++) c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8)
  return (c ^ 0xffffffff) >>> 0
}

function buildZipBuffer(files) {
  const localParts = []
  const centralParts = []
  let offset = 0
  for (const { name, content } of files) {
    const nameBuf = Buffer.from(name, 'utf8')
    const dataBuf = Buffer.isBuffer(content) ? content : Buffer.from(content, 'utf8')
    const crc = crc32(dataBuf)

    const lh = Buffer.alloc(30)
    lh.writeUInt32LE(0x04034b50, 0)
    lh.writeUInt16LE(20, 4)
    lh.writeUInt16LE(0, 6)
    lh.writeUInt16LE(0, 8)
    lh.writeUInt16LE(0, 10)
    lh.writeUInt16LE(0, 12)
    lh.writeUInt32LE(crc, 14)
    lh.writeUInt32LE(dataBuf.length, 18)
    lh.writeUInt32LE(dataBuf.length, 22)
    lh.writeUInt16LE(nameBuf.length, 26)
    lh.writeUInt16LE(0, 28)
    localParts.push(lh, nameBuf, dataBuf)

    const ch = Buffer.alloc(46)
    ch.writeUInt32LE(0x02014b50, 0)
    ch.writeUInt16LE(20, 4)
    ch.writeUInt16LE(20, 6)
    ch.writeUInt16LE(0, 8)
    ch.writeUInt16LE(0, 10)
    ch.writeUInt16LE(0, 12)
    ch.writeUInt16LE(0, 14)
    ch.writeUInt32LE(crc, 16)
    ch.writeUInt32LE(dataBuf.length, 20)
    ch.writeUInt32LE(dataBuf.length, 24)
    ch.writeUInt16LE(nameBuf.length, 28)
    ch.writeUInt16LE(0, 30)
    ch.writeUInt16LE(0, 32)
    ch.writeUInt16LE(0, 34)
    ch.writeUInt16LE(0, 36)
    ch.writeUInt32LE(0, 38)
    ch.writeUInt32LE(offset, 42)
    centralParts.push(ch, nameBuf)

    offset += lh.length + nameBuf.length + dataBuf.length
  }
  const cdBuf = Buffer.concat(centralParts)
  const eocd = Buffer.alloc(22)
  eocd.writeUInt32LE(0x06054b50, 0)
  eocd.writeUInt16LE(0, 4)
  eocd.writeUInt16LE(0, 6)
  eocd.writeUInt16LE(files.length, 8)
  eocd.writeUInt16LE(files.length, 10)
  eocd.writeUInt32LE(cdBuf.length, 12)
  eocd.writeUInt32LE(offset, 16)
  eocd.writeUInt16LE(0, 20)
  return Buffer.concat([...localParts, cdBuf, eocd])
}

function canonicalJson(val) {
  if (val === null) return 'null'
  if (typeof val === 'boolean' || typeof val === 'number') return JSON.stringify(val)
  if (typeof val === 'string') return JSON.stringify(val)
  if (Array.isArray(val)) return '[' + val.map(canonicalJson).join(',') + ']'
  const keys = Object.keys(val).sort()
  return '{' + keys.map((k) => `${JSON.stringify(k)}:${canonicalJson(val[k])}`).join(',') + '}'
}

function sha256Hex(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex')
}

async function main() {
  // 1. Seed silent all-zero WAV fixture for Search P5 & Rhine Lab Archive.
  fs.writeFileSync(
    path.join(musicDir, '01-m5c-rhine-silent.wav'),
    createSilentWavBuffer(44100, 1400)
  )

  // 2. Pre-seed unpacked dev plugin (`com.m5c.smoke.probe`) exercising activate/deactivate,
  //    settings schema, rotating disk logs, UI contributions, and declarative experience roundtrip.
  const probeDir = path.join(dataDir, 'plugins', 'com.m5c.smoke.probe', '1.0.0')
  fs.mkdirSync(probeDir, { recursive: true })
  fs.writeFileSync(
    path.join(probeDir, 'plugin.json'),
    JSON.stringify(
      {
        id: 'com.m5c.smoke.probe',
        name: 'M5c Smoke Probe',
        version: '1.0.0',
        description: 'Live smoke plugin for M5c settings, logs, lifecycle, and declarative UI',
        author: 'M5c Verification',
        license: 'MIT',
        type: ['ui', 'tool'],
        main: 'index.js',
        engines: { twilightEcho: '>=0.1.0' },
        apiVersion: 4,
        permissions: ['ui:inject', 'settings', 'clipboard', 'library:read'],
        contributes: {
          settings: {
            properties: {
              greeting: {
                type: 'string',
                title: '欢迎文案',
                description: '用于验证插件设置持久化',
                default: 'hello-m5c'
              },
              apiToken: {
                type: 'secret',
                title: 'DPAPI 密钥令牌',
                description: '敏感字段应通过 DPAPI/AES-GCM 加密存储'
              },
              autoSync: {
                type: 'boolean',
                title: '自动同步状态',
                default: true
              }
            }
          }
        }
      },
      null,
      2
    )
  )
  fs.writeFileSync(
    path.join(probeDir, 'index.js'),
    `
let clicks = 0;
function makeSchema() {
  return {
    version: 1,
    title: "M5c Declarative Experience",
    state: { clicks: clicks, mode: "live" },
    root: {
      kind: "column",
      gap: 12,
      children: [
        { kind: "text", value: "M5c 声明式交互计数: " + clicks },
        { kind: "button", label: "递增计数 (+1)", actionId: "bump-click", tone: "accent" }
      ]
    }
  };
}
export async function activate(context) {
  context.logger.info("m5c-smoke-activate-ok");
  twilight.ui.register({ id: "smoke-page", kind: "sidebarPage", title: "Smoke 页面", command: "smoke.ping" });
  twilight.ui.register({ id: "smoke-tb", kind: "titleBarButton", title: "Smoke 按钮", command: "smoke.ping" });
  await twilight.ui.pushExperienceSchema("smoke-exp", makeSchema());
  twilight.ui.onExperienceAction(async (ev) => {
    if (ev.actionId === "bump-click") {
      clicks += 1;
      context.logger.info("m5c-smoke-exp-click-" + clicks);
      await twilight.ui.pushExperienceSchema("smoke-exp", makeSchema());
      return { clicks: clicks };
    }
    return { ok: true };
  });
  twilight.ui.onCommand("smoke.ping", async () => ({ ok: true, clicks: clicks }));
}
export async function deactivate(context) {
  context.logger.info("m5c-smoke-deactivate-ok");
}
`
  )

  // 3. Pre-seed Rhine Lab Archive experience (`bridgeVersion: 2`, `main: null`) so Rhine Lab
  //    can be opened directly from the Installed Plugins page.
  const rhineDir = path.join(dataDir, 'plugins', 'com.twilightecho.experience.rhine-lab', '1.0.0')
  fs.mkdirSync(path.join(rhineDir, 'experience'), { recursive: true })
  fs.writeFileSync(
    path.join(rhineDir, 'experience', 'index.html'),
    '<!doctype html><html><body>Rhine Lab</body></html>'
  )
  fs.writeFileSync(
    path.join(rhineDir, 'plugin.json'),
    JSON.stringify(
      {
        id: 'com.twilightecho.experience.rhine-lab',
        name: 'Rhine Lab 物理介质档案馆',
        version: '1.0.0',
        description: '莱茵生命物理黑胶/CD 3D 唱盘与发行档案体验',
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
      },
      null,
      2
    )
  )

  // 4. Build ephemeral Ed25519 keypair + valid `.tep` + tampered `.tep` served over loopback HTTP.
  const { publicKey, privateKey } = crypto.generateKeyPairSync('ed25519')
  const publicKeyPem = publicKey.export({ type: 'spki', format: 'pem' })
  const keyId = 'm5c-smoke-pub-1'
  const trustedPublishersPath = path.join(profile, 'trusted-publishers.json')
  fs.writeFileSync(
    trustedPublishersPath,
    JSON.stringify(
      {
        schemaVersion: 1,
        keys: [
          {
            keyId,
            publisherName: 'M5c Ephemeral Publisher',
            publicKeyPem
          }
        ],
        revokedKeyIds: []
      },
      null,
      2
    )
  )

  const validManifest = {
    id: 'com.m5c.market.valid',
    name: 'M5c Signed Extension',
    version: '1.0.0',
    description: 'Ed25519 signed & SHA-256 verified marketplace test plugin',
    author: 'M5c Ephemeral Publisher',
    license: 'MIT',
    type: ['tool'],
    main: 'index.js',
    engines: { twilightEcho: '>=0.1.0' },
    apiVersion: 4,
    permissions: ['settings']
  }
  const validTepBuf = buildZipBuffer([
    { name: 'plugin.json', content: JSON.stringify(validManifest, null, 2) },
    {
      name: 'index.js',
      content: `export async function activate(ctx){ctx.logger.info("market-valid-activated");}
export async function deactivate(ctx){ctx.logger.info("market-valid-deactivated");}`
    }
  ])
  const validSha = sha256Hex(validTepBuf)

  const tamperedManifest = {
    id: 'com.m5c.market.tampered',
    name: 'M5c Tampered Package',
    version: '1.0.0',
    description: 'Intentionally mismatched SHA-256 to prove tamper rejection',
    author: 'Untrusted Mirror',
    license: 'MIT',
    type: ['tool'],
    main: 'index.js',
    engines: { twilightEcho: '>=0.1.0' },
    apiVersion: 4,
    permissions: ['settings']
  }
  const tamperedTepBuf = buildZipBuffer([
    { name: 'plugin.json', content: JSON.stringify(tamperedManifest, null, 2) },
    { name: 'index.js', content: 'export async function activate(){}' }
  ])

  let marketServer = null
  let child = null
  let win = null
  let lastUi = null
  let lastPlugins = null

  try {
    let marketBase = ''
    marketServer = http.createServer((req, res) => {
      if (req.url === '/plugins.json') {
        const signEntry = (entryObj) => {
          const payload = canonicalJson({
            entry: entryObj,
            indexOrigin: marketBase,
            schemaVersion: 1
          })
          const sigB64 = crypto
            .sign(null, Buffer.from(payload, 'utf8'), privateKey)
            .toString('base64')
          return {
            ...entryObj,
            publisherSignature: {
              schemaVersion: 1,
              algorithm: 'ed25519',
              keyId,
              value: sigB64
            }
          }
        }
        const validEntry = signEntry({
          ...validManifest,
          sourceUrl: `${marketBase}/packages/valid.tep`,
          checksumSha256: validSha,
          tags: ['m5c', 'signed'],
          verified: true
        })
        const tamperedEntry = {
          ...tamperedManifest,
          sourceUrl: `${marketBase}/packages/tampered.tep`,
          checksumSha256: '0'.repeat(64), // deliberate SHA-256 tamper!
          tags: ['tampered'],
          verified: false
        }
        const body = JSON.stringify([validEntry, tamperedEntry])
        res.writeHead(200, { 'Content-Type': 'application/json', ETag: '"m5c-v1"' })
        res.end(body)
        return
      }
      if (req.url === '/packages/valid.tep') {
        res.writeHead(200, { 'Content-Type': 'application/octet-stream' })
        res.end(validTepBuf)
        return
      }
      if (req.url === '/packages/tampered.tep') {
        res.writeHead(200, { 'Content-Type': 'application/octet-stream' })
        res.end(tamperedTepBuf)
        return
      }
      res.writeHead(404)
      res.end('not found')
    })
    marketServer.listen(0, '127.0.0.1')
    await once(marketServer, 'listening')
    const port = marketServer.address().port
    marketBase = `http://127.0.0.1:${port}`

    // 5. Seed silent settings.json (`softwareVolume: 0`, `volumeCeiling: 0`).
    fs.writeFileSync(
      path.join(dataDir, 'settings.json'),
      JSON.stringify({
        language: 'zh-CN',
        theme: 'dark',
        onboardingCompleted: true,
        homePageMode: 'local',
        startupHomePage: 'local',
        softwareVolume: 0,
        audioDeviceProfiles: { activeProfileId: 'default', volumeCeiling: 0, profiles: [] },
        libraryFolders: [musicDir],
        watchLibrary: false,
        windowTransparency: false,
        developerMode: true,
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
      })
    )

    const env = {
      ...process.env,
      TWILIGHT_GPUI_PROFILE: profile,
      TWILIGHT_GPUI_AUDIT_STATE: auditPath,
      TWILIGHT_CAPTURE_KEEP_POINTER: '1',
      TWILIGHT_PLUGIN_INDEX_URL: `${marketBase}/plugins.json`,
      TWILIGHT_TRUSTED_PUBLISHERS_PATH: trustedPublishersPath
    }
    const call = (...args) =>
      execFileSync(helper, args.map(String), {
        encoding: 'utf8',
        windowsHide: true,
        env,
        timeout: 15000
      })

    const ui = () => {
      try {
        const s = JSON.parse(fs.readFileSync(auditPath, 'utf8'))
        if (s.pid === child?.pid) lastUi = s
      } catch {}
      return lastUi?.pid === child?.pid ? lastUi : null
    }
    const pluginsUi = () => {
      try {
        lastPlugins = JSON.parse(fs.readFileSync(pluginsAuditPath, 'utf8'))
      } catch {}
      return lastPlugins
    }
    const wait = async (fn, label, timeoutMs = 30000) => {
      const end = Date.now() + timeoutMs
      while (Date.now() < end) {
        if (child?.exitCode != null) throw new Error(`app exited (${child.exitCode}) during ${label}`)
        const v = await fn()
        if (v) return v
        await sleep(140)
      }
      throw new Error(`timed out: ${label}`)
    }
    const snap = (name) => {
      const target = path.join(out, name)
      call(win.hwnd, win.pid ?? child.pid, win.width, win.height, target)
      return target
    }
    const click = async (id, { rightClick = false, inModal = false, maxScrolls = 8 } = {}) => {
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
        const bottomGuard = win.height - Math.round((105 * win.dpi) / 96)
        if (!inModal && !id.startsWith('tb-') && (y > bottomGuard || y < topGuard) && scrolls < maxScrolls) {
          scrolls++
          call(
            '--scroll',
            win.hwnd,
            child.pid,
            Math.round(win.width * 0.55),
            Math.round(win.height * 0.5),
            y > win.height / 2 ? -520 : 520
          )
          await sleep(200)
          continue
        }
        call(rightClick ? '--client-right-click' : '--client-click', win.hwnd, child.pid, x, y)
        await sleep(180)
        return
      }
    }

    const logFd = fs.openSync(path.join(out, 'gpui.log'), 'w')
    child = spawn(exe, [], {
      cwd: root,
      env,
      windowsHide: false,
      stdio: ['ignore', logFd, logFd]
    })
    fs.closeSync(logFd)

    win = await wait(() => {
      const list = JSON.parse(call('--list', child.pid))
      return list.find((w) => /^Twilight\s?Echo(?: GPUI)?$/i.test(w.title) && w.width > 500)
    }, 'GPUI window')

    await wait(() => {
      try {
        const s = JSON.parse(fs.readFileSync(sessionPath, 'utf8'))
        return s.ready && ui()?.pid === child.pid
      } catch {
        return false
      }
    }, 'GPUI session ready')

    const wPx = Math.round((1280 * win.dpi) / 96)
    const hPx = Math.round((840 * win.dpi) / 96)
    call('--prepare-only', win.hwnd, child.pid, wPx, hPx)
    win.width = wPx
    win.height = hPx

    // Scan silent all-zero WAV into isolated SQLite library so Search P5 & Rhine Lab have live local track data.
    await click('tb-settings')
    await click('settings-nav-library')
    await wait(
      () => ui()?.tool === 'Settings' && ui()?.settingsSection === 'library',
      'Library settings open'
    )
    if (!ui()?.diagnosticsOpen) await click('settings-scan-toggle')
    await click('settings-scan-library')
    await wait(
      () => ui()?.scan?.state === 'completed' && (ui()?.libraryCount ?? 0) >= 1,
      'local silent track indexed',
      25000
    )

    // --- STEP 1: P3 Auto-Hydration on Plugins Page ---
    await click('tb-plugins')
    const hydrated = await wait(
      () => {
        const p = pluginsUi()
        return (
          ui()?.tool === 'Plugins' &&
          p?.hydrated === true &&
          p.installed?.some((x) => x.id === 'com.twilightecho.provider.ncm' && x.builtIn === true) &&
          p.installed?.some((x) => x.id === 'com.m5c.smoke.probe') &&
          p.installed?.some((x) => x.id === 'com.twilightecho.experience.rhine-lab') &&
          p
        )
      },
      'P3 auto-hydration with bundled NCM + dev probe + Rhine Lab'
    )
    assert(hydrated.installedCount >= 3, 'expected >=3 installed plugins hydrated')
    await sleep(300)
    snap('01-plugins-installed.png')

    // --- STEP 2: Market Refresh + Ed25519 Verification + SHA-256 Tamper Rejection + Install Confirm Modal ---
    await click('plug-tab-1')
    await click('plug-refresh-market')
    const marketSnap = await wait(() => {
      const p = pluginsUi()
      return (
        p?.market?.some((m) => m.id === 'com.m5c.market.valid' && m.signatureStatus === 'valid') &&
        p?.market?.some((m) => m.id === 'com.m5c.market.tampered') &&
        p
      )
    }, 'loopback Ed25519 market entries loaded')
    assert(marketSnap.marketCount >= 2)
    assert.equal(
      marketSnap.indexStatus?.originVerified,
      false,
      'custom loopback HTTP index must NOT claim originVerified=true'
    )
    await sleep(250)
    snap('02-plugins-market.png')

    // Tampered SHA-256 install MUST fail cleanly with error, clear stale notice, and NOT open install confirm!
    await click('mkt-inst-com.m5c.market.tampered')
    const tamperRes = await wait(
      () => pluginsUi()?.error && !(pluginsUi()?.busyIds || []).includes('com.m5c.market.tampered') && pluginsUi(),
      'tampered SHA-256 rejected cleanly'
    )
    assert.equal(tamperRes.activeModalKind, null, 'tampered package must not open install confirm modal')
    assert.equal(tamperRes.notice, null, 'stale green notice must be cleared when error banner is shown')
    await sleep(200)
    snap('03-market-tamper-rejected.png')

    // Valid Ed25519 signed `.tep` opens PluginInstallConfirmModal with SHA-256 & publisher evidence!
    await click('mkt-inst-com.m5c.market.valid')
    const confirmModal = await wait(
      () => pluginsUi()?.activeModalKind === 'install-confirm' && pluginsUi(),
      'PluginInstallConfirmModal opened'
    )
    assert.equal(confirmModal.activeModal.pluginId, 'com.m5c.market.valid')
    assert.equal(confirmModal.activeModal.signatureStatus, 'valid')
    assert.equal(confirmModal.activeModal.official, false, 'custom publisher signed package must not be mislabeled official=true')
    assert.equal(confirmModal.activeModal.sha256, validSha)
    assert.equal(confirmModal.activeModal.publisher, 'M5c Ephemeral Publisher')
    await sleep(250)
    snap('04-modal-install-confirm.png')

    await click('plug-modal-install-confirm', { inModal: true })
    await wait(
      () =>
        pluginsUi()?.activeModalKind === null &&
        pluginsUi()?.installed?.some((p) => p.id === 'com.m5c.market.valid'),
      'signed market plugin committed to disk & hydrated'
    )
    const committedManifest = path.join(
      dataDir,
      'plugins',
      'com.m5c.market.valid',
      '1.0.0',
      'plugin.json'
    )
    assert(fs.existsSync(committedManifest), `expected committed plugin at ${committedManifest}`)

    // --- STEP 3: Enable/Disable Persistence + deactivate() Disk Log + Settings + Logs + Experience + Uninstall ---
    await click('plug-tab-0')
    await wait(() => ui()?.elements?.['plug-sw-com.m5c.smoke.probe'], 'installed tab visible')

    // Ensure probe plugin is enabled first (newly discovered dev plugins default to disabled until enabled),
    // verify dynamic sidebar contribution registered, then disable -> verify persisted state + deactivate() log,
    // then re-enable for settings/logs/experience!
    const probeInitial = pluginsUi()?.installed?.find((p) => p.id === 'com.m5c.smoke.probe')
    if (!probeInitial?.enabled) {
      await click('plug-sw-com.m5c.smoke.probe')
      await wait(
        () => pluginsUi()?.installed?.find((p) => p.id === 'com.m5c.smoke.probe')?.enabled === true,
        'probe plugin enabled initially'
      )
    }
    await wait(
      () =>
        (ui()?.navigationPages || []).some(
          (n) => n.id === 'plugin-page:com.m5c.smoke.probe:smoke-page'
        ),
      'dynamic plugin sidebarPage registered in navigationPages'
    )

    // Disable probe plugin -> verify persisted state + deactivate() written to disk log!
    await click('plug-sw-com.m5c.smoke.probe')
    await wait(
      () =>
        pluginsUi()?.installed?.find((p) => p.id === 'com.m5c.smoke.probe')?.enabled === false &&
        !(pluginsUi()?.busyIds || []).includes('com.m5c.smoke.probe') &&
        pluginsUi()?.notice?.includes('已停用'),
      'probe plugin disabled'
    )
    const statesPath = path.join(dataDir, 'plugin-data', 'plugin-states.json')
    const statesJson = JSON.parse(fs.readFileSync(statesPath, 'utf8'))
    assert.equal(
      statesJson.plugins?.['com.m5c.smoke.probe']?.enabled,
      false,
      'plugin-states.json persisted disabled'
    )
    const probeLogPath = path.join(dataDir, 'logs', 'plugins', 'com.m5c.smoke.probe.log')
    const probeLogDisk = fs.readFileSync(probeLogPath, 'utf8')
    assert(probeLogDisk.includes('m5c-smoke-activate-ok'), 'activate log missing on disk')
    assert(probeLogDisk.includes('m5c-smoke-deactivate-ok'), 'deactivate log missing on disk')
    assert(
      !ui()?.elements?.['plug-exp-com.m5c.smoke.probe'],
      'disabled plugin must hide Open Experience button'
    )

    // Re-enable probe plugin
    await click('plug-sw-com.m5c.smoke.probe')
    await wait(
      () =>
        pluginsUi()?.installed?.find((p) => p.id === 'com.m5c.smoke.probe')?.enabled === true &&
        !(pluginsUi()?.busyIds || []).includes('com.m5c.smoke.probe') &&
        pluginsUi()?.notice?.includes('已启用'),
      'probe plugin re-enabled'
    )

    // Settings Modal -> type DPAPI secret canary, save, verify redaction in audit.plugins.json & DPAPI encryption on disk!
    const secretCanary = 'M5C_DPAPI_CANARY_SECRET_9911'
    await click('plug-set-com.m5c.smoke.probe')
    await wait(() => pluginsUi()?.activeModalKind === 'settings', 'PluginSettingsModal opened')
    await click('plug-set-field-apiToken', { inModal: true })
    call('--text', win.hwnd, child.pid, secretCanary)
    await wait(
      () => pluginsUi()?.activeModal?.values?.apiToken === '[REDACTED]',
      'secret field redacted in audit.plugins.json after typing'
    )
    assert(
      !fs.readFileSync(pluginsAuditPath, 'utf8').includes(secretCanary),
      'audit.plugins.json must NEVER contain plaintext secret canary after typing'
    )
    await click('plug-set-field-autoSync', { inModal: true })
    await click('plug-settings-save', { inModal: true })
    const savedSettings = await wait(
      () => pluginsUi()?.activeModal?.notice?.includes('已保存') && pluginsUi(),
      'plugin settings saved'
    )
    assert.equal(savedSettings.activeModal.values.autoSync, false)
    assert.equal(savedSettings.activeModal.values.apiToken, '[REDACTED]')
    assert(
      !fs.readFileSync(pluginsAuditPath, 'utf8').includes(secretCanary),
      'audit.plugins.json must NEVER contain plaintext secret canary after save'
    )
    await sleep(200)
    snap('05-modal-settings.png')
    await click('plug-modal-close', { inModal: true })
    await wait(() => pluginsUi()?.activeModalKind === null, 'Settings modal closed')

    // Re-open Settings Modal -> verify secret stays redacted in audit.plugins.json & encrypted on disk!
    await click('plug-set-com.m5c.smoke.probe')
    const reopenedSettings = await wait(
      () =>
        pluginsUi()?.activeModalKind === 'settings' &&
        pluginsUi()?.activeModal?.values?.apiToken === '[REDACTED]' &&
        pluginsUi(),
      'reopened Settings modal keeps secret redacted'
    )
    assert.equal(reopenedSettings.activeModal.values.apiToken, '[REDACTED]')
    assert(
      !fs.readFileSync(pluginsAuditPath, 'utf8').includes(secretCanary),
      'audit.plugins.json must NEVER contain plaintext secret canary after reopen'
    )
    const probeSettingsDir = path.join(dataDir, 'plugin-data', 'settings', 'com.m5c.smoke.probe')
    const probeSecretsPath = path.join(probeSettingsDir, 'secrets.json')
    const probePlainPath = path.join(probeSettingsDir, 'settings.json')
    assert(fs.existsSync(probeSecretsPath), `expected DPAPI secrets.json at ${probeSecretsPath}`)
    const probeSecretsRaw = fs.readFileSync(probeSecretsPath, 'utf8')
    const probeSecretsJson = JSON.parse(probeSecretsRaw)
    assert(
      typeof probeSecretsJson.apiToken?.ciphertext === 'string' &&
        probeSecretsJson.apiToken.ciphertext.length > 0,
      'secrets.json must hold DPAPI ciphertext for apiToken'
    )
    assert(
      !probeSecretsRaw.includes(secretCanary),
      'secrets.json must NOT contain plaintext secret canary'
    )
    assert(fs.existsSync(probePlainPath), `expected settings.json at ${probePlainPath}`)
    const probePlainRaw = fs.readFileSync(probePlainPath, 'utf8')
    const probePlainJson = JSON.parse(probePlainRaw)
    assert.equal(probePlainJson.apiToken, undefined, 'settings.json must NOT contain apiToken key')
    assert(
      !probePlainRaw.includes(secretCanary),
      'settings.json must NOT contain plaintext secret canary'
    )
    await click('plug-modal-close', { inModal: true })
    await wait(() => pluginsUi()?.activeModalKind === null, 'Reopened settings modal closed')

    // Logs Modal -> verify disk log tail rendered
    await click('plug-log-com.m5c.smoke.probe')
    const logsModal = await wait(
      () =>
        pluginsUi()?.activeModalKind === 'logs' &&
        pluginsUi()?.activeModal?.content?.includes('m5c-smoke-deactivate-ok') &&
        pluginsUi(),
      'PluginLogsModal displays rotating disk log tail'
    )
    assert(logsModal.activeModal.logPath.endsWith('com.m5c.smoke.probe.log'))
    await sleep(200)
    snap('06-modal-logs.png')
    await click('plug-modal-close', { inModal: true })
    await wait(() => pluginsUi()?.activeModalKind === null, 'Logs modal closed')

    // Declarative Experience Overlay -> interactive button roundtrip (`clicks: 0 -> 1`)
    await click('plug-exp-com.m5c.smoke.probe')
    await wait(
      () => pluginsUi()?.activeExperience?.kind === 'declarative',
      'DeclarativeExperienceOverlay opened'
    )
    const expBtnId = await wait(() => {
      const els = ui()?.elements || {}
      return Object.keys(els).find((k) => k.startsWith('exp-btn-') && els[k]?.some((b) => b[2] > 0))
    }, 'declarative experience button')
    await click(expBtnId, { inModal: true })
    await wait(
      () =>
        (pluginsUi()?.activeExperience?.schema_json?.state?.clicks ??
          pluginsUi()?.activeExperience?.schemaJson?.state?.clicks) === 1,
      'declarative experience roundtrip incremented clicks to 1'
    )
    await sleep(200)
    snap('07-declarative-experience.png')
    await click('plug-exp-close', { inModal: true })
    await wait(() => pluginsUi()?.activeExperience === null, 'Experience overlay closed')

    // B3: Live click on rendered TitleBar plugin button (`tb-plug-com.m5c.smoke.probe-smoke-tb`)
    //     proving it invokes `smoke.ping` command AND opens the experience cleanly (including repeated click)!
    await click('tb-plug-com.m5c.smoke.probe-smoke-tb')
    const tbClick1 = await wait(
      () =>
        pluginsUi()?.notice?.includes('smoke.ping') &&
        pluginsUi()?.activeExperience?.kind === 'declarative' &&
        pluginsUi(),
      'TitleBar plugin button fired smoke.ping and opened experience'
    )
    assert(
      tbClick1.notice.includes('"clicks":1') || tbClick1.notice.includes('"ok":true'),
      `expected smoke.ping output in notice, got: ${tbClick1.notice}`
    )
    await sleep(200)
    snap('07b-titlebar-plugin-click.png')
    await click('plug-exp-close', { inModal: true })
    await wait(() => pluginsUi()?.activeExperience === null, 'Experience overlay closed after 1st TB click')

    // Second click proves repeated TitleBar plugin button clicks always re-trigger cleanly!
    await click('tb-plug-com.m5c.smoke.probe-smoke-tb')
    await wait(
      () => pluginsUi()?.activeExperience?.kind === 'declarative',
      'Repeated TitleBar plugin button click opened experience again'
    )
    await click('plug-exp-close', { inModal: true })
    await wait(() => pluginsUi()?.activeExperience === null, 'Experience overlay closed after 2nd TB click')

    // Uninstall Modal on market plugin with removeData=true -> removes dir while bundled NCM stays protected!
    await click('plug-del-com.m5c.market.valid')
    await wait(() => pluginsUi()?.activeModalKind === 'uninstall', 'PluginUninstallModal opened')
    await click('plug-uninstall-remove-data', { inModal: true })
    await wait(() => pluginsUi()?.activeModal?.removeData === true, 'removeData toggled on')
    await sleep(200)
    snap('08-modal-uninstall.png')
    await click('plug-uninstall-confirm', { inModal: true })
    await wait(
      () =>
        pluginsUi()?.activeModalKind === null &&
        !pluginsUi()?.installed?.some((p) => p.id === 'com.m5c.market.valid'),
      'market plugin uninstalled cleanly'
    )
    assert(!fs.existsSync(path.join(dataDir, 'plugins', 'com.m5c.market.valid')))
    assert(
      pluginsUi()?.installed?.some((p) => p.id === 'com.twilightecho.provider.ncm' && p.builtIn === true),
      'bundled NCM must remain installed & protected'
    )

    // --- STEP 4: Rhine Lab Archive Live Actions ---
    // B5 hides "打开界面" when disabled, so enable Rhine Lab first if needed.
    const rhineInitial = pluginsUi()?.installed?.find(
      (p) => p.id === 'com.twilightecho.experience.rhine-lab'
    )
    if (!rhineInitial?.enabled) {
      await click('plug-sw-com.twilightecho.experience.rhine-lab')
      await wait(
        () =>
          pluginsUi()?.installed?.find((p) => p.id === 'com.twilightecho.experience.rhine-lab')
            ?.enabled === true,
        'Rhine Lab plugin enabled'
      )
    }
    await click('plug-exp-com.twilightecho.experience.rhine-lab')
    await wait(
      () => ui()?.page === 'rhine-archive' && ui()?.tool == null && pluginsUi()?.rhineArchive?.trackCount >= 1,
      'Rhine Lab Archive opened with live local track'
    )
    await click('rhine-tone-btn')
    await click('rhine-media-1')
    await click('rhine-all-fetch')
    const rhineAfterFetch = await wait(
      () => pluginsUi()?.rhineArchive?.checkedAt != null && pluginsUi(),
      'Rhine Lab metadata lookup completed'
    )
    assert.equal(
      rhineAfterFetch.rhineArchive.mbStatus,
      'not-found',
      'untagged Unknown Album WAV must not fabricate MusicBrainz match'
    )
    assert.equal(
      rhineAfterFetch.rhineArchive.qqStatus,
      'not-found',
      'untagged Unknown Artist WAV must not fabricate QQ Credits match'
    )
    assert.equal(rhineAfterFetch.rhineArchive.error, null, 'non-error lookup notice must not set rhine.error')
    await click('rhine-console-toggle')
    await wait(() => pluginsUi()?.rhineArchive?.console?.open === true, 'Rhine Lab console opened')
    await click('rhine-play-toggle')
    await sleep(300)
    snap('09-rhine-archive.png')
    await click('rhine-exit')
    await wait(() => ui()?.page === 'local-home', 'exited Rhine Lab Archive cleanly')

    // --- STEP 5: P5 Search Context Menu -> TrackInfoDialog ---
    const searchNavId = ui()?.elements?.['nav-item-search']
      ? 'nav-item-search'
      : ui()?.elements?.['nav-child-search']
        ? 'nav-child-search'
        : null
    if (!searchNavId) {
      // Open sidebar if collapsed
      if (!ui()?.menuOpen) await click('tb-menu')
    }
    const resolvedSearchNav = await wait(() => {
      const els = ui()?.elements || {}
      return els['nav-item-search'] ? 'nav-item-search' : els['nav-child-search'] ? 'nav-child-search' : false
    }, 'search sidebar item')
    await click(resolvedSearchNav)
    await wait(() => ui()?.page === 'search', 'Search page opened')
    await click('streaming-unified-search')
    call('--text', win.hwnd, child.pid, '01-m5c-rhine-silent')
    await sleep(180)
    call('--key', win.hwnd, child.pid, 'enter')
    await wait(() => ui()?.elements?.['search-result-0'], 'search local track row rendered')
    await click('search-result-0', { rightClick: true })
    await wait(
      () => ui()?.elements?.['search-row-menu-0-item-2'],
      'search context menu opened with track-info'
    )
    await click('search-row-menu-0-item-2', { inModal: true })
    const dlgState = await wait(() => ui()?.dialog && ui(), 'TrackInfoDialog opened from Search context menu')
    assert(
      /曲目|信息|详情|Track/i.test(String(dlgState.dialog)),
      `expected TrackInfoDialog title, got: ${dlgState.dialog}`
    )
    await sleep(300)
    snap('10-search-track-info-dialog.png')

    const report = {
      ok: true,
      outDir: out,
      installedCountBeforeUninstall: hydrated.installedCount,
      verifiedMarketSha256: validSha,
      tamperRejectedError: tamperRes.error,
      rhineCheckedAt: pluginsUi()?.rhineArchive?.checkedAt,
      searchTrackInfoDialog: dlgState.dialog,
      screenshots: [
        '01-plugins-installed.png',
        '02-plugins-market.png',
        '03-market-tamper-rejected.png',
        '04-modal-install-confirm.png',
        '05-modal-settings.png',
        '06-modal-logs.png',
        '07-declarative-experience.png',
        '07b-titlebar-plugin-click.png',
        '08-modal-uninstall.png',
        '09-rhine-archive.png',
        '10-search-track-info-dialog.png'
      ].map((f) => path.join(out, f))
    }
    fs.writeFileSync(path.join(out, 'report.json'), JSON.stringify(report, null, 2))
    console.log(JSON.stringify(report, null, 2))
  } finally {
    if (marketServer) {
      try {
        marketServer.close()
      } catch {}
    }
    if (child && child.exitCode === null) {
      try {
        if (win) {
          execFileSync(helper, ['--close', String(win.hwnd), String(child.pid)], {
            windowsHide: true,
            timeout: 5000
          })
          await Promise.race([once(child, 'exit'), sleep(5000)])
        }
      } catch {}
      if (child.exitCode === null) {
        try {
          child.kill('SIGKILL')
        } catch {}
      }
    }
  }
}

main().catch((err) => {
  console.error(err?.stack || err)
  process.exit(1)
})
