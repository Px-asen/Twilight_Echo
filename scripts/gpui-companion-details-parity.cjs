'use strict'
const fs = require('node:fs'), path = require('node:path')
const { pathToFileURL } = require('node:url')
const { createRequire } = require('node:module')
const { execFileSync } = require('node:child_process')
async function main() {
  const [ref, out, mode] = process.argv.slice(2)
  if (!ref || !out) throw Error('Expected REFERENCE NEW_OUTPUT [--reference-only]')
  const reference = path.resolve(ref), output = path.resolve(out)
  if (fs.existsSync(output)) throw Error('Use a new evidence directory')
  fs.mkdirSync(output, { recursive: true })
  const { DEFAULT_DESKTOP_LYRICS_SETTINGS: defaults } = await import(pathToFileURL(path.join(reference, 'src/shared/desktopLyrics.ts')))
  const previews = [
    ['horizontal', {}],
    ['bilingual', { translationVisible: true, romanizationVisible: true }],
    ['clear', { textOutline: false, shadowStrength: 0, inactiveOpacity: 25 }],
    ['font-weight', { fontFamily: 'Microsoft YaHei UI', fontWeight: 700, palette: 'twilight', textAlign: 'left', translationVisible: true }],
    ['vertical', { writingMode: 'vertical', translationVisible: true, romanizationVisible: true }],
    ['vertical-single', { writingMode: 'vertical', displayMode: 'single', translationVisible: true, textOutline: false, shadowStrength: 100 }]
  ].map(([name, patch]) => ({ name, settings: { ...defaults, enabled: true, ...patch } }))
  const session = { schemaVersion: 1, sessionId: 'taskbar-details', contentRevision: 1, track: { id: 'taskbar-fixture', title: 'Night Bloom', artist: 'Echo Quartet' }, status: 'ready', lyricOffsetMs: 0, lines: [{ id: 'first', startMs: 1000, endMs: 10000, text: '晚风拂过回响', translation: 'The evening wind carries the echo', romanization: 'Wan feng fu guo hui xiang', words: [] }] }
  const clock = { schemaVersion: 1, sessionId: session.sessionId, sequence: 1, epoch: 1, positionMs: 2000, durationMs: 12000, rate: 1, state: 'paused', capturedAtMs: 0 }
  const taskbar = [
    ['taskbar', {}],
    ['taskbar-bilingual', { translationVisible: true }],
    ['taskbar-narrow', { translationVisible: true, taskbarWidth: 160, windowWidth: 160 }],
    ['taskbar-large', { translationVisible: true, taskbarFontSize: 28, fontSize: (48 - 6) / 1.8, palette: 'twilight', fontWeight: 700 }]
  ].map(([name, patch]) => ({ name, settings: { ...defaults, enabled: true, placement: 'taskbar', taskbarWidth: 320, taskbarFontSize: 18, windowX: 0, windowY: 0, windowWidth: 320, windowHeight: 48, resolvedFontFamily: 'MiSans', fontSize: 18, writingMode: 'horizontal', displayMode: 'single', romanizationVisible: false, alwaysOnTop: true, locked: true, ...patch }, session, clock, hover: false }))
  const input = path.join(output, 'scenes.json')
  const lyricsInput = path.join(output, 'taskbar-scenes.json')
  fs.writeFileSync(input, JSON.stringify({ previews, taskbar }, null, 2))
  fs.writeFileSync(lyricsInput, JSON.stringify(taskbar, null, 2))
  const root = path.resolve(__dirname, '..'), env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  env.PATH = [path.join(root, 'target/debug'), process.env.PATH].join(path.delimiter)
  delete env.Path
  const run = (exe, args, label) => {
    const log = fs.openSync(path.join(output, label + '.txt'), 'wx')
    try { execFileSync(exe, args, { cwd: root, env, windowsHide: true, stdio: ['ignore', log, log], timeout: 120000 }) } finally { fs.closeSync(log) }
  }
  run(process.execPath, ['--experimental-strip-types', path.join(__dirname, 'gpui-companion-details-reference.cjs'), reference, input, path.join(output, 'reference')], 'reference')
  const req = createRequire(path.join(reference, 'package.json'))
  run(req('electron'), ['--no-sandbox', path.join(__dirname, 'gpui-desktop-lyrics-reference.cjs'), reference, lyricsInput, path.join(output, 'reference-taskbar')], 'reference-taskbar')
  if (mode !== '--reference-only') run(path.join(root, 'target/debug/examples/companion_details_states.exe'), [input, path.join(output, 'native')], 'native')
}
main().catch((e) => { console.error(e); process.exitCode = 1 })
