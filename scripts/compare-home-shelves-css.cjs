'use strict'
const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict'), { PNG } = require('pngjs')
const [source, native] = process.argv.slice(2, 4).map(p => path.resolve(p))
const originals = JSON.parse(fs.readFileSync(path.join(source, 'receipt.json'), 'utf8')).records
const actual = JSON.parse(fs.readFileSync(path.join(native, 'receipt.json'), 'utf8'))
const pairs = [], problems = []
if (actual.completed !== true) problems.push('native lifecycle did not complete; visual diagnostics below do not constitute acceptance')
const rgb = value => {
  value = String(value).trim()
  if (value === 'transparent') return [0, 0, 0, 0]
  if (/^#[a-f\d]{3,4}$/i.test(value)) value = '#' + [...value.slice(1)].map(c => c + c).join('')
  if (/^#[a-f\d]{6}([a-f\d]{2})?$/i.test(value)) {
    const n = value.slice(1).match(/../g).map(n => parseInt(n, 16)); return n.length === 3 ? [...n, 255] : n
  }
  const m = value.match(/^(rgba?)\((.+)\)$/) || value.match(/^(color)\(srgb\s+(.+)\)$/)
  if (!m) return null
  const parts = m[2].split(/[ ,/]+/), alpha = parts[3] === undefined ? 1 : parseFloat(parts[3]) / (parts[3].endsWith('%') ? 100 : 1)
  const channels = parts.slice(0, 3).map(n => Math.round(parseFloat(n) * (n.endsWith('%') ? 255 / 100 : m[1] === 'color' ? 255 : 1)))
  return [...channels, Math.round(alpha * 255)]
}
const cssClass = selector => selector === '.chart-bar span' ? '' : selector.replace(/^\./, '').replaceAll('.', '.')
const properties = { color: 'color', background: 'background-color', radius: 'border-top-left-radius', font: 'font-size', weight: 'font-weight', opacity: 'opacity' }
const selected = {
  'normal-priority': ['.fresh-name', '.fresh-format'],
  'recent-author': ['.fresh-name', '.fresh-artist', '.fresh-format', '.fresh-cover', '.block-more'],
  'recent-grid': ['.fresh-name', '.fresh-artist', '.fresh-cover'],
  'recent-hover': ['.fresh-format', '.fresh-play', '.fresh-name'],
  'footprint-author': ['.chart-panel', '.panel-kicker', '.chart-title', '.chart-sub', '.chart-rank.is-podium', '.chart-plays'],
  'rank-hover': ['.chart-row', '.chart-title', '.chart-rank.is-podium'],
  'calendar-author': ['.cal-panel', '.cal-month', '.cal-nav-btn', '.cal-nav-btn:disabled', '.cal-cell.lv-0', '.cal-summary'],
  'calendar-hover': ['.cal-cell.lv-0'],
  'gallery-author': ['.gallery-cover', '.gallery-name', '.gallery-artist', '.gallery-count', '.gallery-play'],
  'dark-calendar': ['.cal-panel', '.cal-month', '.cal-nav-btn:disabled', '.cal-cell.lv-0'],
  'narrow-calendar': ['.cal-panel', '.cal-month', '.cal-summary']
}
function sourceNode(nodes, selector) {
  if (selector === '.cal-nav-btn:disabled') return nodes['.cal-nav-btn']?.find(n => n.disabled)
  if (nodes[selector]?.length) return nodes[selector][0]
  const [base, ...classes] = selector.slice(1).split('.')
  return nodes['.' + base]?.find(n => classes.every(c => n.classes.split(' ').includes(c)))
}

function nativeStyle(record, selector) {
  const ids = {
    '.fresh-name':'home-recent-0-fresh-name','.fresh-artist':'home-recent-0-fresh-artist','.fresh-format':'home-recent-0-fresh-format','.fresh-play':'home-recent-0-fresh-play',
    '.chart-row':'home-rank-0','.chart-title':'home-rank-0-chart-title','.chart-sub':'home-rank-0-chart-sub','.chart-rank.is-podium':'home-rank-0-chart-rank','.chart-plays':'home-rank-0-chart-plays',
    '.cal-nav-btn':'home-month-prev','.cal-nav-btn:disabled':'home-month-next','.cal-cell.lv-0':'home-day-2026-11-01',
    '.gallery-name':'home-gallery-0-gallery-name','.gallery-artist':'home-gallery-0-gallery-artist','.gallery-count':'home-gallery-0-gallery-count','.gallery-play':'home-gallery-0-gallery-play'
  }
  const id=ids[selector]
  if (id) {
    assert(record.windowId, `${record.name}: missing window identity`)
    const value = record.values?.[`home-css-node-${record.windowId}-${id}`]
    if (value) return JSON.parse(value).properties
  }
  return record.styles[cssClass(selector)]?.properties
}

for (const { name, state } of originals) {
  const record = actual.production.find(r => r.name === `production-${name}`)
  assert(record, `missing native production ${name}`)
  assert.deepEqual(record.viewport, state.viewport, `${name} viewport`)
  const sourceImage = PNG.sync.read(fs.readFileSync(path.join(source, `production-${name}.png`)))
  const nativeImage = PNG.sync.read(fs.readFileSync(path.join(native, `production-${name}.png`)))
  assert.equal(sourceImage.width, nativeImage.width); assert.equal(sourceImage.height, nativeImage.height)
  const pair = new PNG({ width: sourceImage.width, height: sourceImage.height * 2 + 8 }); pair.data.fill(255)
  PNG.bitblt(sourceImage, pair, 0, 0, sourceImage.width, sourceImage.height, 0, 0)
  PNG.bitblt(nativeImage, pair, 0, 0, nativeImage.width, nativeImage.height, 0, sourceImage.height + 8)
  fs.writeFileSync(path.join(native, `pair-${name}.png`), PNG.sync.write(pair))
  const geometry = [], styles = []
  const compare = (id, box) => {
    const n = record.marks[id]?.[0]; if (!n || !box) return
    geometry.push({ id, source: box, native: n, delta: n.map((v, i) => v - box[i]) })
  }
  for (const [selector, id] of [['.footprint-grid', 'home-footprint-grid'], ['.chart-panel', 'home-chart-panel'], ['.cal-panel', 'home-calendar-panel']]) compare(id, state.nodes[selector]?.[0]?.rect)
  for (const type of ['fresh', 'gallery']) state.nodes[`.${type}-tile`]?.forEach((row, i) => {
    const id = type === 'fresh' ? 'home-recent' : 'home-gallery'; compare(`${id}-${i}`, row.rect)
    for (const part of ['cover', 'name', 'artist']) compare(`${id}-${i}-${part}`, state.nodes[`.${type}-${part}`]?.[i]?.rect)
  })
  state.nodes['.chart-row']?.forEach((row, i) => compare(`home-rank-${i}`, row.rect))
  for (const selector of selected[name] || []) {
    const s = sourceNode(state.nodes, selector), n = nativeStyle(record,selector)
    if (!s || !n) { problems.push(`${name}: missing style ${selector}`); continue }
    for (const [field, property] of Object.entries(properties)) {
      if (n[property] === undefined) continue
      let equal
      if (field === 'color' || field === 'background') {
        const left = rgb(s[field]), right = rgb(n[property])
        if (!left || !right) { problems.push(`${name}: unparsed ${selector} ${property}: ${s[field]} / ${n[property]}`); continue }
        equal = JSON.stringify(left) === JSON.stringify(right)
      } else equal = Math.abs(parseFloat(s[field]) - parseFloat(n[property])) < 0.05
      styles.push({ selector, property, source: s[field], native: n[property], equal })
      if (!equal) problems.push(`${name}: ${selector} ${property} ${s[field]} != ${n[property]}`)
    }
  }
  pairs.push({ name, geometry, styles, maxGeometry: Math.max(0, ...geometry.flatMap(g => g.delta.map(Math.abs))), inspected: false })
}
fs.writeFileSync(path.join(native, 'comparison.json'), JSON.stringify({ pairs, problems, lifecycle: { saved: actual.savedReadback, applied: actual.applied, reopened: actual.reopened, uninstalled: actual.uninstalled } }, null, 2))
console.log(JSON.stringify({ cases: pairs.map(r => ({ name: r.name, maxGeometry: r.maxGeometry })), problems }, null, 2))
if (problems.length || pairs.some(r => r.maxGeometry > 2)) process.exitCode = 1
