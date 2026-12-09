'use strict'
// Computed-value comparison accompanies, and never replaces, viewing every PNG.
const fs = require('node:fs'), path = require('node:path')
const output = path.resolve(process.argv[2])
const receipt = JSON.parse(fs.readFileSync(path.join(output, 'receipt.json'), 'utf8'))
const color = value => {
  if (typeof value !== 'string') return null
  value = value.trim()
  if (/^#[0-9a-f]{3,4}$/i.test(value)) value = '#' + [...value.slice(1)].map(c => c + c).join('')
  if (/^#[0-9a-f]{6}([0-9a-f]{2})?$/i.test(value)) {
    const hex = value.slice(1)
    return [0, 2, 4, 6].map((offset, i) => i === 3 ? (hex.length === 8 ? parseInt(hex.slice(offset, offset + 2), 16) / 255 : 1) : parseInt(hex.slice(offset, offset + 2), 16))
  }
  const srgb = value.match(/^color\(srgb\s+([^)]*)\)$/)?.[1].split(/[\s/]+/).filter(Boolean).map(Number)
  if (srgb?.length >= 3 && srgb.every(Number.isFinite)) return [...srgb.slice(0, 3).map(v => v * 255), srgb[3] ?? 1]
  const values = value.match(/^rgba?\((.*)\)$/)?.[1].split(/[\s,/]+/).filter(Boolean).map(Number)
  return values?.length >= 3 && values.every(Number.isFinite) ? [...values.slice(0, 3), values[3] ?? 1] : null
}
const mappings = [
  ['.music-hero', 'music-hero', ['radius', 'border-top-left-radius']],
  ['.music-primary', 'music-primary', ['background', 'background-color'], ['color', 'color'], ['radius', 'border-top-left-radius']],
  ['.music-track', 'music-track', ['background', 'background-color'], ['radius', 'border-top-left-radius']],
  ['.stage-title', 'stage-title', ['color', 'color'], ['font', 'font-size']],
  ['.stage-btn-primary', 'stage-btn.stage-btn-primary', ['background', 'background-color'], ['color', 'color'], ['radius', 'border-top-left-radius']],
  ['.track-tools', 'track-tools', ['background', 'background-color'], ['border', 'border-top-color'], ['radius', 'border-top-left-radius']],
  ['.row-title', 'row-title.metadata-link', ['color', 'color'], ['font', 'font-size']],
  ['.row-cover', 'row-cover', ['radius', 'border-top-left-radius']],
  ['.stage-list-head', 'stage-list-head', ['background', 'background-color'], ['font', 'font-size']]
]
const states = []
for (const record of receipt.records) {
  if (!record.source?.nodes) continue
  const checks = []
  for (const [selector, key, ...properties] of mappings) {
    const source = record.source.nodes[selector]?.[0]
    if (!source) continue
    const native = record.native.styles[key] ?? record.native.styles[`${key}.default-track-cover`]
    for (const [sourceKey, nativeKey] of properties) {
      const expected = source[sourceKey], actual = native?.properties[nativeKey]
      let passed = false, delta = null
      const a = color(expected), b = color(actual)
      if (a && b) {
        delta = Math.max(...a.map((v, i) => Math.abs(v - b[i]) * (i === 3 ? 255 : 1)))
        passed = delta <= 1.1
      } else if (/^-?\d+(\.\d+)?px$/.test(expected ?? '') && /^-?\d+(\.\d+)?px$/.test(actual ?? '')) {
        delta = Math.abs(parseFloat(expected) - parseFloat(actual))
        passed = delta <= 0.1
      } else passed = expected === actual
      checks.push({ selector, property: nativeKey, source: expected, native: actual ?? null, delta, passed })
    }
  }
  states.push({ name: record.name, checks })
}
const result = {
  processCompleted: receipt.completed,
  computedValuesMatch: states.every(s => s.checks.every(c => c.passed)),
  screenshotsRequireIndividualReview: true,
  states,
  scope: 'Checks declared computed colors, sizes and radii. Layout, generated paint, artwork, focus and motion require the paired screenshots and interaction receipts.'
}
fs.writeFileSync(path.join(output, 'computed-comparison.json'), JSON.stringify(result, null, 2))
console.log(JSON.stringify({ processCompleted: result.processCompleted, comparedStates: states.length, failures: states.flatMap(s => s.checks.filter(c => !c.passed).map(c => ({ name: s.name, ...c }))) }, null, 2))
