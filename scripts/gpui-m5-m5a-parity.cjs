'use strict'
// M5a Dual-End Live Visual Parity Script (Electron `d:\Project\Twilight_Echo` vs GPUI `twilight-echo-gpui.exe`)
// Captures paired 1200x800 (DPI-scaled) screenshots and computes gpui-pixel-diff.cjs diagnostics for:
//   1. m5a-search             (F15 Unified Search)
//   2. m5a-radio-stations     (F18 Radio & Podcasts — Radio tab)
//   3. m5a-podcast-episodes   (F18 Radio & Podcasts — Podcast tab)
//   4. m5a-network-profiles   (F19 Network Sources — Profiles view)
//   5. m5a-network-browse     (F19 Network Sources — WebDAV Browser view)
// STRICT INVARIANTS:
//   - SILENT AUDIO ONLY: all WAVs are all-zero PCM (amplitude: 0, freqHz: 0), Electron `--mute-audio` +
//     `setAudioMuted(true)`, GPUI `softwareVolume: 0` + `volumeCeiling: 0`.
//   - NON-INTRUSIVE DESKTOP: TWILIGHT_CAPTURE_KEEP_POINTER=1, Electron `showInactive()`, GPUI & Electron
//     captured via `capture_client.exe` (`SW_SHOWNOACTIVATE` + `PrintWindow-client-fullcontent`),
//     zero `SetForegroundWindow` / `SetCursorPos` / `SendInput`, full teardown in `finally`.

const fs = require('node:fs')
const path = require('node:path')
const http = require('node:http')
const assert = require('node:assert/strict')
const { spawn, spawnSync, execFileSync } = require('node:child_process')
const { once } = require('node:events')
const { CdpClient, evaluate } = require('./theme-visual-regression.cjs')
const { compareFiles } = require('./gpui-pixel-diff.cjs')

const root = path.resolve(__dirname, '..')
const referenceRoot = path.resolve(process.env.TWILIGHT_REFERENCE_ROOT || 'D:/Project/Twilight_Echo')
const out = path.resolve(
  process.argv[2] ?? path.join(root, '.cache/parity', `m5a-${Date.now()}`)
)
assert(!fs.existsSync(out), `Evidence directory already exists: ${out}`)
fs.mkdirSync(out, { recursive: true })

const referenceProfile = path.join(out, 'electron-profile')
const nativeProfile = path.join(out, 'gpui-profile')
fs.mkdirSync(referenceProfile, { recursive: true })
fs.mkdirSync(path.join(nativeProfile, 'data'), { recursive: true })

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
  const buf = Buffer.alloc(44 + dataBytes, 0)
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
const SILENT_WAV = createSilentWavBuffer()

let streamPort = 0
const fixtureServer = http.createServer((req, res) => {
  const urlPath = decodeURIComponent((req.url || '/').split('?')[0])
  req.resume()
  if (req.method === 'OPTIONS') {
    res.writeHead(200, { DAV: '1,2', Allow: 'OPTIONS,PROPFIND,GET,HEAD' }).end()
    return
  }
  if (req.method === 'PROPFIND') {
    const xml = `<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:">
  <D:response>
    <D:href>/</D:href>
    <D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>
  </D:response>
  <D:response>
    <D:href>/HiFi-Studio/</D:href>
    <D:propstat><D:prop><D:displayname>HiFi-Studio</D:displayname><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>
  </D:response>
  <D:response>
    <D:href>/Reference-Zero.wav</D:href>
    <D:propstat><D:prop><D:displayname>Reference-Zero.wav</D:displayname><D:getcontentlength>${SILENT_WAV.length}</D:getcontentlength><D:getcontenttype>audio/wav</D:getcontenttype><D:resourcetype/></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>
  </D:response>
</D:multistatus>`
    res.writeHead(207, { 'Content-Type': 'application/xml; charset=utf-8' }).end(xml)
    return
  }
  if (urlPath === '/podcast/feed.xml') {
    const xml = `<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
  <channel>
    <title>Twilight Parity Podcast</title>
    <itunes:author>Twilight Studio</itunes:author>
    <item>
      <guid>parity-ep-1</guid>
      <title>Episode 01: Visual Parity Reference</title>
      <enclosure url="http://127.0.0.1:${streamPort}/audio/ep1.wav" length="${SILENT_WAV.length}" type="audio/wav" />
      <itunes:duration>00:12:00</itunes:duration>
    </item>
    <item>
      <guid>parity-ep-2</guid>
      <title>Episode 02: Lossless Architecture</title>
      <enclosure url="http://127.0.0.1:${streamPort}/audio/ep2.wav" length="${SILENT_WAV.length}" type="audio/wav" />
      <itunes:duration>00:18:30</itunes:duration>
    </item>
  </channel>
</rss>`
    res.writeHead(200, { 'Content-Type': 'application/rss+xml; charset=utf-8', ETag: '"parity-v1"' }).end(xml)
    return
  }
  if (urlPath.endsWith('.wav')) {
    res.writeHead(200, { 'Content-Type': 'audio/wav', 'Content-Length': SILENT_WAV.length }).end(SILENT_WAV)
    return
  }
  res.writeHead(404).end()
})

const listen = async (srv) => {
  srv.listen(0, '127.0.0.1')
  await once(srv, 'listening')
  return srv.address().port
}
const release = (srv) =>
  new Promise((resolve) => {
    if (!srv.listening) return resolve()
    srv.close(() => resolve())
  })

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

  const bounded = async (op, label, ms = 8000) => {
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
    streamPort = await listen(fixtureServer)
    const baseUrl = `http://127.0.0.1:${streamPort}`

    // Verify reference commit matches project contract
    const refCommit = execFileSync('git', ['rev-parse', 'HEAD'], {
      cwd: referenceRoot,
      encoding: 'utf8'
    }).trim()
    assert.equal(refCommit, '14834fe4e5ab2e80b83f3ca98cfc0d43e3bab864', 'unexpected reference commit')

    const commonSettings = {
      onboardingCompleted: true,
      language: 'zh-CN',
      theme: 'dark',
      homePageMode: 'local',
      startupHomePage: 'local',
      softwareVolume: 0,
      audioDeviceProfiles: { activeProfileId: 'default', volumeCeiling: 0, profiles: [] },
      libraryFolders: [],
      watchLibrary: false,
      windowTransparency: false,
      launchAtLogin: false,
      smtcEnabled: false,
      remoteControlEnabled: false,
      closeWindowBehavior: 'quit',
      musicIdentification: { setup: 'declined' },
      navigationPages: {
        version: 1,
        order: ['local-home', 'search', 'streaming-home', 'discover', 'library', 'cloud', 'radio', 'network'],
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
    const gpuiLogFd = fs.openSync(path.join(out, 'gpui.log'), 'w')
    const gpuiChild = spawn(gpuiExe, [], {
      cwd: path.dirname(gpuiExe),
      env: {
        ...env,
        TWILIGHT_GPUI_PROFILE: nativeProfile,
        TWILIGHT_GPUI_AUDIT_STATE: auditPath,
        TWILIGHT_GPUI_VISUAL_FRAME_SECONDS: '0',
        TWILIGHT_RADIO_BROWSER_MIRRORS: baseUrl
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

    await until(() => {
      try {
        const s = JSON.parse(fs.readFileSync(path.join(nativeProfile, 'audit-state.session.json'), 'utf8'))
        return s.ready && readGpui()?.pid === gpuiChild.pid
      } catch {
        return false
      }
    }, 'GPUI ready')

    // Prepare both windows at identical 1200x800 physical client size without focus stealing
    call('--prepare-only', refWin.hwnd, refChild.pid, width, height)
    call('--prepare-only', gpuiWin.hwnd, gpuiChild.pid, width, height)

    const clickGpui = async (id) => {
      const r = await until(
        () => readGpui()?.elements?.[id]?.find((b) => b[2] > 0 && b[3] > 0),
        `GPUI element ${id}`
      )
      call(
        '--client-click',
        gpuiWin.hwnd,
        gpuiChild.pid,
        Math.round(((r[0] + r[2] / 2) * gpuiWin.dpi) / 96),
        Math.round(((r[1] + r[3] / 2) * gpuiWin.dpi) / 96)
      )
      await sleep(160)
    }

    const navElectron = async (pageId) => {
      await evaluate(
        cdp,
        `if(document.querySelector('.menu-btn')?.getAttribute('aria-expanded')!=='true')document.querySelector('.menu-btn')?.click()`
      )
      await evaluate(
        cdp,
        `(()=>{const grp=document.querySelector('button[aria-controls="sidebar-group-streaming"]');if(grp&&grp.getAttribute('aria-expanded')!=='true')grp.click();})()`
      )
      await until(
        () => evaluate(cdp, `!!document.querySelector('[data-page-id="${pageId}"]')`),
        `Electron nav ${pageId}`
      )
      await evaluate(cdp, `document.querySelector('[data-page-id="${pageId}"]').click()`)
      await sleep(250)
      await evaluate(
        cdp,
        `if(document.querySelector('.menu-btn')?.getAttribute('aria-expanded')==='true')document.querySelector('.menu-btn').click()`
      )
      await evaluate(
        cdp,
        'document.activeElement?.blur();document.getAnimations().filter(a=>Number.isFinite(a.effect.getComputedTiming().endTime)).forEach(a=>a.finish())'
      )
      await sleep(450)
    }

    const navGpui = async (_query, _routeId, pageId) => {
      if (!readGpui()?.menuOpen) {
        await clickGpui('tb-menu')
        await until(() => readGpui()?.menuOpen === true, `GPUI menu open for ${pageId}`)
      }
      const direct = `nav-item-${pageId}`
      const child = `nav-child-${pageId}`
      if (readGpui()?.elements?.[direct]) {
        await clickGpui(direct)
      } else if (readGpui()?.elements?.[child]) {
        await clickGpui(child)
      } else if (readGpui()?.elements?.['nav-group-streaming']) {
        await clickGpui('nav-group-streaming')
        await until(() => readGpui()?.elements?.[child], `GPUI child ${child}`)
        await clickGpui(child)
      } else {
        throw new Error(`GPUI sidebar route missing for ${pageId}`)
      }
      await until(() => readGpui()?.page === pageId, `GPUI page ${pageId}`)
      if (readGpui()?.menuOpen) {
        await clickGpui('tb-menu')
        await until(() => readGpui()?.menuOpen === false, `GPUI menu closed after ${pageId}`)
      }
      await sleep(450)
    }

    const scenes = []
    const capturePair = async (name) => {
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

    // Scene 1: F15 Unified Search
    await navElectron('search')
    await navGpui('>搜索', 'page:search', 'search')
    await capturePair('m5a-search')

    // Scene 2: F18 Radio Stations tab (add identical loopback HTTP station on both ends)
    await navElectron('radio')
    await evaluate(
      cdp,
      `(()=>{
        const set=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set;
        const name=document.querySelector('.radio-tools input[type="text"]');
        const url=document.querySelector('.radio-tools input[type="url"]');
        const cb=document.querySelector('.radio-tools input[type="checkbox"]');
        if(name){set.call(name,'Parity Silent FM');name.dispatchEvent(new Event('input',{bubbles:true}));}
        if(url){set.call(url,${JSON.stringify(`${baseUrl}/radio/stream.wav`)});url.dispatchEvent(new Event('input',{bubbles:true}));}
        if(cb&&!cb.checked){cb.click();}
        const add=[...document.querySelectorAll('.radio-tools button')].find(b=>b.innerText.includes('添加到我的电台'));
        if(add)add.click();
      })()`
    )
    await until(
      () => evaluate(cdp, `document.body.innerText.includes('Parity Silent FM')`),
      'Electron radio station added'
    )
    await navGpui('>电台', 'page:radio', 'radio')
    await clickGpui('rp-name-in')
    call('--text', gpuiWin.hwnd, gpuiChild.pid, 'Parity Silent FM')
    await clickGpui('rp-url-in')
    call('--text', gpuiWin.hwnd, gpuiChild.pid, `${baseUrl}/radio/stream.wav`)
    await clickGpui('rp-allow-http')
    await clickGpui('rp-add-station')
    await until(
      () => Object.keys(readGpui()?.elements || {}).some((k) => k === 'rp-play-st-0'),
      'GPUI radio station added'
    )
    await sleep(400)
    await capturePair('m5a-radio-stations')

    // Scene 3: F18 Podcast Episodes tab (subscribe loopback RSS on both ends)
    await evaluate(
      cdp,
      `(()=>{const btns=[...document.querySelectorAll('button[role="tab"]')];const pod=btns.find(b=>b.innerText.includes('播客'));if(pod)pod.click();})()`
    )
    await until(
      () => evaluate(cdp, `!!document.querySelector('#podcast-feed-url')`),
      'Electron podcast tab open'
    )
    await evaluate(
      cdp,
      `(()=>{const inp=document.querySelector('#podcast-feed-url');
        if(inp){const set=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set;
          set.call(inp,${JSON.stringify(`${baseUrl}/podcast/feed.xml`)});
          inp.dispatchEvent(new Event('input',{bubbles:true}));}
        const btn=[...document.querySelectorAll('.podcast-subscribe-form button')].find(b=>b.innerText.trim()==='订阅');
        if(btn)btn.click();})()`
    )
    await until(
      () => evaluate(cdp, `document.querySelectorAll('.episode-list li').length >= 2`),
      'Electron podcast episodes loaded'
    )
    await clickGpui('rp-tab-podcast')
    await clickGpui('pod-feed-url')
    call('--text', gpuiWin.hwnd, gpuiChild.pid, `${baseUrl}/podcast/feed.xml`)
    await clickGpui('pod-subscribe')
    await until(
      () => Object.keys(readGpui()?.elements || {}).some((k) => k === 'pod-play-0'),
      'GPUI podcast episodes loaded'
    )
    await sleep(500)
    await capturePair('m5a-podcast-episodes')

    // Scene 4: F19 Network Sources — Profiles view (add loopback WebDAV on both ends)
    await navElectron('network')
    await evaluate(
      cdp,
      `(()=>{const add=[...document.querySelectorAll('button')].find(b=>b.innerText.includes('添加网络源'));
        if(add)add.click();})()`
    )
    await until(
      () => evaluate(cdp, `!!document.querySelector('.network-create-form')`),
      'Electron network form open'
    )
    await evaluate(
      cdp,
      `(()=>{
        const set=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set;
        const form=document.querySelector('.network-create-form');
        const name=form.querySelector('input[placeholder*="NAS"]');
        const host=form.querySelector('input[placeholder*="nas.local"]');
        const port=form.querySelector('input[type="number"]');
        if(name){set.call(name,'Parity WebDAV');name.dispatchEvent(new Event('input',{bubbles:true}));}
        if(host){set.call(host,'127.0.0.1');host.dispatchEvent(new Event('input',{bubbles:true}));}
        if(port){set.call(port,${JSON.stringify(String(streamPort))});port.dispatchEvent(new Event('input',{bubbles:true}));}
        const save=form.querySelector('button[type="submit"]');
        if(save)save.click();
      })()`
    )
    await until(
      () => evaluate(cdp, `document.querySelectorAll('.network-profile-card').length >= 1`),
      'Electron WebDAV profile saved'
    )
    await navGpui('>网络源', 'page:network', 'network')
    await clickGpui('net-top-add')
    await until(() => readGpui()?.network?.formOpen, 'GPUI network form open')
    await clickGpui('net-in-name')
    call('--text', gpuiWin.hwnd, gpuiChild.pid, 'Parity WebDAV')
    await clickGpui('net-in-host')
    call('--text', gpuiWin.hwnd, gpuiChild.pid, baseUrl)
    await clickGpui('net-save')
    await until(() => !readGpui()?.network?.formOpen && readGpui()?.network?.profiles?.length === 1, 'GPUI WebDAV saved')
    await sleep(600)
    await capturePair('m5a-network-profiles')

    // Scene 5: F19 Network Sources — Connected WebDAV Browse view
    await evaluate(
      cdp,
      `(()=>{const b=[...document.querySelectorAll('.network-profile-actions button')].find(x=>x.innerText.includes('浏览'));if(b)b.click();})()`
    )
    await until(
      () => evaluate(cdp, `document.querySelectorAll('.network-entry').length >= 2`),
      'Electron WebDAV entries visible'
    )
    await clickGpui('net-browse-0')
    await until(
      () => Object.keys(readGpui()?.elements || {}).some((k) => k.startsWith('net-entry-open-0-')),
      'GPUI WebDAV entries visible'
    )
    await sleep(600)
    await capturePair('m5a-network-browse')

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
      `<!doctype html><html><body style="background:#0f172a;color:#e2e8f0;font-family:sans-serif;padding:24px;"><h1>M5a Dual-End Visual Parity</h1>${cards}</body></html>`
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
    await release(fixtureServer)
  }
}

main().catch((err) => {
  console.error(err)
  process.exitCode = 1
})
