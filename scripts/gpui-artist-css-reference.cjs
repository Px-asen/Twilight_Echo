'use strict'
// Both clients consume this fixture; the original renderer stays hidden throughout.
const fs = require('node:fs'), path = require('node:path')
const { createRequire } = require('node:module'), { execFileSync } = require('node:child_process')
const [source, base, output] = process.argv.slice(2, 5).map(p => path.resolve(p))
const req = createRequire(path.join(source, 'package.json'))
if (fs.existsSync(output)) throw Error('Use a fresh Artist acceptance directory')
fs.mkdirSync(output, { recursive: true })
for (const name of ['service.cjs', 'workshop-service.cjs', 'gpui-workshop-blur-checker.json', 'compiler.cjs', 'album-services.cjs', 'base-project.json', 'album-exercise.cjs']) {
  fs.copyFileSync(path.join(base, name), path.join(output, name))
}
fs.copyFileSync(path.join(__dirname, 'fixtures/gpui-artist-css.cjs'), path.join(output, 'advanced-exercise.cjs'))
const { PNG } = require('pngjs')
const bitmap = (width, height, phase) => {
  const p = new PNG({ width, height })
  for (let y = 0; y < height; y++) for (let x = 0; x < width; x++) {
    const i = (y * width + x) * 4
    p.data[i] = 24 + Math.floor(x / width * 130)
    p.data[i + 1] = 62 + Math.floor(y / height * 120)
    p.data[i + 2] = 136 - Math.floor((x + y) / (width + height) * 70) + phase * 15
    p.data[i + 3] = 255
  }
  return PNG.sync.write(p)
}
const covers = [0, 1, 2].map(i => {
  const b = bitmap(240, 240, i); fs.writeFileSync(path.join(output, `cover-${i}.png`), b)
  return 'data:image/png;base64,' + b.toString('base64')
})
const portrait = bitmap(576, 420, 0), small = bitmap(128, 96, 1)
fs.writeFileSync(path.join(output, 'artist-portrait.png'), portrait)
fs.writeFileSync(path.join(output, 'artist-small.png'), small)
fs.writeFileSync(path.join(output, 'artist-images.json'), JSON.stringify({ portrait: 'data:image/png;base64,' + portrait.toString('base64'), small: 'data:image/png;base64,' + small.toString('base64') }))
const tracks = Array.from({ length: 28 }, (_, i) => ({
  id: `artist-track-${i}`, title: `Track ${String(i).padStart(2, '0')} — Tide and memory`,
  artist: 'Echo Quartet', album: `Album ${String(Math.floor(i / 2)).padStart(2, '0')} — Coastal sessions`,
  albumId: `artist-album-${Math.floor(i / 2)}`, source: 'local',
  filePath: `C:/Music/Echo Quartet/track-${i}.wav`, fileName: `track-${i}.wav`,
  duration: 60, addedAt: 1000 + i, releaseDate: '2024-09-12',
  cover: i % 7 === 0 ? null : covers[Math.floor(i / 2) % 3], sampleRate: 48000, bitDepth: 16,
  format: 'wav', size: 0, lyrics: null
}))
fs.writeFileSync(path.join(output, 'artist-tracks.json'), JSON.stringify(tracks))
fs.writeFileSync(path.join(output, 'tracks.json'), JSON.stringify(tracks.map(t => [t.id, t.title, t.artist, t.album, t.sampleRate, t.bitDepth, t.duration])))
let host = fs.readFileSync(path.join(base, 'capture.cjs'), 'utf8').replaceAll('\r\n', '\n')
const begin = host.indexOf('const tracks = '), end = host.indexOf('\nlet settings,', begin)
if (begin < 0 || end < 0 || !host.includes("require('./advanced-exercise.cjs').run(")) throw Error('Original hidden host contract moved')
host = host.slice(0, begin) + "const tracks = require('./artist-tracks.json')\n" + host.slice(end)
host = host.replace('...(queueRowsHost?.domainSnapshot?.() ?? {}),', '...(queueRowsHost?.domainSnapshot?.() ?? {}),\n  ...(albumCssHost?.snapshot?.() ?? {}),')
host = host.replace("':memory:'", "path.join(profile,'artist.sqlite')")
host = host.replace("'use strict'", "'use strict'\nprocess.env.NODE_PATH = " + JSON.stringify(path.join(source, 'node_modules')) + "; require('node:module').Module._initPaths()")
fs.writeFileSync(path.join(output, 'capture.cjs'), host)
const env = { ...process.env, NODE_PATH: path.join(source, 'node_modules'), TWILIGHT_GPUI_DEFAULT_HOME_PROBE: 'library' }
for (const key of Object.keys(env)) if (/^TWILIGHT_GPUI_(TITLEBAR|ALBUM|HOME|STUDIO|STREAMING|COLLECTION|PLAYLIST|ARTIST)_/.test(key)) delete env[key]
delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs'), '--toolbar-declared'], {
  cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 420000
})