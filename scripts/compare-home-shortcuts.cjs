'use strict'
const fs = require('node:fs'), path = require('node:path'), {PNG} = require('pngjs')
const [source, native] = process.argv.slice(2, 4).map(p => path.resolve(p))
const originals = JSON.parse(fs.readFileSync(path.join(source, 'receipt.json'))).records
const actuals = JSON.parse(fs.readFileSync(path.join(native, 'receipt.json'))).records
const pixel = (p, x, y) => [...p.data.subarray((Math.round(y) * p.width + Math.round(x)) * 4, (Math.round(y) * p.width + Math.round(x)) * 4 + 3)]
const records = []
for (const {name, state} of originals.filter(r => r.state)) {
  const actual = actuals.find(r => r.name === name)
  if (!actual) throw Error('Missing native state ' + name)
  const a = PNG.sync.read(fs.readFileSync(path.join(source, `electron-${name}.png`)))
  const b = PNG.sync.read(fs.readFileSync(path.join(native, `gpui-${name}.png`)))
  if (a.width !== b.width || a.height !== b.height) throw Error('Viewport differs: ' + name)
  const pair = new PNG({width:a.width, height:a.height * 2 + 8})
  pair.data.fill(255)
  PNG.bitblt(a, pair, 0, 0, a.width, a.height, 0, 0)
  PNG.bitblt(b, pair, 0, 0, b.width, b.height, 0, a.height + 8)
  fs.writeFileSync(path.join(native, `pair-${name}.png`), PNG.sync.write(pair))
  const cards = state.figures.map((sourceCard, i) => {
    const original = sourceCard.card.rect, target = actual.cards[i].bounds[0]
    // Card interior at left + 8 and vertical center is clear of text and borders.
    const sourcePixel = pixel(a, original[0] + 8, original[1] + original[3] / 2)
    const nativePixel = pixel(b, target[0] + 8, target[1] + target[3] / 2)
    return {source:original, native:target, delta:target.map((v, j) => v - original[j]), sourcePixel, nativePixel,
      maxColorDelta:Math.max(...sourcePixel.map((v,j) => Math.abs(v-nativePixel[j]))),
      sourceCount:sourceCard.value.text, nativeCount:actual.cards[i].state.count,
      sourceSize:sourceCard.value.fontSize, nativeSize:actual.cards[i].state.countSize}
  })
  records.push({name, cards})
}
fs.writeFileSync(path.join(native,'comparison.json'), JSON.stringify({records},null,2))
console.log(JSON.stringify(records.map(r => ({name:r.name, geometry:r.cards.map(c=>c.delta), color:r.cards.map(c=>c.maxColorDelta)})),null,2))
if (records.some(r=>r.cards.some(c=>c.maxColorDelta>2 || c.delta.some(d=>Math.abs(d)>1.5)))) process.exitCode=1
