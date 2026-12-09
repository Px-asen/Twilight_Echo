'use strict'
// Full PNG review covers geometry; these unchanged empty pixels check the
// actual background paint for the eight cases that retain the original layout.
const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict')
const { PNG } = require('pngjs')
const [source, native] = process.argv.slice(2, 4).map(p => path.resolve(p))
const cases = JSON.parse(fs.readFileSync(path.join(source, 'container-cases.json')))
const points = [[460, 300], [500, 400], [600, 400], [650, 400], [700, 400], [500, 480], [650, 480]]
const read = file => PNG.sync.read(fs.readFileSync(file))
const pixel = (p, x, y) => [...p.data.subarray((y * p.width + x) * 4, (y * p.width + x) * 4 + 3)]
const records = cases.filter(({ name }) => !['nearest-and-self', 'nested-containers', 'size-height'].includes(name)).map(({ name }) => {
  const a = read(path.join(source, name + '.png')), b = read(path.join(native, name + '.png'))
  assert.equal(a.width, b.width); assert.equal(a.height, b.height)
  const samples = points.map(([x, y]) => {
    const electron = pixel(a, x, y), gpui = pixel(b, x, y)
    return { x, y, electron, gpui, maxDelta: Math.max(...electron.map((v, i) => Math.abs(v - gpui[i]))) }
  })
  return { name, samples, maxDelta: Math.max(...samples.map(s => s.maxDelta)) }
})
fs.writeFileSync(path.join(native, 'container-background-pixel-comparison.json'), JSON.stringify({ points, records }, null, 2))
for (const record of records) console.log(record.name + ': max RGB delta ' + record.maxDelta)
if (records.some(record => record.maxDelta > 2)) process.exitCode = 1
