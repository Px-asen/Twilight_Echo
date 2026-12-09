'use strict'
const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict'), { PNG } = require('pngjs')
const [source, native] = process.argv.slice(2, 4).map(p => path.resolve(p))
const { records: originals } = JSON.parse(fs.readFileSync(path.join(source, 'receipt.json'), 'utf8'))
const actual = JSON.parse(fs.readFileSync(path.join(native, 'receipt.json'), 'utf8'))
const problems = [], pairs = []
if (actual.completed !== true) problems.push('native Archive trial and install lifecycle did not complete; visual diagnostics do not constitute acceptance')
if (!actual.install?.registry?.cssReadback || !actual.reopened?.registry?.cssReadback) problems.push('installed and reopened package readbacks are missing')
const rgba = value => {
  value = String(value).trim()
  if (value === 'transparent') return [0, 0, 0, 0]
  if (/^#[a-f\d]{3,4}$/i.test(value)) value = '#' + [...value.slice(1)].map(c => c + c).join('')
  if (/^#[a-f\d]{6}([a-f\d]{2})?$/i.test(value)) {
    const channels = value.slice(1).match(/../g).map(n => parseInt(n, 16))
    return channels.length === 3 ? [...channels, 255] : channels
  }
  const match = value.match(/^(rgba?)\((.+)\)$/) || value.match(/^(color)\(srgb\s+(.+)\)$/)
  if (!match) return null
  const parts = match[2].split(/[ ,/]+/)
  const alpha = parts[3] === undefined ? 1 : parseFloat(parts[3]) / (parts[3].endsWith('%') ? 100 : 1)
  return [...parts.slice(0, 3).map(n => Math.round(parseFloat(n) * (n.endsWith('%') ? 2.55 : match[1] === 'color' ? 255 : 1))), Math.round(alpha * 255)]
}
const selected = {
  baseline: ['.archive-masthead h1', '.archive-eyebrow', '.archive-record strong'],
  'normal-priority': ['.archive-masthead h1', '.archive-record strong'],
  masthead: ['.archive-masthead h1', '.archive-title-dot', '.archive-eyebrow', '.archive-shuffle'],
  stats: ['.archive-stats>button', '.archive-stats strong', '.archive-stats small'],
  rotation: ['.archive-rotation', '.archive-record strong', '.archive-record small', '.archive-record-format'],
  'record-hover': ['.archive-record strong', '.archive-record-play', '.archive-record-format'],
  'tabs-disabled': ['.archive-tabs button:selected', '.archive-paging button:disabled', '.archive-page-count'],
  artwork: ['.archive-artwork', '.archive-artwork-letter', '.archive-artwork-label', '.archive-artwork-grooves'],
  discover: ['.archive-resume', '.archive-resume-copy h3', '.archive-album strong', '.archive-album small'],
  'dark-artwork': ['.archive-rotation', '.archive-artwork-label'],
  narrow: ['.archive-rotation', '.archive-record strong', '.archive-page-count'],
  restored: ['.archive-masthead h1', '.archive-eyebrow', '.archive-record strong']
}
const styleFields = { color: 'color', background: 'background-color', radius: 'border-top-left-radius', font: 'font-size', weight: 'font-weight', opacity: 'opacity', display: 'display' }
selected['discover-narrow'] = selected.discover
function sourceNode(nodes, selector) {
  if (selector.endsWith(':selected')) return nodes[selector.replace(':selected', '')]?.find(n => n.selected === 'true')
  if (selector.endsWith(':disabled')) return nodes[selector.replace(':disabled', '')]?.find(n => n.disabled)
  return nodes[selector]?.[0]
}
function controls(record, prefix) {
  return Object.entries(record.marks).filter(([key, boxes]) => key.startsWith(prefix) && boxes[0]?.[2] > 0)
    .sort((a, b) => a[1][0][1] - b[1][0][1] || a[1][0][0] - b[1][0][0])
}
function properties(record, selector, expected) {
  const firstRecord = controls(record, 'arc-record-')[0]?.[0].slice('arc-record-'.length)
  const firstAlbum = controls(record, 'arc-album-')[0]?.[0].slice('arc-album-'.length)
  const ids = {
    '.archive-masthead h1': 'archive-h1-', '.archive-title-dot': 'archive-span-archive-title-dot',
    '.archive-shuffle': 'arc-roam-btn',
    '.archive-stats>button': 'arc-stat-artists', '.archive-stats strong': 'arc-stat-artists-value', '.archive-stats small': 'arc-stat-artists-label',
    '.archive-record strong': `arc-title-${firstRecord}`, '.archive-record small': `arc-artist-${firstRecord}`,
    '.archive-record-format': `arc-format-${firstRecord}`, '.archive-record-play': `arc-play-${firstRecord}`,
    '.archive-artwork': `arc-artwork-record-${firstRecord}`,
    '.archive-artwork-grooves': `arc-artwork-grooves-record-${firstRecord}`,
    '.archive-artwork-letter': `arc-artwork-letter-record-${firstRecord}`,
    '.archive-artwork-label': `arc-artwork-label-record-${firstRecord}`,
    '.archive-album strong': `arc-title-album-${firstAlbum}`, '.archive-album small': `arc-sub-album-${firstAlbum}`,
    '.archive-resume-copy h3': 'arc-resume-title', '.archive-paging button:disabled': 'arc-page-prev',
    '.archive-tabs button:selected': expected.id.replace('archive-tab-', 'arc-tab-')
  }
  const key = ids[selector]
  if (key) {
    const value = record.values?.[`archive-css-node-${record.windowId}-${key}`]
    return value ? JSON.parse(value).properties : null
  }
  return record.styles[selector.slice(1)]?.properties
}
const geometryNodes = [
  ['.archive-home', 'archive-main-archive-home.dashboard-wrapper'], ['.archive-page', 'archive-div-archive-page'],
  ['.archive-masthead', 'archive-header-archive-masthead'], ['.archive-masthead h1', 'archive-h1-'],
  ['.archive-eyebrow', 'archive-p-archive-eyebrow'], ['.archive-stats', 'arc-stats'],
  ['.archive-rotation', 'archive-section-archive-rotation'], ['.archive-rotation-head', 'archive-div-archive-rotation-head'],
  ['.archive-tabs', 'archive-div-archive-tabs'], ['.archive-paging', 'archive-div-archive-paging'],
  ['.archive-activity-panel', 'archive-div-archive-activity-panel'], ['.archive-rotation-footer', 'archive-footer-archive-rotation-footer'],
  ['.archive-discover', 'archive-div-archive-discover'], ['.archive-resume', 'archive-div-archive-resume'],
  ['.archive-colophon', 'archive-footer-archive-colophon']
]
for (const { name, state } of originals) {
  const caseRecord = actual.records.find(r => r.name === name)
  const record = caseRecord?.production
  assert(record, `missing native Archive case ${name}`)
  assert.deepEqual(record.viewport, state.viewport, `${name}: viewport`)
  if (caseRecord.uiTrial) {
    assert.equal(record.barMode, 'standard', `${name}: production bar does not match source standard/user setting`)
    assert.equal(caseRecord.uiTrial.trial, true, `${name}: UI trial was not active`)
    assert.equal(caseRecord.uiTrial.globalWorkshop, false, `${name}: UI trial leaked to the global theme`)
    assert.equal(caseRecord.uiTrial.selection.id, 'builtin:aurora-reference', `${name}: UI trial changed selection`)
    assert.equal(typeof caseRecord.uiTrial.windowWorkshop, 'string', `${name}: UI trial project is absent`)
    assert.equal(record.trial, false, `${name}: production capture retained editor trial state`)
    assert.equal(record.windowWorkshop, caseRecord.uiTrial.windowWorkshop, `${name}: production and UI trial projects differ`)
    assert.equal(caseRecord.trialRestored, true, `${name}: trial did not restore confirmed theme`)
  } else {
    assert.equal(record.trial, true, `${name}: legacy trial is inactive`)
    problems.push(`${name}: legacy combined editor/full-preview capture; UI trial and scoped production evidence are not separated`)
  }
  assert.equal(record.selection.id, 'builtin:aurora-reference', `${name}: production changed selection`)
  assert.equal(record.globalWorkshop, false, `${name}: trial leaked to the global theme`)
  const geometry = [], styles = []
  const compareBox = (selector, id, sourceBox, nativeBox) => {
    if (!sourceBox || !nativeBox) { problems.push(`${name}: missing geometry ${selector} / ${id}`); return }
    geometry.push({ selector, id, source: sourceBox, native: nativeBox, delta: nativeBox.map((n, i) => n - sourceBox[i]) })
  }
  for (const [selector, id] of geometryNodes) compareBox(selector, id, sourceNode(state.nodes, selector)?.rect, record.marks[id]?.[0])
  for (const [selector, prefix] of [['.archive-record', 'arc-record-'], ['.archive-album', 'arc-album-']]) {
    const nodes = state.nodes[selector], nativeNodes = controls(record, prefix)
    if (nodes.length !== nativeNodes.length) problems.push(`${name}: ${selector} count ${nodes.length} != ${nativeNodes.length}`)
    nodes.forEach((node, index) => compareBox(selector, nativeNodes[index]?.[0], node.rect, nativeNodes[index]?.[1][0]))
  }
  const firstRecord = controls(record, 'arc-record-')[0]?.[0].slice('arc-record-'.length)
  if (firstRecord) {
    // Compare the fitted letter box as well as the jacket. A full-width
    // stretch can appear centered by its box while the glyph paints at x=0.
    const selector = '.archive-artwork-letter'
    const id = `arc-artwork-letter-record-${firstRecord}`
    compareBox(selector, id, sourceNode(state.nodes, selector)?.rect, record.marks[id]?.[0])
  }
  for (const selector of selected[name]) {
    const expected = sourceNode(state.nodes, selector), measured = expected && properties(record, selector, expected)
    if (!expected || !measured) { problems.push(`${name}: missing exact style ${selector}`); continue }
    for (const [field, property] of Object.entries(styleFields)) {
      if (measured[property] === undefined) continue
      let equal
      if (field === 'color' || field === 'background') {
        const left = rgba(expected[field]), right = rgba(measured[property])
        if (!left || !right) { problems.push(`${name}: unparsed ${selector} ${property}: ${expected[field]} / ${measured[property]}`); continue }
        equal = JSON.stringify(left) === JSON.stringify(right)
      } else if (field === 'display') {
        // Chromium exposes a legacy clamp's *used* display type. The native
        // declaration and actual text rows are compared independently.
        equal = expected[field] === measured[property] || (expected[field] === 'flow-root' &&
          measured[property] === '-webkit-box' && Number(measured['-webkit-line-clamp']) === expected.lineClamp)
      }
      else equal = Math.abs(parseFloat(expected[field]) - parseFloat(measured[property])) < 0.05
      styles.push({ selector, property, source: expected[field], native: measured[property], equal })
      if (!equal) problems.push(`${name}: ${selector} ${property} ${expected[field]} != ${measured[property]}`)
    }
  }
  const textLayout = []
  const heading = sourceNode(state.nodes, '.archive-masthead h1')
  const headingLines = record.textLayout?.['archive-masthead-title-layout']?.lines ?? []
  const continuousHeading = headingLines.length === 1 && headingLines[0].text === heading.text
  textLayout.push({ selector: '.archive-masthead h1', title: heading.text, native: headingLines, equal: continuousHeading })
  if (!continuousHeading) problems.push(`${name}: the masthead did not shape the title and period as one line`)
  for (const [selector, layoutKey, mark] of [
    ['.archive-resume-copy h3', () => 'archive-resume-title-layout', () => 'arc-resume-title'],
    ['.archive-album strong', id => `archive-album-title-${id}-layout`, id => `arc-title-album-${id}`]
  ]) {
    for (const [index, node] of (state.nodes[selector] ?? []).entries()) {
      // This assertion applies to the long-title fixture, not short titles
      // that happen to carry a clamp without exercising it.
      if (!(node.wrappedLines?.total > node.lineClamp)) continue
      const id = selector.startsWith('.archive-album') ? controls(record, 'arc-album-')[index]?.[0].slice('arc-album-'.length) : ''
      const box = record.marks[mark(id)]?.[0]
      const layout = record.textLayout?.[layoutKey(id)]
      const lines = layout?.lines.map(line => line.text)
      const prefix = lines?.join(' ').replace(/…$/, '').trimEnd()
      const equal = lines?.length === node.wrappedLines.visible &&
        lines.at(-1)?.endsWith('…') && Boolean(prefix) && node.text.startsWith(prefix) &&
        Math.abs((box?.[3] ?? 0) - node.rect[3]) < 1
      textLayout.push({ selector, title: node.text, source: node.wrappedLines, native: lines, equal })
      if (!equal) problems.push(`${name}: ${selector} did not render ${node.wrappedLines.visible} clipped title lines: ${JSON.stringify({lines,box})}`)
    }
  }
  const sourceImage = PNG.sync.read(fs.readFileSync(path.join(source, `production-${name}.png`)))
  const nativeImage = PNG.sync.read(fs.readFileSync(path.join(native, `production-${name}.png`)))
  assert.equal(sourceImage.width, nativeImage.width); assert.equal(sourceImage.height, nativeImage.height)
  const pair = new PNG({ width: sourceImage.width, height: sourceImage.height * 2 + 8 }); pair.data.fill(255)
  PNG.bitblt(sourceImage, pair, 0, 0, sourceImage.width, sourceImage.height, 0, 0)
  PNG.bitblt(nativeImage, pair, 0, 0, nativeImage.width, nativeImage.height, 0, sourceImage.height + 8)
  fs.writeFileSync(path.join(native, `pair-${name}.png`), PNG.sync.write(pair))
  pairs.push({ name, geometry, styles, textLayout, maxGeometry: Math.max(0, ...geometry.flatMap(g => g.delta.map(Math.abs))), inspected: false })
}
fs.writeFileSync(path.join(native, 'comparison.json'), JSON.stringify({ pairs, problems, install: actual.install, reopened: actual.reopened }, null, 2))
console.log(JSON.stringify({ cases: pairs.map(p => ({ name: p.name, maxGeometry: p.maxGeometry })), problems }, null, 2))
if (problems.length || pairs.some(p => p.maxGeometry > 2)) process.exitCode = 1
