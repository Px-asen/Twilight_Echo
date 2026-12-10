'use strict'
const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict')
const [source, native] = process.argv.slice(2, 4).map(value => path.resolve(value))
const original = JSON.parse(fs.readFileSync(path.join(source, 'receipt.json'), 'utf8'))
const actual = JSON.parse(fs.readFileSync(path.join(native, 'receipt.json'), 'utf8'))
assert(original.completed && actual.completed, 'both runs must finish before comparison')
assert.equal(original.records.length, 35)
assert.equal(actual.records.length, 35)
const rows = []
const delta = (a, b) => a === undefined || b === undefined ? null : Math.round((b - a) * 1000) / 1000
const sameRgba = (browser, native) => {
  const channels = browser?.match(/^rgba?\((\d+), (\d+), (\d+)(?:, ([\d.]+))?\)$/)
  if (!channels) return false
  const expected = '#' + [Number(channels[1]), Number(channels[2]), Number(channels[3]), Math.round(255 * Number(channels[4] ?? 1))]
    .map(value => value.toString(16).padStart(2, '0')).join('')
  const hex = native?.toLowerCase()
  return hex === expected || (expected.endsWith('ff') && hex === expected.slice(0, -2)) || native === browser
}
for (const expected of original.records) {
  const record = actual.records.find(record => record.name === expected.name)
  assert(record, 'missing native state ' + expected.name)
  const n = record.native, nodes = expected.computed.nodes
  const selector = expected.kind === 'albums' ? '.local-album-card' : expected.kind === 'artists' ? '.artist-card' : '.folder-card'
  const sourceCard = nodes[selector][0], nativeCard = n.marks['collection-card-0']?.[0]
  const sourceHeader = nodes['.song-list-header'][0], nativeHeader = n.marks['collection-header']?.[0]
  const grid = nodes['.card-grid'][0]
  const columns = grid?.columns.trim().split(/\s+/).length
  const geometry = n.geometry
  const nativeKeys = Object.keys(n.marks).filter(key => /^collection-card-\d+$/.test(key))
  assert(nativeKeys.length < 100, expected.name + ': unbounded native card tree')
  if (expected.name.endsWith('-empty')) assert.equal(nativeKeys.length, 0, expected.name + ': empty result retained cards')
  else assert(nativeKeys.length > 0, expected.name + ': populated result has no cards')
  for (const dir of [source, native]) assert(fs.statSync(path.join(dir, expected.name + '.png')).size > 1000, 'missing rendered screenshot')
  const cardWidth = sourceCard && Number.parseFloat(sourceCard.width)
  const cardHeight = sourceCard && Number.parseFloat(sourceCard.height)
  const issues = []
  if (grid && geometry?.columns !== columns) issues.push('column count')
  if (grid && Math.abs(delta(cardWidth, geometry?.cardWidth)) > 1) issues.push('card width')
  if (grid && Math.abs(delta(cardHeight, geometry?.cardHeight)) > 1) issues.push('card height')
  if (nativeHeader && Math.abs(delta(sourceHeader.rect[3], nativeHeader[3])) > 1) issues.push('header height')
  if (expected.name.endsWith('letter-m')) {
    assert(n.scroll > 500, 'native A-Z did not scroll')
    assert(nativeKeys.includes('collection-card-192'), 'native M target is absent')
  }
  let focusOutline
  if (expected.name.endsWith('-focus')) {
    assert(sourceCard.focus, expected.name + ': original did not focus the first card')
    const expectedOutline = sourceCard.outline.match(/^(rgba?\(.+\)) (\S+) (\S+)$/)
    assert(expectedOutline, expected.name + ': source outline is absent')
    const nativeFocus = Object.entries(n.marks).find(([key, boxes]) =>
      key.startsWith('collection-focused:') && JSON.stringify(boxes[0]) === JSON.stringify(nativeCard))
    assert(nativeFocus, expected.name + ': native did not focus the first card')
    const id = nativeFocus[0].slice('collection-focused:'.length)
    const kind = expected.kind[0].toUpperCase() + expected.kind.slice(1)
    const style = n.controlStyles[`collection-style:collection-card-${kind}-${id}`]
    const measured = style && JSON.parse(style).properties
    focusOutline = {
      source: { color: expectedOutline[1], style: expectedOutline[2], width: expectedOutline[3], offset: sourceCard.outlineOffset },
      native: { color: measured?.['outline-color'], style: measured?.['outline-style'], width: measured?.['outline-width'], offset: measured?.['outline-offset'] },
      match: measured?.['outline-style'] === expectedOutline[2] && measured?.['outline-width'] === expectedOutline[3] &&
        measured?.['outline-offset'] === sourceCard.outlineOffset && sameRgba(expectedOutline[1], measured?.['outline-color'])
    }
  }
  let darkPlaceholder
  if (expected.name === 'folders-dark') {
    const left = nodes['.playlist-cover-placeholder'][0]
    const right = n.styles['playlist-cover-placeholder']?.properties
    assert.equal(left.image, 'none', 'dark original fixture must show a flat folder placeholder')
    darkPlaceholder = {
      source: { background: left.background, image: left.image },
      native: { background: right?.['background-color'], image: right?.['background-image'] },
      match: right?.['background-image'] === 'none' && sameRgba(left.background, right?.['background-color'])
    }
  }
  rows.push({
    name: expected.name, issues, viewport: n.viewport, sourceColumns: columns, nativeColumns: geometry?.columns,
    sourceCard: sourceCard?.rect, nativeCard, sourceHeader: sourceHeader.rect, nativeHeader,
    cardWidthDelta: delta(cardWidth, geometry?.cardWidth), cardHeightDelta: delta(cardHeight, geometry?.cardHeight),
    headerHeightDelta: delta(sourceHeader.rect[3], nativeHeader?.[3]),
    sourceScroll: expected.computed.scrollTop, nativeScroll: n.scroll, renderedCards: nativeKeys.length, darkPlaceholder, focusOutline
  })
}
const report = { states: rows.length, behaviorChecksPassed: true, geometryMismatches: rows.filter(r => r.issues.length),
  styleMismatches: rows.flatMap(row => ['darkPlaceholder', 'focusOutline']
    .filter(key => row[key]?.match === false).map(key => ({ name: row.name, [key]: row[key] }))),
  rows, visualReviewRequired: true }
fs.writeFileSync(path.join(native, 'comparison.json'), JSON.stringify(report, null, 2))
const escape = value => value.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('"', '&quot;')
const fileUrl = file => 'file:///' + file.replaceAll('\\', '/').split('/').map((part, i) => i === 0 ? part : encodeURIComponent(part)).join('/')
const panels = rows.map(row => `<section><h2>${row.name}</h2><p>${row.issues.length ? escape(row.issues.join(', ')) : 'Geometry within 1 px; inspect the paired render.'}${row.darkPlaceholder?.match === false ? ' Dark folder placeholder paint differs.' : ''}</p><div class="pair"><figure><img src="${fileUrl(path.join(source, row.name + '.png'))}"><figcaption>Electron original</figcaption></figure><figure><img src="${fileUrl(path.join(native, row.name + '.png'))}"><figcaption>GPUI production</figcaption></figure></div></section>`).join('\n')
fs.writeFileSync(path.join(native, 'comparison.html'), `<!doctype html><meta charset="utf-8"><title>Collection CSS comparison</title><style>body{font:15px system-ui;margin:28px;background:#eef0f3;color:#172033}.pair{display:grid;grid-template-columns:1fr 1fr;gap:16px}figure{margin:0}img{width:100%}section{margin-bottom:32px}figcaption{padding:8px 0}</style><h1>专辑、艺人、文件夹 CSS 实机对照</h1><p>35 states. Actual card geometry, A–Z navigation, empty results and rendered images. Visual review remains required.</p>${panels}`)
console.log(JSON.stringify({ states: rows.length, geometryMismatches: report.geometryMismatches.map(r => ({ name: r.name, issues: r.issues })), styleMismatches: report.styleMismatches, report: path.join(native, 'comparison.json') }, null, 2))
if (report.geometryMismatches.length || report.styleMismatches.length) process.exitCode = 1
