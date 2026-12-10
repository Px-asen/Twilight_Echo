import assert from 'node:assert/strict'
import { copyFile, mkdir, readFile, realpath, stat, unlink, writeFile } from 'node:fs/promises'
import { join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'

// Convert a run's synthetic JSON with Electron's own streaming migration, not a
// second SQL schema or 100,000 dummy media files. Both apps open the same WAV.
export async function preparePerfLibrary(electronRoot, runDirectory, output) {
  const run = await realpath(runDirectory)
  const profile = join(run, 'profile')
  const config = JSON.parse(await readFile(join(run, 'config.json'), 'utf8'))
  assert(Number.isSafeInteger(config.size) && config.size > 0, 'Missing benchmark track count')
  const covers = Array.from({ length: 12 }, (_, i) => `memory-${i}.png`)
  const coverSource = join(profile, 'music-cache', 'cover-cache')
  const sourceFile = join(profile, 'music-library.json')
  const sourceWav = await realpath(join(profile, 'media', 'silence.wav'))
  const wavBytes = (await stat(sourceWav)).size
  await Promise.all([sourceFile, ...covers.map(name => join(coverSource, name))].map(path => stat(path)))

  const original = join(resolve(electronRoot), 'src', 'main', 'library', 'libraryDatabase.ts')
  const { openLibraryDatabase } = await import(pathToFileURL(original).href)
  // An existing source or output can never be opened as the conversion target.
  await mkdir(output)
  const coverDirectory = join(output, 'cover-cache')
  await mkdir(coverDirectory)
  const copiedJson = join(output, 'music-library.json')
  await copyFile(sourceFile, copiedJson)
  await Promise.all(covers.map(name => copyFile(join(coverSource, name), join(coverDirectory, name))))
  const db = await openLibraryDatabase(copiedJson, coverDirectory)
  let receipt
  try {
    const { trackCount } = db.getMetadata()
    assert.equal(trackCount, config.size, 'Converted track count differs from the benchmark run')
    const last = trackCount - 1
    const ids = [...new Set(['memory-local-0', `memory-local-${last}`])]
    const tracks = db.getTracksByIds(ids).tracks
    const first = tracks.find(track => track.id === ids[0])
    const tail = tracks.find(track => track.id === ids.at(-1))
    assert(first && tail, 'Converted library lost a fixture endpoint')
    assert.equal(await realpath(first.filePath), sourceWav, 'Playback would use a different WAV')
    assert.equal(first.size, wavBytes, 'WAV byte length differs from the library record')
    assert.equal(first.cover, 'cover://memory-0.png')
    assert.equal(tail.cover, `cover://memory-${last % 12}.png`)
    receipt = { run, trackCount, firstId: first.id, lastId: tail.id, wav: sourceWav,
      wavBytes, wavDurationSeconds: first.duration, covers }
  } finally {
    db.close()
  }
  await unlink(copiedJson)
  await writeFile(join(output, 'receipt.json'), JSON.stringify(receipt, null, 2))
  return receipt
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  const [electronRoot, runDirectory, output] = process.argv.slice(2)
  if (!electronRoot || !runDirectory || !output) {
    console.error('node scripts/gpui-perf-library.mjs <Electron checkout> <benchmark run directory> <new legacy fixture directory>')
    process.exitCode = 1
  } else {
    console.log(JSON.stringify(await preparePerfLibrary(electronRoot, runDirectory, resolve(output)), null, 2))
  }
}
