'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict'),
  { PNG } = require('pngjs')
const [before, after] = process.argv.slice(2).map((d) => path.resolve(d))
const read = (d) => JSON.parse(fs.readFileSync(path.join(d, 'interlude.json')))
const a = read(before),
  b = read(after),
  districts = []
function rangeInk(dir, f, p, scale) {
  const png = PNG.sync.read(fs.readFileSync(path.join(dir, f + '.png')))
  const cx = (p.x + p.size / 2) * scale,
    cy = (p.y + p.size / 2) * scale
  const at = (x, y) => png.data[4 * (Math.round(y) * png.width + Math.round(x))]
  const bg = (at(cx, cy - 7 * scale) + at(cx, cy + 7 * scale)) / 2,
    ink = at(cx, cy)
  const opaque = png.data[4 * (Math.round(cy) * png.width + Math.round(cx)) + 3] === 255
  return { ink, bg, contrast: ink - bg, opaque, paintedAlpha: (ink - bg) / (255 - bg) }
}
for (const r of a.samples) {
  const n = b.samples.find((v) => v.name === r.name),
    dots = n?.dots
  assert.equal(dots?.length, 3, r.name)
  for (let i = 0; i < 3; i++) {
    const x = r.dots[i],
      y = dots[i]
    assert(Math.abs(x.alpha - y.alpha) < 0.0012, r.name + ' opacity')
    assert(Math.abs(x.size - y.size) < 0.055, r.name + ' size')
    const sep = (arr) => arr[2].x + arr[2].size / 2 - arr[0].x - arr[0].size / 2
    assert(Math.abs(sep(r.dots) - sep(dots)) < 0.14, 'horizontal spacing')
    const sourcePixel = rangeInk(before, r.name, x, 1),
      nativePixel = rangeInk(after, r.name, y, n.dpi)
    // A resized offscreen Electron framebuffer can retain a translucent backdrop.
    // There a straight-RGB reading alone does not establish source-over alpha.
    if (sourcePixel.opaque && nativePixel.opaque) {
      assert(
        Math.abs(sourcePixel.paintedAlpha - x.alpha) < 0.065,
        r.name + ' Electron painted alpha'
      )
      assert(Math.abs(nativePixel.paintedAlpha - y.alpha) < 0.065, r.name + ' GPUI painted alpha')
    }
    districts.push({
      name: r.name,
      i,
      delta: [y.x - x.x, y.y - x.y],
      sizeError: y.size - x.size,
      opacityError: y.alpha - x.alpha,
      sourcePixel,
      nativePixel
    })
  }
}
assert.equal(b.clockBefore, a.initial)
assert.equal(b.cancelRetained, true)
assert.equal(a.keyboardSeek, 24)
assert.equal(b.keySeek, a.keyboardSeek)
assert.equal(a.clickedSeek, 48)
assert.equal(b.clickedSeek, 48)
assert.equal(b.singing.dots, null)
assert(Math.abs(a.between.position - 30) < 0.3, 'source scrub reached second gap')
assert.equal(
  b.samples.find((s) => s.name === 'between').dots?.length ?? 0,
  a.between.dots,
  'second gap matches the original scrub behavior'
)
assert.equal(a.focused.focusVisible, true)
assert.equal(b.singing.firstStyle.focusVisible, true)
assert.equal(b.singing.firstStyle.outline.width, parseFloat(a.focused.outlineWidth))
assert.equal(b.singing.firstStyle.outline.offset, parseFloat(a.focused.outlineOffset))
fs.writeFileSync(
  path.join(after, 'comparison.json'),
  JSON.stringify(
    {
      dots: districts,
      sourceKeyboardSeek: a.keyboardSeek,
      sourceScrub: a.between,
      sourceFocus: a.focused,
      nativeFocus: b.singing.firstStyle.outline
    },
    null,
    2
  )
)
console.log(
  'Compared ' + districts.length + ' painted positions and native callback/transport outcomes'
)
