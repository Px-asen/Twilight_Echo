'use strict'
// Compare the artifacts themselves, independently of the status each player returned.
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict'),
  { createRequire } = require('node:module')
const { flac, cover, lyrics } = require('./fixtures/download-output.cjs')
function frames(bytes) {
  assert.equal(bytes.subarray(0, 4).toString(), 'fLaC')
  let pos = 4,
    done = false
  while (!done) {
    done = (bytes[pos] & 128) !== 0
    const n = bytes.readUIntBE(pos + 1, 3)
    pos += n + 4
    assert(pos <= bytes.length)
  }
  return bytes.subarray(pos)
}
async function main() {
  const [src, original, native, dst] = process.argv.slice(2).map((p) => path.resolve(p)),
    req = createRequire(path.join(src, 'package.json')),
    music = req('music-metadata')
  const read = async (root) => {
    const dir = path.join(root, 'audio'),
      base = path.join(dir, '夜曲 - 海边.flac'),
      s = await music.parseFile(base)
    assert.deepEqual(fs.readFileSync(path.join(dir, '来自音源.flac')), flac())
    assert.deepEqual(frames(fs.readFileSync(base)), frames(flac()))
    assert.deepEqual(
      frames(fs.readFileSync(path.join(dir, '夜曲 - 海边 (1).flac'))),
      frames(flac())
    )
    const pic = s.common.picture[0]
    assert.deepEqual(Buffer.from(pic.data), cover())
    assert.equal(pic.format, 'image/png')
    assert.equal(fs.readFileSync(path.join(dir, '夜曲 - 海边.lrc'), 'utf8'), lyrics.lyrics)
    assert.equal(
      fs.readFileSync(path.join(dir, '夜曲 - 海边.translated.lrc'), 'utf8'),
      lyrics.translatedLyrics
    )
    assert.equal(fs.readFileSync(path.join(dir, '夜曲 - 海边.yrc'), 'utf8'), lyrics.wordLyrics)
    assert.equal(fs.readFileSync(path.join(dir, '夜曲 - 海边 (1).lrc'), 'utf8'), '自己的歌词')
    return {
      files: fs.readdirSync(dir).sort(),
      title: s.common.title,
      artist: s.common.artist,
      album: s.common.album,
      lyrics: s.common.lyrics[0].text,
      cover: pic.format,
      coverBytes: pic.data.length,
      sampleRate: s.format.sampleRate,
      bits: s.format.bitsPerSample,
      audioFramesPreserved: true
    }
  }
  const electron = await read(original),
    gpui = await read(native)
  assert.deepEqual(gpui, electron)
  fs.writeFileSync(dst, JSON.stringify({ electron, gpui }, null, 2))
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
