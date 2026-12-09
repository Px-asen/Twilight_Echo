'use strict'
// The original complete renderer runs in an isolated, hidden Electron window.
const fs = require('node:fs'), path = require('node:path')
const { createRequire } = require('node:module'), { execFileSync } = require('node:child_process')
const { PNG } = require('pngjs')
const [source, base, output] = process.argv.slice(2, 5).map(value => path.resolve(value))
const req = createRequire(path.join(source, 'package.json'))
if (fs.existsSync(output)) throw Error('Use a fresh Genre acceptance directory')
fs.mkdirSync(output, { recursive: true })
for (const name of ['service.cjs', 'workshop-service.cjs', 'gpui-workshop-blur-checker.json', 'compiler.cjs', 'album-services.cjs', 'base-project.json', 'album-exercise.cjs']) {
  fs.copyFileSync(path.join(base, name), path.join(output, name))
}
fs.copyFileSync(path.join(__dirname, 'fixtures/gpui-genre-css.cjs'), path.join(output, 'advanced-exercise.cjs'))
const covers = Array.from({ length: 6 }, (_, phase) => {
  const image = new PNG({ width: 320, height: 320 })
  for (let y = 0; y < 320; y++) for (let x = 0; x < 320; x++) {
    const offset = (y * 320 + x) * 4
    image.data[offset] = 30 + Math.floor(x / 3) + phase * 16
    image.data[offset + 1] = 45 + Math.floor(y / 3) + phase * 8
    image.data[offset + 2] = 190 - Math.floor((x + y) / 7) - phase * 12
    image.data[offset + 3] = 255
  }
  const bytes = PNG.sync.write(image)
  fs.writeFileSync(path.join(output, `genre-cover-${phase}.png`), bytes)
  return 'data:image/png;base64,' + bytes.toString('base64')
})
const genres = ['Jazz', 'Ambient', 'Electronic', 'Folk', 'Rock', 'Classical', 'R&B', 'Soundtrack', 'ACG', '实验', '流派 2', '流派 10']
const tracks = Array.from({ length: 156 }, (_, i) => ({
  id: `genre-track-${i}`, title: `Movement ${String(i).padStart(3, '0')}`,
  artist: 'Echo Quartet', album: `Sessions ${Math.floor(i / 6)}`, albumId: `genre-album-${Math.floor(i / 6)}`,
  genre: i % 13 === 12 ? '' : genres[i % 12] + (i % 7 === 0 ? ';Jazz' : ''),
  source: 'local', filePath: `C:/Music/Genre/track-${i}.wav`, fileName: `track-${i}.wav`,
  duration: 60, addedAt: 1000 + i, cover: i % 5 === 0 ? null : covers[Math.floor(i / 6) % 6],
  sampleRate: 48000, bitDepth: 16, format: 'wav', size: 0, lyrics: null
}))
fs.writeFileSync(path.join(output, 'genre-tracks.json'), JSON.stringify(tracks))
fs.writeFileSync(path.join(output, 'tracks.json'), JSON.stringify(tracks.map(t => [t.id, t.title, t.artist, t.album, t.sampleRate, t.bitDepth, t.duration])))
let host = fs.readFileSync(path.join(base, 'capture.cjs'), 'utf8').replaceAll('\r\n', '\n')
const begin = host.indexOf('const tracks = '), end = host.indexOf('\nlet settings,', begin)
if (begin < 0 || end < 0 || !host.includes("require('./advanced-exercise.cjs').run(")) throw Error('Original hidden host contract moved')
host = host.slice(0, begin) + "const tracks = require('./genre-tracks.json')\n" + host.slice(end)
host = host.replace("'use strict'", "'use strict'\nprocess.env.NODE_PATH = " + JSON.stringify(path.join(source, 'node_modules')) + "; require('node:module').Module._initPaths()")
fs.writeFileSync(path.join(output, 'capture.cjs'), host)
const env = { ...process.env, NODE_PATH: path.join(source, 'node_modules'), TWILIGHT_GPUI_DEFAULT_HOME_PROBE: 'library' }
for (const key of Object.keys(env)) if (/^TWILIGHT_GPUI_(TITLEBAR|ALBUM|HOME|STUDIO|STREAMING|COLLECTION|PLAYLIST|ARTIST|GENRE)_/.test(key)) delete env[key]
delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs'), '--toolbar-declared'], {
  cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 420000
})
