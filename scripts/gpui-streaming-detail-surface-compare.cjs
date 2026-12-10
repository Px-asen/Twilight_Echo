'use strict'
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { PNG } = require('pngjs')

const [electron, gpui] = process.argv.slice(2).map(dir => path.resolve(dir))
const read = file => JSON.parse(fs.readFileSync(file, 'utf8'))
const png = file => PNG.sync.read(fs.readFileSync(file))
const pixel = (image, [x, y, width, height]) => {
  const samples = []
  // Between the leading metadata and the trailing album/duration columns.
  const cx = Math.round(x + 0.45 * width)
  // The first row is partly behind the floating player on the two narrowest
  // windows. Read the upper interior, before the player's compositing plane.
  const cy = Math.round(y + 0.15 * height)
  for (let dy = -2; dy <= 2; dy++) {
    for (let dx = -2; dx <= 2; dx++) {
      const [px, py] = [cx + dx, cy + dy]
      assert(px >= 0 && px < image.width && py >= 0 && py < image.height)
      const offset = 4 * (py * image.width + px)
      samples.push([...image.data.subarray(offset, offset + 3)])
    }
  }
  return [0, 1, 2].map(channel => samples.map(rgb => rgb[channel]).sort((a, b) => a - b)[12])
}
const coverError = (reference, [rx, ry, rw, rh], candidate, [cx, cy, cw, ch]) => {
  const [w, h] = [Math.min(rw, cw), Math.min(rh, ch)]
  // The shared jacket's lower field contains the thin lines that alias under
  // direct bilinear shrink. Keep clear of the rounded corners and the ring.
  const inset = 12
  const start = Math.floor(h * 0.6)
  let total = 0
  let channels = 0
  for (let y = start; y < h - inset; y++) {
    for (let x = inset; x < w - inset; x++) {
      const a = 4 * ((ry + y) * reference.width + rx + x)
      const b = 4 * ((cy + y) * candidate.width + cx + x)
      for (let ch = 0; ch < 3; ch++) {
        total += Math.abs(reference.data[a + ch] - candidate.data[b + ch])
        channels++
      }
    }
  }
  assert(channels > 0 && Number.isFinite(total), 'Empty or invalid cover sample')
  const meanRgbError = +(total / channels).toFixed(3)
  return { meanRgbError, samples: channels / 3, pass: meanRgbError <= 2 }
}
const states = []
for (const viewport of [1180, 920, 760, 640, 560, '1180-dark']) {
  const name = 'visual-detail-' + viewport
  const { source, marks } = read(path.join(gpui, name + '-receipt.json'))
  const geometry = [
    ['.stage-hero', 'streaming-box-stage-hero'],
    ['.stage-cover', 'streaming-box-stage-cover'],
    ['.stage-copy', 'streaming-box-stage-copy'],
    ['.track-tools', 'streaming-box-track-tools'],
    ['.stage-list-head', 'streaming-box-stage-list-head'],
    ['.stage-row', 'stream-row-0']
  ].map(([selector, key]) => {
    const a = source.nodes[selector]?.[0]?.rect
    const b = marks[key]?.[0]
    assert(a && b, name + ': missing geometry ' + selector)
    const delta = a.map((value, axis) => +(b[axis] - value).toFixed(3))
    return { selector, electron: a, gpui: b, delta, pass: delta.every(value => Math.abs(value) <= 2) }
  })
  const row = geometry.at(-1)
  // A virtual row can keep the correct height even when its cells stack and clip.
  const title = marks['stream-row-title-0']?.[0]
  const play = marks['stream-recording-button-0']?.[0]
  assert(title && play, name + ': missing first track controls')
  assert(title[0] >= play[0] + play[2], name + ': title must follow the index column')
  for (const cell of [play, title]) {
    assert(cell[1] >= row.gpui[1] && cell[1] + cell[3] <= row.gpui[1] + row.gpui[3] + 1,
      name + ': first track control falls outside its row')
  }
  const reference = png(path.join(electron, name + '.png'))
  const candidate = png(path.join(gpui, name + '.png'))
  const expected = pixel(reference, row.electron)
  const actual = pixel(candidate, row.gpui)
  const rowSurface = { electron: expected, gpui: actual, pass: actual.every((v, i) => Math.abs(v - expected[i]) <= 2) }
  const cover = geometry.find(item => item.selector === '.stage-cover')
  const jacketLines = coverError(reference, cover.electron.map(Math.round), candidate, cover.gpui.map(Math.round))
  states.push({ name, geometry, rowSurface, jacketLines })
}
const failures = states.flatMap(state => [
  ...state.geometry.filter(result => !result.pass),
  ...(state.rowSurface.pass ? [] : [state.rowSurface]),
  ...(state.jacketLines.pass ? [] : [state.jacketLines])
].map(result => ({ name: state.name, ...result })))
fs.writeFileSync(path.join(gpui, 'detail-surface-comparison.json'), JSON.stringify({ states, failures }, null, 2))
console.log(JSON.stringify({ states: states.length, failures }, null, 2))
if (failures.length) process.exitCode = 1
