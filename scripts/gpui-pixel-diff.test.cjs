'use strict'
const { test } = require('node:test')
const assert = require('node:assert/strict')
const { comparePixels } = require('./gpui-pixel-diff.cjs')
const frame = (pixels) => ({ width: 2, height: 1, data: Buffer.from(pixels) })
test('exact comparison detects even one RGB or alpha level without a tolerance', () => {
  const original = frame([21, 22, 23, 255, 32, 33, 34, 0])
  assert.equal(comparePixels(original, original).passed, true)
  for (const channel of [0, 3, 7]) {
    const changed = frame(original.data)
    changed.data[channel] ^= 1
    const diff = comparePixels(original, changed)
    assert.equal(diff.passed, false)
    assert.equal(diff.changedPixels, 1)
    assert.equal(diff.maximumChannelDelta, 1)
    assert.equal(diff.bounds.left, channel >= 4 ? 1 : 0)
  }
})
test('dimensions are a failure, never resampled', () => {
  assert.equal(comparePixels(frame([1, 2, 3, 255, 1, 2, 3, 255]), {
    width: 1, height: 2, data: Buffer.alloc(8)
  }).reason, 'dimensions-differ')
})
