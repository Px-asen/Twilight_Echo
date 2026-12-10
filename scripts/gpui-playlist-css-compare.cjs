'use strict'
const fs = require('node:fs'), path = require('node:path'), { PNG } = require('pngjs')
const [source, native] = process.argv.slice(2, 4).map(value => path.resolve(value))
const original = JSON.parse(fs.readFileSync(path.join(source, 'receipt.json'), 'utf8'))
const actual = JSON.parse(fs.readFileSync(path.join(native, 'receipt.json'), 'utf8'))
const results = [], problems = []
if (!actual.completed) problems.push('Native behavior/lifecycle run did not complete')
const rgb = value => {
  if (value === 'transparent') return [0, 0, 0, 0]
  if (/^#[\da-f]{3,4}$/i.test(value)) value = '#' + [...value.slice(1)].map(char => char + char).join('')
  if (/^#[\da-f]{6}([\da-f]{2})?$/i.test(value)) { const parts = value.slice(1).match(/../g).map(n => parseInt(n, 16)); return parts.length === 3 ? [...parts, 255] : parts }
  const match = String(value).match(/^rgba?\((.+)\)$/)
  if (!match) return null
  const parts = match[1].split(/[ ,/]+/).map(Number); return [...parts.slice(0, 3), Math.round((parts[3] ?? 1) * 255)]
}
const geometryMap = {
  '.application-playlists-page': 'application-playlists-page', '.playlist-content': 'playlist-content',
  '.playlist-library': 'playlist-library', '.library-header': 'playlist-header', '.library-header h1': 'playlist-heading',
  '.library-actions': 'playlist-actions', '.library-toolbar': 'playlist-toolbar', '.library-toolbar label': 'playlist-search-label',
  '.playlist-grid': 'playlist-grid', '.empty-state': 'playlist-empty', '.empty-state strong': 'playlist-empty-heading',
  '.create-overlay': 'shelf-create-overlay', '.create-dialog': 'shelf-create-dialog', '.create-dialog h2': 'shelf-create-title',
  '.create-dialog p': 'shelf-create-error', '.create-dialog footer': 'shelf-create-footer',
  '.song-list': 'manual-song-list', '.table-view': 'manual-table-view', '.song-list-header': 'manual-header',
  '.header-left': 'manual-header-left', '.title-group': 'manual-title-group', '.title-line': 'manual-title-line',
  '.song-list-title': 'manual-title', '.view-stats': 'manual-stats', '.library-play-actions': 'manual-play-actions',
  '.header-right': 'manual-header-right', '.playlist-lifecycle-actions': 'manual-lifecycle',
  '.playlist-export-controls': 'manual-export-controls', '.playlist-export-format': 'manual-export-label-box',
  '.playlist-export-format select': 'manual-export-format', '.playlist-export-format i': 'manual-export-chevron',
  '.track-table-wrapper': 'manual-table-wrapper', '.track-table': 'manual-table',
}
function styleFor(record, id) {
  const value = record.native.cssValues[`playlist-css-node-${record.native.windowId}-${id}`]
  return value && JSON.parse(value).properties
}
for (const sourceRecord of original.records) {
  const { name, state } = sourceRecord
  const record = actual.records.find(record => record.name === name)
  if (!record) { problems.push(name + ': missing native record'); continue }
  const sourceFile = path.join(source, 'production-' + name + '.png'), nativeFile = path.join(native, name + '.png')
  const src = PNG.sync.read(fs.readFileSync(sourceFile)), dst = PNG.sync.read(fs.readFileSync(nativeFile))
  if (src.width !== dst.width || src.height !== dst.height) { problems.push(name + ': actual raster viewport differs'); continue }
  const pair = new PNG({ width: src.width, height: src.height * 2 + 8 }); pair.data.fill(255)
  PNG.bitblt(src, pair, 0, 0, src.width, src.height, 0, 0)
  PNG.bitblt(dst, pair, 0, 0, dst.width, dst.height, 0, src.height + 8)
  const pairFile = path.join(native, 'pair-' + name + '.png'); fs.writeFileSync(pairFile, PNG.sync.write(pair))
  const geometry = [], styles = []
  function check(selector, id, sourceNode) {
    const node = sourceNode ?? state.nodes[selector]?.[0]
    if (!node) return
    const rect = record.native.marks[id]?.[0]
    if (rect) {
      const delta = rect.map((n, i) => n - node.rect[i]); geometry.push({ selector, id, source: node.rect, native: rect, delta })
      if (delta.some(n => Math.abs(n) > 1.5)) problems.push(name + ': geometry ' + selector + ' ' + delta.map(n => n.toFixed(2)).join('/'))
    } else problems.push(name + ': missing geometry ' + selector + ' (' + id + ')')
    const css = styleFor(record, id)
    if (!css) return
    for (const [field, property] of [['font', 'font-size'], ['color', 'color'], ['background', 'background-color'], ['radius', 'border-top-left-radius'], ['weight', 'font-weight']]) {
      if (css[property] === undefined) continue
      const left = field === 'color' || field === 'background' ? rgb(node[field]) : parseFloat(node[field])
      const right = field === 'color' || field === 'background' ? rgb(css[property]) : parseFloat(css[property])
      if (left === null || right === null || Number.isNaN(left) || Number.isNaN(right)) continue
      const matches = Array.isArray(left) ? left.every((value, i) => value === right[i]) : Math.abs(left - right) < .1
      styles.push({ selector, property, source: node[field], native: css[property], matches })
      if (!matches) problems.push(name + ': style ' + selector + ' ' + property + ': ' + node[field] + ' / ' + css[property])
    }
  }
  for (const [selector, id] of Object.entries(geometryMap)) check(selector, id)
  for (const [index, title] of (state.nodes['.card-copy strong'] ?? []).entries()) {
    const playlist = record.native.playlists.find(playlist => playlist.title === title.text)
    if (!playlist) { problems.push(name + ': missing stored playlist ' + title.text); continue }
    for (const [selector, prefix] of [['.playlist-card', 'pl-surface-'], ['.card-open', 'pl-card-'], ['.card-cover', 'shelf-art-'], ['.card-copy', 'pl-copy-'], ['.card-copy strong', 'pl-title-'], ['.card-copy small', 'pl-summary-'], ['.card-kind', 'pl-kind-'], ['.card-actions', 'pl-actions-']]) {
      check(selector, prefix + playlist.id, state.nodes[selector]?.[index])
    }
  }
  for (const [index, id] of ['manual-lifecycle-identity', 'manual-lifecycle-files', 'manual-lifecycle-repair'].entries()) check('.playlist-action-group', id, state.nodes['.playlist-action-group']?.[index])
  for (const [index, node] of (state.nodes['.track-row'] ?? []).entries()) check('.track-row', 'library-row-' + index, node)
  results.push({ name, pair: path.basename(pairFile), geometry, styles })
}
const report = { completed: actual.completed === true && problems.length === 0, actualRunCompleted: actual.completed, cases: results.length, problems, results }
fs.writeFileSync(path.join(native, 'comparison.json'), JSON.stringify(report, null, 2))
const escape = value => String(value).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('"', '&quot;')
fs.writeFileSync(path.join(native, 'gallery.html'), `<!doctype html><meta charset="utf-8"><title>Playlist parity</title><style>body{background:#15171b;color:#eee;font:16px system-ui;margin:24px}h1{font-size:24px}section{margin:30px 0}img{display:block;max-width:100%;height:auto}p{color:#bbb}</style><h1>Playlist · Electron / GPUI</h1><p>Each pair: original above, native below. ${escape(problems.length)} discrepancies.</p>` + results.map(result => `<section><h2>${escape(result.name)}</h2><img src="${escape(result.pair)}"></section>`).join(''))
console.log(JSON.stringify({ actualRunCompleted: actual.completed, cases: results.length, problems: problems.length, output: path.join(native, 'comparison.json') }))
if (problems.length) process.exitCode = 1
