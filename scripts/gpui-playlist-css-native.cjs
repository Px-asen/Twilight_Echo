'use strict'
const fs = require('node:fs'), path = require('node:path')
const { execFileSync } = require('node:child_process')
const [binary, output, source, longSource] = process.argv.slice(2, 6).map(value => value && path.resolve(value))
if (!binary || !output || !source || !longSource) throw Error('Usage: gpui-playlist-css-native.cjs <executable> <fresh output> <production source> <long source>')
if (fs.existsSync(output)) throw Error('Acceptance output must be new: ' + output)
const receipt = JSON.parse(fs.readFileSync(path.join(source, 'receipt.json'), 'utf8'))
const cases = JSON.parse(fs.readFileSync(path.join(source, 'playlist-css-cases.json'), 'utf8'))
const long = JSON.parse(fs.readFileSync(path.join(longSource, 'receipt.json'), 'utf8'))
if (!receipt.completed || receipt.records.length !== cases.length) throw Error('Original production playlist receipts are incomplete')
let longLimitation = null
if (!long.completed) {
  // Preserve the original's failed last-row check as counterevidence. Its
  // authored 84px rows still use 68px virtual spacers; native acceptance must
  // expose and select the last occurrence rather than copy that defect.
  const failure = JSON.parse(fs.readFileSync(path.join(longSource, 'failure.json'), 'utf8'))
  const top = long.records?.find(record => record.name === 'manual-height-top')
  const bottom = long.records?.find(record => record.name === 'manual-height-bottom')
  const author = cases.find(item => item.name === 'manual-row-height')
  const last = bottom?.state.rows.find(row => row.label.startsWith('408 · Tide'))
  if (!failure.error.includes('last actual member cannot be scrolled fully into view') || !top || !bottom || !last || !author) throw Error('Original long-list failure is not the recorded row-height defect')
  for (const record of [top, bottom]) {
    if (record.project.css !== author.css || record.state.viewport[0] !== 1180 || record.state.viewport[1] !== 900 || record.state.rows.length >= 80 || record.state.rows.some(row => Math.abs(row.rect[3] - 84) >= 1)) throw Error('Original long-list geometry/project evidence differs')
  }
  if (last.rect[1] + last.rect[3] <= bottom.state.rootRect[1] + bottom.state.rootRect[3] + .5) throw Error('Original last-row failure no longer reproduces in its retained evidence')
  longLimitation = { completed: false, failure: path.join(longSource, 'failure.json'), error: failure.error, persistenceReadback: false, observedRowHeight: 84, originalVirtualStride: 68 }
}
const byName = new Map(receipt.records.map(record => [record.name, record]))
for (const item of cases) {
  const record = byName.get(item.name)
  if (!record || record.project.css !== item.css || item.project.css !== item.css || record.state.viewport[0] !== item.width) throw Error('Original saved project/viewport mismatch: ' + item.name)
}
fs.mkdirSync(path.dirname(output), { recursive: true }); fs.mkdirSync(output)
const input = path.join(output, 'playlist-native-input.json')
fs.writeFileSync(input, JSON.stringify({
  sourceDirectory: source, longSourceDirectory: longSource,
  tracks: JSON.parse(fs.readFileSync(path.join(source, 'tracks.json'), 'utf8')),
  cases: cases.map(item => ({ ...item, source: byName.get(item.name).state })), long: long.records,
  originalLong: longLimitation ?? { completed: true, persistenceReadback: long.persistenceReadback === true },
}, null, 2))
const env = { ...process.env }
for (const key of Object.keys(env)) if (key.startsWith('TWILIGHT_GPUI_')) delete env[key]
env.TWILIGHT_GPUI_PLAYLIST_CSS_CASES = input
try {
  execFileSync(binary, [path.join(output, 'native')], { env, windowsHide: true, stdio: 'inherit', timeout: 1200000 })
} catch (error) {
  fs.writeFileSync(path.join(output, 'launch-failure.json'), JSON.stringify({ status: error.status, signal: error.signal, error: String(error) }, null, 2))
  throw error
}
const native = JSON.parse(fs.readFileSync(path.join(output, 'native', 'receipt.json'), 'utf8'))
if (!native.completed || native.records.length !== cases.length || native.longEntries !== 408 || !native.cssPersistenceReadback || !native.rowHeightRestore || !native.keyboardOpen) throw Error('Native playlist acceptance is incomplete')
console.log(JSON.stringify({ completed: true, cases: cases.length, longEntries: 408, originalLongCompleted: long.completed === true, originalLongLimitation: longLimitation, output }))
