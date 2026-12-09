import assert from 'node:assert/strict'
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import { preparePerfLibrary } from './gpui-perf-library.mjs'

test('stages Electron benchmark tracks and covers without changing its isolated run', async t => {
  const work = await mkdtemp(join(tmpdir(), 'twilight-perf-library-'))
  t.after(() => rm(work, { recursive: true, force: true }))
  const run = join(work, 'run'), profile = join(run, 'profile'), media = join(profile, 'media')
  const sourceCovers = join(profile, 'music-cache', 'cover-cache')
  const wav = join(media, 'silence.wav'), size = 14
  await Promise.all([mkdir(media, { recursive: true }), mkdir(sourceCovers, { recursive: true })])
  const covers = Array.from({ length: 12 }, (_, i) => `memory-${i}.png`)
  await Promise.all(covers.map((name, i) => writeFile(join(sourceCovers, name), Buffer.from([i]))))
  const audio = Buffer.alloc(44 + 8000 * 2)
  audio.write('RIFF')
  audio.writeUInt32LE(audio.length - 8, 4)
  audio.write('WAVEfmt ', 8)
  audio.writeUInt32LE(16, 16)
  audio.writeUInt16LE(1, 20)
  audio.writeUInt16LE(1, 22)
  audio.writeUInt32LE(8000, 24)
  audio.writeUInt32LE(16000, 28)
  audio.writeUInt16LE(2, 32)
  audio.writeUInt16LE(16, 34)
  audio.write('data', 36)
  audio.writeUInt32LE(audio.length - 44, 40)
  await writeFile(wav, audio)
  await writeFile(join(run, 'config.json'), JSON.stringify({ size }))
  const tracks = Array.from({ length: size }, (_, i) => ({
    id: `memory-local-${i}`, title: `Memory song ${i}`, artist: 'Artist', album: 'Album',
    filePath: i === 0 ? wav : join(profile, 'synthetic-library', `synthetic-${i}.wav`),
    duration: i === 0 ? 1 : 180, size: i === 0 ? audio.length : 1000000,
    cover: `cover://${covers[i % covers.length]}`, source: 'local'
  }))
  const sourceJson = JSON.stringify({ version: 2, revision: 1, folders: [media], exclusions: [], tracks })
  await writeFile(join(profile, 'music-library.json'), sourceJson)
  const root = fileURLToPath(new URL('../', import.meta.url))
  const output = join(work, 'legacy')
  const receipt = await preparePerfLibrary(root, run, output)
  assert.equal(receipt.trackCount, size)
  assert.equal(receipt.lastId, 'memory-local-13')
  assert.equal(receipt.wavDurationSeconds, 1)
  assert.deepEqual(JSON.parse(await readFile(join(output, 'receipt.json'), 'utf8')), receipt)
  const sqlite = new DatabaseSync(join(output, 'music-library.sqlite'), { readOnly: true })
  try {
    assert.equal(sqlite.prepare('SELECT COUNT(*) AS count FROM tracks').get().count, size)
  } finally {
    sqlite.close()
  }
  for (const [i, name] of covers.entries()) {
    assert.deepEqual(await readFile(join(output, 'cover-cache', name)), Buffer.from([i]))
  }
  await assert.rejects(preparePerfLibrary(root, run, output), { code: 'EEXIST' })
  assert.equal(await readFile(join(profile, 'music-library.json'), 'utf8'), sourceJson)
  await assert.rejects(readFile(join(profile, 'music-library.sqlite')), { code: 'ENOENT' })
})
