'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { pathToFileURL } = require('node:url')
const { createRequire } = require('node:module')
const { execFileSync } = require('node:child_process')

async function main() {
  const [source, output] = process.argv.slice(2).map(dir => path.resolve(dir))
  const load = file => import(pathToFileURL(path.join(source, file)).href)
  const { exportPlaylistDocument } = await load('src/shared/playlistLifecycle.ts')
  const { playlistExportFilename } = await load('src/renderer/src/utils/playlistExport.ts')
  const name = 'Road: 旅途.'
  const tide = { id: 'export-local', source: 'local', title: '潮汐, 01', artist: '回声', album: '测试', duration: 79.5, filePath: 'Z:\\Music\\回声\\潮汐.flac' }
  const entries = [
    tide,
    { id: 'mock:stream', source: 'mock', title: 'Sea Glass', artist: '', album: 'Meridian', duration: 0, filePath: 'mock:stream' },
    { id: 'export-detached', source: 'local', title: 'Detached Fixture', artist: 'Nobody', album: 'Fixture', duration: 20, filePath: 'Z:\\Offline\\absent.flac', detached: true },
    tide,
    { id: 'mock:pathless', source: 'mock', title: '没有本地文件', artist: 'Meridian', album: '测试', duration: 10.49, filePath: '' }
  ]
  // The original playlist view excludes a missing local recording with no
  // replacement; order and repeats are kept and snapshots keep empty paths.
  const visible = entries.filter(entry => !entry.detached)
  const files = Object.fromEntries(['m3u', 'm3u8', 'pls'].map(format => [format, {
    name: playlistExportFilename(name, format),
    contents: exportPlaylistDocument(visible, format)
  }]))
  fs.writeFileSync(output, JSON.stringify({ name, entries, files }, null, 2))
  if (process.argv[4]) {
    const prior = path.resolve(process.argv[4]), evidence = path.resolve(process.argv[5])
    fs.mkdirSync(evidence)
    for (const file of ['service.cjs', 'capture.cjs', 'tracks.json']) fs.copyFileSync(path.join(prior, file), path.join(evidence, file))
    fs.copyFileSync(output, path.join(evidence, 'export-fixture.json'))
    fs.copyFileSync(path.join(__dirname, 'fixtures', 'gpui-manual-export-electron.cjs'), path.join(evidence, 'queue-rows.cjs'))
    const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith('TWILIGHT_GPUI_') && key !== 'ELECTRON_RUN_AS_NODE'))
    Object.assign(env, { NODE_PATH: path.join(source, 'node_modules'), TWILIGHT_GPUI_QUEUE_ROWS: '1', TWILIGHT_GPUI_MANUAL_MEMBERS: '1' })
    const req = createRequire(path.join(source, 'package.json'))
    execFileSync(req('electron'), ['--no-sandbox', path.join(evidence, 'capture.cjs')], { cwd: evidence, env, windowsHide: true, stdio: 'inherit', timeout: 120000 })
  }
}
main().catch(error => { console.error(error); process.exitCode = 1 })
