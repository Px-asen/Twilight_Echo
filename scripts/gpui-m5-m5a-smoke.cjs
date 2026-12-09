'use strict'
// M5a Live E2E Smoke Gate (F15 Search, F16 Streaming/Discovery/Library/Downloads/Login,
// F18 Radio & Podcasts, F19 Network Sources).
// STRICT INVARIANTS:
//   - SILENT AUDIO ONLY: all generated WAVs are all-zero PCM (amplitude: 0, freqHz: 0),
//     softwareVolume: 0, volumeCeiling: 0.
//   - NON-INTRUSIVE DESKTOP: TWILIGHT_CAPTURE_KEEP_POINTER=1, capture_client.exe
//     (PrintWindow + PostMessageW + SW_SHOWNOACTIVATE), zero foreground/cursor hijacking,
//     all child processes & loopback servers cleaned up in `finally`.

const fs = require('node:fs')
const path = require('node:path')
const http = require('node:http')
const assert = require('node:assert/strict')
const { spawn, execFileSync } = require('node:child_process')
const { once } = require('node:events')

const root = path.resolve(__dirname, '..')
const out = path.resolve(
  process.argv[2] ?? path.join(root, '.cache/m5a-smoke', String(Date.now()))
)
assert(!fs.existsSync(out), 'use a fresh output directory')

const profile = path.join(out, 'profile')
const dataDir = path.join(profile, 'data')
const auditPath = path.join(profile, 'audit.json')
const sessionPath = path.join(profile, 'audit.session.json')
fs.mkdirSync(dataDir, { recursive: true })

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

const SILENT_WAV = createSilentWavBuffer(44100, 1500)

function serveRangeWav(req, res, buf, stats) {
  stats.getHits++
  const total = buf.length
  const range = req.headers.range
  if (req.method === 'HEAD') {
    res.writeHead(200, {
      'Content-Type': 'audio/wav',
      'Content-Length': total,
      'Accept-Ranges': 'bytes'
    })
    res.end()
    return
  }
  if (range && /^bytes=\d*-\d*$/.test(range)) {
    stats.rangeHits++
    const [rawStart, rawEnd] = range.replace('bytes=', '').split('-')
    const start = rawStart ? Number(rawStart) : 0
    const end = rawEnd ? Math.min(total - 1, Number(rawEnd)) : total - 1
    if (start >= total || start > end) {
      res.writeHead(416, { 'Content-Range': `bytes */${total}` }).end()
      return
    }
    const slice = buf.subarray(start, end + 1)
    res.writeHead(206, {
      'Content-Type': 'audio/wav',
      'Content-Length': slice.length,
      'Content-Range': `bytes ${start}-${end}/${total}`,
      'Accept-Ranges': 'bytes'
    })
    res.end(slice)
    return
  }
  res.writeHead(200, {
    'Content-Type': 'audio/wav',
    'Content-Length': total,
    'Accept-Ranges': 'bytes'
  })
  res.end(buf)
}

const davStats = { propfindHits: 0, getHits: 0, rangeHits: 0 }
const webdavServer = http.createServer((req, res) => {
  const urlPath = decodeURIComponent((req.url || '/').split('?')[0])
  req.resume()
  if (req.method === 'OPTIONS') {
    res.writeHead(200, { DAV: '1,2', Allow: 'OPTIONS,PROPFIND,GET,HEAD' }).end()
    return
  }
  if (req.method === 'PROPFIND') {
    davStats.propfindHits++
    const depth = String(req.headers.depth ?? '1')
    const norm = urlPath.endsWith('/') ? urlPath : `${urlPath}/`
    let items = ''
    if (norm === '/') {
      items = `
        <D:response>
          <D:href>/</D:href>
          <D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>
        </D:response>`
      if (depth !== '0') {
        items += `
        <D:response>
          <D:href>/album-hifi/</D:href>
          <D:propstat><D:prop><D:displayname>album-hifi</D:displayname><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>
        </D:response>
        <D:response>
          <D:href>/ambient-silent.wav</D:href>
          <D:propstat><D:prop><D:displayname>ambient-silent.wav</D:displayname><D:getcontentlength>${SILENT_WAV.length}</D:getcontentlength><D:getcontenttype>audio/wav</D:getcontenttype><D:getetag>"dav-root-1"</D:getetag><D:resourcetype/></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>
        </D:response>`
      }
    } else if (norm === '/album-hifi/') {
      items = `
        <D:response>
          <D:href>/album-hifi/</D:href>
          <D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>
        </D:response>`
      if (depth !== '0') {
        items += `
        <D:response>
          <D:href>/album-hifi/silent-master.wav</D:href>
          <D:propstat><D:prop><D:displayname>silent-master.wav</D:displayname><D:getcontentlength>${SILENT_WAV.length}</D:getcontentlength><D:getcontenttype>audio/wav</D:getcontenttype><D:getetag>"dav-sub-1"</D:getetag><D:resourcetype/></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>
        </D:response>`
      }
    } else {
      res.writeHead(404).end()
      return
    }
    const xml = `<?xml version="1.0" encoding="utf-8"?><D:multistatus xmlns:D="DAV:">${items}</D:multistatus>`
    res.writeHead(207, { 'Content-Type': 'application/xml; charset=utf-8' }).end(xml)
    return
  }
  if ((req.method === 'GET' || req.method === 'HEAD') && urlPath.endsWith('.wav')) {
    serveRangeWav(req, res, SILENT_WAV, davStats)
    return
  }
  res.writeHead(404).end()
})

const streamStats = {
  radioHits: 0,
  directoryHits: 0,
  feedHits: 0,
  feed304Hits: 0,
  podcastPlayHits: 0,
  providerDownloadHits: 0,
  getHits: 0,
  rangeHits: 0
}
let streamPort = 0
const streamsServer = http.createServer((req, res) => {
  const urlPath = decodeURIComponent((req.url || '/').split('?')[0])
  req.resume()
  if (urlPath === '/radio/stream.wav' || urlPath === '/radio/m3u-stream.wav') {
    streamStats.radioHits++
    serveRangeWav(req, res, SILENT_WAV, streamStats)
    return
  }
  if (urlPath.startsWith('/json/stations/byname/')) {
    streamStats.directoryHits++
    const body = JSON.stringify([
      {
        stationuuid: 'm5a-rb-uuid-1',
        name: 'Loopback Silent Jazz',
        url_resolved: `http://127.0.0.1:${streamPort}/radio/stream.wav`,
        homepage: `http://127.0.0.1:${streamPort}/`,
        favicon: '',
        country: 'CN',
        language: 'zh',
        codec: 'WAV',
        bitrate: 1411,
        tags: 'jazz,silent,hifi'
      }
    ])
    res.writeHead(200, { 'Content-Type': 'application/json' }).end(body)
    return
  }
  if (urlPath === '/podcast/feed.xml') {
    streamStats.feedHits++
    if (String(req.headers['if-none-match'] || '').includes('"m5a-pod-v1"')) {
      streamStats.feed304Hits++
      res.writeHead(304, { ETag: '"m5a-pod-v1"' }).end()
      return
    }
    const xml = `<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
  <channel>
    <title>Twilight Silent Lab Podcast</title>
    <itunes:author>Twilight Echo QA</itunes:author>
    <description>Loopback RSS 2.0 silent verification feed</description>
    <item>
      <guid>m5a-ep-1</guid>
      <title>Episode 01: Quiet Reference</title>
      <enclosure url="http://127.0.0.1:${streamPort}/podcast/ep1.wav" length="${SILENT_WAV.length}" type="audio/wav" />
      <itunes:duration>00:05:00</itunes:duration>
    </item>
    <item>
      <guid>m5a-ep-2</guid>
      <title>Episode 02: Pure Zero PCM</title>
      <enclosure url="http://127.0.0.1:${streamPort}/podcast/ep2.wav" length="${SILENT_WAV.length}" type="audio/wav" />
      <itunes:duration>00:08:00</itunes:duration>
    </item>
  </channel>
</rss>`
    res
      .writeHead(200, {
        'Content-Type': 'application/rss+xml; charset=utf-8',
        ETag: '"m5a-pod-v1"'
      })
      .end(xml)
    return
  }
  if (urlPath.startsWith('/podcast/ep') && urlPath.endsWith('.wav')) {
    streamStats.podcastPlayHits++
    serveRangeWav(req, res, SILENT_WAV, streamStats)
    return
  }
  if (urlPath === '/provider/download.wav') {
    streamStats.providerDownloadHits++
    serveRangeWav(req, res, SILENT_WAV, streamStats)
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

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
let child
let win
let lastAudit = null
let lastSession = null
let runEnv = {}

function callHelper(...args) {
  return execFileSync(helper, args.map(String), {
    encoding: 'utf8',
    windowsHide: true,
    env: runEnv,
    timeout: 15000
  })
}

function readJsonSafe(file) {
  try {
    return JSON.parse(fs.readFileSync(file, 'utf8'))
  } catch {
    return null
  }
}

function ui() {
  const s = readJsonSafe(auditPath)
  if (s && s.pid === child?.pid) lastAudit = s
  return lastAudit?.pid === child?.pid ? lastAudit : null
}

function session() {
  const s = readJsonSafe(sessionPath)
  if (s && s.pid === child?.pid) lastSession = s
  return lastSession?.pid === child?.pid ? lastSession : null
}

async function wait(fn, label, timeoutMs = 30000) {
  const end = Date.now() + timeoutMs
  while (Date.now() < end) {
    if (child?.exitCode != null) throw new Error(`app exited (${child.exitCode}) during ${label}`)
    const v = fn()
    if (v) return v
    await sleep(100)
  }
  throw new Error(`timed out: ${label}`)
}

async function click(id, rightClick = false) {
  let prev = null
  let stable = 0
  const r = await wait(() => {
    const box = ui()?.elements?.[id]?.find((b) => b[2] > 0 && b[3] > 0)
    if (!box) return false
    const key = JSON.stringify(box)
    stable = key === prev ? stable + 1 : 0
    prev = key
    return stable >= 1 && box
  }, `element ${id}`)
  const x = Math.round(((r[0] + r[2] / 2) * win.dpi) / 96)
  const y = Math.round(((r[1] + r[3] / 2) * win.dpi) / 96)
  if (y > win.height - (110 * win.dpi) / 96 || y < (42 * win.dpi) / 96) {
    callHelper(
      '--scroll',
      win.hwnd,
      child.pid,
      Math.round(win.width * 0.65),
      Math.round(win.height * 0.55),
      y > win.height / 2 ? -480 : 480
    )
    await sleep(220)
    const next = ui()?.elements?.[id]?.[0]
    if (next && Math.abs(next[1] - r[1]) >= 1) return click(id, rightClick)
  }
  callHelper(rightClick ? '--client-right-click' : '--client-click', win.hwnd, child.pid, x, y)
  await sleep(150)
}

function typeText(text) {
  callHelper('--text', win.hwnd, child.pid, text)
}

function pressKey(k) {
  callHelper('--key', win.hwnd, child.pid, k)
}

function capturePng(name, prepare = false) {
  const file = path.join(out, name)
  const args = [win.hwnd, child.pid, win.width, win.height, file]
  if (prepare) args.push('--prepare')
  callHelper(...args)
  assert(fs.existsSync(file) && fs.statSync(file).size > 2000, `screenshot ${name} too small`)
  return file
}

async function navigatePage(expectedPage) {
  if (!ui()?.menuOpen) {
    await click('tb-menu')
    await wait(() => ui()?.menuOpen === true, `menu open for ${expectedPage}`)
  }
  const direct = `nav-item-${expectedPage}`
  const child = `nav-child-${expectedPage}`
  if (ui()?.elements?.[direct]) {
    await click(direct)
  } else if (ui()?.elements?.[child]) {
    await click(child)
  } else if (ui()?.elements?.['nav-group-streaming']) {
    await click('nav-group-streaming')
    await wait(() => ui()?.elements?.[child], `streaming child ${child}`)
    await click(child)
  } else {
    throw new Error(`navigation item for ${expectedPage} not found in sidebar`)
  }
  await wait(() => ui()?.page === expectedPage, `page ${expectedPage}`)
  if (ui()?.menuOpen) {
    await click('tb-menu')
    await wait(() => ui()?.menuOpen === false, `menu close after ${expectedPage}`)
  }
  await sleep(300)
}

async function openCommandRoute(query, routeId, expectedPage) {
  await wait(() => ui()?.dialog === null, `no open dialog before ${routeId}`)
  callHelper('--client-hotkey', win.hwnd, child.pid, 'Ctrl+K')
  await wait(() => ui()?.dialog === '命令面板', `palette open for ${routeId}`)
  await click('cmd-search')
  const cur = ui()?.commandQuery || ''
  pressKey('end')
  for (const _ of cur) pressKey('backspace')
  typeText(query)
  await wait(
    () => ui()?.commandPalette?.rows?.some((r) => r.id === routeId && !r.disabled),
    `command route ${routeId}`
  )
  pressKey('enter')
  await wait(() => ui()?.page === expectedPage, `page ${expectedPage}`)
  await sleep(300)
}

function seedProfileAndPlugins(baseStreamUrl) {
  const dlDir = path.join(out, 'downloads')
  const libDir = path.join(out, 'library')
  fs.mkdirSync(dlDir, { recursive: true })
  fs.mkdirSync(libDir, { recursive: true })
  fs.writeFileSync(
    path.join(dataDir, 'settings.json'),
    JSON.stringify({
      language: 'zh-CN',
      theme: 'dark',
      streamingActiveProvider: 'm5a-online',
      softwareVolume: 0,
      audioDeviceProfiles: {
        activeProfileId: 'default',
        volumeCeiling: 0,
        profiles: []
      },
      watchLibrary: false,
      libraryFolders: [libDir],
      downloadFolder: dlDir,
      onboardingCompleted: true,
      closeWindowBehavior: 'quit',
      remoteControlEnabled: false,
      remoteControlNativeOptIn: false,
      smtcEnabled: false,
      launchAtLogin: false,
      musicIdentification: { setup: 'declined' },
      navigationPages: {
        version: 1,
        order: [
          'local-home',
          'search',
          'streaming-home',
          'discover',
          'library',
          'cloud',
          'radio',
          'network'
        ],
        hidden: []
      }
    })
  )

  const pluginId = 'com.example.m5a-smoke'
  const pluginDir = path.join(dataDir, 'plugins', 'm5a-smoke')
  fs.mkdirSync(pluginDir, { recursive: true })
  fs.writeFileSync(
    path.join(pluginDir, 'plugin.json'),
    JSON.stringify({
      id: pluginId,
      name: 'M5a Smoke Provider',
      description: 'Deterministic silent-audio loopback provider for M5a smoke',
      author: 'Twilight QA',
      license: 'MIT',
      version: '1.0.0',
      type: ['provider'],
      main: 'index.js',
      engines: { twilightEcho: '>=0.20.0' },
      apiVersion: 4,
      permissions: ['network', 'library:read']
    })
  )
  fs.writeFileSync(
    path.join(pluginDir, 'index.js'),
    `module.exports = {
  async activate(ctx) {
    const wavUrl = ${JSON.stringify(baseStreamUrl + '/provider/download.wav')};
    const wavSize = ${SILENT_WAV.length};
    const mkTrack = (i) => ({
      id: 'm5a-online:' + i,
      source: 'm5a-online',
      providerId: 'm5a-online',
      title: 'Silent Echo Track ' + i,
      artist: 'Quiet Ensemble',
      album: 'Zero PCM Sessions',
      duration: 180
    });
    await ctx.twilight.mediaProviders.register({
      id: 'm5a-online',
      name: '静音流媒体测试源',
      capabilities: ['search', 'playbackUrl', 'playlist', 'library', 'login', 'download'],
      ui: {
        icon: 'pi pi-cloud',
        description: 'M5a 静音回环测试音源',
        authType: 'qr',
        streamingSections: [
          { id: 'fm', title: '私人漫游', icon: 'pi pi-compass', method: 'fetchPersonalFm', eyebrow: 'M5a FM' }
        ]
      },
      async checkLogin() {
        return { loggedIn: true, profile: { userId: 7701, nickname: 'M5a 验收听众', signature: '零分贝静音测试' } };
      },
      async getProfile() {
        return { userId: 7701, nickname: 'M5a 验收听众', signature: '零分贝静音测试' };
      },
      async fetchRecommendPlaylists() {
        return [{ id: 'rec-1', name: 'M5a 静音精选歌单', trackCount: 3 }];
      },
      async fetchPersonalFm() {
        return [mkTrack(1), mkTrack(2), mkTrack(3)];
      },
      async fetchToplists() {
        return [{ id: 'top-1', name: 'M5a 试音热榜', trackCount: 3 }];
      },
      async fetchPlaylistCategories() {
        return { all: { name: '全部' }, categories: { '0': '风格' }, sub: [{ name: 'Hi-Res', category: 0 }] };
      },
      async fetchDiscoveryPlaylists() {
        return { items: [{ id: 'disc-1', name: '高解析试音集', trackCount: 3 }], total: 1, hasMore: false };
      },
      async fetchUserLibrary() {
        return {
          profile: { userId: 7701, nickname: 'M5a 验收听众', signature: '零分贝静音测试' },
          likedPlaylist: { id: 'liked-1', name: '我喜欢的静音曲目', trackCount: 3 },
          playlists: [
            { id: 'pl-1', name: 'M5a 自建清单', owned: true, trackCount: 3 }
          ]
        };
      },
      async fetchLikedTracksPage() {
        return { tracks: [mkTrack(1), mkTrack(2), mkTrack(3)], total: 3, hasMore: false };
      },
      async fetchPlaylistTracksPage() {
        return { tracks: [mkTrack(1), mkTrack(2), mkTrack(3)], total: 3, hasMore: false };
      },
      async fetchIntelligenceList() {
        return [mkTrack(1), mkTrack(2), mkTrack(3)];
      },
      async searchSongs(query, limit, offset) {
        if (!String(query || '').toLowerCase().includes('silent')) return { items: [], total: 0 };
        return { items: [mkTrack(1), mkTrack(2), mkTrack(3)], total: 3 };
      },
      async searchAlbums(query) {
        return { items: [{ id: 'alb-1', name: 'Zero PCM Sessions', artist: 'Quiet Ensemble', trackCount: 3 }], total: 1 };
      },
      async searchArtists(query) {
        return { items: [{ id: 'art-1', name: 'Quiet Ensemble', albumSize: 1, musicSize: 3 }], total: 1 };
      },
      async searchPlaylists(query) {
        return { items: [{ id: 'pl-1', name: 'M5a 自建清单', trackCount: 3 }], total: 1 };
      },
      async getPlaybackUrl() {
        return { streamUrl: wavUrl, quality: 'lossless' };
      },
      async likeTrack() { return { ok: true }; },
      async createDownload(req) {
        return { jobId: 'm5a-dl-1', status: 'ready', progress: 0.5, requestedQuality: req.quality, actualQuality: 'lossless', fileName: 'silent-download.wav', fileSize: wavSize };
      },
      async getDownloadStatus(jobId) {
        return { jobId, status: 'ready', progress: 0.5 };
      },
      async getDownloadFile() {
        return { url: wavUrl, fileName: 'silent-download.wav', fileSize: wavSize, actualQuality: 'lossless' };
      },
      async cancelDownload() { return { ok: true }; }
    });
    await ctx.twilight.mediaProviders.register({
      id: 'm5a-broken',
      name: 'M5a 故障告警测试源',
      capabilities: ['search'],
      async searchSongs() { throw new Error('intentional m5a smoke warning'); }
    });
  }
};`
  )
  const pluginData = path.join(dataDir, 'plugin-data')
  fs.mkdirSync(pluginData, { recursive: true })
  fs.writeFileSync(
    path.join(pluginData, 'plugin-states.json'),
    JSON.stringify({
      'com.twilightecho.provider.ncm': {
        enabled: false,
        installedAt: '2026-11-22T00:00:00Z',
        updatedAt: '2026-11-22T00:00:00Z',
        source: 'bundled'
      },
      [pluginId]: {
        enabled: true,
        installedAt: '2026-11-22T00:00:00Z',
        updatedAt: '2026-11-22T00:00:00Z',
        source: 'directory'
      }
    })
  )
}

async function closeApp() {
  if (!child || child.exitCode !== null) return
  const done = once(child, 'exit')
  try {
    if (win) callHelper('--close', win.hwnd, child.pid)
    else child.kill()
  } catch {
    child.kill()
  }
  let timer
  try {
    await Promise.race([
      done,
      new Promise((_, reject) => {
        timer = setTimeout(() => reject(new Error('app did not quit cleanly')), 12000)
      })
    ])
  } catch {
    try {
      child.kill()
    } catch {}
  } finally {
    clearTimeout(timer)
  }
}

async function main() {
  const screenshots = {}
  try {
    const davPort = await listen(webdavServer)
    streamPort = await listen(streamsServer)
    const baseStreamUrl = `http://127.0.0.1:${streamPort}`
    seedProfileAndPlugins(baseStreamUrl)

    runEnv = {
      ...process.env,
      TWILIGHT_GPUI_PROFILE: profile,
      TWILIGHT_GPUI_AUDIT_STATE: auditPath,
      TWILIGHT_CAPTURE_KEEP_POINTER: '1',
      TWILIGHT_RADIO_BROWSER_MIRRORS: baseStreamUrl
    }

    const logFd = fs.openSync(path.join(out, 'gpui.log'), 'w')
    child = spawn(exe, [], {
      cwd: path.dirname(exe),
      stdio: ['ignore', logFd, logFd],
      windowsHide: false,
      env: runEnv
    })
    fs.closeSync(logFd)

    win = await wait(
      () =>
        JSON.parse(callHelper('--list', child.pid)).find(
          (w) => w.visible && w.title === 'Twilight Echo' && w.width > 500
        ),
      'main window'
    )
    const targetW = Math.round((1200 * win.dpi) / 96)
    const targetH = Math.round((800 * win.dpi) / 96)
    callHelper('--prepare-only', win.hwnd, child.pid, targetW, targetH)
    win = { ...win, width: targetW, height: targetH }

    await wait(() => session()?.ready && ui()?.pid === child.pid, 'session ready')
    await sleep(500)

    // -----------------------------------------------------------------------
    // 1. F15: Unified Search (query, health warning, context menu, silent play)
    // -----------------------------------------------------------------------
    await openCommandRoute('>搜索', 'page:search', 'search')
    await wait(() => ui()?.streaming?.searchStatus?.native, 'native search ready')
    await click('streaming-unified-search')
    typeText('Silent')
    await wait(
      () =>
        ui()?.streaming?.searchLoading === false &&
        (ui()?.streaming?.searchTracks?.length || 0) >= 3,
      'search tracks populated'
    )
    assert(
      ui().streaming.searchStatus.warnings.some((w) => w.includes('故障告警测试源')),
      'expected provider health warning in searchStatus.warnings'
    )
    // Right-click first search track for ContextMenuOverlay
    await click('search-result-0-hit', true)
    await sleep(300)
    screenshots.searchContextMenu = capturePng('01-search-context-menu.png')
    pressKey('escape')
    await sleep(200)

    // Play first search track (silent WAV, volume=0)
    await click('search-result-0-hit')
    if (ui()?.streaming?.searchStatus?.doubleClickToPlay) pressKey('enter')
    await wait(() => ui()?.streaming?.searchStatus?.busy === false, 'search play settled')
    await sleep(350)
    screenshots.searchResults = capturePng('02-search-results.png')

    // -----------------------------------------------------------------------
    // 2. F16: Streaming Home / Library / Downloads / Login Accounts
    // -----------------------------------------------------------------------
    await navigatePage('streaming-home')
    await sleep(600)
    screenshots.streamingHome = capturePng('03-streaming-home.png')

    await navigatePage('library')
    await wait(
      () => ui()?.elements?.['stream-library-downloads'] || ui()?.elements?.['stream-library-source'],
      'streaming library rendered'
    )
    await sleep(400)
    screenshots.streamingLibrary = capturePng('04-streaming-library.png')

    // Open Login / Accounts overlay
    await click('tb-login')
    await wait(() => ui()?.providerAccounts?.providers?.length >= 1, 'provider accounts loaded')
    await sleep(400)
    screenshots.loginProviders = capturePng('05-login-providers.png')
    await click('tb-back')
    await sleep(300)

    // -----------------------------------------------------------------------
    // 3. F18: Radio & Podcasts (add HTTP, M3U import, RadioBrowser, play;
    //         RSS subscribe, rate 1.25x, done toggle, play, ETag 304 refresh, unsub+undo)
    // -----------------------------------------------------------------------
    await navigatePage('radio')
    await click('rp-allow-http')
    await click('rp-name-in')
    typeText('Loopback Silent FM')
    await click('rp-url-in')
    typeText(`${baseStreamUrl}/radio/stream.wav`)
    await click('rp-add-station')
    const radioFile = path.join(dataDir, 'radio-stations.json')
    await wait(() => {
      const doc = readJsonSafe(radioFile)
      return (doc?.data?.stations?.length || doc?.stations?.length || 0) >= 1
    }, 'radio station persisted')

    // M3U / PLS import (distinct URL so RadioService does not deduplicate)
    await click('rp-m3u-in')
    typeText(`File1=${baseStreamUrl}/radio/m3u-stream.wav`)
    await click('rp-import-m3u')
    await wait(() => {
      const doc = readJsonSafe(radioFile)
      return (doc?.data?.stations?.length || doc?.stations?.length || 0) >= 2
    }, 'M3U station imported')

    // RadioBrowser directory search via TWILIGHT_RADIO_BROWSER_MIRRORS
    await click('rp-dir-in')
    typeText('Loopback')
    await click('rp-dir-search')
    await wait(() => streamStats.directoryHits >= 1, 'RadioBrowser loopback search hit')
    await wait(() => ui()?.elements?.['rp-dir-add-0'], 'RadioBrowser result rendered')

    // Play station (silent WAV)
    await click('rp-play-st-0')
    await sleep(400)
    screenshots.radioStations = capturePng('06-radio-stations.png')

    // Switch to Podcast tab
    await click('rp-tab-podcast')
    await wait(() => ui()?.elements?.['pod-feed-url'], 'podcast tab visible')
    await click('pod-feed-url')
    typeText(`${baseStreamUrl}/podcast/feed.xml`)
    await click('pod-subscribe')
    const podFile = path.join(dataDir, 'podcast-subscriptions.json')
    await wait(() => {
      const doc = readJsonSafe(podFile)
      const subs = doc?.data?.subscriptions || doc?.subscriptions || []
      return subs.length === 1 && subs[0].episodes.length === 2
    }, 'podcast subscribed')

    // Set playback rate 1.25x (`pod-rate-2` -> index 2 in [0.75, 1.0, 1.25, 1.5, 2.0])
    await click('pod-rate-2')
    await wait(() => {
      const doc = readJsonSafe(podFile)
      const rate = doc?.data?.defaultPlaybackRate ?? doc?.defaultPlaybackRate
      return Math.abs((rate || 0) - 1.25) < 0.01
    }, 'podcast default rate 1.25 persisted')

    // Mark episode 0 completed
    await click('pod-done-0')
    await wait(() => {
      const doc = readJsonSafe(podFile)
      const subs = doc?.data?.subscriptions || doc?.subscriptions || []
      return subs[0]?.episodes?.[0]?.completed === true
    }, 'podcast episode marked completed')

    // Refresh all -> ETag 304 preserves completed flag
    await click('pod-refresh-all')
    await wait(() => streamStats.feed304Hits >= 1, 'podcast ETag 304 hit')
    await sleep(250)
    {
      const doc = readJsonSafe(podFile)
      const subs = doc?.data?.subscriptions || doc?.subscriptions || []
      assert.equal(subs[0]?.episodes?.[0]?.completed, true, '304 refresh must preserve episode state')
    }

    // Play episode 1 (silent WAV)
    await click('pod-play-1')
    await sleep(400)
    screenshots.podcastEpisodes = capturePng('07-podcast-episodes.png')

    // Unsubscribe + Undo restore preserving completed flag
    await click('pod-unsub-0')
    await wait(() => {
      const doc = readJsonSafe(podFile)
      const subs = doc?.data?.subscriptions || doc?.subscriptions || []
      return subs.length === 0
    }, 'podcast unsubscribed')
    await wait(() => ui()?.elements?.['pod-undo-unsub'], 'undo unsubscribe button visible')
    await click('pod-undo-unsub')
    await wait(() => {
      const doc = readJsonSafe(podFile)
      const subs = doc?.data?.subscriptions || doc?.subscriptions || []
      return subs.length === 1 && subs[0]?.episodes?.[0]?.completed === true
    }, 'podcast restored via undo with progress preserved')

    // -----------------------------------------------------------------------
    // 4. F19: Network Sources (WebDAV create/test/browse/bookmark/import/library/enrich/play/cache)
    // -----------------------------------------------------------------------
    await navigatePage('network')
    await wait(() => ui()?.network?.loading === false, 'network page ready')
    await click('net-top-add')
    await wait(() => ui()?.network?.formOpen, 'network create form open')
    // Exercise masked secret input (`net-in-pass`) audit bounds & WM_CHAR text entry
    await click('net-auth-1')
    await wait(() => ui()?.elements?.['net-in-pass'], 'net-in-pass audit bounds recorded')
    await click('net-in-pass')
    typeText('s3cr3t-wm-char-test')
    await sleep(120)
    await click('net-auth-0')
    await click('net-in-name')
    typeText('M5a Silent WebDAV')
    await click('net-in-host')
    typeText(`http://127.0.0.1:${davPort}`)
    await click('net-save')
    await wait(
      () => !ui()?.network?.formOpen && ui()?.network?.profiles?.length === 1 && !ui()?.network?.loading,
      'network profile saved'
    )
    await click('net-test-0')
    await wait(() => !ui()?.network?.loading && ui()?.network?.profiles?.[0]?.connected, 'webdav probe succeeded')

    // Browse directory, toggle bookmark, capture screenshot
    await click('net-browse-0')
    await wait(
      () => Object.keys(ui()?.elements || {}).some((k) => k.startsWith('net-entry-open-0-')),
      'webdav directory entries listed'
    )
    await click('net-bm-toggle')
    await sleep(300)
    screenshots.networkBrowse = capturePng('08-network-browse.png')

    // Import directory to network library
    await click('net-imp-dir')
    const netLibFile = path.join(dataDir, 'network-sources', 'library.json')
    await wait(() => {
      const doc = readJsonSafe(netLibFile)
      if (!doc || typeof doc !== 'object') return false
      const libs = doc?.data?.libraries || doc?.libraries || doc
      return Object.values(libs).some(
        (l) => Array.isArray(l?.entries) && l.entries.filter((e) => e?.kind === 'audio').length >= 2
      )
    }, 'webdav directory imported into library')

    // Switch to Library tab, enrich metadata, play entry (silent), clear cache
    await click('net-view-lib')
    await wait(() => ui()?.elements?.['net-enrich'], 'network library view open')
    await click('net-enrich')
    await sleep(600)
    const firstPlayKey = await wait(
      () => Object.keys(ui()?.elements || {}).find((k) => k.startsWith('net-play-')),
      'network library row playable'
    )
    await click(firstPlayKey)
    await sleep(450)
    screenshots.networkLibrary = capturePng('09-network-library.png')
    await click('net-clear-cache')
    await sleep(300)

    await closeApp()

    const report = {
      passed: true,
      silentAudioEnforced: true,
      nonIntrusiveDesktopEnforced: true,
      davStats,
      streamStats,
      screenshots
    }
    fs.writeFileSync(path.join(out, 'result.json'), JSON.stringify(report, null, 2))
    console.log(JSON.stringify(report, null, 2))
  } catch (err) {
    fs.writeFileSync(
      path.join(out, 'failure.json'),
      JSON.stringify(
        {
          error: String(err?.stack || err),
          page: ui()?.page,
          dialog: ui()?.dialog,
          streaming: ui()?.streaming,
          network: ui()?.network,
          providerAccounts: ui()?.providerAccounts,
          elements: Object.keys(ui()?.elements || {}),
          davStats,
          streamStats
        },
        null,
        2
      )
    )
    throw err
  } finally {
    await closeApp()
    await release(webdavServer)
    await release(streamsServer)
  }
}

main().catch((err) => {
  console.error(err)
  process.exitCode = 1
})
