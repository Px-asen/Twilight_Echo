'use strict'
const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict')
const { PNG } = require('pngjs')
const [source, native] = process.argv.slice(2, 4).map(value => path.resolve(value))
const expected = JSON.parse(fs.readFileSync(path.join(source, 'receipt.json'), 'utf8'))
const actual = JSON.parse(fs.readFileSync(path.join(native, 'receipt.json'), 'utf8'))
assert(expected.completed && expected.hidden, 'the original run must have completed while hidden')
assert.equal(expected.records.length, 23)
if (actual.completed) assert.equal(actual.records.length, expected.records.length)
const mappings = [
  ['.artist-hero', 'artist-hero'], ['.artist-portrait', 'artist-portrait'],
  ['.artist-portrait img', 'artist-photo-box'], ['#local-artist-title', 'artist-title'],
  ['.artist-play-primary', 'artist-play-all'],
  ['.artist-manage-disclosure summary', 'artist-manage'],
  ['.artist-biography-grid', 'artist-biography-grid'], ['.artist-biography-text', 'artist-biography'],
  ['.artist-album-grid', 'artist-album-grid'], ['.editor-label textarea', 'artist-text-input']
]
const rows = []
for (const record of actual.records) {
  const original = expected.records.find(value => value.name === record.name)
  assert(original, 'unexpected native scene ' + record.name)
  const n = record.native, nodes = original.computed.nodes
  assert(record.hidden && n.profile.error === '', record.name + ': hidden and healthy production state')
  assert.deepEqual(n.viewport, original.computed.viewport, record.name + ': viewport must match')
  const left = PNG.sync.read(fs.readFileSync(path.join(source, record.name + '.png')))
  const right = PNG.sync.read(fs.readFileSync(path.join(native, record.name + '.png')))
  assert.equal(left.width, right.width); assert.equal(left.height, right.height)
  const pair = new PNG({ width: left.width, height: left.height * 2 + 8 }); pair.data.fill(255)
  PNG.bitblt(left, pair, 0, 0, left.width, left.height, 0, 0)
  PNG.bitblt(right, pair, 0, 0, right.width, right.height, 0, left.height + 8)
  fs.writeFileSync(path.join(native, 'pair-' + record.name + '.png'), PNG.sync.write(pair))
  const geometry = [], missing = [], outsideViewport = []
  const compare = (selector, id, index = 0) => {
    const s = nodes[selector]?.[index], box = n.marks[id]?.[0]
    if (!s) return
    if (selector.startsWith('.editor-') && !n.profile.introductionEditing) return
    if (selector === '.artist-portrait img' && !n.profile.portrait) return
    // Closed HTML details retains misleading descendant rectangles. Only the
    // active panel and an open native editor are measured here.
    if (s.rect[2] <= 0 || s.rect[3] <= 0) return
    // Keep the viewport designation alongside geometry, so a complete but
    // off-screen box is not mistaken for a visible misrender or a missing mark.
    // Audit its geometry anyway: album shelves can overflow both viewports.
    if (s.rect[1] + s.rect[3] <= 40 || s.rect[1] >= left.height) outsideViewport.push(id)
    if (!box) { missing.push(id); return }
    geometry.push({ id, source: s.rect, native: box, delta: box.map((v, i) => Math.round((v - s.rect[i]) * 1000) / 1000) })
  }
  for (const [selector, id] of mappings) compare(selector, id)
  for (let i = 0; i < 5; i++) compare('.artist-section-tabs button', 'artist-tab-' + i, i)
  for (const [i] of (nodes['.local-album-card'] || []).entries()) compare('.local-album-card', 'artist-album-' + i, i)
  rows.push({ name: record.name, sourceScroll: original.computed.scrollTop, nativeScroll: n.scroll,
    profile: n.profile, missing, outsideViewport, geometry, geometryMismatches: geometry.filter(value => value.delta.some(d => Math.abs(d) > 1)) })
}
const report = { originalStates: expected.records.length, nativeStates: rows.length,
  lifecycleCompleted: actual.completed === true, keyboard: actual.keyboard, queueCount: actual.queueCount,
  uninstalled: actual.uninstalled, visualReviewRequired: true, rows }
fs.writeFileSync(path.join(native, 'comparison.json'), JSON.stringify(report, null, 2))
const escape = value => value.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('"', '&quot;')
const panels = rows.map(row => `<section><h2>${escape(row.name)}</h2><p>${row.missing.length} missing marks; ${row.geometryMismatches.length} boxes differ by more than 1 px; ${row.outsideViewport.length} audited boxes are outside the source screenshot.</p><img src="pair-${row.name}.png" alt="Electron above, GPUI below"></section>`).join('\n')
fs.writeFileSync(path.join(native, 'comparison.html'), `<!doctype html><meta charset="utf-8"><title>Artist detail comparison</title><style>body{font:15px system-ui;margin:28px;background:#eef0f3;color:#172033}img{width:100%;max-width:1180px}section{margin:32px 0}</style><h1>艺术家详情、身份与独立草稿实机对照</h1><p>${rows.length} / ${expected.records.length} states. Lifecycle completed: ${actual.completed === true}. Electron above; GPUI below. Inspect the rendered pairs before acceptance.</p>${panels}`)
console.log(JSON.stringify({ states: rows.length, lifecycleCompleted: report.lifecycleCompleted,
  differences: rows.filter(row => row.missing.length || row.geometryMismatches.length).map(row => ({ name: row.name, missing: row.missing, boxes: row.geometryMismatches.map(value => value.id) })),
  report: path.join(native, 'comparison.json') }, null, 2))
