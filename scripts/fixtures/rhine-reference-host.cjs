'use strict'
// Controlled bridge v2 peer for the unmodified, fixed Rhine Lab 0.2.9 dist.
// This file is a test host, not a replacement implementation of the plugin.
const fs = require('node:fs')
const path = require('node:path')

function library(count) {
  const genres = ['Ambient', 'Electronic', 'Chamber', 'Jazz'].map((name, i) => ({ id: `g${i}`, name }))
  const albums = Array.from({ length: count }, (_, i) => {
    const id = `album-${String(i).padStart(4, '0')}`
    return {
      id, title: `回声档案 ${String(i + 1).padStart(4, '0')}`, artist: `SYNTHETIC ENSEMBLE ${i % 6 + 1}`,
      year: 2020 + i % 6, genreId: genres[i % genres.length].id, rawGenres: [genres[i % genres.length].name],
      folder: `synthetic/${id}`, producers: [{ name: 'Synthetic Composer', role: '作曲', source: 'local' }], offline: false,
      coverUrl: `/fixtures/cover-${i % 12}.svg`,
      tracks: Array.from({ length: 3 }, (_, j) => ({ id: `${id}-track-${j}`, albumId: id, album: `回声档案 ${String(i + 1).padStart(4, '0')}`,
        title: ['未命名的回声', '雾中的坐标', '向远方'][j], artist: `SYNTHETIC ENSEMBLE ${i % 6 + 1}`,
        trackNumber: j + 1, duration: 240, format: 'FLAC', sampleRate: 48000, bitsPerSample: 24,
        browserPlayable: false, audioUrl: '', relativePath: `synthetic/${id}/${j}.flac` }))
    }
  })
  return { version: 1, revision: 1, total: count, roots: [], scan: { running: false }, onlineEnabled: false, genres, albums }
}

function writeFixtures(out) {
  fs.mkdirSync(out, { recursive: true })
  for (const n of [12, 1000]) fs.writeFileSync(path.join(out, `library-${n}.json`), JSON.stringify(library(n), null, 2))
  for (let i = 0; i < 12; i++) {
    const hue = (i * 29 + 16) % 360
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024"><defs><linearGradient id="g" x2="1" y2="1"><stop stop-color="hsl(${hue} 40% 16%)"/><stop offset="1" stop-color="hsl(${hue + 35} 30% 65%)"/></linearGradient></defs><rect width="1024" height="1024" fill="url(#g)"/><circle cx="${330 + i * 22}" cy="360" r="225" fill="hsl(${hue + 160} 60% 75%)" opacity=".7"/><path d="M0 670L330 440 680 710 1024 500V1024H0" fill="#0b1520" opacity=".65"/><path d="M0 820Q420 610 1024 850V1024H0" fill="#d1d5be" opacity=".5"/><text x="76" y="128" font-family="sans-serif" font-size="42" fill="#f7f2df">ECHO ARCHIVE</text><text x="76" y="925" font-family="sans-serif" font-size="94" fill="#f7f2df">${String(i + 1).padStart(2, '0')}</text></svg>`
    fs.writeFileSync(path.join(out, `cover-${i}.svg`), svg)
  }
}

function html(config) {
  return `<!doctype html><meta charset="utf-8"><style>html,body{margin:0;width:100%;height:100%;overflow:hidden}iframe{border:0;width:100vw;height:100vh}</style><iframe id="guest"></iframe><script>(${host.toString()})(${JSON.stringify(config)});</script>`
}

function host(config) {
  const clone = value => structuredClone(value)
  const lib = config.library
  const tracks = lib.albums.flatMap(a => a.tracks)
  let peer, held = [], preferences = { localPreferences: { 'rhine-music-preferences': JSON.stringify({ theme: config.theme || 'day', quality: 'original', reduced: config.reduced === true, useDefaultCovers: true, bgm: false, sound: false, arrayMode: config.arrayMode || 'filled' }) } }
  const calls = [], events = [], errors = []
  let heldMetadata = []
  let metadata = { revision: 1, value: config.settings ? { config: { onlineEnabled: false, musicBrainzContact: '' } } : {} }
  const state = { transport: 'paused', currentTrack: tracks[0] || null, currentIndex: 0, currentTime: 13, duration: 240,
    playing: false, loading: false, buffering: false, playbackRate: 1, volume: .6, songTransitionMode: 'gapless' }
  const lyric = '[00:00]声音档案 / SOUND ARCHIVE\n[00:04]在晨雾中寻找方向\n[00:08]让微光穿过无声的海\n[00:12]每一次回声，都有新的坐标\n[00:17]我们仍向未知的远方\n[00:22]\n[00:27]终将在此留下回响\n[00:32]继续，直到星河的另一端'
  const translation = '[00:00]Sound archive\n[00:04]Finding our way through the mist\n[00:08]Let the light cross a silent sea\n[00:12]Every echo finds a new coordinate\n[00:17]Onward, into the unknown\n[00:27]Will leave their echoes here\n[00:32]Until the other side of the stars'
  const emit = (event, value) => { events.push({ event, at: performance.now() }); peer?.postMessage({ event, value: clone(value) }) }
  const publish = patch => { Object.assign(state, patch); emit('player', state) }
  const methods = ['preferences.read', 'preferences.write', 'host.capabilities', 'player.state', 'player.queue', 'player.lyrics',
    'player.seek', 'player.toggle', 'player.play', 'player.pause', 'player.stop', 'player.next', 'player.previous', 'player.volume', 'player.rate', 'player.sleep',
    'music.library', 'music.metadata.read', 'music.metadata.operate', 'audio.read', 'radio.list', 'podcasts.list', 'network.profiles', 'stats.read']
  window.reference = {
    calls, events, errors, config, state,
    release() { config.holdLibrary = false; for (const resolve of held) resolve(); held = [] },
    setFailure(value) { config.failLibrary = value },
    releaseMetadata() { config.holdMetadata = false; for (const resolve of heldMetadata) resolve(); heldMetadata = [] },
    replaceLibrary(value) { Object.assign(lib, clone(value)); tracks.splice(0, tracks.length, ...lib.albums.flatMap(a => a.tracks)); emit('library', { revision: lib.revision }) },
    publish, emit,
    metadata(value) { metadata = clone(value) },
    snapshot() { return clone({ calls, events, errors, state, preferences, metadata, count: lib.albums.length }) }
  }
  addEventListener('message', event => {
    if (event.source !== document.getElementById('guest').contentWindow || event.data?.type !== 'twilight-experience-ready') return
    const channel = new MessageChannel()
    peer = channel.port1
    peer.onmessage = async ({ data: request }) => {
      const call = { id: request.id, method: request.method, args: request.args, started: performance.now() }
      calls.push(call)
      let value, error
      try {
        const args = request.args || {}
        switch (request.method) {
          case 'preferences.read': if (config.failBootstrap) { config.failBootstrap = false; throw Error('受控参考：宿主初始化失败') } value = preferences; break
          case 'preferences.write': preferences = args.value; value = true; break
          case 'host.capabilities': value = { bridgeVersion: 2, methods }; break
          case 'player.state': value = state; break
          case 'player.queue': value = tracks.map((t, i) => ({ ...t, queueEntryId: `entry-${i}` })); break
          case 'music.metadata.read': value = metadata; break
          case 'music.metadata.write':
            if (!config.settings) throw Error('Unsupported fixture metadata write')
            if (args.revision !== metadata.revision) throw Error('资料已变化，请重新读取')
            metadata = { revision: metadata.revision + 1, value: clone(args.value) }; value = metadata; break
          case 'music.metadata.operate':
            if (args.operation === 'status') { value = config.metadataStatus || {}; break }
            if (config.albumContent && ['introductions', 'credits'].includes(args.operation)) {
              if (config.holdMetadata) await new Promise(resolve => heldMetadata.push(resolve))
              if (config.failMetadataOperation) throw Error(config.failMetadataOperation)
              value = { [args.operation]: { running: false, total: 1, completed: 1, updated: 0 } }; break
            }
            if (!config.settings) throw Error('Unsupported fixture metadata operation')
            if (args.operation === 'task') value = { version: 1, albums: lib.albums.map(a => ({ id: a.id, title: a.title, artist: a.artist, year: a.year, expectedRevision: 'fixture-1', tracks: a.tracks.map(t => ({ title: t.title, trackNumber: t.trackNumber, duration: t.duration })) })) }
            else if (args.operation === 'preview') value = { canApply: true, counts: { add: 1, replace: 0, skip: 0, conflict: 0 }, entries: [{ id: lib.albums[0].id, title: lib.albums[0].title, artist: lib.albums[0].artist, action: 'add', reason: '已核对专辑身份与来源。', description: '这是隔离测试提供的专辑介绍，用于核验正文与来源的展示。', sources: [{ name: '受控资料来源', url: 'https://example.org/album', kind: 'editorial', author: 'Fixture Author', license: '用户提供' }] }] }
            else if (args.operation === 'import') value = { imported: 1, backup: 'fixture-backup' }
            else if (['introductions', 'credits', 'enrich'].includes(args.operation)) value = { running: false }
            else throw Error('Unsupported fixture metadata operation: ' + args.operation)
            break
          case 'music.scan':
            if (!config.settings) throw Error('Unsupported fixture scan')
            if (args.roots) lib.roots = args.roots.map(p => ({ path: p, status: 'online' }))
            lib.scan = { running: false, finishedAt: '2026-11-28T08:00:00Z' }; value = lib; break
          case 'files.export': if (!config.settings) throw Error('Unsupported fixture export'); value = { saved: true }; break
          case 'host.fullscreen': if (!config.settings) throw Error('Unsupported fixture fullscreen'); value = true; break
          case 'player.transition': publish({ songTransitionMode: args.mode }); value = state; break
          case 'music.library': {
            if (config.holdLibrary) await new Promise(resolve => held.push(resolve))
            if (config.failLibrary) throw Error('受控参考：曲库读取失败')
            const offset = args.offset || 0, limit = Math.min(100, args.limit || 100)
            if (config.revisionRace && offset === 100 && lib.revision === 1) lib.revision = 2
            value = args.revision === lib.revision ? { ...lib, albums: [], unchanged: true } : { ...lib, albums: lib.albums.slice(offset, offset + limit) }
            call.page = { offset, limit, revision: value.revision, total: value.total, albums: value.albums.length, unchanged: !!value.unchanged }
            break
          }
          case 'player.lyrics': value = { id: state.currentTrack?.id, lyrics: lyric, translatedLyrics: translation, ...config.lyricDocument }; break
          case 'player.seek': publish({ currentTime: args.value }); value = state; break
          case 'player.toggle': publish({ playing: !state.playing, transport: state.playing ? 'paused' : 'playing' }); value = state; break
          case 'player.pause': publish({ playing: false, transport: 'paused' }); value = state; break
          case 'player.stop': publish({ playing: false, transport: 'stopped', currentTime: 0 }); value = state; break
          case 'player.play': {
            const track = tracks.find(t => t.id === args.id) || state.currentTrack
            publish({ currentTrack: track, currentTime: 0, playing: true, transport: 'playing' }); value = state; break
          }
          case 'player.next': case 'player.previous': {
            const next = Math.max(0, Math.min(tracks.length - 1, tracks.findIndex(t => t.id === state.currentTrack?.id) + (request.method === 'player.next' ? 1 : -1)))
            publish({ currentTrack: tracks[next], currentTime: 0 }); emit('lyrics', {}); value = state; break
          }
          case 'player.volume': publish({ volume: args.value }); value = state; break
          case 'player.rate': publish({ playbackRate: args.value }); value = state; break
          case 'player.sleep': value = null; break
          case 'audio.read': value = { output: 'controlled-host', device: 'bridge', devices: [] }; break
          case 'radio.list': case 'podcasts.list': case 'network.profiles': value = []; break
          case 'stats.read': value = { total: 0, recent: [], top: [] }; break
          default: throw Error('Unsupported reference method: ' + request.method)
        }
      } catch (e) { error = e.message; errors.push({ method: request.method, error }) }
      call.ended = performance.now(); call.error = error || null
      peer.postMessage({ id: request.id, value: clone(value), error })
    }
    peer.start()
    event.source.postMessage({ type: 'twilight-experience-connect', bridgeVersion: 2 }, location.origin, [channel.port2])
  })
  // Register the peer before navigation even when the 1000-album JSON takes longer to parse.
  document.getElementById('guest').src = config.developer ? '/index.html' : '/index.html?lab=0'
}

module.exports = { library, writeFixtures, html }
