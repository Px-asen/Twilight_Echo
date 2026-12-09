'use strict'
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const sharp = require('sharp')
const [reference, native] = process.argv.slice(2).map(p => path.resolve(p))
const source = JSON.parse(fs.readFileSync(path.join(reference, 'receipt.json'), 'utf8'))
const receipt = JSON.parse(fs.readFileSync(path.join(native, 'receipt.json'), 'utf8'))
const controls = ['rhine-host-back', 'rhine-host-minimize', 'rhine-host-maximize', 'rhine-host-close']

async function main() {
  assert.deepEqual(source.commands, ['back', 'minimize', 'toggleMaximize', 'close'])
  assert.deepEqual(receipt.captionCommandsReadBack, ['Minimize', 'Maximize', 'Close'])
  for (const key of ['captionBackAndEnter', 'upgradeReplacesSessionPreservesPlayback', 'disableWithoutErrorToast', 'favoriteBidirectional']) assert.equal(receipt[key], true, key)
  const frames = []
  for (const [tone, name] of [['day', 'library'], ['night', 'host-chrome-night']]) {
    const expected = source.observations.find(o => o.tone === tone)
    const actual = JSON.parse(fs.readFileSync(path.join(native, name + '.json'), 'utf8'))
    for (const [i, id] of controls.entries()) {
      const r = expected.buttons[i].rect
      assert.deepEqual(actual.audit[id], [[r.x, r.y, r.width, r.height]], id)
    }
    for (const file of [path.join(reference, tone + '.png'), path.join(native, name + '.png')]) {
      const meta = await sharp(file).metadata()
      assert.equal(meta.width, 1440)
      assert.equal(meta.height, 960)
      frames.push(await sharp(file).extract({ left: 0, top: 0, width: 1440, height: 30 }).png().toBuffer())
    }
  }
  await sharp({ create: { width: 1440, height: 120, channels: 4, background: '#fff' } })
    .composite(frames.map((input, index) => ({ input, left: 0, top: 30 * index })))
    .png().toFile(path.join(native, 'host-caption-pairs.png'))
  fs.writeFileSync(path.join(native, 'host-caption-review.json'), JSON.stringify({
    source: reference, native, geometryPassed: true, commandDispatchPassed: true,
    captureOrder: ['Electron day', 'GPUI day', 'Electron night', 'GPUI night'],
    nativeWindowCommands: 'Minimize/maximize/close read back before OS dispatch; Back and Enter consumed by production controller',
    image: 'host-caption-pairs.png'
  }, null, 2))
  console.log(JSON.stringify({ geometryPassed: true, commandDispatchPassed: true, image: path.join(native, 'host-caption-pairs.png') }))
}
main().catch(error => { console.error(error); process.exitCode = 1 })
