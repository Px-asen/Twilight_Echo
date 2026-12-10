'use strict'
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')

const [source, native] = process.argv.slice(2).map(p => path.resolve(p))
const read = (dir, name) => JSON.parse(fs.readFileSync(path.join(dir, name), 'utf8'))
const electron = read(source, 'result.json')
const gpui = read(native, 'result.json')
assert(electron.completed && gpui.completed)
const formats = gpui.files.map((file, index) => {
  const original = electron.states[index]
  assert.equal(file.format, original.format)
  assert.equal(file.suggested, original.suggested)
  assert.equal(file.notice, original.status)
  assert(fs.readFileSync(path.join(source, original.suggested)).equals(fs.readFileSync(file.written)))
  return { format: file.format, bytes: file.bytes, suggested: file.suggested }
})
assert.equal(formats.length, 3)
assert.equal(gpui.cancelUnchanged, true)
assert(gpui.writeError && gpui.membership.length === 5)
const nativePage = read(native, 'manual-export-m3u8-saved.json').audit
const boxes = []
for (const [selector, key] of [
  ['.song-list', 'manual-song-list'], ['.song-list-header', 'manual-header'],
  ['.header-right', 'manual-header-right'], ['.playlist-lifecycle-actions', 'manual-lifecycle'],
  ['.search-box', 'manual-search'], ['.track-table thead', 'manual-thead'], ['.track-row', 'library-row-0']
]) {
  const a = electron.page[selector]?.rect, b = nativePage[key]?.[0]
  assert(a && b, `missing ${selector} / ${key}`)
  const delta = a.map((value, i) => +(b[i] - value).toFixed(3))
  boxes.push({ selector, electron: a, gpui: b, delta, pass: delta.every(value => Math.abs(value) <= 2) })
}
const stats = { electron: electron.page['.view-stats'].text, gpui: gpui.stats }
const failures = boxes.filter(box => !box.pass)
if (stats.electron !== stats.gpui) failures.push({ stats })
fs.writeFileSync(path.join(native, 'electron-comparison.json'), JSON.stringify({ formats, stats, boxes, failures }, null, 2))
console.log(JSON.stringify({ formats, stats, failures }, null, 2))
if (failures.length) process.exitCode = 1
