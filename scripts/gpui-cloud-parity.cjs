// A disposable copy of each program's own bundled provider. Only its upstream
// HTTP responses are replaced; no production plugin, account, or install is edited.
'use strict'
const fs = require('node:fs')
const path = require('node:path')
const http = require('node:http')
const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { evaluate } = require('./theme-visual-regression.cjs')
const { jacket } = require('./fixtures/streaming-artwork.cjs')
const join = path.join,
  sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const id = 'com.twilightecho.provider.ncm'
function link(src, dest) {
  if (fs.statSync(src).isDirectory()) fs.symlinkSync(path.resolve(src), dest, 'junction')
  else fs.copyFileSync(src, dest)
}
// This function is serialized into the installed fixture, using no Node globals.
function fixtureRequest(base) {
  let imported = false
  const titles = [
    '海岸线录音',
    '雨水中的灯塔',
    '夜航手记',
    '沿岸电台',
    '返航',
    '微光之下',
    '冬季观测'
  ]
  return async function request(path) {
    if (path.startsWith('/login/status'))
      return {
        code: 200,
        profile: { userId: 1234, nickname: '云盘审听', signature: '', follows: 0, followeds: 0 }
      }
    if (path.startsWith('/user/cloud')) {
      const offset = Number((path.match(/offset=(\d+)/) || [])[1] || 0)
      const records = imported ? [...titles, '测试素材'] : titles
      const window = records.slice(offset, offset === 0 ? 4 : undefined)
      return {
        code: 200,
        count: records.length,
        hasMore: offset + window.length < records.length,
        data: window.map((name, k) => {
          const i = offset + k,
            artist = ['周遥', 'Harbor Ensemble', '南风录音社'][i % 3],
            album = ['海岸电台', '雨夜现场', '夜航日志'][i % 3]
          return {
            songId: 800 + i,
            fileName: artist + ' - ' + name + '.wav',
            fileSize: 3840044,
            addTime: 1704000000000 + i * 86400000,
            simpleSong: {
              id: 200 + i,
              name,
              dt: 40000,
              type: 'wav',
              size: 3840044,
              ar: [{ id: 30 + (i % 3), name: artist }],
              al: { id: 70 + (i % 3), name: album, picUrl: base + '/jacket/' + (i % 3) + '.png' }
            }
          }
        })
      }
    }
    if (path.startsWith('/song/url') || path.startsWith('/song/music/url'))
      return {
        code: 200,
        data: [
          { code: 200, url: base + '/audio.wav', type: 'wav', size: 3840044, br: 768000, expi: 600 }
        ]
      }
    if (path.startsWith('/cloud/upload/token')) {
      const q = (k) =>
        decodeURIComponent((path.match(new RegExp('[?&]' + k + '=([^&]*)')) || [])[1] || '')
      return {
        code: 200,
        data: {
          needUpload: true,
          songId: 8822,
          resourceId: 3721,
          uploadToken: 'fixture-storage-grant',
          uploadUrl: base + '/upload',
          md5: q('md5'),
          fileSize: Number(q('fileSize')),
          filename: q('filename')
        }
      }
    }
    if (path.startsWith('/cloud/upload/complete')) {
      imported = true
      return { code: 200, data: { songId: 8822 } }
    }
    if (path.startsWith('/song/cloud/download'))
      return { code: 200, data: { url: base + '/audio.wav' } }
    if (path.startsWith('/user/playlist')) return { code: 200, playlist: [] }
    if (path.startsWith('/likelist')) return { code: 200, ids: [] }
    if (path.startsWith('/lyric')) return { code: 200, lrc: { lyric: '' } }
    return { code: 200, data: [], list: [], playlist: [], songs: [] }
  }
}
// Hold only the isolated NOS acknowledgement until each desktop displays its live task.
const uploadBarriers = new Map()
async function prepare({
  root,
  referenceRoot,
  output,
  native,
  env,
  referenceProfile,
  nativeProfile
}) {
  let songFile = join(output, 'fixture-music', 'Night Garden', 'Night Bloom.wav')
  if (!fs.existsSync(songFile)) {
    const b = Buffer.alloc(44 + 40 * 96000)
    b.write('RIFF')
    b.writeUInt32LE(b.length - 8, 4)
    b.write('WAVEfmt ', 8)
    b.writeUInt32LE(16, 16)
    b.writeUInt16LE(1, 20)
    b.writeUInt16LE(1, 22)
    b.writeUInt32LE(48000, 24)
    b.writeUInt32LE(96000, 28)
    b.writeUInt16LE(2, 32)
    b.writeUInt16LE(16, 34)
    b.write('data', 36)
    b.writeUInt32LE(b.length - 44, 40)
    songFile = join(output, 'cloud-tone.wav')
    fs.writeFileSync(songFile, b)
  }
  const audio = fs.readFileSync(songFile),
    demo = join(output, 'cloud-selected.wav')
  fs.writeFileSync(demo, audio)
  const jackets = [0, 1, 2].map(jacket),
    requests = []
  const record = (event) => {
    requests.push(event)
    fs.writeFileSync(join(output, 'cloud-http.json'), JSON.stringify(requests, null, 2))
  }
  let release
  const acknowledged = new Promise((resolve) => {
    release = resolve
  })
  uploadBarriers.set(output, release)
  const server = http.createServer((req, res) => {
    const u = new URL(req.url, 'http://127.0.0.1')
    if (!['127.0.0.1', 'cloud-audio.example'].includes(u.hostname)) {
      res.writeHead(404).end()
      return
    }
    if (u.pathname === '/upload' && req.method === 'POST') {
      let bytes = 0
      req.on('data', (c) => {
        bytes += c.length
      })
      req.on('end', async () => {
        record({ host: u.hostname, path: u.pathname, bytes })
        await acknowledged
        if (!res.destroyed) res.writeHead(200).end('{}')
      })
      return
    }
    const art = u.pathname.match(/^\/jacket\/([0-2])\.png$/)
    if (!art && u.pathname !== '/audio.wav') {
      res.writeHead(404).end()
      return
    }
    const data = art ? jackets[+art[1]] : audio
    const range = req.headers.range?.match(/^bytes=(\d+)-(\d*)$/)
    const a = range ? +range[1] : 0,
      b = range && range[2] ? Math.min(+range[2], data.length - 1) : data.length - 1
    if (a > b) {
      res.writeHead(416).end()
      return
    }
    record({ host: u.hostname, path: u.pathname, a, b })
    res
      .writeHead(range ? 206 : 200, {
        'Content-Type': art ? 'image/png' : 'audio/wav',
        'Accept-Ranges': 'bytes',
        'Content-Length': b - a + 1,
        ...(range ? { 'Content-Range': 'bytes ' + a + '-' + b + '/' + data.length } : {})
      })
      .end(data.subarray(a, b + 1))
  })
  server.on('connect', (_, s) => s.end('HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n'))
  await new Promise((ok, no) => {
    server.once('error', no)
    server.listen(0, '127.0.0.1', ok)
  })
  try {
    const port = server.address().port,
      local = 'http://127.0.0.1:' + port
    for (const k of [
      'HTTP_PROXY',
      'HTTPS_PROXY',
      'ALL_PROXY',
      'http_proxy',
      'https_proxy',
      'all_proxy'
    ])
      env[k] = local
    env.NO_PROXY = env.no_proxy = 'localhost,127.0.0.1,::1'
    const referenceCwd = join(output, 'electron-cloud-app'),
      nativeDir = join(output, 'gpui-cloud-app')
    fs.mkdirSync(referenceCwd)
    fs.mkdirSync(nativeDir)
    for (const f of ['package.json', 'out', 'dist', 'node_modules', 'build', 'audio-engine'])
      if (fs.existsSync(join(referenceRoot, f))) link(join(referenceRoot, f), join(referenceCwd, f))
    const staged = join(nativeDir, path.basename(native))
    fs.copyFileSync(native, staged)
    env.PATH = path.dirname(native) + path.delimiter + env.PATH
    for (const [application, original, base, profile, nativeSide] of [
      [referenceCwd, referenceRoot, local, referenceProfile, false],
      [nativeDir, root, 'http://cloud-audio.example', join(nativeProfile, 'data'), true]
    ]) {
      const resources = join(application, 'resources')
      fs.mkdirSync(resources)
      for (const e of fs.readdirSync(join(original, 'resources'))) {
        if (e !== 'plugins') link(join(original, 'resources', e), join(resources, e))
      }
      const bundled = join(resources, 'plugins', 'ncm-provider')
      fs.mkdirSync(bundled, { recursive: true })
      fs.copyFileSync(
        join(original, 'resources/plugins/ncm-provider/plugin.json'),
        join(bundled, 'plugin.json')
      )
      const code = fs.readFileSync(
        join(original, 'resources/plugins/ncm-provider/index.mjs'),
        'utf8'
      )
      const anchor = '  await loadProviderWriteResults()'
      assert.ok(code.includes(anchor), 'bundled provider changed')
      fs.writeFileSync(
        join(bundled, 'index.mjs'),
        code.replace(
          anchor,
          () =>
            anchor +
            '\n  ncmApi = {...ncmApi,request: (' +
            fixtureRequest.toString() +
            ')(' +
            JSON.stringify(base) +
            ')}\n  await saveCookie("MUSIC_U=isolated-cloud-fixture")'
        )
      )
      const settings = join(profile, 'settings.json'),
        prefs = JSON.parse(fs.readFileSync(settings, 'utf8'))
      Object.assign(prefs, {
        streamingActiveProvider: 'ncm',
        proxyMode: 'custom',
        proxyHost: '127.0.0.1',
        proxyPort: port,
        cachePolicy: { ...prefs.cachePolicy, streamingAudio: 'off' },
        musicIdentification: { setup: 'declined', newImports: false, history: false }
      })
      fs.writeFileSync(settings, JSON.stringify(prefs))
      const states = {
        [id]: {
          source: 'bundled',
          enabled: true,
          activeVersion: JSON.parse(fs.readFileSync(join(bundled, 'plugin.json'), 'utf8')).version,
          installedAt: '2026-11-20T00:00:00Z',
          updatedAt: '2026-11-20T00:00:00Z'
        }
      }
      const statePath = nativeSide
        ? join(profile, 'plugin-data', 'plugin-states.json')
        : join(profile, 'plugin-state.json')
      fs.mkdirSync(path.dirname(statePath), { recursive: true })
      fs.writeFileSync(
        statePath,
        JSON.stringify(nativeSide ? { version: 1, plugins: states } : states)
      )
    }
    return {
      referenceCwd,
      native: staged,
      audioOrigins: { reference: local, native: 'http://cloud-audio.example' },
      close: () => {
        release()
        uploadBarriers.delete(output)
        server.closeAllConnections()
        server.close()
      }
    }
  } catch (e) {
    server.closeAllConnections()
    server.close()
    throw e
  }
}
async function check({
  output,
  cdp,
  capture,
  captureOne,
  until,
  env,
  referenceWindow: sw,
  candidateWindow: nw,
  readCandidateState: ui
}) {
  const ref = (s) => evaluate(cdp, s)
  const click = (sel) =>
    until(
      () =>
        ref(
          '(()=>{const x=document.querySelector(' +
            JSON.stringify(sel) +
            ');if(!x)return false;x.click();return true})()'
        ),
      sel,
      10000
    )
  const hit = async (id) => {
    const z = nw.dpi / 96
    const send = (mode, x, y, extra = []) =>
      execFileSync(
        capture,
        [
          mode,
          String(nw.hwnd),
          String(nw.pid),
          String(Math.round(x * z)),
          String(Math.round(y * z)),
          ...extra
        ],
        { env, windowsHide: true }
      )
    const bounds = () => ui()?.elements?.[id]?.[0]
    const visible = () => {
      const r = bounds()
      return r &&
        r[2] > 0 &&
        r[3] > 0 &&
        (!id.startsWith('cloud-') || (r[1] + r[3] / 2 >= 40 && r[1] + r[3] / 2 < ui().height - 84))
        ? r
        : null
    }
    let b = visible()
    if (!b && id.startsWith('cloud-')) {
      for (let i = 0; i < 7 && !b; i++) {
        const r = bounds(),
          down = r ? r[1] >= ui().height - 100 : id === 'cloud-more'
        send('--scroll', 590, 480, [String((down ? -1 : 1) * 360)])
        await sleep(250)
        b = visible()
      }
    }
    b = b || (await until(visible, id, 10000))
    send('--client-click', b[0] + b[2] / 2, b[1] + b[3] / 2)
  }
  const record = (tag, obj) =>
    fs.writeFileSync(join(output, 'cloud-' + tag + '.json'), JSON.stringify(obj, null, 2))
  const pair = async (name) => {
    await sleep(550)
    if (process.env.TWILIGHT_GPUI_CLOUD_INPUT_ONLY !== '1') {
      captureOne(sw, 'electron-' + name)
      captureOne(nw, 'gpui-' + name)
    }
  }
  const choose = (win, file, save = false) =>
    execFileSync(
      'powershell.exe',
      [
        '-NoProfile',
        '-NonInteractive',
        '-ExecutionPolicy',
        'Bypass',
        '-File',
        join(__dirname, 'gpui-artwork-picker.ps1'),
        '-ProcessId',
        String(win.pid),
        '-Selection',
        file,
        ...(save ? ['-NewFile'] : [])
      ],
      { env, windowsHide: true, timeout: 18000 }
    )
  const receipts = () =>
    ref(
      "({songs:[...document.querySelectorAll('.cloud-song .song-main strong')].map(e=>e.textContent.trim()),pending:document.querySelector('.upload-queue')?.innerText??null,transfers:document.querySelector('.recent-transfers')?.innerText??null,total:document.querySelector('.cloud-header p')?.textContent,queue:window.__cloudQueue})"
    )
  try {
    await ref(
      "window.api.core.onMessage(({message})=>{if(message.kind==='state'&&message.snapshot.queue){const {total,index}=message.snapshot.queue;window.__cloudQueue={total,index}}});document.querySelector('dialog.metadata-setup[open] button')?.click();document.querySelector('[aria-label=展开导航]')?.click();document.querySelector('.menu-group-toggle[aria-label=流媒体音乐][aria-expanded=false]')?.click();true"
    )
    await click('[data-page-id=cloud]')
    if (ui()?.elements?.['consent-decline']) await hit('consent-decline')
    if (!ui()?.menuOpen) await hit('tb-menu')
    if (!ui()?.expandedGroups?.includes('streaming')) await hit('nav-group-streaming')
    await hit('nav-child-cloud')
    if (ui()?.menuOpen) await hit('tb-menu')
    await until(
      () => ref("document.querySelectorAll('.cloud-song').length===4"),
      'Electron first cloud page',
      16000
    )
    await until(
      () => ui()?.cloudLibrary?.count === 4 && ui().cloudLibrary.total === 7,
      'native first cloud page',
      16000
    )
    await pair('cloud-library')
    record('initial', { electron: await receipts(), native: ui().cloudLibrary })
    await click('.load-more')
    await hit('cloud-more')
    await until(
      () => ui()?.cloudLibrary?.count === 7 && !ui().cloudLibrary.hasMore,
      'native next cursor',
      10000
    )
    await until(
      () => ref("document.querySelectorAll('.cloud-song').length===7"),
      'source next cursor',
      10000
    )
    await click('.cloud-song:nth-child(2)')
    await hit('cloud-row-1')
    await until(
      () =>
        ui()?.queue?.total === 7 &&
        ui().queue.current_index === 1 &&
        ui().cloudLibrary.current === 'ncm:201',
      'native selected occurrence',
      10000
    )
    await until(
      () => ref('window.__cloudQueue?.total===7&&window.__cloudQueue.index===1'),
      'source selected occurrence',
      10000
    )
    record('play', { electron: await receipts(), native: ui().queue })
    await click('.cloud-header-actions .primary')
    choose(sw, join(output, 'cloud-selected.wav'))
    await hit('cloud-choose')
    choose(nw, join(output, 'cloud-selected.wav'))
    await until(() => ui()?.cloudLibrary?.files?.length === 1, 'native picked audio', 10000)
    await until(
      () => ref("!!document.querySelector('.upload-queue .transfer-row')"),
      'source picked audio',
      10000
    )
    await pair('cloud-upload-queue')
    await click('.upload-queue button.primary')
    await hit('cloud-upload-0')
    await until(
      () => ref("!!document.querySelector('.transfer-actions button[title=取消上传]')"),
      'source observed active upload before server commits',
      12000
    )
    await until(
      () => ui()?.cloudLibrary?.tasks?.some((t) => t.upload && t.stage === 'uploading'),
      'native observed active upload before server commits',
      12000
    )
    await until(
      () =>
        JSON.parse(fs.readFileSync(join(output, 'cloud-http.json'), 'utf8')).filter(
          (r) => r.path === '/upload'
        ).length === 2,
      'both byte bodies received',
      12000
    )
    record('upload-active', { electron: await receipts(), native: ui().cloudLibrary })
    uploadBarriers.get(output)()
    await until(
      () =>
        ui()?.cloudLibrary?.tasks?.some((t) => t.upload && t.stage === 'completed') &&
        ui().cloudLibrary.total === 8,
      'native real upload',
      20000
    )
    await until(
      () =>
        ref(
          "document.querySelector('.cloud-header p')?.textContent.includes('8 首')&&document.querySelector('.recent-transfers')?.innerText.includes('已上传')"
        ),
      'source real upload',
      20000
    )
    record('uploaded', { electron: await receipts(), native: ui().cloudLibrary })
    const truth = fs.readFileSync(join(output, 'cloud-selected.wav')),
      from = join(output, 'cloud-electron-download.wav'),
      to = join(output, 'cloud-gpui-download.wav')
    await click('.cloud-song button[title=下载]')
    choose(sw, from, true)
    await hit('cloud-download-0')
    choose(nw, to, true)
    await until(
      () =>
        fs.existsSync(from) &&
        fs.existsSync(to) &&
        ui()?.cloudLibrary?.tasks?.some((t) => !t.upload && t.stage === 'completed'),
      'both selected downloads committed',
      20000
    )
    assert.ok(
      truth.equals(fs.readFileSync(from)) && truth.equals(fs.readFileSync(to)),
      'downloaded audio differs'
    )
    const requests = JSON.parse(fs.readFileSync(join(output, 'cloud-http.json'), 'utf8'))
    assert.deepEqual(
      requests
        .filter((r) => r.path === '/upload')
        .map((r) => r.bytes)
        .sort(),
      [truth.length, truth.length]
    )
    record('downloaded', {
      electron: await receipts(),
      native: ui().cloudLibrary,
      bytes: truth.length
    })
  } catch (e) {
    record('failure', {
      error: String(e),
      native: ui(),
      reference: await ref('document.body.innerText.slice(0,4500)').catch(String)
    })
    throw e
  }
}
module.exports = { prepare, check }
