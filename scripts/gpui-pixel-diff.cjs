'use strict'

const { readFileSync, writeFileSync, mkdirSync } = require('node:fs')
const { resolve, join } = require('node:path')
const { PNG } = require('pngjs')

/** Compare original RGBA pixels. No resizing, threshold, masks or alpha normalization. */
function comparePixels(reference, candidate) {
  if (reference.width !== candidate.width || reference.height !== candidate.height) {
    return {
      passed: false,
      reason: 'dimensions-differ',
      reference: { width: reference.width, height: reference.height },
      candidate: { width: candidate.width, height: candidate.height }
    }
  }
  const { width, height } = reference
  const expected = width * height * 4
  if (!width || !height || reference.data.length !== expected || candidate.data.length !== expected) {
    throw new Error('Invalid RGBA image')
  }
  const difference = new PNG({ width, height })
  const overlay = new PNG({ width, height })
  let changedPixels = 0
  let maximumChannelDelta = 0
  let totalChannelDelta = 0
  let left = width
  let top = height
  let right = -1
  let bottom = -1
  for (let offset = 0; offset < expected; offset += 4) {
    let changed = false
    for (let channel = 0; channel < 4; channel++) {
      const delta = Math.abs(reference.data[offset + channel] - candidate.data[offset + channel])
      maximumChannelDelta = Math.max(maximumChannelDelta, delta)
      totalChannelDelta += delta
      changed ||= delta !== 0
      overlay.data[offset + channel] = Math.round(
        (reference.data[offset + channel] + candidate.data[offset + channel]) / 2
      )
    }
    if (changed) {
      changedPixels++
      const index = offset / 4
      const x = index % width
      const y = Math.floor(index / width)
      left = Math.min(left, x)
      top = Math.min(top, y)
      right = Math.max(right, x)
      bottom = Math.max(bottom, y)
    }
    difference.data.set(changed ? [255, 0, 128, 255] : [0, 0, 0, 255], offset)
  }
  return {
    passed: changedPixels === 0,
    reason: changedPixels === 0 ? 'identical' : 'pixels-differ',
    width,
    height,
    changedPixels,
    totalPixels: width * height,
    maximumChannelDelta,
    meanChannelDelta: totalChannelDelta / expected,
    bounds: changedPixels ? { left, top, right, bottom } : null,
    difference,
    overlay
  }
}

function compareFiles(referencePath, candidatePath, outputDirectory) {
  const referenceBytes = readFileSync(referencePath)
  const candidateBytes = readFileSync(candidatePath)
  const { difference, overlay, ...result } = comparePixels(
    PNG.sync.read(referenceBytes), PNG.sync.read(candidateBytes)
  )
  mkdirSync(outputDirectory, { recursive: true })
  // Preserve evidence exactly as captured, including its original dimensions and color data.
  writeFileSync(join(outputDirectory, 'electron.png'), referenceBytes)
  writeFileSync(join(outputDirectory, 'gpui.png'), candidateBytes)
  if (difference) writeFileSync(join(outputDirectory, 'difference.png'), PNG.sync.write(difference))
  if (overlay) writeFileSync(join(outputDirectory, 'overlay.png'), PNG.sync.write(overlay))
  const report = {
    schemaVersion: 1,
    criterion: 'exact-rgba',
    referencePath: resolve(referencePath),
    candidatePath: resolve(candidatePath),
    ...result
  }
  writeFileSync(join(outputDirectory, 'result.json'), JSON.stringify(report, null, 2) + '\n')
  return report
}

module.exports = { comparePixels, compareFiles }
if (require.main === module) {
  const [reference, candidate, output] = process.argv.slice(2)
  if (!reference || !candidate || !output) {
    console.error('Usage: node scripts/gpui-pixel-diff.cjs <electron.png> <gpui.png> <output-directory>')
    process.exitCode = 2
  } else {
    try {
      const result = compareFiles(reference, candidate, output)
      console.log(JSON.stringify(result, null, 2))
      process.exitCode = result.passed ? 0 : 1
    } catch (error) {
      console.error(error.message)
      process.exitCode = 2
    }
  }
}
