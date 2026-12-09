'use strict'

// A source-side oracle for fresh scans. Only the RIFF files are shared with
// GPUI; the Electron catalog is independent and never placed in either profile.
const fs = require('node:fs')
const path = require('node:path')
const { pathToFileURL } = require('node:url')
const { DatabaseSync } = require('node:sqlite')
const assert = require('node:assert/strict')

function chunk(id, contents) {
  const dst = Buffer.alloc(8 + contents.length + (contents.length & 1))
  dst.write(id, 0, 4, 'ascii')
  dst.writeUInt32LE(contents.length, 4)
  contents.copy(dst, 8)
  return dst
}
function taggedAudio(file, tags, rate = 8000, depth = 16, seconds = 1) {
  const format = Buffer.alloc(16)
  const frame = depth / 8
  format.writeUInt16LE(1, 0) // mono PCM
  format.writeUInt16LE(1, 2)
  format.writeUInt32LE(rate, 4)
  format.writeUInt32LE(rate * frame, 8)
  format.writeUInt16LE(frame, 12)
  format.writeUInt16LE(depth, 14)
  const info = Object.entries(tags).map(([id, text]) => chunk(id, Buffer.from(text + '\0')))
  fs.writeFileSync(file, chunk('RIFF', Buffer.concat([
    Buffer.from('WAVE'), chunk('fmt ', format), chunk('LIST', Buffer.concat([Buffer.from('INFO'), ...info])),
    chunk('data', Buffer.alloc(rate * frame * seconds))
  ])), { flag: 'wx' })
}
async function main(source, output) {
  const { readWaveMetadata } = await import(pathToFileURL(path.join(source, 'src/main/library/wavMetadata.ts')))
  const { LibraryDatabase } = await import(pathToFileURL(path.join(source, 'src/main/library/libraryDatabase.ts')))
  const music = path.join(output, 'music')
  const filename = path.join(output, 'reference.sqlite')
  assert(!fs.existsSync(filename), 'reference database must be new')
  const fixtures = [
    ['原盘 A', '01.wav', 'North Gate', '1'],
    ['原盘 A', '02.wav', 'Night Ferry', '2'],
    ['再版 B', '01.wav', 'North Gate', '1']
  ]
  const tracks = []
  for (const [folder, name, title, number] of fixtures) {
    const dir = path.join(music, folder), filePath = path.join(dir, name)
    fs.mkdirSync(dir, { recursive: true })
    taggedAudio(filePath, { INAM: title, IART: 'Juniper', IPRD: 'Northern Lights', ITRK: number })
    const tag = await readWaveMetadata(filePath)
    assert.equal(tag?.title, title)
    assert.equal(tag.artist, 'Juniper')
    assert.equal(tag.album, 'Northern Lights')
    assert.equal(tag.trackNumber, Number(number))
    tracks.push({ id: 'reference:' + tracks.length, source: 'local', filePath, fileName: name, dir,
      title: tag.title, artist: tag.artist, album: tag.album, trackNumber: tag.trackNumber,
      format: 'wav', duration: tag.duration, size: fs.statSync(filePath).size, cover: null, lyrics: null })
  }
  const sourceDb = new LibraryDatabase(filename)
  try {
    sourceDb.replaceDocument({ version: 2, revision: 1, tracks, folders: [music], exclusions: [] })
    while (sourceDb.catalogStatus().localPending) sourceDb.catalogAdvance(200)
    assert.equal(sourceDb.catalogQuery({ kind: 'release' }).total, 2)
  } finally {
    sourceDb.close()
  }
  const sql = new DatabaseSync(filename, { readOnly: true })
  try {
    const rows = tracks.map((t) => {
      const row = sql.prepare(`SELECT s.source_key,s.album_key,s.release_id,e.title,e.artist
        FROM catalog_sources s JOIN catalog_entities e ON e.id=s.release_id
        WHERE provider='local' AND track_id=? AND e.kind='release' AND e.identity='source'`).get(t.id)
      assert(row)
      return { file: t.filePath, ...row, card: JSON.parse(row.album_key)[2] }
    })
    assert.equal(rows[0].release_id, rows[1].release_id)
    assert.notEqual(rows[1].release_id, rows[2].release_id)
    fs.writeFileSync(path.join(output, 'reference.json'), JSON.stringify(rows, null, 2))
  } finally {
    sql.close()
  }
}
module.exports = { taggedAudio }
if (require.main === module) main(...process.argv.slice(2)).catch((e) => { console.error(e); process.exitCode = 1 })
