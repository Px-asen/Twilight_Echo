'use strict'
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { PNG } = require('pngjs')

const root = path.resolve(process.argv[2] || '.cache/parity/batch-20261126/collections')
const read = (directory, file) => JSON.parse(fs.readFileSync(path.join(root, directory, file), 'utf8'))
const native = read('native', 'query-readback.json')
const reference = read('reference', 'query-readback.json')
assert.equal(native.length, 32)
assert.deepEqual(native, reference, 'collection totals, full ordered names, and member counts differ')
const fixture = directory => read(directory, 'fixture.json').map(({ cover: _cover, ...track }) => track)
assert.deepEqual(fixture('native'), fixture('reference'))
const persistence = read('native', 'readback.json')
assert.equal(persistence.count, 416)
assert.deepEqual(persistence.albums, { sort: 'added-newest', genre: 'jazz' })
assert.deepEqual(persistence.artists, { sort: 'name-asc', genre: null })
assert.equal(read('native', 'gpui-reopened.json').state.grid.state.sort, 'added-newest')
assert.equal(read('native', 'gpui-reopened.json').state.grid.state.genre, 'jazz')

const states = ['albums-wide', 'albums-letter-m', 'album-enter', 'albums-jazz', 'albums-added', 'artists-wide', 'artist-space', 'albums-narrow', 'artists-narrow', 'artists-empty']
const frames = states.map(name => {
  const a = read('native', `gpui-${name}.json`)
  const b = read('reference', `electron-${name}.json`)
  assert(a.hidden)
  assert(Object.keys(a.cards).length < 100)
  assert(b.cards.length < 100)
  for (const [dir, prefix] of [['native', 'gpui'], ['reference', 'electron']]) assert(fs.statSync(path.join(root, dir, `${prefix}-${name}.png`)).size > 1000)
  return { name, nativeRendered: Object.keys(a.cards).length, sourceRendered: b.cards.length }
})
assert.equal(read('native', 'gpui-album-enter.json').state.album.id, 'id:album-192')
assert.equal(read('reference', 'electron-album-enter.json').opened[0].filter, 'album:id:album-192')
assert.equal(read('native', 'gpui-artist-space.json').state.artist.name, 'A Ensemble 000')
assert.equal(read('native', 'gpui-artists-empty.json').state.grid.artists.length, 0)
assert(read('native', 'gpui-albums-letter-m.json').state.scroll < -1000)
assert.equal(read('native', 'gpui-albums-letter-m.json').state.grid.albums.length, 416)
const headerAfterJump = read('native', 'gpui-albums-letter-m.json').elements['collection-header'][0]
assert(headerAfterJump[1] + headerAfterJump[3] < 40, 'header must scroll away with the grid')

// A decoded asset alone is insufficient: sample the actual native capture inside the cover.
const wide = read('native', 'gpui-albums-wide.json')
const cover = wide.cards['collection-card-0'][0]
const png = PNG.sync.read(fs.readFileSync(path.join(root, 'native', 'gpui-albums-wide.png')))
const x = Math.floor(cover[0] + cover[2] / 2), y = Math.floor(cover[1] + cover[3] / 2)
const pixel = [...png.data.subarray((y * png.width + x) * 4, (y * png.width + x) * 4 + 4)]
assert(pixel[0] < 100 && pixel[1] > 80 && pixel[1] < 150 && pixel[2] > 100 && pixel[2] < 180, `cover did not paint: ${pixel}`)
const background = [...png.data.subarray((200 * png.width + 10) * 4, (200 * png.width + 10) * 4 + 4)]
assert.deepEqual(background, [255, 255, 255, 255], 'default collection surface differs from source pureWhite')
assert.equal(read('reference', 'electron-albums-wide.json').surface.color, 'rgb(255, 255, 255)')

const report = { queryCases: 32, fixtureTracks: 416, matricesEqual: true, fixtureEqual: true, persistence, coverCenter: pixel, surface: background, headerScrolledAway: true, frames, scope: 'Original Electron SongList component against production GPUI window. The native capture includes app title and player bars. No playback was requested.' }
fs.writeFileSync(path.join(root, 'comparison.json'), JSON.stringify(report, null, 2))
const rows = states.map(name => `<section><h2>${name}</h2><div class="pair"><figure><img src="reference/electron-${name}.png"><figcaption>Electron SongList</figcaption></figure><figure><img src="native/gpui-${name}.png"><figcaption>GPUI production window</figcaption></figure></div></section>`).join('\n')
fs.writeFileSync(path.join(root, 'index.html'), `<!doctype html><meta charset="utf-8"><title>Collection migration comparison</title><style>body{font:15px system-ui;background:#f3f4f7;color:#172033;margin:32px}h1{margin-bottom:8px}.pair{display:grid;grid-template-columns:1fr 1fr;gap:16px}figure{margin:0}img{width:100%;border-radius:8px}figcaption{margin:8px 0 24px}section{margin-top:36px}</style><h1>专辑与艺术家集合迁移验收</h1><p>416 条数据，32 组完整查询结果一致。原生窗口与源 SongList 组件的截图范围见说明。</p><p>${report.scope}</p>${rows}`)
console.log(JSON.stringify({ queryCases: 32, frames: frames.length, coverCenter: pixel, persistence: 'passed', gallery: path.join(root, 'index.html') }, null, 2))
