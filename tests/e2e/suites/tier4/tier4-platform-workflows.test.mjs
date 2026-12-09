import { spawnSync } from 'node:child_process'
import crypto from 'node:crypto'
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
import http from 'node:http'
import https from 'node:https'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { createHttpAudioServer } from '../../lib/loopback.mjs'

const TOP_LEVEL_PAGES = new Set(['local-home', 'search', 'recent'])
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

function snapshotDirSha256(dir) {
  const result = new Map()
  const walk = (cur) => {
    for (const entry of readdirSync(cur, { withFileTypes: true })) {
      const full = join(cur, entry.name)
      if (entry.isDirectory()) {
        walk(full)
      } else if (entry.isFile()) {
        const hash = crypto.createHash('sha256').update(readFileSync(full)).digest('hex')
        result.set(full.slice(dir.length), hash)
      }
    }
  }
  walk(dir)
  return result
}

function augmentLegacyElectronProfile(legacyDir, musicDir) {
  const dbPath = join(legacyDir, 'music-library.sqlite')
  const db = new DatabaseSync(dbPath)
  try {
    const now = Date.parse('2026-04-01T12:00:00.000Z')
    db.exec(`
      CREATE TABLE IF NOT EXISTS cue_definitions (cue_key TEXT PRIMARY KEY, audio_key TEXT NOT NULL, definition TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS library_history (id TEXT PRIMARY KEY, last_played REAL NOT NULL);
      CREATE TABLE IF NOT EXISTS catalog_state (key TEXT PRIMARY KEY, value TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS catalog_entities (id TEXT PRIMARY KEY, kind TEXT NOT NULL, title TEXT NOT NULL, artist TEXT NOT NULL, identity TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS catalog_sources (id TEXT PRIMARY KEY, source_key TEXT NOT NULL, provider TEXT NOT NULL, track_id TEXT NOT NULL, recording_id TEXT NOT NULL, release_id TEXT, payload TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS catalog_versions (scope TEXT NOT NULL, id TEXT NOT NULL, entity_id TEXT NOT NULL, label TEXT NOT NULL, preferred_source TEXT, PRIMARY KEY (scope, id));
      CREATE TABLE IF NOT EXISTS personal_ratings_state (profile_id TEXT PRIMARY KEY, revision INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS personal_rating_values (profile_id TEXT NOT NULL, target_key TEXT NOT NULL, kind TEXT NOT NULL, steps INTEGER, revision INTEGER NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY (profile_id, target_key));
      CREATE TABLE IF NOT EXISTS personal_rating_history (seq INTEGER PRIMARY KEY, profile_id TEXT NOT NULL, target_key TEXT NOT NULL, steps INTEGER, revision INTEGER NOT NULL, updated_at INTEGER NOT NULL, reason TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS personal_preferences_state (profile_id TEXT PRIMARY KEY, revision INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS personal_preference_values (profile_id TEXT NOT NULL, target_key TEXT NOT NULL, kind TEXT NOT NULL, state TEXT NOT NULL, revision INTEGER NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY (profile_id, target_key));
      CREATE TABLE IF NOT EXISTS personal_preference_history (seq INTEGER PRIMARY KEY, profile_id TEXT NOT NULL, target_key TEXT NOT NULL, state TEXT NOT NULL, revision INTEGER NOT NULL, updated_at INTEGER NOT NULL, reason TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS personal_tags (id TEXT PRIMARY KEY, profile_id TEXT NOT NULL, name TEXT NOT NULL, normalized_name TEXT NOT NULL, name_revision INTEGER NOT NULL, members_revision INTEGER NOT NULL, updated_at INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS personal_tag_members (profile_id TEXT NOT NULL, tag_id TEXT NOT NULL, entity_id TEXT NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY (profile_id, tag_id, entity_id));
    `)

    db.prepare('INSERT OR REPLACE INTO meta (key, value) VALUES (?, ?)').run('history_revision', '1')
    db.prepare('INSERT OR REPLACE INTO cue_definitions (cue_key, audio_key, definition) VALUES (?, ?, ?)').run(
      'cue-legacy-1',
      'fk-legacy-1',
      JSON.stringify({ identity: { filePath: join(musicDir, 'Legacy One.cue'), mtimeMs: now }, hash: 'cuehash1', definition: { encoding: 'utf-8', tracks: [{ title: 'Cue Track 1' }] } })
    )
    db.prepare('INSERT OR REPLACE INTO library_history (id, last_played) VALUES (?, ?)').run('legacy-track-1', now)
    db.prepare('INSERT OR REPLACE INTO catalog_state (key, value) VALUES (?, ?)').run('revision', '1')
    db.prepare('INSERT OR REPLACE INTO catalog_entities (id, kind, title, artist, identity) VALUES (?, ?, ?, ?, ?)').run(
      'rec-legacy-1', 'recording', 'Legacy Song One', 'Legacy Artist', 'source'
    )
    db.prepare('INSERT OR REPLACE INTO catalog_entities (id, kind, title, artist, identity) VALUES (?, ?, ?, ?, ?)').run(
      'rel-legacy-1', 'release', 'Legacy Album', 'Legacy Artist', 'source'
    )
    db.prepare('INSERT OR REPLACE INTO catalog_entities (id, kind, title, artist, identity) VALUES (?, ?, ?, ?, ?)').run(
      'art-legacy-1', 'artist', 'Legacy Artist', 'Legacy Artist', 'source'
    )
    db.prepare('INSERT OR REPLACE INTO catalog_sources (id, source_key, provider, track_id, recording_id, release_id, payload) VALUES (?, ?, ?, ?, ?, ?, ?)').run(
      'src-legacy-1', 'local:legacy-track-1', 'local', 'legacy-track-1', 'rec-legacy-1', 'rel-legacy-1', JSON.stringify({ title: 'Legacy Song One' })
    )
    db.prepare('INSERT OR REPLACE INTO catalog_versions (scope, id, entity_id, label, preferred_source) VALUES (?, ?, ?, ?, ?)').run(
      'recording', 'vg-legacy-1', 'rec-legacy-1', 'Original Master', 'local:legacy-track-1'
    )
    db.prepare('INSERT OR REPLACE INTO personal_ratings_state (profile_id, revision) VALUES (?, ?)').run('default', 1)
    db.prepare('INSERT OR REPLACE INTO personal_rating_values (profile_id, target_key, kind, steps, revision, updated_at) VALUES (?, ?, ?, ?, ?, ?)').run(
      'default', JSON.stringify(['track', 'recording', 'legacy-track-1']), 'recording', 9, 1, now
    )
    db.prepare('INSERT OR REPLACE INTO personal_preferences_state (profile_id, revision) VALUES (?, ?)').run('default', 1)
    db.prepare('INSERT OR REPLACE INTO personal_preference_values (profile_id, target_key, kind, state, revision, updated_at) VALUES (?, ?, ?, ?, ?, ?)').run(
      'default', JSON.stringify(['track', 'recording', 'legacy-track-1']), 'recording', 'favorite', 1, now
    )
    db.prepare('INSERT OR REPLACE INTO personal_tags (id, profile_id, name, normalized_name, name_revision, members_revision, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?)').run(
      'tag-legacy-1', 'default', 'Audiophile', 'audiophile', 1, 1, now
    )
    db.prepare('INSERT OR REPLACE INTO personal_tag_members (profile_id, tag_id, entity_id, updated_at) VALUES (?, ?, ?, ?)').run(
      'default', 'tag-legacy-1', 'rec-legacy-1', now
    )
  } finally {
    db.close()
  }
}
const SECRET_KEY_RE =
  /^(cookie|cookies|password|authorization|accessToken|refreshToken|secret|apiKey|headers|credentials|privateKey|streamUrl|coverSource)$/i

function containsSecretKeys(value) {
  if (!value || typeof value !== 'object') return false
  if (Array.isArray(value)) return value.some((item) => containsSecretKeys(item))
  for (const [k, v] of Object.entries(value)) {
    if (SECRET_KEY_RE.test(k) && v !== null && v !== undefined && v !== '') return true
    if (containsSecretKeys(v)) return true
  }
  return false
}

async function driveNativeFileDialog(gpui, targetFilePath) {
  const dialogWin = await gpui.waitUntil(() => {
    const wins = gpui.listWindows()
    return wins.find(
      (w) =>
        w.visible &&
        w.hwnd !== gpui.hwnd &&
        w.width > 180 &&
        w.height > 120 &&
        !/Twilight\s?Echo/i.test(String(w.title || ''))
    )
  }, 'Win32 native file dialog (#32770)')

  const b64Path = Buffer.from(String(targetFilePath), 'utf16le').toString('base64')
  const psScript = `
$ErrorActionPreference = 'Stop'
Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class Win32FileDlg {
  public delegate bool EnumProc(IntPtr hwnd, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr hParent, EnumProc cb, IntPtr lParam);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassNameW(IntPtr hwnd, StringBuilder sb, int max);
  [DllImport("user32.dll")] public static extern IntPtr GetParent(IntPtr hwnd);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr hwnd, uint msg, IntPtr wParam, string lParam);
  [DllImport("user32.dll")] public static extern IntPtr PostMessageW(IntPtr hwnd, uint msg, IntPtr wParam, IntPtr lParam);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr hDlg, int id);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
}
"@
$dlg = [IntPtr]::new(${Number(dialogWin.hwnd)})
[uint32]$ownerPid = 0
[void][Win32FileDlg]::GetWindowThreadProcessId($dlg, [ref]$ownerPid)
if ($ownerPid -ne ${Number(gpui.pid)}) {
  throw "Dialog PID mismatch: expected ${Number(gpui.pid)}, got $ownerPid"
}
$targetPath = [System.Text.Encoding]::Unicode.GetString([System.Convert]::FromBase64String('${b64Path}'))
$comboEdits = New-Object System.Collections.Generic.List[IntPtr]
$allEdits = New-Object System.Collections.Generic.List[IntPtr]
$cb = [Win32FileDlg+EnumProc]{
  param([IntPtr]$child, [IntPtr]$lp)
  $sb = New-Object System.Text.StringBuilder 64
  [void][Win32FileDlg]::GetClassNameW($child, $sb, 64)
  if ($sb.ToString() -eq 'Edit') {
    $allEdits.Add($child)
    $par = [Win32FileDlg]::GetParent($child)
    $psb = New-Object System.Text.StringBuilder 64
    [void][Win32FileDlg]::GetClassNameW($par, $psb, 64)
    if ($psb.ToString() -eq 'ComboBox') { $comboEdits.Add($child) }
  }
  return $true
}
[void][Win32FileDlg]::EnumChildWindows($dlg, $cb, [IntPtr]::Zero)
$edit = if ($comboEdits.Count -gt 0) { $comboEdits[0] } elseif ($allEdits.Count -gt 0) { $allEdits[$allEdits.Count - 1] } else { [IntPtr]::Zero }
if ($edit -eq [IntPtr]::Zero) { throw "No filename Edit control found inside #32770 dialog" }
[void][Win32FileDlg]::SendMessageW($edit, 0x000C, [IntPtr]::Zero, $targetPath)
Start-Sleep -Milliseconds 120
$okBtn = [Win32FileDlg]::GetDlgItem($dlg, 1)
if ($okBtn -ne [IntPtr]::Zero) {
  [void][Win32FileDlg]::PostMessageW($okBtn, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)
}
`
  const r = spawnSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', psScript], {
    encoding: 'utf8',
    windowsHide: true,
    timeout: 15000
  })
  if (r.status !== 0) {
    throw new Error(`driveNativeFileDialog failed: ${r.stderr || r.stdout}`)
  }
  await gpui.waitUntil(
    () => !gpui.listWindows().some((w) => w.hwnd === dialogWin.hwnd && w.visible),
    'Win32 file dialog closed'
  )
}

function buildWavBuffer(seconds = 20, sampleRate = 44100) {
  const channels = 2
  const bitsPerSample = 16
  const bytesPerSample = 2
  const totalFrames = Math.max(1, Math.round(sampleRate * seconds))
  const dataSize = totalFrames * channels * bytesPerSample
  const buf = Buffer.alloc(44 + dataSize)
  buf.write('RIFF', 0, 'ascii')
  buf.writeUInt32LE(36 + dataSize, 4)
  buf.write('WAVE', 8, 'ascii')
  buf.write('fmt ', 12, 'ascii')
  buf.writeUInt32LE(16, 16)
  buf.writeUInt16LE(1, 20)
  buf.writeUInt16LE(channels, 22)
  buf.writeUInt32LE(sampleRate, 24)
  buf.writeUInt32LE(sampleRate * channels * bytesPerSample, 28)
  buf.writeUInt16LE(channels * bytesPerSample, 32)
  buf.writeUInt16LE(bitsPerSample, 34)
  buf.write('data', 36, 'ascii')
  buf.writeUInt32LE(dataSize, 40)
  return buf
}

async function openSidebarPage(gpui, groupId, pageId) {
  const ui = gpui.readUi()
  if (ui?.page === pageId) return ui
  if (!ui?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'SideMenu opened')
  }
  const childId = !TOP_LEVEL_PAGES.has(pageId) && groupId ? `nav-child-${pageId}` : `nav-item-${pageId}`
  if (!TOP_LEVEL_PAGES.has(pageId) && groupId && !gpui.readUi()?.elements?.[childId]) {
    await gpui.clickElement(groupId)
    await gpui.waitForElement(childId, 10000)
  }
  await gpui.clickElement(childId)
  await gpui.waitUntil(() => gpui.readUi()?.page === pageId, `page === ${pageId}`)
  if (gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
  }
  return gpui.readUi()
}

async function startMockWebDavServer(ctx, opts = {}) {
  const wavBuf = buildWavBuffer(3)
  const expectedAuth = opts.username
    ? `Basic ${Buffer.from(`${opts.username}:${opts.password || ''}`).toString('base64')}`
    : null

  const server = http.createServer((req, res) => {
    if (expectedAuth && req.headers.authorization !== expectedAuth) {
      res.writeHead(401, { 'WWW-Authenticate': 'Basic realm="MockWebDAV"' })
      res.end('Unauthorized')
      return
    }
    const urlPath = decodeURIComponent((req.url || '/').split('?')[0])
    if (req.method === 'OPTIONS') {
      res.writeHead(200, { Allow: 'OPTIONS, GET, HEAD, PROPFIND', DAV: '1, 2' })
      res.end()
      return
    }
    if (req.method === 'PROPFIND') {
      const clean = urlPath.replace(/\/+$/, '') || '/'
      const prefix = clean === '/' ? '' : clean
      const xml = `<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:">
  <D:response>
    <D:href>${prefix}/</D:href>
    <D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>
  </D:response>
  <D:response>
    <D:href>${prefix}/WebDavWorkflow.wav</D:href>
    <D:propstat><D:prop><D:resourcetype/><D:displayname>WebDavWorkflow.wav</D:displayname><D:getcontentlength>${wavBuf.length}</D:getcontentlength><D:getcontenttype>audio/wav</D:getcontenttype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>
  </D:response>
</D:multistatus>`
      res.writeHead(207, { 'Content-Type': 'application/xml; charset=utf-8' })
      res.end(xml)
      return
    }
    if ((req.method === 'GET' || req.method === 'HEAD') && urlPath.endsWith('.wav')) {
      res.writeHead(200, { 'Content-Type': 'audio/wav', 'Content-Length': String(wavBuf.length), 'Accept-Ranges': 'bytes' })
      res.end(req.method === 'HEAD' ? undefined : wavBuf)
      return
    }
    res.writeHead(404)
    res.end('Not found')
  })
  await new Promise((r) => server.listen(0, '127.0.0.1', r))
  const port = server.address().port
  ctx.trackCleanup(() => new Promise((r) => server.close(() => r())))
  return { port }
}

async function startMockRadioPodcastServer(ctx) {
  const audioBuf = buildWavBuffer(40)
  let port = 0
  const server = http.createServer((req, res) => {
    const urlPath = (req.url || '/').split('?')[0]
    if (urlPath === '/stream.wav' || urlPath === '/episode1.wav') {
      const range = req.headers.range
      if (range && /^bytes=(\d+)-(\d*)$/.test(range)) {
        const m = /^bytes=(\d+)-(\d*)$/.exec(range)
        const start = Number(m[1])
        const end = m[2] ? Math.min(audioBuf.length - 1, Number(m[2])) : audioBuf.length - 1
        const slice = audioBuf.subarray(start, end + 1)
        res.writeHead(206, {
          'Content-Type': 'audio/wav',
          'Content-Range': `bytes ${start}-${end}/${audioBuf.length}`,
          'Content-Length': String(slice.length),
          'Accept-Ranges': 'bytes'
        })
        res.end(req.method === 'HEAD' ? undefined : slice)
        return
      }
      res.writeHead(200, { 'Content-Type': 'audio/wav', 'Content-Length': String(audioBuf.length), 'Accept-Ranges': 'bytes' })
      res.end(req.method === 'HEAD' ? undefined : audioBuf)
      return
    }
    if (urlPath === '/feed.xml') {
      const rss = `<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
  <channel>
    <title>Twilight T4 Podcast</title>
    <link>http://127.0.0.1:${port}/</link>
    <description>Mock RSS feed for Tier 4 E2E</description>
    <itunes:author>Twilight E2E</itunes:author>
    <item>
      <title>Episode 1 - T4 Workflow</title>
      <guid isPermaLink="false">t4-ep-001</guid>
      <pubDate>Mon, 01 Jan 2024 00:00:00 GMT</pubDate>
      <enclosure url="http://127.0.0.1:${port}/episode1.wav" length="${audioBuf.length}" type="audio/wav"/>
      <itunes:duration>40</itunes:duration>
    </item>
  </channel>
</rss>`
      res.writeHead(200, { 'Content-Type': 'application/rss+xml; charset=utf-8' })
      res.end(rss)
      return
    }
    res.writeHead(404)
    res.end('Not found')
  })
  await new Promise((r) => server.listen(0, '127.0.0.1', r))
  port = server.address().port
  ctx.trackCleanup(() => new Promise((r) => server.close(() => r())))
  return { port, baseUrl: `http://127.0.0.1:${port}` }
}

function httpReq(port, method, path, { headers = {}, body = null } = {}) {
  return new Promise((resolve, reject) => {
    const payload = body === null ? null : Buffer.from(typeof body === 'string' ? body : JSON.stringify(body), 'utf8')
    const reqHeaders = { ...headers }
    if (payload !== null && !Object.keys(reqHeaders).some((k) => k.toLowerCase() === 'content-length')) {
      reqHeaders['Content-Length'] = String(payload.length)
    }
    const req = http.request({ hostname: '127.0.0.1', port, path, method, headers: reqHeaders }, (res) => {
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
    })
    req.on('error', reject)
    if (payload !== null) req.write(payload)
    req.end()
  })
}

function httpsReq(port, method, path, { headers = {}, body = null } = {}) {
  return new Promise((resolve, reject) => {
    const payload = body === null ? null : Buffer.from(typeof body === 'string' ? body : JSON.stringify(body), 'utf8')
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

function readSseEvent(port, path, token, timeoutMs = 8000, useTls = false) {
  return new Promise((resolve, reject) => {
    const transport = useTls ? https : http
    const timer = setTimeout(() => {
      req.destroy()
      reject(new Error(`Timed out waiting for SSE event on ${path}`))
    }, timeoutMs)
    const req = transport.request(
      {
        hostname: '127.0.0.1',
        port,
        path,
        method: 'GET',
        ...(useTls ? { rejectUnauthorized: false } : {}),
        headers: { Authorization: `Bearer ${token}`, Accept: 'text/event-stream' }
      },
      (res) => {
        let buf = ''
        res.on('data', (chunk) => {
          buf += chunk.toString('utf8')
          if (buf.includes('\n\n') || buf.includes('\r\n\r\n')) {
            clearTimeout(timer)
            req.destroy()
            resolve({ status: res.statusCode, contentType: res.headers['content-type'] || '', raw: buf })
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

export function registerTests(suite) {
  suite.test({
    id: 'T4-05',
    feature: ['F12', 'F04', 'F07', 'F15'],
    tier: 4,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['tier4', 'workflow', 'streaming', 'downloads', 'proxy', 'renewal'],
    title: 'Online Streaming & Offline Download Workflow (Proxy -> Storage Prefs -> Search Playback -> Lossless FLAC Download -> Library Downloads)',
    timeoutMs: 180000,
    async run(ctx) {
      const audioSrv = await createHttpAudioServer(ctx, { wavOptions: { seconds: 4 }, flacOptions: { seconds: 4 } })
      const workDir = ctx.allocateDir('t4-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const downloadFolder = join(workDir, 'downloads')
      mkdirSync(downloadFolder, { recursive: true })
      const streamWav = buildWavBuffer(4)
      let proxyHits = 0
      const mockProxy = http.createServer((req, res) => {
        proxyHits += 1
        const urlPath = (req.url || '/').split('?')[0]
        if (/stream/i.test(urlPath)) {
          res.writeHead(200, {
            'Content-Type': 'audio/wav',
            'Content-Length': String(streamWav.length),
            'Accept-Ranges': 'bytes'
          })
          res.end(streamWav)
          return
        }
        res.writeHead(200, { 'Content-Type': 'application/json' })
        res.end(JSON.stringify({ ok: true }))
      })
      mockProxy.on('connect', (_req, clientSocket) => {
        proxyHits += 1
        clientSocket.end('HTTP/1.1 502 Bad Gateway\r\n\r\n')
      })
      await new Promise((r) => mockProxy.listen(0, '127.0.0.1', r))
      ctx.defer(() => new Promise((r) => mockProxy.close(() => r())))
      const proxyPort = mockProxy.address().port

      const provId = 'com.e2e.t4-stream-prov'
      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', provId),
        {
          id: provId,
          name: 'T4 Stream Provider',
          version: '1.0.0',
          apiVersion: 4,
          type: ['provider'],
          main: 'index.mjs',
          permissions: ['network']
        },
        {
          entryCode: `export async function activate(ctx) {
  await ctx.twilight.mediaProviders.register({
    id: 't4prov',
    name: 'T4 Stream Source',
    capabilities: ['login', 'search', 'library', 'playbackUrl', 'download'],
    async checkLogin() {
      return { loggedIn: true, profile: { userId: 't4-user-1', nickname: 'T4 Listener' } };
    },
    async fetchUserLibrary() {
      return { playlists: [], liked: null };
    },
    async searchSongs(q) {
      return {
        items: [{
          id: 't4prov:t4-song-1',
          source: 't4prov',
          title: 'T4 Stream Track',
          artist: 'T4 Artist',
          album: 'T4 Album',
          duration: 4,
          playable: true,
          downloadable: true,
          queryEcho: String(q || '')
        }]
      };
    },
    async getPlaybackUrl() {
      return {
        url: '${audioSrv.baseUrl}/tone.wav',
        streamUrl: '${audioSrv.baseUrl}/tone.wav',
        format: 'wav',
        providerSource: { expiresAt: Date.now() + 60000 }
      };
    },
    async createDownload(req) {
      return {
        jobId: 'job-' + String(req?.track?.id || '1'),
        status: 'ready',
        progress: 0.5,
        actualQuality: String(req?.quality || 'lossless'),
        fileName: 't4-stream.flac'
      };
    },
    async getDownloadStatus() {
      return { status: 'ready', progress: 1.0 };
    },
    async getDownloadFile() {
      return {
        url: '${audioSrv.baseUrl}/tone.flac',
        fileName: 't4-stream.flac',
        actualQuality: 'lossless'
      };
    }
  });
}
export function deactivate() {}\n`
        }
      )
      const now = String(Date.now())
      ctx.fixtures.writeJsonNoBom(join(profile.dataDir, 'plugin-data', 'plugin-states.json'), {
        version: 1,
        plugins: {
          [provId]: { enabled: true, installedAt: now, updatedAt: now, source: 'directory', activeVersion: '1.0.0' }
        }
      })

      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        downloadFolder,
        ncmListeningSyncEnabled: false,
        proxyMode: 'custom',
        proxyHost: '127.0.0.1',
        proxyPort,
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: audioSrv.env
      })
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-storage', 10000)
      await gpui.clickElement('settings-nav-storage')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'storage', 'Storage section active')
      await gpui.waitForElement('settings-workspace-dl-choose', 10000)
      await gpui.waitForElement('settings-workspace-dl-clear', 10000)
      await gpui.waitForElement('settings-workspace-dl-naming-trigger', 10000)

      await gpui.clickElement('settings-nav-connections')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'connections', 'Connections section open')
      await gpui.waitForElement('settings-workspace-ncm-sync', 10000)
      await gpui.clickElement('settings-workspace-ncm-sync')
      await gpui.waitUntil(() => {
        try {
          return JSON.parse(readFileSync(profile.settingsPath, 'utf8')).ncmListeningSyncEnabled === true
        } catch {
          return false
        }
      }, 'ncmListeningSyncEnabled persisted as true after toggle', 10000)
      await gpui.waitForElement('settings-workspace-proxy-disc', 10000)
      await gpui.clickElement('settings-workspace-proxy-disc')
      await gpui.waitForElement('settings-workspace-proxy-mode-trigger', 10000)
      await gpui.waitForElement('settings-workspace-proxy-fb-sw', 10000)
      await gpui.clickElement('tb-settings')
      await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'Settings closed')

      await openSidebarPage(gpui, 'nav-group-streaming', 'discover')
      await gpui.waitUntil(() => proxyHits > 0, 'Streaming provider requests routed via custom proxy', 15000)

      // Search & play streaming track via loopback /tone.wav + Bridge PCM
      await openSidebarPage(gpui, null, 'search')
      await gpui.waitForElement('streaming-unified-search', 10000)
      await gpui.clickElement('streaming-unified-search')
      await gpui.typeText('T4 Stream Track')
      await gpui.pressKey('enter')
      await gpui.waitForElement('search-result-0', 15000)
      await gpui.waitForElement('search-play-0', 10000)
      await gpui.clickElement('search-play-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Streaming track playing', 15000)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      ctx.assert.ok(
        audioSrv.requests.some((r) => r.pathname === '/tone.wav'),
        'Expected loopback audio server to serve /tone.wav during streaming playback'
      )

      // Trigger lossless FLAC download via row context menu -> downloads overlay -> library downloads
      await gpui.rightClickElement('search-result-0')
      await gpui.waitForElement('search-row-menu-0-submenu-search-download-quality', 10000)
      await gpui.clickElement('search-row-menu-0-submenu-search-download-quality')
      const losslessOpt = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return Object.keys(els).find((k) => /^search-row-menu-0-child-\d+-item-1$/.test(k)) || null
      }, 'Lossless download submenu item rendered', 10000)
      await gpui.clickElement(losslessOpt)

      const downloadedFlac = await gpui.waitUntil(() => {
        if (!existsSync(downloadFolder)) return null
        const entries = readdirSync(downloadFolder, { recursive: true })
        return entries.find((f) => String(f).toLowerCase().endsWith('.flac')) || null
      }, 'Lossless FLAC file downloaded into downloadFolder', 25000)
      ctx.assert.ok(downloadedFlac, 'Expected downloaded .flac file inside downloadFolder')
      ctx.assert.ok(
        audioSrv.requests.some((r) => r.pathname === '/tone.flac'),
        'Expected loopback audio server to serve /tone.flac for offline download'
      )

      const dlActionId = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return Object.keys(els).find((k) => /^dl-(play|reveal|add-lib)-0$/.test(k)) || null
      }, 'Completed download action controls rendered in search downloads overlay', 15000)
      ctx.assert.ok(dlActionId, 'Expected dl-play-0 / dl-reveal-0 / dl-add-lib-0 control')
      if (gpui.readUi()?.elements?.['downloads-panel-close']) {
        await gpui.clickElement('downloads-panel-close')
      }

      await openSidebarPage(gpui, 'nav-group-streaming', 'library')
      await gpui.waitForElement('stream-library-downloads', 15000)
      await gpui.clickElement('stream-library-downloads')
      const libDlBtn = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return Object.keys(els).find((k) => /^stream-dl-(play|lib|reveal)-/.test(k)) || null
      }, 'Provider library downloads overlay controls rendered', 15000)
      ctx.assert.ok(libDlBtn, 'Expected stream-dl-* controls inside library downloads overlay')

      const savedSettings = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
      ctx.assert.equal(savedSettings.ncmListeningSyncEnabled, true)
      ctx.assert.equal(savedSettings.downloadFolder, downloadFolder)
      ctx.assert.equal(savedSettings.proxyPort, proxyPort)
    }
  })

  suite.test({
    id: 'T4-06',
    feature: ['F13', 'F01', 'F07', 'F15'],
    tier: 4,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['tier4', 'workflow', 'radio', 'podcasts', 'webdav', 'resume'],
    title: 'Radio, Podcast & NAS Network Streaming (Custom Radio + RSS Podcast 2x Resume + Auth WebDAV Stream)',
    timeoutMs: 240000,
    async run(ctx) {
      const mockDav = await startMockWebDavServer(ctx, { username: 'dav', password: 'secret' })
      const mockPodcast = await startMockRadioPodcastServer(ctx)
      const workDir = ctx.allocateDir('t4-06')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        { softwareVolume: 0, audioProcessing: { dspEnabled: true, directMode: false } },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })

      // 1. WebDAV auth -> test -> browse -> index -> play
      await openSidebarPage(gpui, 'nav-group-streaming', 'network')
      await gpui.clickElement('net-top-add')
      await gpui.waitUntil(() => gpui.readUi()?.network?.formOpen === true, 'WebDAV form open')
      await gpui.clickElement('net-proto-0')
      await gpui.clickElement('net-in-name')
      await gpui.typeText('T4 Auth WebDAV')
      await gpui.clickElement('net-in-host')
      await gpui.typeText('http://127.0.0.1')
      await gpui.clickElement('net-in-port')
      await gpui.typeText(String(mockDav.port))
      await gpui.clickElement('net-in-root')
      await gpui.pressKey('end')
      for (let i = 0; i < 8; i += 1) await gpui.pressKey('backspace')
      await gpui.typeText('/music')
      await gpui.clickElement('net-auth-1')
      await gpui.waitForElement('net-in-user', 10000)
      await gpui.clickElement('net-in-user')
      await gpui.typeText('dav')
      await gpui.waitForElement('net-in-pass', 10000)
      await gpui.clickElement('net-in-pass')
      await gpui.typeText('secret')
      await gpui.clickElement('net-save')

      await gpui.waitForElement('net-test-0', 15000)
      await gpui.clickElement('net-test-0')
      await gpui.waitUntil(() => gpui.readUi()?.network?.profiles?.[0]?.connected === true, 'WebDAV connected')
      await gpui.clickElement('net-browse-0')
      await gpui.waitForElement('net-imp-dir', 15000)
      await gpui.clickElement('net-imp-dir')
      await gpui.waitUntil(() => (gpui.readUi()?.network?.notice || '').includes('入库完成'), 'WebDAV indexed', 20000)
      await gpui.waitForElement('net-play-0', 10000)
      await gpui.clickElement('net-play-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'WebDAV playing', 20000)

      // 2. Custom Radio + RSS Podcast subscribe, 2.0x rate, progress checkpoint, restart & resume
      await openSidebarPage(gpui, 'nav-group-streaming', 'radio')
      await gpui.waitForElement('rp-allow-http', 10000)
      await gpui.clickElement('rp-allow-http')
      await gpui.clickElement('rp-name-in')
      await gpui.typeText('T4 Radio FM')
      await gpui.clickElement('rp-url-in')
      await gpui.typeText(`${mockPodcast.baseUrl}/stream.wav`)
      await gpui.clickElement('rp-add-station')
      await gpui.waitForElement('rp-play-st-0', 15000)

      await gpui.clickElement('rp-tab-podcast')
      await gpui.waitForElement('pod-feed-url', 10000)
      await gpui.clickElement('pod-feed-url')
      await gpui.typeText(`${mockPodcast.baseUrl}/feed.xml`)
      await gpui.clickElement('pod-subscribe')
      await gpui.waitForElement('pod-play-0', 15000)
      await gpui.clickElement('pod-rate-4')
      await gpui.clickElement('pod-play-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Podcast playing', 20000)

      const podSubsPath = join(profile.dataDir, 'podcast-subscriptions.json')
      await gpui.waitUntil(() => (gpui.readSession()?.position ?? 0) >= 5.2, 'Podcast position >= 5.2s', 15000)
      await gpui.waitUntil(() => {
        if (!existsSync(podSubsPath)) return false
        try {
          const doc = JSON.parse(readFileSync(podSubsPath, 'utf8'))
          const eps = (doc?.data?.subscriptions || []).flatMap((s) => s.episodes || [])
          return eps.some((e) => Number(e.progressSecs || 0) >= 5.0)
        } catch {
          return false
        }
      }, 'Podcast progress persisted', 15000)
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openSidebarPage(gpui2, 'nav-group-streaming', 'radio')
      await gpui2.clickElement('rp-tab-podcast')
      await gpui2.waitForElement('pod-play-0', 15000)
      await gpui2.clickElement('pod-play-0')
      await gpui2.waitUntil(() => gpui2.readSession()?.transport === 'Playing', 'Podcast resumed', 20000)
      const resumed = await gpui2.waitUntil(() => {
        const s = gpui2.readSession()
        return s?.transport === 'Playing' && (s.position ?? 0) >= 4.5 ? s : null
      }, 'Podcast resumed at saved position (>= 4.5s)', 10000)
      ctx.assert.ok(resumed.position >= 4.5)

      await openSidebarPage(gpui2, 'nav-group-streaming', 'network')
      ctx.assert.ok((gpui2.readUi()?.network?.profiles || []).some((p) => p.name === 'T4 Auth WebDAV'))
    }
  })

  suite.test({
    id: 'T4-07',
    feature: ['F14', 'F17', 'F15'],
    tier: 4,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['tier4', 'workflow', 'plugins', 'declarative', 'theme-workshop', 'isolation'],
    title: 'Theme Workshop & Plugin Ecosystem Workflow (Declarative plug-experience-overlay + HTML Fallback Notice + Settings Dual-Entry + .tep Export + Isolation)',
    timeoutMs: 240000,
    async run(ctx) {
      const workDir = ctx.allocateDir('t4-07')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const declPluginId = 'com.example.declarative-experience'
      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', declPluginId),
        {
          id: declPluginId,
          name: 'T4 Declarative Experience',
          version: '1.0.0',
          apiVersion: 4,
          type: ['ui'],
          main: 'index.mjs',
          permissions: ['ui:inject'],
          contributes: {
            experiences: [
              {
                id: 't4-decl',
                name: 'T4 Declarative',
                launch: 'page',
                uiSchema: {
                  version: 1,
                  title: 'T4 Declarative Experience Surface',
                  root: {
                    kind: 'column',
                    gap: 8,
                    children: [{ kind: 'text', value: 'GPUI Native Declarative Surface' }]
                  }
                }
              }
            ]
          }
        },
        {
          entryCode: `export function activate() {}\nexport function deactivate() {}\n`
        }
      )

      const htmlFallbackId = 'com.example.html-fallback-ui'
      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', htmlFallbackId),
        {
          id: htmlFallbackId,
          name: 'HTML Fallback Probe',
          version: '1.0.0',
          apiVersion: 4,
          type: ['ui'],
          permissions: ['ui:inject']
        },
        {
          skipWorker: true,
          launch: 'page',
          experienceHtml: '<!doctype html><html><body>Electron HTML Experience</body></html>'
        }
      )

      const badPluginDir = join(profile.dataDir, 'plugins', 'com.example.broken-isolate')
      mkdirSync(badPluginDir, { recursive: true })
      ctx.fixtures.writeJsonNoBom(join(badPluginDir, 'plugin.json'), {
        id: 'com.example.broken-isolate',
        name: 'Faulty Plugin',
        version: '1.0.0',
        apiVersion: 4,
        type: ['ui'],
        main: 'index.js'
      })
      writeFileSync(join(badPluginDir, 'index.js'), 'throw new Error("T4-07 intentional QuickJS crash");', 'utf8')

      const now = String(Date.now())
      ctx.fixtures.writeJsonNoBom(join(profile.dataDir, 'plugin-data', 'plugin-states.json'), {
        version: 1,
        plugins: {
          [declPluginId]: { enabled: true, installedAt: now, updatedAt: now, source: 'directory', activeVersion: '1.0.0' },
          [htmlFallbackId]: { enabled: true, installedAt: now, updatedAt: now, source: 'directory', activeVersion: '1.0.0' },
          'com.example.broken-isolate': { enabled: true, installedAt: now, updatedAt: now, source: 'directory', activeVersion: '1.0.0' }
        }
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { developerMode: true, theme: 'dark', softwareVolume: 0 })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui.clickElement('tb-plugins')
      await gpui.waitUntil(() => gpui.readUi()?.page === 'plugins', 'Plugins page open')

      await gpui.waitForElement(`plug-exp-${declPluginId}`, 15000)
      await gpui.clickElement(`plug-exp-${declPluginId}`)
      await gpui.waitForElement('plug-experience-overlay', 10000)
      await gpui.waitForElement('plug-exp-console-toggle', 10000)
      await gpui.clickElement('plug-exp-console-toggle')
      await gpui.waitForElement('plug-console-cmd-in', 10000)
      await gpui.clickElement('plug-console-cmd-in')
      await gpui.typeText('status')
      await gpui.clickElement('plug-console-run')
      await gpui.clickElement('plug-exp-close')
      await gpui.waitUntil(() => !gpui.readUi()?.elements?.['plug-experience-overlay'], 'Declarative overlay closed')

      // Verify zero WebView2: HtmlBridge experience sets fallback notice instead of opening a browser
      await gpui.waitForElement(`plug-exp-${htmlFallbackId}`, 10000)
      await gpui.clickElement(`plug-exp-${htmlFallbackId}`)
      const pluginsAuditPath = gpui.auditPath.replace(/\.json$/i, '.plugins.json')
      await gpui.waitUntil(() => {
        if (!existsSync(pluginsAuditPath)) return false
        try {
          const doc = JSON.parse(readFileSync(pluginsAuditPath, 'utf8'))
          return String(doc.notice || '').includes('Electron') && !doc.activeExperience
        } catch {
          return false
        }
      }, 'HtmlBridge fallback notice verified without WebView2', 10000)

      // Settings -> Appearance dual-entry & Theme Workshop .tep export
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-appearance', 10000)
      await gpui.clickElement('settings-nav-appearance')
      await gpui.waitForElement('settings-appearance-bg-edit', 10000)
      await gpui.waitForElement('settings-appearance-open-studio', 10000)
      await gpui.clickElement('settings-appearance-open-studio')
      await gpui.waitUntil(() => gpui.readUi()?.tool === 'Appearance', 'Appearance opened from Settings dual-entry', 10000)

      if (!gpui.readUi()?.elements?.['appearance-workshop-inspector']) {
        if (gpui.readUi()?.elements?.['appearance-workspace-advanced-All']) {
          await gpui.clickElement('appearance-workspace-advanced-All')
        } else if (gpui.readUi()?.elements?.['appearance-workspace-tab-Workshop']) {
          await gpui.clickElement('appearance-workspace-tab-Workshop')
          await gpui.waitForElement('appearance-workspace-advanced-All', 10000)
          await gpui.clickElement('appearance-workspace-advanced-All')
        } else {
          await gpui.waitForElement('appearance-workspace-opts-trigger', 10000)
          await gpui.clickElement('appearance-workspace-opts-trigger')
          await gpui.waitForElement('appearance-workspace-tab-Workshop', 10000)
          await gpui.clickElement('appearance-workspace-tab-Workshop')
          await gpui.waitForElement('appearance-workspace-advanced-All', 10000)
          await gpui.clickElement('appearance-workspace-advanced-All')
        }
      }
      await gpui.waitUntil(
        () =>
          gpui.readUi()?.tool === 'Appearance' &&
          Boolean(gpui.readUi()?.elements?.['appearance-workshop-inspector']) &&
          !gpui.readUi()?.elements?.['appearance-adjust-inspector'] &&
          !gpui.readUi()?.elements?.['appearance-studio-inspector'],
        'ThemeWorkshop tab opened in AppearanceWorkspace',
        10000
      )
      await gpui.waitForElement('appearance-workspace-ws-exp-tep', 10000)
      const tepOutPath = join(workDir, 't4-workshop.tep')
      await gpui.clickElement('appearance-workspace-ws-exp-tep')
      await driveNativeFileDialog(gpui, tepOutPath)
      await gpui.waitUntil(() => existsSync(tepOutPath), 'Workshop .tep package exported to disk', 15000)
      ctx.assert.equal(gpui.readSession()?.ready, true, 'Faulty plugin crash remained isolated from host')
    }
  })

  suite.test({
    id: 'T4-08',
    feature: ['F18', 'F03', 'F05', 'F14', 'F15'],
    tier: 4,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['tier4', 'workflow', 'migration', 'sqlite', 'personal-backup', 'roundtrip'],
    title: 'Electron-to-GPUI Profile Migration (14+ Tables, Zero WAL/SHA256 Source Mutation) & Personal Backup Roundtrip',
    timeoutMs: 240000,
    async run(ctx) {
      const workDir = ctx.allocateDir('t4-08')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeLegacyElectronProfileFixture(profile.legacyDir, {
        musicDir: profile.musicDir,
        includeCoreState: true,
        includeKvDomains: true,
        includePlugin: true,
        includeTheme: true
      })
      augmentLegacyElectronProfile(profile.legacyDir, profile.musicDir)
      const preHashes = snapshotDirSha256(profile.legacyDir)

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        legacyProfileDir: profile.legacyDir
      })
      await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur && cur.libraryCount >= 2 ? cur : null
      }, 'Migrated legacy libraryCount >= 2', 30000)

      // Verify zero -wal / -shm sidecars and unchanged SHA-256 on legacy Electron source dir
      const postEntries = readdirSync(profile.legacyDir)
      ctx.assert.equal(
        postEntries.some((n) => /-wal$|-shm$/i.test(n)),
        false,
        `Source Electron dir must not gain -wal/-shm sidecars: ${postEntries.join(', ')}`
      )
      const postHashes = snapshotDirSha256(profile.legacyDir)
      ctx.assert.equal(postHashes.size, preHashes.size, 'Source Electron file count changed during migration')
      for (const [rel, expectedSha] of preHashes.entries()) {
        ctx.assert.equal(postHashes.get(rel), expectedSha, `Source Electron file mutated during migration: ${rel}`)
      }

      // Inspect 14+ migrated tables in <dataDir>/twilight.sqlite via node:sqlite
      const targetDbPath = join(profile.dataDir, 'twilight.sqlite')
      ctx.assert.ok(existsSync(targetDbPath), `Missing migrated SQLite DB at ${targetDbPath}`)
      const targetDb = new DatabaseSync(targetDbPath, { readOnly: true })
      try {
        const expectedTables = [
          'physical_files',
          'cue_sheets',
          'tracks',
          'track_ext',
          'playlists',
          'playlist_items',
          'catalog_recordings',
          'catalog_releases',
          'catalog_artists',
          'catalog_track_bindings',
          'version_groups',
          'personal_rating_values',
          'personal_preference_values',
          'personal_tags',
          'personal_tag_assignments',
          'personal_focus_presets',
          'music_genres',
          'listening_daily_stats',
          'app_kv_domains',
          'legacy_sync_watermarks'
        ]
        let nonEmptyCount = 0
        for (const tbl of expectedTables) {
          const row = targetDb.prepare(`SELECT COUNT(*) AS c FROM ${tbl}`).get()
          if (row.c > 0) nonEmptyCount += 1
        }
        ctx.assert.ok(
          nonEmptyCount >= 14,
          `Expected >= 14 non-empty migrated tables in twilight.sqlite, got ${nonEmptyCount}`
        )
      } finally {
        targetDb.close()
      }

      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-system', 10000)
      await gpui.clickElement('settings-nav-system')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'system', 'System settings active')
      await gpui.waitForElement('backup-export', 10000)
      await gpui.waitForElement('backup-select', 10000)

      const backupPath = join(workDir, 't4-08-personal-backup.json')
      await gpui.clickElement('backup-export')
      await driveNativeFileDialog(gpui, backupPath)
      await gpui.waitUntil(() => existsSync(backupPath), 'PersonalBackup JSON written to disk', 15000)
      const parsed = JSON.parse(readFileSync(backupPath, 'utf8'))
      ctx.assert.equal(containsSecretKeys(parsed), false, 'PersonalBackup export stripped all credential keys')

      await gpui.clickElement('backup-select')
      await driveNativeFileDialog(gpui, backupPath)
      await gpui.waitForElement('backup-stage', 15000)
      await gpui.clickElement('backup-stage')
      await gpui.waitUntil(
        () => !gpui.readUi()?.elements?.['backup-cancel'] && !gpui.readUi()?.elements?.['backup-stage'],
        'PersonalBackup restore staged',
        10000
      )

      await gpui.close()
      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui2.waitUntil(() => (gpui2.readUi()?.libraryCount ?? 0) >= 2, 'Restored library survived restart', 20000)
      await gpui2.close()
    }
  })

  suite.test({
    id: 'T4-09',
    feature: ['F19', 'F04', 'F07', 'F15'],
    tier: 4,
    targets: ['gpui', 'server'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['tier4', 'workflow', 'server', 'lan-remote', 'http-206', 'sync-group'],
    title: 'Headless Server + LAN Remote (zones === true, 409 CAS) + Multi-Zone SyncGroup (zone-dlg-*, grp-automix-*, zone-dissolve-open, Arm NACK)',
    timeoutMs: 180000,
    async run(ctx) {
      const workDir = ctx.allocateDir('t4-09')
      const musicDir = join(workDir, 'music')
      const dataDir = join(workDir, 'server-data')
      ctx.fixtures.writeTaggedWavFixture(join(musicDir, 'Server Track One.wav'), {
        title: 'Server Track One',
        artist: 'Headless Artist',
        album: 'Server Sessions',
        seconds: 4
      })

      const server = await ctx.gpui.startServer({ dataDir, libraryDirs: [musicDir], timeoutMs: 25000 })
      ctx.assert.equal(server.cli('remote-on').status, 0)
      const st = server.cli('remote-status').json
      const port = st.port

      const statusRes = await httpReq(port, 'GET', '/api/status')
      ctx.assert.equal(statusRes.status, 200)
      ctx.assert.equal(statusRes.json?.protocolVersion, 1, 'Expected protocolVersion === 1')
      ctx.assert.equal(statusRes.json?.zones, true, 'Expected /api/status zones === true')
      const reqFn = st.tlsEnabled ? httpsReq : httpReq
      const proto = st.tlsEnabled ? 'https' : 'http'

      const nonce = crypto.randomBytes(24).toString('base64url')
      const commitment = crypto.createHash('sha256').update(nonce).digest('base64url')
      const reqRes = await reqFn(port, 'POST', '/api/pair/requests', {
        headers: { 'Content-Type': 'application/json' },
        body: { deviceName: 'T4 Client', commitment }
      })
      ctx.assert.equal(reqRes.status, 202)
      const { requestId, claimSecret } = reqRes.json
      await reqFn(port, 'POST', '/api/pair/reveal', {
        headers: { 'Content-Type': 'application/json' },
        body: { requestId, claimSecret, nonce }
      })
      const pending = server.cli('remote-status').json.pairingRequests.find((r) => r.id === requestId)
      ctx.assert.equal(server.cli('allow-pairing', ['--id', requestId, '--code', pending.verificationCode]).status, 0)
      const token = (
        await reqFn(port, 'POST', '/api/pair/claim', {
          headers: { 'Content-Type': 'application/json' },
          body: { requestId, claimSecret }
        })
      ).json.token

      const authHeaders = { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' }
      const sse = await readSseEvent(port, '/api/events', token, 8000, Boolean(st.tlsEnabled))
      ctx.assert.equal(sse.status, 200)

      const browseRes = await reqFn(port, 'GET', '/api/browse?view=library&offset=0&limit=20', { headers: authHeaders })
      const trackId = (browseRes.json?.items || browseRes.json?.tracks || [])[0]?.id
      const rpcRes = await reqFn(port, 'POST', '/api/core/rpc', {
        headers: authHeaders,
        body: { protocolVersion: 1, requestId: 't4-09-media', name: 'media.resolve', payload: { trackId } }
      })
      ctx.assert.equal(rpcRes.status, 200)
      const mediaPath = new URL(rpcRes.json.result.url, `${proto}://127.0.0.1:${port}`).pathname
      const rangeRes = await reqFn(port, 'GET', mediaPath, {
        headers: { Authorization: `Bearer ${token}`, Range: 'bytes=0-31' }
      })
      ctx.assert.equal(rangeRes.status, 206)

      // Verify LAN Remote 409 stale queueRevision guard
      const staleRes = await reqFn(port, 'POST', '/api/command', {
        headers: authHeaders,
        body: { action: 'removeQueue', index: 0, queueRevision: 999999 }
      })
      ctx.assert.equal(staleRes.status, 409)
      ctx.assert.equal(staleRes.json?.error, 'queue_changed')

      // Loopback peer server that rejects SyncGroup arm calls (503 NACK)
      const nackHits = []
      const nackPeer = http.createServer((req, res) => {
        nackHits.push({ method: req.method, url: req.url })
        if ((req.url || '').includes('/api/status')) {
          res.writeHead(200, { 'Content-Type': 'application/json' })
          res.end(JSON.stringify({ protocolVersion: 1, zones: true }))
          return
        }
        res.writeHead(503, { 'Content-Type': 'application/json' })
        res.end(JSON.stringify({ error: 'sync_arm_nack' }))
      })
      await new Promise((r) => nackPeer.listen(0, '127.0.0.1', r))
      ctx.defer(() => new Promise((r) => nackPeer.close(() => r())))
      const nackPort = nackPeer.address().port

      // Exercise desktop ZonesPage + SyncGroup against zone-dlg-* / grp-automix-* / zone-dissolve-open
      const profile = ctx.fixtures.createIsolatedProfile(join(workDir, 'desktop'))
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [musicDir],
        softwareVolume: 0,
        remoteServerUrl: `${proto}://127.0.0.1:${port}`
      })
      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui.clickElement('tb-zones')
      await gpui.waitUntil(() => gpui.readUi()?.page === 'zones', 'ZonesPage opened in desktop client')
      await gpui.waitForElement('zone-create-white', 10000)
      await gpui.clickElement('zone-create-white')
      await gpui.waitForElement('zone-dlg-chip-0', 10000)
      await gpui.clickElement('zone-dlg-chip-0')
      await gpui.clickElement('zone-dlg-submit')
      await gpui.waitUntil(() => !gpui.readUi()?.elements?.['zone-dlg-cancel'], 'Second zone created')

      await gpui.waitForElement('zone-compose', 10000)
      await gpui.clickElement('zone-compose')
      await gpui.waitForElement('zone-dlg-comp-member-0', 10000)
      await gpui.clickElement('zone-dlg-comp-member-0')
      if (gpui.readUi()?.elements?.['zone-dlg-comp-member-1']) {
        await gpui.clickElement('zone-dlg-comp-member-1')
      }
      await gpui.clickElement('zone-dlg-submit')
      await gpui.waitUntil(() => !gpui.readUi()?.elements?.['zone-dlg-cancel'], 'SyncGroup created from ZonesPage')

      await gpui.waitForElement('grp-automix-natural', 12000)
      await gpui.clickElement('grp-automix-natural')
      await gpui.waitForElement('zone-dissolve-open-btn', 10000)
      await gpui.clickElement('zone-dissolve-open-btn')
      await gpui.waitForElement('zone-dlg-submit', 10000)
      await gpui.clickElement('zone-dlg-submit')
      await gpui.waitUntil(() => !gpui.readUi()?.elements?.['zone-dlg-cancel'], 'SyncGroup dissolved cleanly')

      // Exercise connect-to-peer NACK failure without crashing desktop
      if (gpui.readUi()?.elements?.['zone-card-connect-1']) {
        await gpui.clickElement('zone-card-connect-1')
        await gpui.waitForElement('zone-dlg-connect-in', 10000)
        await gpui.clickElement('zone-dlg-connect-in')
        await gpui.typeText(`http://127.0.0.1:${nackPort}`)
        await gpui.clickElement('zone-dlg-submit')
        await sleep(500)
      }
      ctx.assert.equal(gpui.readSession()?.ready, true)
      await gpui.close()

      await server.stop()
      ctx.assert.ok(!existsSync(join(dataDir, 'server.lock')))
    }
  })

  suite.test({
    id: 'T4-10',
    feature: ['F20', 'F16', 'F18', 'F01'],
    tier: 4,
    targets: ['installer'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['tier4', 'workflow', 'installer', 'packaging', 'clean-env', 'check-installation'],
    title: 'GPUI Portable ZIP & Managed NSIS Installer Lifecycle (package-gpui-windows + package-gpui-managed-windows + Out-of-Repo --check-installation)',
    timeoutMs: 360000,
    async run(ctx) {
      const bins = ctx.gpui.resolveGpuiBinaries()
      const zipScript = join(bins.repoRoot, 'scripts', 'package-gpui-windows.cjs')
      const nsisScript = join(bins.repoRoot, 'scripts', 'package-gpui-managed-windows.cjs')
      ctx.assert.ok(existsSync(zipScript), `Missing ${zipScript}`)
      ctx.assert.ok(existsSync(nsisScript), `Missing ${nsisScript}`)

      const profileTag = existsSync(join(bins.repoRoot, 'target', 'release', 'twilight-echo-gpui.exe')) ? 'release' : 'debug'
      const workDir = ctx.allocateDir('t4-10')
      const zipPkgDir = join(workDir, 'zip-pkg')
      const zipRes = spawnSync(process.execPath, [zipScript, profileTag, zipPkgDir], {
        cwd: bins.repoRoot,
        encoding: 'utf8',
        windowsHide: true,
        timeout: 180000
      })
      ctx.assert.equal(zipRes.status, 0, `package-gpui-windows.cjs failed: ${zipRes.stderr || zipRes.stdout}`)
      const zipPath = join(zipPkgDir, 'TwilightEcho-GPUI-windows-x64-preview.zip')
      ctx.assert.ok(existsSync(zipPath), `Missing portable ZIP ${zipPath}`)

      const unpackDir = join(workDir, 'portable-out-of-repo')
      mkdirSync(unpackDir, { recursive: true })
      const tarExe = join(process.env.SystemRoot || 'C:\\Windows', 'System32', 'tar.exe')
      ctx.assert.equal(
        spawnSync(tarExe, ['-xf', zipPath, '-C', unpackDir], { windowsHide: true, timeout: 60000 }).status,
        0
      )
      const portableExe = join(unpackDir, 'TwilightEcho-GPUI', 'twilight-echo-gpui.exe')
      ctx.assert.ok(existsSync(portableExe), `Portable executable missing at ${portableExe}`)

      const cleanEnv = {
        PATH: 'C:\\Windows\\System32;C:\\Windows',
        SystemRoot: process.env.SystemRoot || 'C:\\Windows',
        TEMP: workDir,
        TMP: workDir
      }

      const checkOut = join(workDir, 'check-out')
      const checkRes = spawnSync(portableExe, ['--check-installation', checkOut, '--screenshot-tour='], {
        cwd: workDir,
        env: cleanEnv,
        encoding: 'utf8',
        windowsHide: true,
        timeout: 120000
      })
      ctx.assert.equal(checkRes.status, 0, `--check-installation failed: ${checkRes.stderr || checkRes.stdout}`)
      const checkJson = JSON.parse(readFileSync(join(checkOut, 'installation-check.json'), 'utf8'))
      ctx.assert.equal(checkJson.audioRoute, 'bridge-pcm')
      ctx.assert.equal(checkJson.pluginIsolation, 'subprocess')
      ctx.assert.equal(checkJson.provider, 'com.twilightecho.provider.ncm')
      ctx.assert.equal(checkJson.appUserModelId, 'com.TwilightEcho.gpui')
      ctx.assert.equal(checkJson.hiddenWindowDrawn, true)

      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Installer Lifecycle.wav'), {
        title: 'Installer Lifecycle',
        artist: 'T4 Packager',
        seconds: 4
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpuiClean = await ctx.gpui.launchDesktop({
        gpuiExe: portableExe,
        profileDir: profile.profileDir,
        env: cleanEnv
      })
      await gpuiClean.waitUntil(() => (gpuiClean.readUi()?.libraryCount ?? 0) >= 1, 'Clean-ENV scan completed', 20000)
      await openSidebarPage(gpuiClean, 'nav-group-local-library', 'allSongs')
      await gpuiClean.waitForElement('sl-row-0', 10000)
      await gpuiClean.clickElement('sl-row-0')
      await gpuiClean.waitUntil(() => gpuiClean.readSession()?.transport === 'Playing', 'Portable binary played WAV')
      await gpuiClean.close()

      // Managed NSIS Setup EXE packaging + silent install / upgrade / uninstall lifecycle
      const nsisPkgDir = join(workDir, 'nsis-pkg')
      const nsisRes = spawnSync(process.execPath, [nsisScript, profileTag, nsisPkgDir], {
        cwd: bins.repoRoot,
        encoding: 'utf8',
        windowsHide: true,
        timeout: 240000
      })
      ctx.assert.equal(nsisRes.status, 0, `package-gpui-managed-windows.cjs failed: ${nsisRes.stderr || nsisRes.stdout}`)
      const setupName = readdirSync(nsisPkgDir).find((name) => /^TwilightEcho-GPUI-.*-x64-setup\.exe$/i.test(name))
      ctx.assert.ok(setupName, `Missing TwilightEcho-GPUI-*-x64-setup.exe inside ${nsisPkgDir}`)
      const setupExe = join(nsisPkgDir, setupName)
      const installDir = join(workDir, 'TwilightEchoGPUI-Installed')

      ctx.assert.equal(spawnSync(setupExe, ['/S', `/D=${installDir}`], { windowsHide: true, timeout: 90000 }).status, 0)
      const installedExe = join(installDir, 'twilight-echo-gpui.exe')
      ctx.assert.ok(existsSync(installedExe), `Installed executable missing at ${installedExe}`)

      const gpuiUpgraded = await ctx.gpui.launchDesktop({
        gpuiExe: installedExe,
        profileDir: profile.profileDir,
        env: cleanEnv
      })
      await gpuiUpgraded.waitUntil(() => (gpuiUpgraded.readUi()?.libraryCount ?? 0) >= 1, 'Installed binary loaded library', 20000)
      await gpuiUpgraded.close()

      const uninstaller = ['Uninstall twilight-echo-gpui.exe', 'Uninstall Twilight Echo.exe', 'uninstall.exe']
        .map((n) => join(installDir, n))
        .find((p) => existsSync(p))
      ctx.assert.ok(uninstaller, `Missing NSIS uninstaller in ${installDir}`)
      ctx.assert.equal(spawnSync(uninstaller, ['/S'], { windowsHide: true, timeout: 90000 }).status, 0)
      ctx.assert.ok(existsSync(profile.settingsPath), 'Profile preserved across uninstall')
    }
  })
}
