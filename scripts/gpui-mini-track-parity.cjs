// Physical PCM silence, embedded tags and adjacent cover art; both desktop applications use their normal transports.
'use strict'
const { execFileSync } = require('node:child_process')
const { readFileSync, writeFileSync } = require('node:fs')
const { join } = require('node:path')
const assert = require('node:assert/strict')
const { evaluate } = require('./theme-visual-regression.cjs')
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
module.exports = async ({
  cdp,
  mainCdp,
  capture,
  candidateWindow: host,
  referenceWindow: sourceHost,
  readCandidateState: state,
  nativeProfile,
  until,
  output,
  env
}) => {
  const call = (...a) =>
    execFileSync(capture, a.map(String), {
      env,
      windowsHide: true,
      encoding: 'utf8',
      timeout: 10000
    })
  const windows = (pid) => JSON.parse(call('--list', pid))
  const session = () => {
    try {
      return JSON.parse(readFileSync(join(nativeProfile, 'audit-state.session.json'), 'utf8'))
    } catch {
      return {}
    }
  }
  const ref = (js) => evaluate(cdp, js)
  const originalWindow =
    "process.mainModule.require('electron').BrowserWindow.getAllWindows().find(w=>w.webContents.getURL().includes('window=mini-player'))"
  const miniJs = (js) =>
    evaluate(
      mainCdp,
      '(async()=>{const w=' +
        originalWindow +
        ';return w && await w.webContents.executeJavaScript(' +
        JSON.stringify(js) +
        ')})()'
    )
  const original = () =>
    miniJs(
      `(()=>{const q=s=>document.querySelector(s);return {title:q('.mini-title')?.title,artist:q('.mini-artist')?.title,kicker:q('.mini-kicker-text')?.title,quality:q('.mini-quality-badge')?.textContent?.trim(),spec:q('.mini-quality-badge')?.title,cover:q('img.mini-artwork')?.getAttribute('src'),play:q('.mini-play-button')?.title,volume:q('.volume-button')?.title,position:+q('.mini-progress-range')?.value,duration:+q('.mini-progress-range')?.max}})()`
    )
  const clickRef = (selector) =>
    miniJs('document.querySelector(' + JSON.stringify(selector) + ')?.click()')
  const click = async (w, id, k = 0.5) => {
    const rect = await until(
      () =>
        (session().miniElements?.[id] || state()?.elements?.[id])?.find(
          (r) => r[2] > 0 && r[3] > 0
        ),
      'visible ' + id,
      10000
    )
    call(
      '--client-click',
      w.hwnd,
      w.pid,
      Math.round(((rect[0] + rect[2] * k) * w.dpi) / 96),
      Math.round(((rect[1] + rect[3] / 2) * w.dpi) / 96)
    )
  }
  const snap = (w, filename) =>
    call(w.hwnd, w.pid, w.width, w.height, join(output, filename + '.png'))
  const record = (name, value) =>
    writeFileSync(join(output, name + '.json'), JSON.stringify(value, null, 2))
  await ref("document.querySelector('dialog.metadata-setup[open] button')?.click()")
  const { DatabaseSync } = require('node:sqlite')
  const db = new DatabaseSync(join(nativeProfile, 'data/twilight.sqlite'), { readOnly: true })
  const consent = db
    .prepare(
      "SELECT 1 FROM catalog_memberships m JOIN catalog_native_bindings b ON b.id=m.source_id JOIN catalog_entities e ON e.id=b.recording WHERE e.kind='recording' LIMIT 1"
    )
    .get()
  db.close()
  if (consent) await click(host, 'consent-decline')
  await until(
    () => ref("!!document.querySelector('.hero-actions .transport-play')"),
    'source playable album'
  )
  await ref("document.querySelector('.hero-actions .transport-play').click()")
  await until(
    () => ref("!!document.querySelector('.player-bar .btn-play[aria-label=暂停]')"),
    'source playing'
  )
  await ref("document.querySelector('.player-bar .btn-play[aria-label=暂停]').click()")
  await click(host, 'home-hero-play')
  await until(() => session().transport === 'Playing', 'native playing')
  await click(host, 'pb-play-pause')
  await until(() => session().transport === 'Paused', 'native paused')
  record('loaded-hosts', {
    electron: await ref(
      "Array.from(document.querySelectorAll('.player-bar button')).map(b=>b.title||b.getAttribute('aria-label'))"
    ),
    native: {
      track: session().track,
      controls: Object.keys(state()?.elements || {}).filter((s) => s.startsWith('pb-'))
    }
  })
  await until(() => ref("!!document.querySelector('.mini-player-btn')"), 'source mini entry')
  await ref("document.querySelector('.mini-player-btn').click()")
  const sourceId = await until(
    () =>
      evaluate(
        mainCdp,
        '(()=>{const w=' +
          originalWindow +
          ';return w?.isVisible()&&w.getNativeWindowHandle().readUInt32LE(0).toString()})()'
      ),
    'source mini HWND'
  )
  const sw = await until(
    () => windows(sourceHost.pid).find((w) => w.hwnd === sourceId && w.visible),
    'source mini visible'
  )
  await click(host, 'pb-mini')
  const nw = await until(
    () => windows(host.pid).find((w) => w.title === 'Twilight Echo Mini Player' && w.visible),
    'native mini visible'
  )
  await until(
    () =>
      !windows(host.pid).find((w) => w.hwnd === host.hwnd)?.visible &&
      !windows(sourceHost.pid).find((w) => w.hwnd === sourceHost.hwnd)?.visible,
    'both main windows hidden'
  )
  await until(async () => (await original())?.play === '播放', 'source paused track')
  await sleep(650)
  snap(sw, 'electron-mini-loaded')
  snap(nw, 'gpui-mini-loaded')
  const first = await original(),
    native = session()
  record('mini-track-initial', {
    electron: first,
    native: {
      track: native.track,
      queueIndex: native.queueIndex,
      transport: native.transport,
      engine: native.native
    },
    clients: [sw, nw]
  })
  assert.equal(first.title, native.track.title)
  assert.equal(first.artist, native.track.artist)
  assert.ok(first.kicker?.includes(native.track.album))
  assert.ok(first.quality)
  assert.ok(native.track.cover)
  if (process.env.TWILIGHT_GPUI_MINI_LOADED_FORMS === '1') {
    const forms = []
    for (const [name, width, height] of [
      ['stage', 640, 260],
      ['poster', 300, 480],
      ['strip', 360, 88],
      ['card', 440, 184]
    ]) {
      const old = windows(nw.pid).find((w) => w.hwnd === nw.hwnd)
      call(
        '--client-click',
        old.hwnd,
        old.pid,
        Math.round(old.width * 0.4),
        Math.round(old.height * 0.06)
      )
      await miniJs("document.querySelectorAll('.mini-tools button')[1].click()")
      await click(nw, 'mp-form-next')
      const size = (pid, id) =>
        windows(pid).find(
          (w) =>
            w.hwnd === id &&
            Math.abs(w.width - (width * w.dpi) / 96) < 1.1 &&
            Math.abs(w.height - (height * w.dpi) / 96) < 1.1
        )
      const source = await until(() => size(sw.pid, sw.hwnd), 'source ' + name)
      const candidate = await until(() => size(nw.pid, nw.hwnd), 'native ' + name)
      await miniJs(
        "document.querySelector('.mini-player-root').dispatchEvent(new MouseEvent('mouseleave'))"
      )
      call('--client-leave', candidate.hwnd, candidate.pid)
      await sleep(600)
      snap(source, 'electron-mini-loaded-' + name)
      snap(candidate, 'gpui-mini-loaded-' + name)
      const view = await original()
      assert.equal(view.title, first.title)
      const receipt = { name, width, height, source: view, nativeTrack: session().track?.title }
      if (name === 'strip') {
        await miniJs(
          "(()=>{const e=document.querySelector('.mini-progress-range');e.value=12;e.dispatchEvent(new Event('input',{bubbles:true}))})()"
        )
        await click(candidate, 'mp-seek', 0.3)
        await until(
          async () =>
            Math.abs((await original()).position - 12) < 1 && Math.abs(session().position - 12) < 1,
          'interactive bottom-edge strip seek',
          7000
        )
        receipt.seek = session().position
      }
      if (name === 'stage') {
        await clickRef('.favorite-button')
        await click(candidate, 'mp-fav')
        await until(
          async () =>
            (await miniJs(
              "document.querySelector('.favorite-button').getAttribute('aria-pressed')==='true'"
            )) && session().favorite === true,
          'both favorites set',
          7000
        )
        await clickRef('.favorite-button')
        await click(candidate, 'mp-fav')
        await until(
          async () =>
            (await miniJs(
              "document.querySelector('.favorite-button').getAttribute('aria-pressed')==='false'"
            )) && session().favorite === false,
          'both favorites cleared',
          7000
        )
        receipt.favoriteRoundTrip = true
      }
      forms.push(receipt)
    }
    record('mini-loaded-forms', forms)
  }
  await clickRef('.mini-play-button')
  await click(nw, 'mp-play')
  await until(
    async () => (await original()).play === '暂停' && session().transport === 'Playing',
    'both mini players resume'
  )
  await clickRef('.mini-play-button')
  await click(nw, 'mp-play')
  await until(
    async () => (await original()).play === '播放' && session().transport === 'Paused',
    'both mini players pause'
  )
  await miniJs(
    "(()=>{const e=document.querySelector('.mini-progress-range');e.value=e.max*.55;e.dispatchEvent(new Event('input',{bubbles:true}))})()"
  )
  await click(nw, 'mp-seek', 0.55)
  await until(async () => {
    const s = await original(),
      n = session()
    return s.position > first.duration * 0.48 && n.position > first.duration * 0.46
  }, 'both actual transports seek')
  const seek = { electron: (await original()).position, native: session().position }
  await clickRef('.volume-button')
  await click(nw, 'mp-vol')
  await sleep(130)
  snap(sw, 'electron-mini-volume-hud')
  snap(nw, 'gpui-mini-volume-hud')
  await until(
    async () => (await original()).volume?.includes(' 0%') && session().volume === 0,
    'mute'
  )
  await clickRef('.volume-button')
  await click(nw, 'mp-vol')
  await until(
    async () => !(await original()).volume?.includes(' 0%') && session().volume > 0,
    'restore volume'
  )
  if (process.env.TWILIGHT_GPUI_VERIFY_MINI_UNLOADED === '1') {
    const transitions = []
    let last = ''
    const observed = () => {
      const win = windows(host.pid).find((w) => w.hwnd === nw.hwnd),
        unloaded = session().hiddenUnloaded
      const key = JSON.stringify([win, unloaded])
      if (key !== last) {
        transitions.push({ ms: Date.now(), unloaded, win })
        record('mini-unload-transitions', transitions)
        last = key
      }
      return { win, unloaded }
    }
    await until(() => observed().unloaded, 'native main view released after inactivity', 42000)
    const resident = await until(
      () => {
        const { win } = observed()
        return (
          win?.visible &&
          !win.minimized &&
          win.width === nw.width &&
          win.height === nw.height &&
          win
        )
      },
      'mini client remains at its chosen bounds after the main view is released',
      5000
    )
    snap(resident, 'gpui-mini-unloaded')
    record('mini-track-unloaded', {
      hiddenUnloaded: session().hiddenUnloaded,
      position: session().position,
      engine: session().native,
      track: session().track
    })
  }
  await clickRef('[aria-label="下一首"]')
  await click(nw, 'mp-next')
  await until(
    async () => (await original()).title !== first.title && session().track?.title !== first.title,
    'both next commands received'
  )
  record('mini-track-next', { electron: await original(), native: session().track })
  await until(async () => {
    const s = await original(),
      n = session()
    return s.title !== first.title && n.track?.title === s.title
  }, 'both queues advance')
  const next = { electron: await original(), native: session().track }
  if (next.electron.play === '暂停') {
    await clickRef('.mini-play-button')
  }
  if (session().transport === 'Playing') {
    await click(nw, 'mp-play')
  }
  await clickRef('[aria-label="上一首"]')
  await click(nw, 'mp-prev')
  await until(
    async () => (await original()).title === first.title && session().track?.title === first.title,
    'both queues return'
  )
  await clickRef('[aria-label="返回完整播放器"]')
  call('--client-click', nw.hwnd, nw.pid, Math.round(nw.width * 0.46), Math.round(nw.height * 0.08))
  await click(nw, 'mp-return-main')
  await until(
    () =>
      windows(host.pid).some((w) => w.visible && /^Twilight.?Echo(?: GPUI)?$/i.test(w.title)) &&
      windows(sourceHost.pid).some((w) => w.visible && /^Twilight.?Echo$/i.test(w.title)),
    'both main windows restored'
  )
  record('mini-track-results', { first, seek, next, restored: true, volumeRestored: true })
}
