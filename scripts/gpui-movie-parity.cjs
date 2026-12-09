// Both apps discover this disposable provider normally. The native HTTP proxy serves only
// the named test movie; it cannot forward traffic. Electron's media grant uses its loopback URL.
const fs = require('node:fs')
const path = require('node:path')
const http = require('node:http')
const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { evaluate } = require('./theme-visual-regression.cjs')

exports.prepare = async ({
  root,
  output,
  referenceProfile,
  nativeProfile,
  env,
  catalog = false,
  discovery = false
}) => {
  const fixtureId = discovery
    ? 'com.example.meridian'
    : catalog
      ? 'com.example.harbor'
      : 'com.example.movie-parity'
  const filename =
    process.env.TWILIGHT_GPUI_MV_FIXTURE ||
    path.join(root, '.cache/parity/mv-fixtures/motion-audio.mp4')
  const film = fs.readFileSync(filename),
    song = fs.readFileSync(path.join(output, 'fixture-music', 'Night Garden', 'Night Bloom.wav'))
  const rate = 48000,
    samples = 8 * rate,
    stem = Buffer.alloc(44 + 2 * samples)
  stem.write('RIFF')
  stem.writeUInt32LE(stem.length - 8, 4)
  stem.write('WAVEfmt ', 8)
  stem.writeUInt32LE(16, 16)
  stem.writeUInt16LE(1, 20)
  stem.writeUInt16LE(1, 22)
  stem.writeUInt32LE(rate, 24)
  stem.writeUInt32LE(2 * rate, 28)
  stem.writeUInt16LE(2, 32)
  stem.writeUInt16LE(16, 34)
  stem.write('data', 36)
  stem.writeUInt32LE(2 * samples, 40)
  for (let i = 0; i < samples; i++)
    stem.writeInt16LE(Math.round(260 * Math.sin((i * 2 * Math.PI * 660) / rate)), 44 + 2 * i)
  const jackets =
    catalog && process.env.TWILIGHT_GPUI_STREAM_ART === '1'
      ? [0, 1, 2].map((i) => require('./fixtures/streaming-artwork.cjs').jacket(i))
      : []
  const log = []
  const server = http.createServer((req, res) => {
    const destination = new URL(req.url, 'http://127.0.0.1')
    const cover = /^\/cover\/([0-2])\.png$/.exec(destination.pathname)
    if (
      cover &&
      jackets.length &&
      ['127.0.0.1', 'movie-fixture.example'].includes(destination.hostname)
    ) {
      const image = jackets[Number(cover[1])]
      log.push({ path: destination.pathname, host: destination.hostname, method: req.method })
      fs.writeFileSync(path.join(output, 'film-requests.json'), JSON.stringify(log, null, 2))
      res
        .writeHead(200, {
          'Content-Type': 'image/png',
          'Content-Length': image.length,
          'Cache-Control': 'public, max-age=604800'
        })
        .end(image)
      return
    }
    if (
      !['/film.mp4', '/song.wav', '/stem.wav', '/unavailable.mp4'].includes(destination.pathname) ||
      !['127.0.0.1', 'movie-fixture.example'].includes(destination.hostname)
    ) {
      res.writeHead(404).end()
      return
    }
    if (destination.pathname === '/unavailable.mp4') {
      log.push({ path: destination.pathname, host: destination.hostname })
      fs.writeFileSync(path.join(output, 'film-requests.json'), JSON.stringify(log, null, 2))
      res.writeHead(200, { 'content-type': 'text/html' }).end('Unavailable')
      return
    }
    const data =
      destination.pathname === '/song.wav'
        ? song
        : destination.pathname === '/stem.wav'
          ? stem
          : film
    const range = req.headers.range?.match(/^bytes=(\d+)-(\d*)$/)
    const start = range ? Number(range[1]) : 0,
      end = range && range[2] ? Math.min(+range[2], data.length - 1) : data.length - 1
    if (start > end) {
      res.writeHead(416).end()
      return
    }
    log.push({
      path: destination.pathname,
      track: destination.searchParams.get('track'),
      quality: destination.searchParams.get('quality'),
      host: destination.hostname,
      method: req.method,
      start,
      end,
      referer: req.headers.referer
    })
    fs.writeFileSync(path.join(output, 'film-requests.json'), JSON.stringify(log, null, 2))
    res.writeHead(range ? 206 : 200, {
      'content-type': destination.pathname.endsWith('.wav') ? 'audio/wav' : 'video/mp4',
      'accept-ranges': 'bytes',
      etag: '"first-film"',
      'content-length': end - start + 1,
      ...(range ? { 'content-range': `bytes ${start}-${end}/${data.length}` } : {})
    })
    res.end(req.method === 'HEAD' ? undefined : data.subarray(start, end + 1))
  })
  server.on('connect', (_, socket) =>
    socket.end('HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n')
  )
  await new Promise((ok, reject) => {
    server.once('error', reject)
    server.listen(0, '127.0.0.1', ok)
  })
  const local = 'http://127.0.0.1:' + server.address().port
  Object.assign(env, {
    HTTPS_PROXY: local,
    HTTP_PROXY: local,
    ALL_PROXY: local,
    NO_PROXY: 'localhost,127.0.0.1,::1',
    https_proxy: local,
    http_proxy: local,
    no_proxy: 'localhost,127.0.0.1,::1'
  })
  for (const [profile, native] of [
    [referenceProfile, false],
    [path.join(nativeProfile, 'data'), true]
  ]) {
    const dir = path.join(profile, 'plugins', fixtureId, ...(native ? [] : ['1.0.0']))
    fs.mkdirSync(dir, { recursive: true })
    fs.writeFileSync(
      path.join(dir, 'plugin.json'),
      JSON.stringify({
        id: fixtureId,
        name: 'Movie Test Provider',
        version: '1.0.0',
        description: 'Isolated film',
        author: 'Twilight QA',
        license: 'MIT',
        type: ['provider'],
        main: 'index.mjs',
        engines: { twilightEcho: '>=0.20.0' },
        apiVersion: 4,
        permissions: catalog ? ['network', 'library:read'] : ['network']
      })
    )
    const base = native ? 'http://movie-fixture.example' : local,
      address = base + '/film.mp4'
    const separate = process.env.TWILIGHT_GPUI_MV_AUDIO_SEPARATE === '1',
      recover = process.env.TWILIGHT_GPUI_MV_RETRY === '1'
    fs.writeFileSync(
      path.join(dir, 'index.mjs'),
      [
        "export async function activate(ctx){await ctx.twilight.providers.register({id:'bili',name:'Movie Test Provider',capabilities:['mv','search','playbackUrl','lyrics'],",
        "async getLyrics(t){return t.title==='Night Bloom'?{lyrics:'[00:00.00]夜色渐暖\\n[00:04.00]海风转凉',translatedLyrics:'[00:00.00]Warm light\\n[00:04.00]Cool water'}:null},",
        'async getPlaybackUrl(){return ' + JSON.stringify(local + '/song.wav') + '},',
        "async searchSongs(q){const title=['Night Bloom','Night Rain'].find(t=>q.includes(t));return {items:title?[{id:'bili:'+title,source:'bili',title,artist:'Echo Quartet',duration:40,mvId:'film'}]:[],total:title?1:0}},",
        'async getTrackMv(t,opts){if(' +
          JSON.stringify(process.env.TWILIGHT_GPUI_MV_ROW !== '1') +
          "&&t.title!=='Night Bloom'&&t.title!=='Night Rain')return null;return {url:" +
          JSON.stringify(recover) +
          '&&!opts?.force?' +
          JSON.stringify(base + '/unavailable.mp4') +
          ':' +
          JSON.stringify(address) +
          ',audioUrl:' +
          JSON.stringify(separate ? base + '/stem.wav' : null) +
          ",referer:'https://movie-origin.example/album?private=not-forwarded',providerId:'bili',mvId:'film',quality:opts?.quality&&opts.quality!=='auto'?opts.quality:'720p',title:'Test film',width:320,height:192,durationSeconds:8}}})}"
      ].join('\n')
    )
    if (discovery)
      fs.copyFileSync(
        path.join(root, 'scripts/fixtures/discovery-provider/plugin.json'),
        path.join(dir, 'plugin.json')
      )
    if (catalog) {
      const src = fs
        .readFileSync(
          path.join(
            root,
            'scripts/fixtures',
            discovery ? 'discovery-provider' : 'streaming-provider',
            'index.mjs'
          ),
          'utf8'
        )
        .replace('http://recordings.example', base)
        .replace(
          "const jacketRoot = ''",
          'const jacketRoot = ' + JSON.stringify(jackets.length ? base : '')
        )
        .replace('http://films.example/film.mp4', address)
      fs.writeFileSync(path.join(dir, 'index.mjs'), src)
    }
    const state = (enabled, source) => ({
      enabled,
      source,
      installedAt: '2026-11-21T00:00:00Z',
      updatedAt: '2026-11-21T00:00:00Z',
      activeVersion: '1.0.0'
    })
    const states = { [fixtureId]: state(true, 'directory') }
    for (const dir of fs.readdirSync(path.join(root, 'resources/plugins'))) {
      const manifest = path.join(root, 'resources/plugins', dir, 'plugin.json')
      if (fs.existsSync(manifest))
        states[JSON.parse(fs.readFileSync(manifest, 'utf8')).id] = state(false, 'bundled')
    }
    const dest = native
      ? path.join(profile, 'plugin-data', 'plugin-states.json')
      : path.join(profile, 'plugin-state.json')
    fs.mkdirSync(path.dirname(dest), { recursive: true })
    fs.writeFileSync(dest, JSON.stringify(native ? { version: 1, plugins: states } : states))
  }
  return () => {
    server.closeAllConnections()
    server.close()
  }
}
exports.check = async ({
  output,
  nativeProfile,
  cdp,
  referenceWindow,
  candidateWindow,
  readCandidateState: ui,
  env,
  capture,
  captureOne,
  until
}) => {
  const ref = (expr) => evaluate(cdp, expr)
  const sclick = (sel) =>
    until(
      () =>
        ref(
          `(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e)return false;e.click();return true})()`
        ),
      sel,
      7500
    )
  const hit = async (id, fraction = 0.5) => {
    const b = await until(() => ui()?.elements?.[id]?.[0], id, 8000),
      z = candidateWindow.dpi / 96
    execFileSync(
      capture,
      [
        '--client-click',
        String(candidateWindow.hwnd),
        String(candidateWindow.pid),
        String(Math.round((b[0] + b[2] * fraction) * z)),
        String(Math.round((b[1] + b[3] / 2) * z))
      ],
      { env, windowsHide: true }
    )
  }
  const source = () =>
    ref(
      "(()=>{const v=document.querySelector('.playing-mv-video'),stem=document.querySelector('.playing-mv-audio'),a=stem??v;return v?{ready:v.readyState,time:v.currentTime,paused:v.paused,muted:a.muted,gain:a.volume,videoMuted:v.muted,stem:stem?.getAttribute('src'),decodedAudio:a.webkitAudioDecodedByteCount,width:v.videoWidth,src:v.getAttribute('src'),mode:!!document.querySelector('.playing-mv-backdrop--cinema')}:null})()"
    )
  const record = (name, value) =>
    fs.writeFileSync(path.join(output, name + '.json'), JSON.stringify(value, null, 2))
  const tracks = []
  cdp.socket.addEventListener('message', (event) => {
    const p = JSON.parse(event.data)
    if (p.method === 'Media.playerPropertiesChanged') {
      for (const s of p.params?.properties ?? [])
        if (s.name === 'kVideoTracks' || s.name === 'kVideoDecoderName') {
          tracks.push(s)
          record('reference-decoder', tracks)
        }
    }
  })
  await cdp.send('Media.enable')
  try {
    await ref(
      "window.api.core.onMessage(({message})=>{if(message.kind==='state'&&message.snapshot.playback){const p=message.snapshot.playback;window.__filmClock={state:p.state,position:p.position,volume:p.volume}}});true"
    )
    await ref("document.querySelector('dialog.metadata-setup[open] button')?.click()")
    if (process.env.TWILIGHT_GPUI_MV_ROW === '1') {
      if (ui()?.elements?.['consent-decline']) await hit('consent-decline')
      await sclick('.figures .figure:first-child')
      const n = candidateWindow,
        z = n.dpi / 96
      const mouse = (kind, x, y) =>
        execFileSync(
          capture,
          [
            kind,
            String(n.hwnd),
            String(n.pid),
            String(Math.round(x * z)),
            String(Math.round(y * z))
          ],
          { env, windowsHide: true }
        )
      const b = await until(() => ui()?.elements?.['home-hero-play']?.[0], 'native home controls')
      mouse('--client-click', b[0] + 75, b[1] + 144)
      const row = await until(
        () => ui()?.elements?.['sl-row-0']?.[0],
        'native music library row',
        6000
      )
      mouse('--client-right-click', row[0] + 65, row[1] + row[3] / 2)
      const context = await until(() => ui()?.trackContext, 'single native recording')
      const titles = [
        'Night Bloom',
        'Night Rain',
        'Night Crossing',
        'Night Ferry',
        'Night Radio',
        'Night Letter'
      ]
      const title = titles[Number(context.trackId.split(':')[1])]
      assert(title)
      const target = JSON.stringify(title)
      await until(
        () =>
          ref(
            "(()=>{const row=[...document.querySelectorAll('tr.track-row')].find(r=>r.innerText.includes(" +
              target +
              "));if(!row)return false;row.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:210,clientY:160}));return true})()"
          ),
        'same Electron library recording'
      )
      await until(
        () =>
          ref(
            "(()=>{const b=[...document.querySelectorAll('.context-menu .menu-item')].find(x=>x.innerText.trim()==='播放 MV');if(!b)return false;b.click();return true})()"
          ),
        'source song menu opens MV'
      )
      for (const key of ['down', 'down', 'down', 'enter']) {
        execFileSync(capture, ['--key', String(n.hwnd), String(n.pid), key], {
          env,
          windowsHide: true
        })
        await new Promise((r) => setTimeout(r, 90))
      }
      const pair = await until(
        async () => {
          const m = ui()?.movie,
            v = await source()
          return (
            m?.track === context.trackId &&
            m.ready &&
            m.mode === 'cinema' &&
            v?.mode && { track: context.trackId, title, native: m, electron: v }
          )
        },
        'row starts the intended film in cinema',
        10000
      )
      record('menu-movie', pair)
      return
    }
    await sclick('.hero-actions .transport-play')
    await sclick('.app-shell-player [title=打开播放页面]')
    if (ui()?.elements?.['consent-decline']) await hit('consent-decline')
    await hit('home-hero-play')
    await hit('pb-cover')
    const original = await until(
      async () => {
        const v = await source()
        return v?.ready >= 2 && v.width === 320 && v
      },
      'Electron movie decodes',
      45000
    )
    const native = await until(
      () => {
        const m = ui()?.movie
        return m?.ready && m.frames > 1 && m
      },
      'GPUI movie follows audio clock',
      45000
    )
    const heart = await until(async () => {
      const s = ui(),
        f = s?.currentFavorite
      if (!f?.occurrence || f.loading) return null
      const visible = await ref("!!document.querySelector('.player-bar .favorite-btn')")
      return { native: f.available, button: !!s.elements?.['pb-fav']?.length, reference: visible }
    }, 'resolved favorite availability')
    assert.deepEqual(
      heart,
      { native: false, button: false, reference: false },
      'the movie-only fixture has no likeTrack method'
    )
    record('unsupported-favorite', heart)
    if (process.env.TWILIGHT_GPUI_MV_RETRY === '1') {
      const requests = JSON.parse(fs.readFileSync(path.join(output, 'film-requests.json')))
      assert.equal(native.retry, 1)
      for (const host of ['127.0.0.1', 'movie-fixture.example'])
        assert(requests.some((r) => r.path === '/unavailable.mp4' && r.host === host))
    }
    assert.match(original.src, /^twilight-media:\/\/video\//)
    assert.equal(native.provider, 'bili')
    record('ambient-ready', { original, native })
    await exercise({
      cdpMouse: (x, y) => cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y }),
      ref,
      source,
      sclick,
      hit,
      capture,
      captureOne,
      nw: candidateWindow,
      sw: referenceWindow,
      ui,
      env,
      output,
      nativeProfile,
      until,
      record
    })
  } catch (e) {
    record('last-state', {
      original: await source().catch(() => null),
      native: ui()?.movie,
      shell: ui()?.shell,
      body: await ref('document.body.innerText.slice(-1450)').catch(() => null)
    })
    throw e
  }
}

async function exercise({
  cdpMouse,
  ref,
  source,
  sclick,
  hit,
  capture,
  captureOne,
  nw,
  sw,
  ui,
  env,
  output,
  nativeProfile,
  until,
  record
}) {
  const fs = require('node:fs'),
    wait = (ms) => new Promise((r) => setTimeout(r, ms))
  const clock = () => {
    try {
      return JSON.parse(
        fs.readFileSync(path.join(nativeProfile, 'audit-state.session.json'), 'utf8')
      )
    } catch {
      return {}
    }
  }
  const physical = (win, action, x, y) => {
    const z = win.dpi / 96
    return execFileSync(
      capture,
      [
        action,
        String(win.hwnd),
        String(win.pid),
        String(Math.round(x * z)),
        String(Math.round(y * z))
      ],
      { env, windowsHide: true, timeout: 10000 }
    )
  }
  const measure = async () => ({
    reference: await source(),
    native: ui()?.movie,
    transport: clock().native,
    sourceSong: await ref('window.__filmClock')
  })
  const shot = (tag) => {
    if (process.env.TWILIGHT_GPUI_MV_INPUT_ONLY !== '1') {
      captureOne(sw, 'electron-' + tag)
      captureOne(nw, 'gpui-' + tag)
    }
  }
  const menu = async (label, id) => {
    await ref(
      "document.querySelector('.playing-music').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:240,clientY:150}));true"
    )
    await until(
      () =>
        ref(
          "(()=>{const b=[...document.querySelectorAll('.player-appearance-menu button')].find(x=>x.innerText.includes(" +
            JSON.stringify(label) +
            '));if(!b)return false;b.click();return true})()'
        ),
      label,
      6500
    )
    physical(nw, '--client-right-click', 240, 150)
    await hit(id)
  }
  const pause = async () => {
    await sclick('.app-shell-player [aria-label=暂停]')
    await hit('pb-play-pause')
    await until(() => clock().transport === 'Paused', 'native song paused')
  }
  const play = async () => {
    await sclick('.app-shell-player [aria-label=播放]')
    await hit('pb-play-pause')
    await until(() => clock().transport === 'Playing', 'native song playing')
  }
  const seek = async (t) => {
    const r = await ref(
      "(()=>{const e=document.querySelector('.app-shell-player .progress-slider'),r=e.getBoundingClientRect();return [r.x,r.y,r.width,r.height,Number(e.max)]})()"
    )
    const sourceSeek = (v) =>
      physical(sw, '--client-click', r[0] + (r[2] * v) / r[4], r[1] + r[3] / 2)
    sourceSeek(t)
    await wait(300)
    if (Math.abs((await ref('window.__filmClock')).position - t) > 0.13) {
      await sclick('.app-shell-player [aria-label=播放]')
      await until(
        async () => (await ref('window.__filmClock'))?.state === 'playing',
        'source playing'
      )
      sourceSeek(Math.max(0, t - 0.13))
      await wait(100)
      await sclick('.app-shell-player [aria-label=暂停]')
    }
    const p = await until(
      async () => {
        const v = await ref('window.__filmClock')
        return v?.state === 'paused' && Math.abs(v.position - t) < 0.4 && v.position
      },
      'source verified seek',
      6000
    )
    await hit('pb-standard-seek', p / 40)
    await until(
      async () => {
        const m = ui()?.movie
        const v = await source()
        return m?.ready && v?.paused && Math.abs(v.time - p) < 0.25 && Math.abs(m.pts - p) < 0.25
      },
      'movie clocks follow paused song',
      6000
    )
    return p
  }
  await pause()
  if (Math.abs((await source()).time - 1.5) < 1.4) await seek(5.8)
  await seek(1.5)
  shot('mv-ambient')
  const frozen = ui()?.movie
  await wait(360)
  assert.equal(ui()?.movie?.frames, frozen.frames, 'paused decoder did not read more pictures')
  await menu('播放 MV 原声', 'pm-mv-audio')
  await play()
  const routed = await until(
    async () => {
      const m = ui()?.movie
      const v = await source()
      return (
        m?.sound?.routed &&
        m.sound.state === 'Playing' &&
        m.sound.peak > -90 &&
        !v?.muted &&
        v?.gain > 0 &&
        (await measure())
      )
    },
    'both movie soundtracks playing',
    12000
  )
  assert.equal(
    routed.transport.volume,
    0,
    'song output suppressed independently of the 70% control'
  )
  assert.equal(routed.sourceSong.volume, 0)
  assert(Math.abs(routed.native.sound.volume - routed.reference.gain) < 0.001)
  if (process.env.TWILIGHT_GPUI_MV_AUDIO_SEPARATE === '1') {
    assert(routed.reference.videoMuted)
    assert.match(routed.reference.stem, /^twilight-media:\/\/audio\//)
    const requests = JSON.parse(fs.readFileSync(path.join(output, 'film-requests.json')))
    assert(requests.some((r) => r.path === '/stem.wav' && r.host === 'movie-fixture.example'))
  }
  record('original-audio', routed)
  await menu('切回歌曲音源', 'pm-mv-audio')
  await until(
    async () => !ui()?.movie?.wantsAudio && (await source())?.muted,
    'local song restored'
  )
  const restored = await until(
    async () => {
      const r = await measure()
      return (
        Math.abs(r.transport?.volume - 0.7) < 0.001 &&
        Math.abs(r.sourceSong?.volume - 0.7) < 0.001 &&
        r
      )
    },
    'restore saved song gain',
    4000
  )
  record('song-audio', restored)
  await pause()
  await seek(5)
  await menu('MV 画面延后', 'pm-mv-later')
  await until(() => ui()?.movie?.offset === 0.5, 'offset saved')
  await menu('重置 MV 同步', 'pm-mv-reset')
  await until(() => ui()?.movie?.offset === 0, 'offset reset')
  await menu('播放纯享 MV', 'pm-mv-cinema')
  await until(
    async () => ui()?.movie?.mode === 'cinema' && (await source())?.mode,
    'cinema on both'
  )
  await wait(480)
  shot('mv-cinema')
  record('cinema', await measure())
  if (process.env.TWILIGHT_GPUI_MV_INPUT_ONLY !== '1') {
    const { PNG } = require('pngjs')
    const pixels = (which) => {
      const img = PNG.sync.read(fs.readFileSync(path.join(output, which + '-mv-cinema.png')))
      const rgb = (x, y) =>
        Array.from(img.data.subarray((x + y * img.width) * 4, (x + y * img.width) * 4 + 3))
      const xs = [0.11, 0.3, 0.48, 0.82, 0.91],
        ys = [0.2, 0.52, 0.7]
      let first = 0
      while (first < img.height && Math.max(...rgb(Math.floor(img.width * 0.8), first)) < 5) first++
      return {
        first,
        expected: Math.max(0, Math.round((img.height - (img.width * 192) / 320) / 2)),
        colors: ys.flatMap((y) =>
          xs.map((x) => rgb(Math.floor(x * img.width), Math.floor(y * img.height)))
        )
      }
    }
    const electron = pixels('electron'),
      gpui = pixels('gpui')
    const maxDelta = Math.max(
      ...electron.colors.flatMap((c, i) => c.map((v, j) => Math.abs(v - gpui.colors[i][j])))
    )
    record('cinema-pixels', { electron, gpui, maxDelta })
    assert(
      Math.abs(electron.first - electron.expected) <= 2 &&
        Math.abs(gpui.first - gpui.expected) <= 2,
      'preserve film proportions'
    )
    assert(maxDelta <= 5, 'SD movie color management: ' + maxDelta)
  }
  const size = await ref('({w:innerWidth,h:innerHeight})')
  for (const y of [size.h - 100, size.h - 4]) await cdpMouse(80, y)
  await until(
    () => ref("document.documentElement.dataset.teMvCinemaChrome==='revealed'"),
    'source cinema controls'
  )
  if (process.env.TWILIGHT_GPUI_MV_INPUT_ONLY !== '1') captureOne(sw, 'electron-mv-cinema-controls')
  const nh = await until(() => ui()?.height, 'native client height')
  // Test clients overlap. Actual hover (unlike a targeted click) needs ownership of
  // the physical point. Expose just our candidate during this gesture, then restore it.
  const expose = (cmd) =>
    execFileSync(capture, [cmd, String(nw.hwnd), String(nw.pid)], { env, windowsHide: true })
      .toString()
      .trim()
  const priorTopmost = expose('--expose-pointer-target') === 'true'
  try {
    const hoverState = []
    for (const y of [nh - 106, nh - 7]) {
      const report = JSON.parse(physical(nw, '--hover', 80, y).toString())
      await wait(180)
      hoverState.push({ report, observed: ui()?.cinemaInput })
      record('cinema-pointer', hoverState)
    }
    await until(() => ui()?.elements?.['pm-mv-exit']?.length, 'native cinema controls', 4000)
    if (process.env.TWILIGHT_GPUI_MV_INPUT_ONLY !== '1') captureOne(nw, 'gpui-mv-cinema-controls')
  } finally {
    if (!priorTopmost) expose('--restore-pointer-target')
  }
  await sclick('.mv-cinema-exit-btn')
  await hit('pm-mv-exit')
  await until(
    async () => ui()?.movie?.mode === 'ambient' && !(await source())?.mode,
    'return to lyrics on both'
  )
  if (process.env.TWILIGHT_GPUI_MV_EXTENDED === '1') {
    const pref = () => {
      try {
        return JSON.parse(
          fs.readFileSync(path.join(nativeProfile, 'data', 'playing-mv.json'), 'utf8')
        )
      } catch {
        return {}
      }
    }
    await menu('MV 画质：', 'pm-mv-quality')
    await until(
      async () =>
        ui()?.movie?.quality === '1080p' &&
        ui()?.movie?.ready &&
        (await ref("localStorage.getItem('twilight.nowPlaying.mv.quality')==='1080p'")),
      'reopen requested quality',
      9000
    )
    await menu('MV 来源：', 'pm-mv-source')
    await until(
      async () =>
        ui()?.movie?.ready &&
        ui()?.movie?.source === 'ncm' &&
        ui()?.movie?.provider === 'bili' &&
        (await ref("localStorage.getItem('twilight.nowPlaying.mv.source')==='ncm'")),
      'NCM preference with Bilibili fallback',
      9000
    )
    await menu('关闭背景 MV', 'pm-mv-enable')
    await until(
      async () => ui()?.movie?.enabled === false && !ui()?.movie?.ready && !(await source())?.ready,
      'hide and detach movie',
      6000
    )
    await menu('开启背景 MV', 'pm-mv-enable')
    await until(
      async () => ui()?.movie?.ready && (await source())?.ready >= 2,
      're-enable movie',
      9000
    )
    assert.equal(pref().enabled, true)
    assert.equal(pref().source, 'ncm')
    assert.equal(pref().quality, '1080p')
    record('preferences', {
      gpui: pref(),
      electron: await ref(
        "['enabled','source','quality','displayMode'].map(k=>[k,localStorage.getItem('twilight.nowPlaying.mv.'+k)])"
      )
    })
    await sclick('.app-shell-player [aria-label=下一首]')
    await hit('pb-next')
    const other = await until(
      async () => {
        const m = ui()?.movie,
          v = await source()
        return (
          m?.ready &&
          m.track === 'bili:1' &&
          v?.ready >= 2 &&
          v.src !== routed.reference.src && { native: m, original: v }
        )
      },
      'next occurrence owns its own movie',
      10000
    )
    assert.notEqual(routed.native.occurrence, other.native.occurrence)
    record('next-recording', other)
    await sclick('.visualizer-toggle-button')
    await hit('pm-vis-btn')
    await until(
      async () => ui()?.movie?.track === '' && !ui()?.movie?.ready && !(await source()),
      'visualizer releases movie and song-audio route',
      6000
    )
  }
}
