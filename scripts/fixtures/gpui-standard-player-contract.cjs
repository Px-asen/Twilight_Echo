'use strict'
// The original CorePlayerPresentationService decides favorite availability and
// identity. Only offline playback/platform boundaries are fixture-owned.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { CorePlayerPresentationService } = require('./presentation.cjs')
module.exports.create = ({ s, tracks, queue, playback, snap, profile, settings, window }) => {
  const { DatabaseSync } = require('node:sqlite')
  const likes = new DatabaseSync(path.join(profile, 'standard-favorites.sqlite'))
  likes.exec('CREATE TABLE favorite(id TEXT PRIMARY KEY)')
  Object.assign(settings.playerBar, { mode: 'standard', modeSource: 'user', visibility: 'visible' })
  const initialSettings = JSON.stringify(settings)
  let ready = false, seq = 0, index = 0, remote = null, mode = 'sequential', volume = 0
  const commands = []
  const occurrence = () => remote ? 'occ-unsupported' : 'occ-' + tracks[index].id
  const publish = () => {
    seq++
    const w = window()
    if (ready && w && !w.isDestroyed())
      void w.webContents.executeJavaScript('window.compactFixture.publish(' + JSON.stringify(snap()) + ')').catch(() => {})
  }
  const now = new CorePlayerPresentationService({
    artwork: async () => ({ cover: null, coverSource: null }),
    playlists: {
      isFavorite: async (t) => !!likes.prepare('SELECT id FROM favorite WHERE id=?').get(t.id),
      toggleFavorite: async (t, assertCurrent) => {
        assertCurrent()
        if (likes.prepare('DELETE FROM favorite WHERE id=?').run(t.id).changes) return false
        likes.prepare('INSERT INTO favorite(id) VALUES(?)').run(t.id)
        return true
      }
    },
    supportedMethods: () => [],
    callProvider: async () => { throw Error('unexpected provider/network') },
    changed: publish,
    failed: (error) => { throw error }
  })
  const observe = () => now.observe(remote ?? tracks[index], occurrence())
  observe()
  const names = new Set(['player.presentation', 'playback.favorite', 'playback.control', 'playback.mode',
    'playback.next', 'playback.previous', 'playback.play', 'playback.pause', 'playback.seek', 'playback.volume',
    'desktopLyrics.setEnabled', 'miniPlayer.open', 'metadata.status', 'visualization.subscribe',
    'visualization.unsubscribe', 'player.mv'])
  async function request(n, p) {
    if (n === 'player.presentation') return now.snapshot()
    if (n === 'metadata.status') return { running: false, state: 'idle', progress: null }
    if (n.startsWith('visualization.')) return true
    if (n === 'player.mv') return { available: false, sources: [] }
    commands.push({ n, p, occurrence: occurrence() })
    if (n === 'playback.favorite') {
      const result = await now.toggleFavorite(p)
      publish()
      return result
    }
    if (n === 'miniPlayer.open') return true
    if (n === 'desktopLyrics.setEnabled') return !!p
    if (n === 'playback.mode') mode = p.mode ?? p
    if (n === 'playback.volume') volume = p.volume
    if (n === 'playback.seek') playback.position = playback.positionSec = playback.positionSeconds = p.position
    if (n === 'playback.play' || n === 'playback.pause') playback.state = n === 'playback.play' ? 'playing' : 'paused'
    const action = n === 'playback.control' ? p.type : n.replace('playback.', '')
    if (['toggle', 'toggle-play'].includes(action)) playback.state = playback.state === 'paused' ? 'playing' : 'paused'
    if (action === 'next' || action === 'previous') {
      index = (index + (action === 'next' ? 1 : tracks.length - 1)) % tracks.length
      playback.duration = playback.durationSeconds = tracks[index].duration
      playback.position = playback.positionSec = playback.positionSeconds = 0
      observe()
    }
    publish()
    return true
  }
  function describe() {
    const bar = document.querySelector('.player-bar')
    const describeOne = (e) => {
      if (!e) return null
      const c = getComputedStyle(e), r = e.getBoundingClientRect()
      return { rect: [r.x, r.y, r.width, r.height], text: e.textContent.trim(), label: e.getAttribute('aria-label') || e.title,
        pressed: e.getAttribute('aria-pressed'), expanded: e.getAttribute('aria-expanded'), disabled: !!e.disabled,
        fontFamily: c.fontFamily, fontSize: c.fontSize, fontWeight: c.fontWeight, lineHeight: c.lineHeight,
        color: c.color, background: c.background, backgroundColor: c.backgroundColor, border: c.border,
        radius: c.borderRadius, padding: c.padding, gap: c.gap, gridColumns: c.gridTemplateColumns,
        transform: c.transform, boxShadow: c.boxShadow, backdropFilter: c.backdropFilter,
        visibility: c.visibility, opacity: c.opacity, fontFeatures: c.fontFeatureSettings,
        fontVariantNumeric: c.fontVariantNumeric }
    }
    const selectors = {
      shell: '.player-bar-shell', bar: '.player-bar', left: '.player-left', center: '.player-center', right: '.player-right',
      cover: '.player-cover-slot', fallback: '.cover-placeholder', track: '.player-track-info', title: '.player-title', artist: '.player-artist',
      transport: '.player-controls', previous: '.previous-button', play: '.btn-play', next: '.next-button',
      progress: '.progress-area', rail: '.progress-slider', trackRail: '.progress-track', fill: '.progress-fill',
      favorite: '.favorite-btn', mode: '.mode-btn-right', volume: '.volume-control-button',
      volumeDrawer: '.volume-drawer', volumeSlider: '.volume-drawer-slider', unity: '.volume-unity-btn',
      queue: '.track-menu-button', queuePanel: '.playlist-panel', mini: '.mini-player-btn', lyrics: '.desktop-lyrics-btn', hifi: '.hifi-toggle-button'
    }
    return { viewport: [innerWidth, innerHeight], theme: document.documentElement.dataset.theme,
      controls: Object.fromEntries(Object.entries(selectors).map(([k, v]) => [k, describeOne(document.querySelector(v))])),
      times: [...(bar?.querySelectorAll('.time-label') ?? [])].map(describeOne),
      rightOrder: [...(bar?.querySelectorAll('.player-right > *') ?? [])].map((e) => ({ class: e.className, label: e.getAttribute('aria-label') || e.title })),
      favorite: window.compactFixture.favorite(), diagnostics: window.shellDiagnostics().store,
      playingPage: !!document.querySelector('.playing-music') }
  }
  async function run({ js, win, wait, dir, unknown, rendererErrors }) {
    ready = true
    const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
    const records = []
    const capture = async (name) => {
      await sleep(220)
      assert(!win.isVisible() && !win.isFocused())
      const state = await js('(' + describe.toString() + ')()')
      state.projection = now.snapshot()
      state.playback = { ...playback, playMode: mode, volume }
      state.layout = settings.playerBar.layout
      state.commands = commands.slice()
      fs.writeFileSync(path.join(dir, name + '.json'), JSON.stringify(state, null, 2))
      fs.writeFileSync(path.join(dir, name + '.png'), (await win.webContents.capturePage()).toPNG())
      records.push({ name, state })
      return state
    }
    const point = async (selector, ratio = 0.5) => js('(()=>{const e=document.querySelector(' + JSON.stringify(selector) + ');if(!e)throw Error("missing control");const r=e.getBoundingClientRect();return{x:Math.round(r.x+r.width*' + ratio + '),y:Math.round(r.y+r.height/2)}})()')
    const move = async (selector) => { win.webContents.sendInputEvent({ type: 'mouseMove', ...await point(selector) }); await sleep(200) }
    const click = async (selector) => {
      const p = await point(selector)
      win.webContents.sendInputEvent({ type: 'mouseMove', ...p })
      for (const type of ['mouseDown', 'mouseUp']) win.webContents.sendInputEvent({ type, ...p, button: 'left', clickCount: 1 })
      await sleep(220)
    }
    const tone = async (value) => {
      await js('window.shellWire("switchTone",' + JSON.stringify(value) + ').then(window.compactFixture.settings)')
      await sleep(350)
    }
    const blur = async () => { win.webContents.sendInputEvent({ type: 'mouseMove', x: 300, y: 15 }); await sleep(180) }
    await wait('window.compactFixture.favorite()?.available===true')
    for (const value of ['pureWhite', 'dark']) {
      await tone(value); await blur()
      const v = await capture(value + '-normal')
      assert(v.controls.favorite && v.controls.mode.label === '顺序播放')
      assert.equal(v.rightOrder.length, 7)
    }
    await tone('pureWhite')
    if (await js('document.querySelector(".side-menu")?.classList.contains("open")')) await click('.menu-btn')
    for (const width of [860, 700, 600]) {
      win.setContentSize(width, 900); await sleep(350); await blur()
      await capture('width-' + width)
    }
    await tone('dark'); await capture('dark-width-600')
    await click('.btn-play'); await wait('window.shellDiagnostics().store.playing===true')
    await click('.btn-play'); await wait('window.shellDiagnostics().store.playing===false')
    await click('.favorite-btn'); await wait('window.compactFixture.favorite()?.liked===true')
    await click('.favorite-btn'); await wait('window.compactFixture.favorite()?.liked===false')
    await click('.volume-control-button'); await wait('!!document.querySelector(".volume-drawer")')
    await capture('dark-width-600-volume')
    await click('.volume-control-button'); await wait('!document.querySelector(".volume-drawer")')
    const narrowPoint = await point('.progress-slider', 0.5)
    for (const type of ['mouseDown', 'mouseUp']) win.webContents.sendInputEvent({ type, ...narrowPoint, button: 'left', clickCount: 1 })
    await sleep(200)
    assert(Math.abs(playback.position - tracks[0].duration / 2) < 2)
    await request('playback.seek', { position: 0 })
    win.setContentSize(1264, 727); await sleep(350); await tone('pureWhite')
    await move('.btn-play'); await capture('play-hover')
    await click('.btn-play'); await wait('window.shellDiagnostics().store.playing===true')
    await capture('playing')
    await click('.btn-play'); await wait('window.shellDiagnostics().store.playing===false')
    await click('.favorite-btn'); await wait('window.compactFixture.favorite()?.liked===true')
    await capture('favorite-liked')
    assert(likes.prepare('SELECT id FROM favorite WHERE id=?').get(tracks[0].id))
    await click('.mode-btn-right'); await capture('list-loop')
    assert.equal(mode, 'listLoop')
    await click('.next-button'); await wait('document.querySelector(".player-title")?.textContent.includes("Tide")')
    await capture('next-track')
    await click('.previous-button'); await wait('document.querySelector(".player-title")?.textContent.includes("Daybreak")')
    await capture('previous-track')
    await click('.volume-control-button'); await wait('!!document.querySelector(".volume-drawer")')
    await capture('volume-open')
    await click('.volume-unity-btn'); await wait('document.querySelector(".volume-drawer-val")?.textContent.trim()==="100"')
    await capture('volume-unity')
    await click('.volume-control-button'); await wait('!document.querySelector(".volume-drawer")')
    const p = await point('.progress-slider', 0.37)
    win.webContents.sendInputEvent({ type: 'mouseMove', ...p })
    win.webContents.sendInputEvent({ type: 'mouseDown', ...p, button: 'left', clickCount: 1 })
    await sleep(100)
    const seekCount = commands.filter((v) => v.n === 'playback.seek').length
    await capture('seek-preview')
    assert.equal(commands.filter((v) => v.n === 'playback.seek').length, seekCount)
    win.webContents.sendInputEvent({ type: 'mouseUp', ...p, button: 'left', clickCount: 1 })
    await sleep(200)
    assert.equal(commands.filter((v) => v.n === 'playback.seek').length, seekCount + 1)
    await capture('seek-committed')
    await click('.track-menu-button'); await wait('!!document.querySelector(".playlist-panel")')
    await capture('queue-open')
    await click('.track-menu-button'); await wait('!document.querySelector(".playlist-panel")')
    await click('.player-cover-slot'); await wait('!!document.querySelector(".playing-music")')
    await sleep(1200)
    await capture('cover-destination')
    await click('.player-cover-slot'); await wait('!document.querySelector(".playing-music")')
    remote = { ...tracks[0], id: 'unavailable:a1', source: 'unsupported', sourceTrackId: 'a1' }
    observe(); publish()
    await wait('window.compactFixture.favorite()?.available===false')
    const unavailable = await capture('favorite-unavailable')
    assert.equal(unavailable.controls.favorite, null)
    assert.equal(unavailable.rightOrder.length, 6)
    await tone('pureWhite')
    assert.equal(JSON.stringify(settings), initialSettings)
    assert.deepEqual(unknown, [])
    assert.deepEqual(rendererErrors, [])
    fs.writeFileSync(path.join(dir, 'receipt.json'), JSON.stringify({ hidden: true, originalPresentationService: true,
      settingsUnchanged: true, physicalAudio: false, records, commands, unknown: [...new Set(unknown)], rendererErrors }, null, 2))
    likes.close()
  }
  return { handles: (n) => names.has(n), request, mute: () => ({ muted: false, userVolume: volume, lastAudibleVolume: 0.5 }), projection: () => ({ sequence: seq,
    presentationRevision: now.getRevision(), track: s.projectCoreTrack(remote ?? tracks[index], occurrence()),
    queue: { ...queue, index, occurrenceId: occurrence() }, playback: { ...playback, playMode: mode, volume },
    mute: { muted: false, userVolume: volume, lastAudibleVolume: 0.5 } }), run }
}
