'use strict'
// Background-only pixels lie above the hero and in the gap below it. Full page
// screenshots remain the visual acceptance; these samples verify paint values.
const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict')
const { PNG } = require('pngjs')
const [reference, native] = process.argv.slice(2, 4).map(p => path.resolve(p))
const receipt = JSON.parse(fs.readFileSync(path.join(reference, 'receipt.json')))
const points = [300, 500, 700, 900, 1100].flatMap(x => [140, 520].map(y => [x, y]))
const read = file => PNG.sync.read(fs.readFileSync(file))
const pixel = (png, x, y) => [...png.data.subarray(4 * (y * png.width + x), 4 * (y * png.width + x) + 3)]
const records = receipt.records.map(({ name }) => {
  const a = read(path.join(reference, `electron-${name}.png`)), b = read(path.join(native, `native-${name}.png`))
  assert.equal(a.width, b.width); assert.equal(a.height, b.height)
  const samples = points.map(([x, y]) => {
    const electron = pixel(a, x, y), gpui = pixel(b, x, y)
    return { x, y, electron, gpui, maxDelta: Math.max(...electron.map((v, i) => Math.abs(v - gpui[i]))) }
  })
  return { name, samples, maxDelta: Math.max(...samples.map(s => s.maxDelta)) }
})
fs.writeFileSync(path.join(native, 'background-pixel-comparison.json'), JSON.stringify({ points, records }, null, 2))
for (const record of records) console.log(record.name + ': max RGB delta ' + record.maxDelta)
if (records.some(r => r.maxDelta > 2)) process.exitCode = 1
