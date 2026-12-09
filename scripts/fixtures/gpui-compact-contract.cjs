'use strict'
// Only used by the isolated compact bar oracle. The shipping Vue player store,
// presentation owner, default layouts, full renderer, and navigation are original.
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
module.exports.create = ({
  s,
  tracks,
  queue,
  playback,
  snap,
  profile,
  settingsSnapshot,
  settings,
  window
}) => {
  const { DatabaseSync } = require('node:sqlite'),
    likes = new DatabaseSync(path.join(profile, 'local-favorites.sqlite'))
  likes.exec('CREATE TABLE favorite(id TEXT PRIMARY KEY)')
  let remote = null
  const commands = []
  let seq = 0,
    ready = false,
    index = 0,
    occ = 'occ-a1',
    mode = 'sequential'
  const publish = () => {
    seq++
    if (ready) {
      const w = window()
      if (w && !w.isDestroyed())
        void w.webContents
          .executeJavaScript('window.compactFixture.publish(' + JSON.stringify(snap()) + ')')
          .catch(() => {})
    }
  }
  const now = new s.CorePlayerPresentationService({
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
    callProvider: async () => {
      throw Error('unexpected provider/network')
    },
    changed: publish,
    failed: (e) => {
      throw e
    }
  })
  function observe() {
    now.observe(remote ?? tracks[index], occ)
  }
  observe()
  const names = [
    'playback.next',
    'playback.previous',
    'player.presentation',
    'playback.favorite',
    'playback.control',
    'playback.mode',
    'desktopLyrics.setEnabled',
    'playback.play',
    'playback.pause',
    'metadata.status',
    'visualization.subscribe',
    'visualization.unsubscribe',
    'player.mv'
  ]
  async function request(n, p) {
    if (n === 'player.presentation') return now.snapshot()
    if (n === 'metadata.status') return { running: false, state: 'idle', progress: null }
    if (n.startsWith('visualization.')) return true
    if (n === 'player.mv') return { available: false, sources: [] }
    commands.push({ n, p, occ })
    if (n === 'playback.play' || n === 'playback.pause') {
      playback.state = n === 'playback.play' ? 'playing' : 'paused'
      publish()
      return true
    }
    if (n === 'playback.next' || n === 'playback.previous') {
      index = (index + (n === 'playback.next' ? 1 : tracks.length - 1)) % tracks.length
      occ = 'occ-' + tracks[index].id
      observe()
      publish()
      return true
    }
    if (n === 'playback.favorite') {
      const result = await now.toggleFavorite(p)
      publish()
      return result
    }
    if (n === 'desktopLyrics.setEnabled') return !!p
    if (n === 'playback.mode') {
      mode = p.mode ?? p
      publish()
      return mode
    }
    if (n === 'playback.control') {
      if (['toggle', 'play', 'pause', 'toggle-play'].includes(p.type))
        playback.state = playback.state === 'paused' ? 'playing' : 'paused'
      if (['next', 'previous'].includes(p.type)) {
        index = (index + (p.type === 'next' ? 1 : tracks.length - 1)) % tracks.length
        occ = 'occ-' + tracks[index].id
        observe()
      }
      publish()
      return true
    }
  }
  async function run({ js, win, wait, dir, unknown, rendererErrors }) {
    ready = true
    await js('window.shellSwitch("builtin:aurora-reference","dark")')
    await wait('document.documentElement.dataset.tePresetLayout==="aurora-reference"')
    const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
    const infos = () => {
      const bar = document.querySelector('.player-bar')
      const rect = (n) => {
        if (!n) return null
        const r = n.getBoundingClientRect()
        return [r.x, r.y, r.width, r.height]
      }
      const r = (s) => rect(bar?.querySelector(s))
      return {
        bar: rect(bar),
        playingPage: !!document.querySelector('.playing-music'),
        regions: Object.fromEntries(['left', 'center', 'right'].map((k) => [k, r('.player-' + k)])),
        controls: Object.fromEntries(
          Object.entries({
            cover: '.player-cover-slot',
            title: '.player-title',
            artist: '.player-artist',
            favorite: '.fav-btn,.favorite-btn,button[aria-label*="喜欢"],button[title*="喜欢"]',
            mini: '.mini-player-btn',
            previous: '.previous-button',
            play: '.btn-play',
            next: '.next-button',
            mode: '.mode-btn-right',
            eq: '.equalizer-btn',
            lyrics: '.desktop-lyrics-btn'
          }).map(([id, s]) => {
            const n = bar?.querySelector(s)
            return [
              id,
              n
                ? {
                    bounds: rect(n),
                    tag: n.tagName,
                    text: n.textContent.trim(),
                    label: n.getAttribute('aria-label') || n.title,
                    pressed: n.getAttribute('aria-pressed')
                  }
                : null
            ]
          })
        ),
        favorite: window.compactFixture.favorite(),
        page: document.querySelector('.main-content')?.innerText.trim().slice(0, 220),
        playing: winInfo()
      }
      function winInfo() {
        return window.shellDiagnostics().store
      }
    }
    const snapshot = async (id) => {
      await sleep(180)
      assert(!win.isVisible() && !win.isFocused())
      const v = await js('(' + infos.toString() + ')()')
      v.projection = now.snapshot()
      v.layout = settingsSnapshot().playerBar?.layout
      v.commands = commands.slice()
      fs.writeFileSync(path.join(dir, id + '.json'), JSON.stringify(v, null, 2))
      fs.writeFileSync(path.join(dir, id + '.png'), (await win.webContents.capturePage()).toPNG())
      return v
    }
    const click = async (selector) => {
      await js(
        '(()=>{const n=document.querySelector(' +
          JSON.stringify('.player-bar ' + selector) +
          ');if(!n)throw Error("missing control "+' +
          JSON.stringify(selector) +
          ');n.click();return true})()'
      )
      await sleep(220)
    }
    await wait('window.compactFixture.favorite()?.available===true')
    // The shell crossfades a newly selected theme. DOM boxes already have their
    // final positions before the compositor reaches the real bar/transport colors.
    await js(
      "Promise.all(document.getAnimations().filter(a=>a.playState==='running'&&a.effect?.getComputedTiming().endTime<4000).map(a=>a.finished.catch(()=>null))).then(()=>true)"
    )
    await sleep(700)
    let available = await snapshot('available')
    assert(available.controls.favorite)
    await click('button[title*="喜欢"],.fav-btn,.favorite-btn,button[aria-label*="喜欢"]')
    await wait('window.compactFixture.favorite()?.liked===true')
    await snapshot('liked')
    occ = 'occ-a1-repeated'
    publish()
    await wait('window.compactFixture.favorite()===null')
    let stale = await snapshot('stale-occurrence')
    assert(stale.controls.favorite === null)
    observe()
    publish()
    await wait('window.compactFixture.favorite()?.available===true')
    await click('.desktop-lyrics-btn')
    assert.equal((await snapshot('lyrics-on')).controls.lyrics.pressed, 'true')
    await click('.desktop-lyrics-btn')
    assert.equal((await snapshot('lyrics-off')).controls.lyrics.pressed, 'false')
    await click('.btn-play')
    await wait('window.shellDiagnostics().store.playing===true')
    await snapshot('playing')
    await click('.btn-play')
    await wait('window.shellDiagnostics().store.playing===false')
    await click('.mode-btn-right')
    const controlled = await snapshot('controls')
    assert.notEqual(controlled.controls.mode.label, available.controls.mode.label)
    await click('.next-button')
    await wait('window.shellDiagnostics().store.queue.index===1')
    await snapshot('next')
    await click('.previous-button')
    await wait('window.shellDiagnostics().store.queue.index===0')
    await snapshot('previous')
    await click('.player-title')
    assert(!(await js("!!document.querySelector('.playing-music')")))
    await click('.player-artist')
    const local = await snapshot('local-artist')
    assert(local.page.includes('Mira Chen') && local.page.includes('艺术家'))
    await click('.player-cover-slot')
    await wait("!!document.querySelector('.playing-music')")
    assert((await snapshot('cover-destination')).playingPage)
    await click('.player-cover-slot')
    await wait("!document.querySelector('.playing-music')")
    // Reload the original full app with a real custom layout that omits the cover.
    const bar = settings.playerBar
    const layout = structuredClone(bar.layout)
    layout.compact.left = layout.compact.left.filter((n) => n !== 'cover')
    settings.playerBar = { ...bar, layout }
    await js('window.compactFixture.settings(' + JSON.stringify(settingsSnapshot()) + ')')
    if (!(await js("!!document.querySelector('.player-bar .player-title-button')"))) {
      await win.loadFile(path.join(dir, 'bundle/fixture.html'))
      await wait("!!document.querySelector('.player-bar .player-title-button')")
    }
    assert(!(await snapshot('no-cover')).playingPage)
    await click('.player-title-button')
    await wait("!!document.querySelector('.playing-music')")
    assert((await snapshot('title-destination')).playingPage)
    await click('.player-title-button')
    await wait("!document.querySelector('.playing-music')")
    remote = {
      ...tracks[0],
      id: 'compact-room:a1',
      source: 'compact-room',
      sourceTrackId: 'a1',
      artist: 'Remote Guest',
      artists: [{ id: 'artist-17', name: 'Remote Guest' }]
    }
    occ = 'occ-unsupported'
    observe()
    publish()
    await win.loadFile(path.join(dir, 'bundle/fixture.html'))
    await wait('window.compactFixture.favorite()?.available===false')
    const deny = await snapshot('unavailable')
    assert(!deny.controls.favorite)
    assert.deepEqual(unknown, [])
    assert.equal(rendererErrors.length, 0)
    fs.writeFileSync(
      path.join(dir, 'result.json'),
      JSON.stringify(
        {
          passed: true,
          scope:
            'Original Core presentation and full renderer. Offline playback port records the actual transport requests; no system audio, desktop lyrics or foreground desktop.',
          unknown,
          rendererErrors,
          commands
        },
        null,
        2
      )
    )
    likes.close()
  }
  return {
    handles: (n) => names.includes(n),
    request,
    projection: () => ({
      sequence: seq,
      presentationRevision: now.getRevision(),
      track: s.projectCoreTrack(remote ?? tracks[index], occ),
      queue: { ...queue, index, occurrenceId: occ },
      playback: { ...playback, playMode: mode }
    }),
    run
  }
}
