'use strict'

// CSS paints the soft shadow *over* the paper spread. Sample the complete
// straight rim and both neighboring bands, independently of glyph coverage.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { PNG } = require('pngjs')
const [root, host] = process.argv.slice(2).map(x => path.resolve(x))
const source = path.join(root, 'vue-empty')
const read = file => JSON.parse(fs.readFileSync(file))
const states = read(path.join(source, 'empty-stations.json')).states
const image = (dir, name) => PNG.sync.read(fs.readFileSync(path.join(dir, name + '.png')))
const report = {}
for (const name of ['empty-light', 'empty-dark']) {
  const native = read(path.join(host, name + '.json'))
  const a = image(source, name), b = image(host, name)
  assert.equal(native.dpi, 1)
  for (const [i, station] of states[name].stations.entries()) {
    const original = station.art[0].rect
    const centers = [[original[0] + original[2] / 2, original[1] + original[3] / 2],
      native.art['station-art-' + (i + 1)].layers[0].center].map(v => v.map(Math.round))
    const bands = {}
    for (const [label, depth] of Object.entries({ inner: [28, 29], paper: [30, 31], outer: [32, 33] })) {
      const edges = []
      for (const axis of [0, 1]) for (const sign of [-1, 1]) {
        let error = 0, count = 0
        for (const radius of depth) for (let t = -12; t <= 12; t++) {
          const r = sign < 0 ? -radius - 1 : radius
          const pixels = [a, b].map((im, j) => {
            const [cx, cy] = centers[j], x = cx + (axis ? t : r), y = cy + (axis ? r : t)
            return im.data.subarray(4 * (y * im.width + x), 4 * (y * im.width + x) + 3)
          })
          for (let ch = 0; ch < 3; ch++) error += Math.abs(pixels[0][ch] - pixels[1][ch])
          count += 3
        }
        edges.push(+(error / count).toFixed(3))
      }
      bands[label] = edges
    }
    report[name + '-' + i] = bands
  }
}
fs.writeFileSync(path.join(host, 'station-rim.json'), JSON.stringify(report, null, 2))
console.log(JSON.stringify(report))
for (const bands of Object.values(report)) {
  assert(bands.paper.every(error => error < 5), 'paper spread covers the soft CSS shadow')
  assert([...bands.inner, ...bands.outer].every(error => error < 6), 'incorrect shadow cutout or extent')
}
