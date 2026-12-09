'use strict'
// Reuse the complete original renderer and its real Workshop repository.
// The coordinator launches this hidden Electron process; this script is not a native runner.
const fs = require('node:fs'), path = require('node:path')
const { createRequire } = require('node:module'), { execFileSync } = require('node:child_process')
const [source, base, output] = process.argv.slice(2, 5).map(value => path.resolve(value))
const req = createRequire(path.join(source, 'package.json'))
req.resolve('css-tree')
fs.mkdirSync(path.dirname(output), { recursive: true })
fs.mkdirSync(output)
for (const name of ['service.cjs', 'workshop-service.cjs', 'gpui-workshop-blur-checker.json', 'compiler.cjs', 'album-services.cjs', 'base-project.json']) {
  fs.copyFileSync(path.join(base, name), path.join(output, name))
}
fs.copyFileSync(path.join(base, 'album-exercise.cjs'), path.join(output, 'album-exercise.cjs'))
fs.copyFileSync(path.join(__dirname, 'fixtures/gpui-collection-css.cjs'), path.join(output, 'advanced-exercise.cjs'))
const { PNG } = require('pngjs')
const covers = [0, 1, 2].map(index => {
  const image = new PNG({ width: 240, height: 240 })
  for (let y = 0; y < 240; y++) for (let x = 0; x < 240; x++) {
    const offset = (y * 240 + x) * 4
    image.data[offset] = 32 + Math.floor(x / 4) + index * 35
    image.data[offset + 1] = 72 + Math.floor(y / 3)
    image.data[offset + 2] = 112 + Math.floor((x + y) / 8) - index * 25
    image.data[offset + 3] = 255
  }
  const bytes = PNG.sync.write(image)
  fs.writeFileSync(path.join(output, `cover-${index}.png`), bytes)
  return 'data:image/png;base64,' + bytes.toString('base64')
})
const tracks = Array.from({ length: 416 }, (_, index) => {
  const letter = String.fromCharCode(65 + Math.floor(index / 16))
  const id = `collection-${index}`, padded = String(index).padStart(3, '0')
  return {
    id, title: `Opening ${padded}`, album: `${letter} collection ${padded} — Complete recordings and concert sessions`,
    albumId: `album-${index}`, artist: `${letter} Ensemble ${padded}`, genre: index % 2 ? 'Rock' : 'Jazz;Acoustic',
    source: 'local', filePath: `C:/Music/${letter} collection/${id}.wav`, fileName: `${id}.wav`,
    duration: 180, addedAt: 1000 + index, releaseDate: '2024-09-12',
    // The B folder has no artwork; its placeholder is visible in the first row.
    cover: index % 7 === 0 || (index >= 16 && index < 32) ? null : covers[index % covers.length], sampleRate: 48000, bitDepth: 16,
    format: 'wav', size: 0, lyrics: null
  }
})
fs.writeFileSync(path.join(output, 'collection-tracks.json'), JSON.stringify(tracks))
// Kept for the unchanged host's optional probes; our track binding below uses the complete DTOs.
fs.writeFileSync(path.join(output, 'tracks.json'), JSON.stringify(tracks.map(t => [t.id, t.title, t.artist, t.album, t.sampleRate, t.bitDepth, t.duration])))
let host = fs.readFileSync(path.join(base, 'capture.cjs'), 'utf8').replaceAll('\r\n', '\n')
const begin = host.indexOf('const tracks = '), end = host.indexOf('\nlet settings,', begin)
if (begin < 0 || end < 0) throw Error('Original host track binding moved')
host = host.slice(0, begin) + "const tracks = require('./collection-tracks.json')\n" + host.slice(end)
if (!host.includes("require('./advanced-exercise.cjs').run(")) throw Error('Original Workshop fixture entry moved')
// Electron does not initialize NODE_PATH search paths for an entry point moved to
// another drive. Reinitialize them before the copied services load dependencies.
host = host.replace("'use strict'", "'use strict'\nprocess.env.NODE_PATH = " + JSON.stringify(path.join(source, 'node_modules')) + "; require('node:module').Module._initPaths()")
fs.writeFileSync(path.join(output, 'capture.cjs'), host)
const env = { ...process.env, NODE_PATH: path.join(source, 'node_modules'), TWILIGHT_GPUI_DEFAULT_HOME_PROBE: 'library' }
for (const key of Object.keys(env)) if (/^TWILIGHT_GPUI_(TITLEBAR|ALBUM|HOME|STUDIO|STREAMING)_/.test(key)) delete env[key]
delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs'), '--toolbar-declared'], {
  cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 420000
})
