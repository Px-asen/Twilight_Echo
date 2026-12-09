import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const __dirname = dirname(fileURLToPath(import.meta.url))
const REPO_ROOT = resolve(__dirname, '..', '..', '..')
const require = createRequire(import.meta.url)

const { compareFiles } = require(join(REPO_ROOT, 'scripts', 'gpui-pixel-diff.cjs'))
const { PNG } = require('pngjs')

const PNG_SIGNATURE = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])
const VALID_CAPTURE_METHODS = new Set(['auto', 'copyFromScreen', 'printWindow'])
const FOREGROUND_SURFACE_TYPES = new Set(['companion', 'acrylic', 'menu'])

export const VISUAL_PRESETS = Object.freeze({
  desktop_1800x1200_144dpi: Object.freeze({
    name: '1800x1200@144dpi',
    logicalWidth: 1200,
    logicalHeight: 800,
    expectedPhysicalWidth: 1800,
    expectedPhysicalHeight: 1200,
    expectedDpi: 144
  }),
  narrow_760x692: Object.freeze({
    name: '760x692',
    logicalWidth: 760,
    logicalHeight: 692,
    expectedPhysicalWidth: null,
    expectedPhysicalHeight: null,
    expectedDpi: null
  })
})

export const DESKTOP_1800X1200_144DPI_PRESET = VISUAL_PRESETS.desktop_1800x1200_144dpi
export const NARROW_760X692_PRESET = VISUAL_PRESETS.narrow_760x692

export function resolveVisualPreset(preset) {
  if (!preset) return VISUAL_PRESETS.desktop_1800x1200_144dpi
  if (typeof preset === 'object') return preset
  const key = String(preset).trim().toLowerCase()
  if (key === '1800x1200@144dpi' || key === '1800x1200' || key === 'desktop' || key === 'default') {
    return VISUAL_PRESETS.desktop_1800x1200_144dpi
  }
  if (key === '760x692' || key === 'narrow') {
    return VISUAL_PRESETS.narrow_760x692
  }
  throw new Error(`Unknown visual parity preset "${preset}"`)
}

export function resolveCaptureMethod({
  captureMethod = 'auto',
  foreground = false,
  surfaceType = 'main'
} = {}) {
  const method = String(captureMethod || 'auto')
  if (!VALID_CAPTURE_METHODS.has(method)) {
    throw new Error(
      `Invalid captureMethod "${captureMethod}" (expected copyFromScreen | printWindow | auto)`
    )
  }
  if (method !== 'auto') return method
  if (foreground || FOREGROUND_SURFACE_TYPES.has(String(surfaceType || 'main'))) {
    return 'copyFromScreen'
  }
  return 'printWindow'
}

export function computePhysicalViewport(dpi, logicalWidth = 1200, logicalHeight = 800) {
  const effectiveDpi = Number.isFinite(dpi) && dpi > 0 ? dpi : 96
  const scale = effectiveDpi / 96
  return {
    dpi: effectiveDpi,
    scale,
    logicalWidth,
    logicalHeight,
    width: Math.round(logicalWidth * scale),
    height: Math.round(logicalHeight * scale)
  }
}

export function inspectPng(pngPath) {
  const abs = resolve(pngPath)
  if (!existsSync(abs)) {
    throw new Error(`PNG file does not exist: ${abs}`)
  }
  const bytes = readFileSync(abs)
  if (bytes.length < 24) {
    throw new Error(`PNG file is truncated (${bytes.length} bytes): ${abs}`)
  }
  if (!bytes.subarray(0, 8).equals(PNG_SIGNATURE)) {
    throw new Error(`Invalid PNG signature in ${abs}`)
  }
  let offset = 8
  let chunkIndex = 0
  let sawIend = false
  while (offset < bytes.length) {
    if (sawIend) {
      throw new Error(
        `Truncated or corrupt PNG (trailing bytes after IEND at offset ${offset}): ${abs}`
      )
    }
    if (offset + 12 > bytes.length) {
      throw new Error(
        `Truncated or corrupt PNG (incomplete chunk header at offset ${offset}/${bytes.length}): ${abs}`
      )
    }
    const length = bytes.readUInt32BE(offset)
    if (length > 0x7fffffff || offset + 12 + length > bytes.length) {
      throw new Error(
        `Truncated or corrupt PNG (chunk length ${length} exceeds EOF at offset ${offset}/${bytes.length}): ${abs}`
      )
    }
    const typeBytes = bytes.subarray(offset + 4, offset + 8)
    for (let i = 0; i < 4; i += 1) {
      const b = typeBytes[i]
      if (!((b >= 65 && b <= 90) || (b >= 97 && b <= 122))) {
        throw new Error(`Truncated or corrupt PNG (invalid chunk type at offset ${offset}): ${abs}`)
      }
    }
    const chunkType = typeBytes.toString('ascii')
    if (chunkIndex === 0 && (chunkType !== 'IHDR' || length !== 13)) {
      throw new Error(
        `Truncated or corrupt PNG (expected IHDR(13) as first chunk, got ${chunkType}(${length})): ${abs}`
      )
    }
    if (chunkType === 'IEND') {
      if (length !== 0) {
        throw new Error(`Truncated or corrupt PNG (invalid IEND length ${length}): ${abs}`)
      }
      sawIend = true
    }
    offset += 12 + length
    chunkIndex += 1
  }
  if (!sawIend) {
    throw new Error(`Truncated or corrupt PNG (missing IEND chunk): ${abs}`)
  }
  let png
  try {
    png = PNG.sync.read(bytes)
  } catch (err) {
    throw new Error(`Truncated or corrupt PNG (${err?.message || err}): ${abs}`)
  }
  if (!png.width || !png.height) {
    throw new Error(`PNG has invalid dimensions (${png.width}x${png.height}): ${abs}`)
  }
  let nonBlackPixels = 0
  const totalPixels = png.width * png.height
  for (let i = 0; i < png.data.length; i += 4) {
    if (png.data[i] !== 0 || png.data[i + 1] !== 0 || png.data[i + 2] !== 0) {
      nonBlackPixels += 1
    }
  }
  return {
    path: abs,
    bytes: bytes.length,
    width: png.width,
    height: png.height,
    totalPixels,
    nonBlackPixels,
    isBlankBlack: nonBlackPixels === 0
  }
}

function escapeHtml(text) {
  return String(text ?? '')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
}

export function writeVisualManifest(manifestDir, pairs) {
  const absDir = resolve(manifestDir)
  mkdirSync(absDir, { recursive: true })
  const manifestJsonPath = join(absDir, 'manifest.json')
  const manifestMdPath = join(absDir, 'manifest.md')
  const indexHtmlPath = join(absDir, 'index.html')

  const payload = {
    schemaVersion: 1,
    updatedAt: new Date().toISOString(),
    pairCount: pairs.length,
    pairs
  }
  writeFileSync(manifestJsonPath, `${JSON.stringify(payload, null, 2)}\n`, 'utf8')

  const mdLines = [
    '# Twilight Echo E2E Visual Parity Manifest',
    '',
    `Updated: ${payload.updatedAt}`,
    `Total Pairs: ${pairs.length}`,
    '',
    '| Scene ID | Feature | Dimensions | Match | Changed Pixels | Changed Ratio | Mean Delta | Max Delta | Electron PNG | GPUI PNG |',
    '|---|---|---|---|---:|---:|---:|---:|---|---|'
  ]
  for (const p of pairs) {
    const dims =
      p.width && p.height
        ? `${p.width}x${p.height}`
        : `${p.referenceSize?.width ?? '?'}x${p.referenceSize?.height ?? '?'} vs ${p.candidateSize?.width ?? '?'}x${p.candidateSize?.height ?? '?'}`
    const ratioStr = p.changedRatio != null ? `${(p.changedRatio * 100).toFixed(2)}%` : 'n/a'
    const meanStr = p.meanChannelDelta != null ? p.meanChannelDelta.toFixed(2) : 'n/a'
    mdLines.push(
      `| \`${p.sceneId}\` | ${p.feature || '-'} | ${dims} | ${p.dimensionsMatch ? 'yes' : 'NO'} | ${p.changedPixels ?? 'n/a'} | ${ratioStr} | ${meanStr} | ${p.maximumChannelDelta ?? 'n/a'} | \`${p.electronPng}\` | \`${p.gpuiPng}\` |`
    )
  }
  writeFileSync(manifestMdPath, `${mdLines.join('\n')}\n`, 'utf8')

  const cards = pairs
    .map((p) => {
      const rel = (target) => (target ? escapeHtml(target) : '')
      return `<section class="pair">
  <h2>${escapeHtml(p.sceneId)} — ${escapeHtml(p.title || '')}</h2>
  <p>Feature: <code>${escapeHtml(p.feature || '-')}</code> | Reason: <code>${escapeHtml(p.reason)}</code> | Dimensions Match: <strong>${p.dimensionsMatch ? 'true' : 'false'}</strong> | Changed Pixels: ${p.changedPixels ?? 'n/a'} / ${p.totalPixels ?? 'n/a'} (${p.changedRatio != null ? (p.changedRatio * 100).toFixed(2) + '%' : 'n/a'})</p>
  <div class="grid">
    <figure><figcaption>Electron Reference</figcaption><img src="file:///${rel(p.electronPng).replaceAll('\\', '/')}" /></figure>
    <figure><figcaption>GPUI Candidate</figcaption><img src="file:///${rel(p.gpuiPng).replaceAll('\\', '/')}" /></figure>
    ${p.differencePng ? `<figure><figcaption>Difference</figcaption><img src="file:///${rel(p.differencePng).replaceAll('\\', '/')}" /></figure>` : ''}
    ${p.overlayPng ? `<figure><figcaption>Overlay</figcaption><img src="file:///${rel(p.overlayPng).replaceAll('\\', '/')}" /></figure>` : ''}
  </div>
</section>`
    })
    .join('\n')

  const html = `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <title>Twilight Echo E2E Visual Parity Manifest</title>
  <style>
    body { font-family: system-ui, sans-serif; background: #111318; color: #eef2f7; margin: 24px; }
    .pair { border: 1px solid #2b313c; border-radius: 8px; padding: 16px; margin-bottom: 20px; background: #181b22; }
    .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(320px, 1fr)); gap: 12px; }
    figure { margin: 0; }
    figcaption { font-size: 12px; color: #9aa4b2; margin-bottom: 6px; }
    img { width: 100%; height: auto; border: 1px solid #2b313c; border-radius: 4px; background: #000; }
    code { color: #7dd3fc; }
  </style>
</head>
<body>
  <h1>Twilight Echo E2E Visual Parity Manifest</h1>
  <p>Updated: ${escapeHtml(payload.updatedAt)} | Pairs: ${pairs.length}</p>
  ${cards}
</body>
</html>
`
  writeFileSync(indexHtmlPath, html, 'utf8')

  return {
    manifestJsonPath,
    manifestMdPath,
    indexHtmlPath,
    pairs
  }
}

export function loadVisualManifestPairs(manifestDir) {
  const manifestJsonPath = join(resolve(manifestDir), 'manifest.json')
  if (!existsSync(manifestJsonPath)) return []
  try {
    const parsed = JSON.parse(readFileSync(manifestJsonPath, 'utf8'))
    return Array.isArray(parsed.pairs) ? parsed.pairs : []
  } catch {
    return []
  }
}

export function compareDualEndPair({
  sceneId,
  feature = null,
  title = '',
  electronPng,
  gpuiPng,
  diffOutDir,
  manifestDir,
  captureMethod = null,
  foreground = false,
  expectedPhysicalWidth = null,
  expectedPhysicalHeight = null
}) {
  const electronInfo = inspectPng(electronPng)
  const gpuiInfo = inspectPng(gpuiPng)

  if (electronInfo.isBlankBlack) {
    throw new Error(`Electron PNG is blank/all-black: ${electronInfo.path}`)
  }
  if (gpuiInfo.isBlankBlack) {
    throw new Error(`GPUI PNG is blank/all-black: ${gpuiInfo.path}`)
  }

  const outDir = resolve(diffOutDir)
  mkdirSync(outDir, { recursive: true })

  const raw = compareFiles(electronInfo.path, gpuiInfo.path, outDir)
  const differencePng = join(outDir, 'difference.png')
  const overlayPng = join(outDir, 'overlay.png')

  const record = {
    sceneId,
    feature,
    title,
    captureMethod,
    foreground: Boolean(foreground),
    electronPng: electronInfo.path,
    gpuiPng: gpuiInfo.path,
    diffDir: outDir,
    differencePng: existsSync(differencePng) ? differencePng : null,
    overlayPng: existsSync(overlayPng) ? overlayPng : null,
    resultJson: join(outDir, 'result.json'),
    dimensionsMatch: raw.reason !== 'dimensions-differ',
    reason: raw.reason,
    passedExactRgba: Boolean(raw.passed),
    width: raw.width ?? null,
    height: raw.height ?? null,
    referenceSize: raw.reference ?? { width: electronInfo.width, height: electronInfo.height },
    candidateSize: raw.candidate ?? { width: gpuiInfo.width, height: gpuiInfo.height },
    changedPixels: raw.changedPixels ?? null,
    totalPixels: raw.totalPixels ?? null,
    changedRatio: raw.totalPixels ? raw.changedPixels / raw.totalPixels : null,
    maximumChannelDelta: raw.maximumChannelDelta ?? null,
    meanChannelDelta: raw.meanChannelDelta ?? null,
    bounds: raw.bounds ?? null
  }

  if (manifestDir) {
    const existing = loadVisualManifestPairs(manifestDir).filter((p) => p.sceneId !== sceneId)
    existing.push(record)
    writeVisualManifest(manifestDir, existing)
  }

  if (raw.reason === 'dimensions-differ') {
    throw new Error(
      `Physical dimensions differ (dimensions-differ) for "${sceneId}": Electron ${electronInfo.width}x${electronInfo.height} vs GPUI ${gpuiInfo.width}x${gpuiInfo.height}`
    )
  }

  if (
    expectedPhysicalWidth != null &&
    expectedPhysicalHeight != null &&
    (record.width !== expectedPhysicalWidth || record.height !== expectedPhysicalHeight)
  ) {
    throw new Error(
      `Physical dimensions differ from expected ${expectedPhysicalWidth}x${expectedPhysicalHeight} for "${sceneId}": got ${record.width}x${record.height}`
    )
  }

  return record
}

export async function captureDualEndPair({
  sceneId,
  feature = null,
  title = '',
  electronSession,
  gpuiSession,
  preset = null,
  logicalWidth,
  logicalHeight,
  expectedPhysicalWidth = null,
  expectedPhysicalHeight = null,
  expectedDpi = null,
  strictPreset = Boolean(preset),
  foreground,
  captureMethod = 'auto',
  surfaceType = 'main',
  pairDir,
  manifestDir
}) {
  const dir = resolve(pairDir)
  mkdirSync(dir, { recursive: true })

  const activePreset = preset ? resolveVisualPreset(preset) : null
  const effLogicalW = logicalWidth ?? activePreset?.logicalWidth ?? 1200
  const effLogicalH = logicalHeight ?? activePreset?.logicalHeight ?? 800
  const effExpectedPhysW =
    expectedPhysicalWidth ?? (strictPreset ? activePreset?.expectedPhysicalWidth : null)
  const effExpectedPhysH =
    expectedPhysicalHeight ?? (strictPreset ? activePreset?.expectedPhysicalHeight : null)
  const effExpectedDpi = expectedDpi ?? (strictPreset ? activePreset?.expectedDpi : null)

  const isForeground = Boolean(
    foreground ?? (electronSession?.foreground || gpuiSession?.foreground || process.env.TWILIGHT_E2E_FOREGROUND === '1')
  )
  const effectiveMethod = resolveCaptureMethod({
    captureMethod,
    foreground: isForeground,
    surfaceType
  })

  const electronWin = electronSession.refreshWindow()
  const gpuiWin = gpuiSession.refreshWindow()
  const electronDpi =
    Number.isFinite(electronWin?.dpi) && electronWin.dpi > 0 ? electronWin.dpi : null
  const gpuiDpi = Number.isFinite(gpuiWin?.dpi) && gpuiWin.dpi > 0 ? gpuiWin.dpi : null
  if (electronDpi != null && gpuiDpi != null && electronDpi !== gpuiDpi) {
    throw new Error(
      `Dual-end DPI mismatch for "${sceneId}": Electron dpi=${electronDpi} vs GPUI dpi=${gpuiDpi}`
    )
  }
  const targetDpi = electronDpi ?? gpuiDpi ?? 96
  if (effExpectedDpi != null) {
    if (electronDpi != null && electronDpi !== effExpectedDpi) {
      throw new Error(
        `Electron DPI mismatch for "${sceneId}": expected ${effExpectedDpi}, got ${electronDpi}`
      )
    }
    if (gpuiDpi != null && gpuiDpi !== effExpectedDpi) {
      throw new Error(
        `GPUI DPI mismatch for "${sceneId}": expected ${effExpectedDpi}, got ${gpuiDpi}`
      )
    }
    if (targetDpi !== effExpectedDpi) {
      throw new Error(`DPI mismatch for "${sceneId}": expected ${effExpectedDpi}, got ${targetDpi}`)
    }
  }

  const viewport = computePhysicalViewport(targetDpi, effLogicalW, effLogicalH)
  if (
    effExpectedPhysW != null &&
    effExpectedPhysH != null &&
    (viewport.width !== effExpectedPhysW || viewport.height !== effExpectedPhysH)
  ) {
    throw new Error(
      `Physical viewport mismatch for "${sceneId}": expected ${effExpectedPhysW}x${effExpectedPhysH}, got ${viewport.width}x${viewport.height} (dpi=${targetDpi})`
    )
  }

  const electronPng = join(dir, 'electron.capture.png')
  const gpuiPng = join(dir, 'gpui.capture.png')

  await electronSession.settleAnimations?.()
  if (effectiveMethod === 'copyFromScreen') {
    await electronSession.focusForeground?.()
  }
  await electronSession.captureWindow(electronPng, {
    width: viewport.width,
    height: viewport.height,
    logical: false,
    prepare: true,
    foreground: isForeground,
    captureMethod: effectiveMethod,
    mode: effectiveMethod
  })

  if (effectiveMethod === 'copyFromScreen') {
    await gpuiSession.focusForeground?.()
  }
  await gpuiSession.captureWindow(gpuiPng, {
    width: viewport.width,
    height: viewport.height,
    logical: false,
    prepare: true,
    foreground: isForeground,
    captureMethod: effectiveMethod,
    mode: effectiveMethod
  })

  return compareDualEndPair({
    sceneId,
    feature,
    title,
    electronPng,
    gpuiPng,
    diffOutDir: join(dir, 'diff'),
    manifestDir,
    captureMethod: effectiveMethod,
    foreground: isForeground,
    expectedPhysicalWidth: effExpectedPhysW,
    expectedPhysicalHeight: effExpectedPhysH
  })
}
