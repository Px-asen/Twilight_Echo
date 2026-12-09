'use strict'
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const sharp = require('sharp')
const [reference, native] = process.argv.slice(2).map(p => path.resolve(p))

async function main() {
  const source = JSON.parse(fs.readFileSync(path.join(reference, 'receipt.json'), 'utf8'))
  const receipt = JSON.parse(fs.readFileSync(path.join(native, 'console-receipt.json'), 'utf8'))
  assert(Object.values(receipt).every(value => value === true))
  const comparisons = []
  const images = []
  for (const tone of ['day', 'night']) {
    const expected = source.records.find(record => record.name === `1440-${tone}`)
    const actual = JSON.parse(fs.readFileSync(path.join(native, `host-console-${tone}.json`), 'utf8'))
    const bounds = id => actual.audit[id]?.[0]
    const delta = (a, b) => a.map((value, index) => Number((value - b[index]).toFixed(3)))
    comparisons.push({ tone, headingDelta: delta(bounds('rhine-console-heading'), expected.heading),
      closeDelta: delta(bounds('rhine-console-close'), expected.close),
      contentDelta: delta(bounds('rhine-console-content'), expected.content),
      settingsNavigationDelta: delta(bounds('settings-navigation'), expected.settingsNav) })
    for (const file of [path.join(reference, `1440-${tone}.png`), path.join(native, `host-console-${tone}.png`)])
      images.push(await sharp(file).resize({ width: 720 }).png().toBuffer())
  }
  await sharp({ create: { width: 1440, height: 960, channels: 4, background: '#fff' } })
    .composite(images.map((input, index) => ({ input, left: index % 2 * 720, top: Math.floor(index / 2) * 480 })))
    .png().toFile(path.join(native, 'host-console-pairs.png'))
  const panels = ['equalizer-day', 'dsp-day', 'plugins-day', 'equalizer-night', 'dsp-night', 'plugins-night']
  const cards = await Promise.all(panels.map(name => sharp(path.join(native, `host-console-${name}.png`)).resize({ width: 480 }).png().toBuffer()))
  await sharp({ create: { width: 1440, height: 640, channels: 4, background: '#fff' } })
    .composite(cards.map((input, index) => ({ input, left: index % 3 * 480, top: Math.floor(index / 3) * 320 })))
    .png().toFile(path.join(native, 'host-console-panels.png'))
  fs.writeFileSync(path.join(native, 'host-console-review.json'), JSON.stringify({
    reference, native, functionalReceiptPassed: true, visualAccepted: false, comparisons,
    sourceScope: source.scope,
    gaps: ['Settings rail/content geometry differs from actual source CSS cascade',
      'Heading subtitle line-box height differs', 'Other panel content requires its own original comparison',
      'Night terminal with light Studio draft leaves the dirty-dialog text too pale; repair queued']
  }, null, 2))
  console.log(JSON.stringify({ functionalReceiptPassed: true, visualAccepted: false, comparisons }))
}
main().catch(error => { console.error(error); process.exitCode = 1 })
