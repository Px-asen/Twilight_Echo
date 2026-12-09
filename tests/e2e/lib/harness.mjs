import assert from 'node:assert/strict'
import { existsSync, mkdirSync, readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { launchElectron, CdpClient } from './electron-driver.mjs'
import * as fixtures from './fixtures.mjs'
import {
  captureWindowCopyFromScreen,
  findMainWindow,
  focusWindowForeground,
  isForegroundMode,
  launchDesktop,
  listWindows,
  parseHotkeyCombo,
  resolveGpuiBinaries,
  runServerCli,
  sendForegroundHotkey,
  startServer,
  stopServer
} from './gpui-driver.mjs'
import {
  DESKTOP_1800X1200_144DPI_PRESET,
  NARROW_760X692_PRESET,
  VISUAL_PRESETS,
  captureDualEndPair,
  compareDualEndPair,
  computePhysicalViewport,
  inspectPng,
  resolveCaptureMethod,
  resolveVisualPreset,
  writeVisualManifest
} from './visual-parity.mjs'

const __dirname = dirname(fileURLToPath(import.meta.url))
export const REPO_ROOT = resolve(__dirname, '..', '..', '..')

export const FEATURE_COUNT = 21
export const ALL_FEATURES = Array.from(
  { length: FEATURE_COUNT },
  (_, i) => `F${String(i + 1).padStart(2, '0')}`
)
export const VALID_TIERS = [1, 2, 3, 4]
export const VALID_TARGETS = ['gpui', 'electron', 'both', 'server', 'installer', 'harness-selftest']
export const VALID_GATES = [
  'RUNNABLE_NOW (Reference/SelfCheck)',
  'RUNNABLE_NOW (GPUI Core)',
  'GATED_M1',
  'GATED_M2',
  'GATED_M3',
  'GATED_M4',
  'GATED_M5',
  'GATED_M6',
  'GATED_FINAL'
]

export function isRunnableGate(gate) {
  return typeof gate === 'string' && gate.startsWith('RUNNABLE_NOW')
}

export function matchesGateFilter(gate, patterns = []) {
  if (!Array.isArray(patterns) || patterns.length === 0) return true
  const needle = String(gate || '')
  return patterns.some((raw) => {
    const p = String(raw || '').trim()
    if (!p) return false
    return needle === p || needle.toLowerCase().startsWith(p.toLowerCase())
  })
}

export function normalizeFeatureId(raw) {
  const str = String(raw || '').trim().toUpperCase()
  const match = /^F(\d{1,2})$/.exec(str)
  if (!match) {
    throw new Error(`Invalid feature ID "${raw}" (expected F01..F21)`)
  }
  const num = Number(match[1])
  if (num < 1 || num > FEATURE_COUNT) {
    throw new Error(`Feature ID out of range "${raw}" (expected F01..F21)`)
  }
  return `F${String(num).padStart(2, '0')}`
}

export function normalizeTestDescriptor(raw, sourceFile = '<unknown>') {
  if (!raw || typeof raw !== 'object') {
    throw new Error(`Invalid test descriptor in ${sourceFile}: expected object`)
  }
  const id = String(raw.id || '').trim()
  if (!id) {
    throw new Error(`Test descriptor in ${sourceFile} is missing non-empty "id"`)
  }
  const title = String(raw.title || '').trim()
  if (!title) {
    throw new Error(`Test "${id}" in ${sourceFile} is missing non-empty "title"`)
  }
  const tier = Number(raw.tier)
  if (!VALID_TIERS.includes(tier)) {
    throw new Error(`Test "${id}" in ${sourceFile} has invalid tier "${raw.tier}" (expected 1..4)`)
  }

  const gate = String(raw.gate || '').trim()
  if (!VALID_GATES.includes(gate)) {
    throw new Error(
      `Test "${id}" in ${sourceFile} has missing or invalid gate "${raw.gate}" (expected one of: ${VALID_GATES.join(', ')})`
    )
  }

  const rawFeatures = Array.isArray(raw.feature) ? raw.feature : [raw.feature]
  if (rawFeatures.length === 0 || rawFeatures.some((f) => !f)) {
    throw new Error(`Test "${id}" in ${sourceFile} is missing "feature"`)
  }
  const features = [...new Set(rawFeatures.map((f) => normalizeFeatureId(f)))]
  const primaryFeature = features[0]

  const targetInput = raw.targets ?? raw.target
  const rawTargets = targetInput
    ? Array.isArray(targetInput)
      ? targetInput
      : [targetInput]
    : ['gpui']
  const targets = []
  for (const t of rawTargets) {
    const val = String(t).toLowerCase()
    if (val === 'both') {
      targets.push('gpui', 'electron')
    } else if (VALID_TARGETS.includes(val)) {
      targets.push(val)
    } else {
      throw new Error(`Test "${id}" in ${sourceFile} has invalid target "${t}"`)
    }
  }
  const uniqueTargets = [...new Set(targets)]

  const tags = Array.isArray(raw.tags) ? raw.tags.map(String) : []
  const defaultTimeout = tier <= 2 ? 60000 : tier === 3 ? 120000 : 180000
  const timeoutMs =
    raw.timeoutMs != null ? Number(raw.timeoutMs) : defaultTimeout
  if (!Number.isFinite(timeoutMs) || timeoutMs <= 0) {
    throw new Error(`Test "${id}" in ${sourceFile} has invalid timeoutMs "${raw.timeoutMs}"`)
  }
  const runFn = typeof raw.run === 'function' ? raw.run : raw.fn
  if (typeof runFn !== 'function') {
    throw new Error(`Test "${id}" in ${sourceFile} is missing async run(ctx) function`)
  }

  return {
    id,
    title,
    tier,
    gate,
    foreground: Boolean(raw.foreground),
    feature: primaryFeature,
    features,
    targets: uniqueTargets,
    tags,
    timeoutMs,
    ...(raw.r1Scope !== undefined ? { r1Scope: raw.r1Scope } : {}),
    ...(raw.outOfScopeCheck !== undefined ? { outOfScopeCheck: Boolean(raw.outOfScopeCheck) } : {}),
    file: resolve(sourceFile),
    run: runFn
  }
}

export function validateCoverageThresholds(tests = []) {
  const byFeature = {}
  for (const f of ALL_FEATURES) {
    byFeature[f] = { total: 0, tier1: 0, tier2: 0, tier3: 0, tier4: 0 }
  }
  let tier1 = 0
  let tier2 = 0
  let tier3 = 0
  let tier4 = 0

  for (const t of tests) {
    if (t.tier === 1) {
      tier1 += 1
      if (byFeature[t.feature]) byFeature[t.feature].tier1 += 1
    } else if (t.tier === 2) {
      tier2 += 1
      if (byFeature[t.feature]) byFeature[t.feature].tier2 += 1
    } else if (t.tier === 3) {
      tier3 += 1
    } else if (t.tier === 4) {
      tier4 += 1
    }
    for (const f of t.features || [t.feature]) {
      if (byFeature[f]) {
        byFeature[f].total += 1
        if (t.tier === 3) byFeature[f].tier3 += 1
        if (t.tier === 4) byFeature[f].tier4 += 1
      }
    }
  }

  const errors = []
  for (const f of ALL_FEATURES) {
    const b = byFeature[f]
    if (b.total === 0) {
      errors.push(`Feature ${f} has 0 test cases`)
    }
    if (b.tier1 < 5) {
      errors.push(`Feature ${f} has ${b.tier1} Tier 1 test(s) (minimum 5 required)`)
    }
    if (b.tier2 < 5) {
      errors.push(`Feature ${f} has ${b.tier2} Tier 2 test(s) (minimum 5 required)`)
    }
  }
  if (tier1 < 5 * FEATURE_COUNT) {
    errors.push(`Total Tier 1 tests ${tier1} < ${5 * FEATURE_COUNT}`)
  }
  if (tier2 < 5 * FEATURE_COUNT) {
    errors.push(`Total Tier 2 tests ${tier2} < ${5 * FEATURE_COUNT}`)
  }
  if (tier3 < FEATURE_COUNT) {
    errors.push(`Total Tier 3 tests ${tier3} < ${FEATURE_COUNT}`)
  }
  if (tier4 < Math.max(5, Math.ceil(FEATURE_COUNT / 2))) {
    errors.push(`Total Tier 4 tests ${tier4} < ${Math.max(5, Math.ceil(FEATURE_COUNT / 2))}`)
  }

  return {
    valid: errors.length === 0,
    errors,
    counts: {
      total: tests.length,
      tier1,
      tier2,
      tier3,
      tier4,
      byFeature
    }
  }
}

export function assertCoverageThresholds(tests = []) {
  const res = validateCoverageThresholds(tests)
  if (!res.valid) {
    throw new Error(`Coverage threshold validation failed:\n- ${res.errors.join('\n- ')}`)
  }
  return res
}

export function createSuiteBuilder(sourceFile) {
  const descriptors = []
  const register = (desc) => {
    descriptors.push(normalizeTestDescriptor(desc, sourceFile))
  }
  return {
    test: register,
    add: register,
    getTests: () => descriptors
  }
}

export async function loadTestsFromFile(filePath) {
  const abs = resolve(filePath)
  const mod = await import(pathToFileURL(abs).href)
  const collected = []

  if (typeof mod.registerTests === 'function') {
    const suite = createSuiteBuilder(abs)
    await mod.registerTests(suite)
    collected.push(...suite.getTests())
  }
  if (Array.isArray(mod.default)) {
    for (const item of mod.default) {
      collected.push(normalizeTestDescriptor(item, abs))
    }
  }
  if (collected.length === 0 && typeof mod.registerTests !== 'function' && !Array.isArray(mod.default)) {
    throw new Error(
      `Suite file ${abs} must export registerTests(suite) or default array of test descriptors`
    )
  }
  return collected
}

export function createAssert() {
  const assertPngValid = (pngPath, expectedSize = null) => {
    const abs = resolve(pngPath)
    assert.ok(existsSync(abs), `Expected PNG to exist: ${abs}`)
    const header = readFileSync(abs).subarray(0, 8)
    const pngSig = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])
    assert.ok(header.equals(pngSig), `Invalid PNG signature in ${abs}`)
    const info = inspectPng(abs)
    assert.ok(!info.isBlankBlack, `PNG is completely black (0 non-black pixels): ${abs}`)
    if (expectedSize) {
      if (expectedSize.width != null) {
        assert.equal(info.width, expectedSize.width, `PNG width mismatch for ${abs}`)
      }
      if (expectedSize.height != null) {
        assert.equal(info.height, expectedSize.height, `PNG height mismatch for ${abs}`)
      }
    }
    return info
  }

  const assertDimensionsMatch = (pngPathA, pngPathB, msg) => {
    const a = inspectPng(pngPathA)
    const b = inspectPng(pngPathB)
    assert.equal(
      a.width,
      b.width,
      msg || `PNG widths differ (${a.width} vs ${b.width}): ${pngPathA} vs ${pngPathB}`
    )
    assert.equal(
      a.height,
      b.height,
      msg || `PNG heights differ (${a.height} vs ${b.height}): ${pngPathA} vs ${pngPathB}`
    )
    return { a, b }
  }

  const assertAuditContains = (auditState, matcher, msg) => {
    assert.ok(auditState && typeof auditState === 'object', msg || 'Expected non-null audit state')
    if (typeof matcher === 'function') {
      assert.ok(matcher(auditState), msg || 'Audit state predicate failed')
      return
    }
    for (const [key, expected] of Object.entries(matcher)) {
      assert.deepStrictEqual(
        auditState[key],
        expected,
        msg || `Audit state mismatch for key "${key}"`
      )
    }
  }

  const includes = (haystack, needle, msg) => {
    assert.ok(
      typeof haystack?.includes === 'function' && haystack.includes(needle),
      msg || `Expected ${JSON.stringify(haystack)} to include ${JSON.stringify(needle)}`
    )
  }

  return {
    ok: assert.ok,
    equal: assert.equal,
    strictEqual: assert.strictEqual,
    notEqual: assert.notEqual,
    notStrictEqual: assert.notStrictEqual,
    deepEqual: assert.deepEqual,
    deepStrictEqual: assert.deepStrictEqual,
    match: assert.match,
    throws: assert.throws,
    rejects: assert.rejects,
    fail: assert.fail,
    includes,
    assertPngValid,
    assertDimensionsMatch,
    assertAuditContains
  }
}

export function createTestContext({
  test,
  runDir,
  outDir,
  visualDir,
  target = 'both',
  foreground = false,
  buildProfile = null,
  signal = null
}) {
  const absRunDir = resolve(runDir)
  mkdirSync(absRunDir, { recursive: true })
  const absOutDir = resolve(outDir)
  const absVisualDir = resolve(visualDir || join(absOutDir, 'visual'))
  const ctxForeground = Boolean(
    foreground || test?.foreground || process.env.TWILIGHT_E2E_FOREGROUND === '1'
  )
  const ctxBuildProfile =
    buildProfile || process.env.TWILIGHT_E2E_BUILD_PROFILE || 'auto'

  const cleanupController = new AbortController()
  const onExternalAbort = () => {
    if (!cleanupController.signal.aborted) {
      cleanupController.abort(signal?.reason)
    }
  }
  if (signal) {
    if (signal.aborted) {
      cleanupController.abort(signal.reason)
    } else {
      signal.addEventListener('abort', onExternalAbort, { once: true })
    }
  }

  const linkSignal = (callerSignal) => {
    if (!callerSignal) return cleanupController.signal
    const merged = new AbortController()
    const forward = (src) => {
      if (!merged.signal.aborted) {
        merged.abort(src.reason)
      }
    }
    if (cleanupController.signal.aborted) {
      forward(cleanupController.signal)
    } else if (callerSignal.aborted) {
      forward(callerSignal)
    } else {
      cleanupController.signal.addEventListener('abort', () => forward(cleanupController.signal), {
        once: true
      })
      callerSignal.addEventListener('abort', () => forward(callerSignal), { once: true })
    }
    return merged.signal
  }

  const cleanups = []
  const logs = []
  let allocSeq = 0

  const trackCleanup = (fn) => {
    if (typeof fn === 'function') {
      cleanups.push(fn)
    }
    return fn
  }

  const allocateDir = (name = 'tmp') => {
    allocSeq += 1
    const safe = String(name).replace(/[^a-zA-Z0-9._-]+/g, '_')
    const dir = join(absRunDir, `${String(allocSeq).padStart(2, '0')}-${safe}`)
    mkdirSync(dir, { recursive: true })
    return dir
  }

  const log = (...args) => {
    const line = `[${new Date().toISOString()}] ${args.map((a) => (typeof a === 'string' ? a : JSON.stringify(a))).join(' ')}`
    logs.push(line)
  }

  const gpui = {
    resolveGpuiBinaries: (opts = {}) =>
      resolveGpuiBinaries({ buildProfile: ctxBuildProfile, ...opts }),
    isForegroundMode,
    focusWindowForeground,
    captureWindowCopyFromScreen,
    sendForegroundHotkey,
    parseHotkeyCombo,
    listWindows,
    findMainWindow,
    runServerCli: (args, opts = {}) =>
      runServerCli(args, { buildProfile: ctxBuildProfile, ...opts }),
    stopServer: (dataDir, pid = null, opts = {}) =>
      stopServer(dataDir, pid, { buildProfile: ctxBuildProfile, ...opts }),
    async launchDesktop(opts = {}) {
      const profileDir = opts.profileDir || allocateDir('gpui-profile')
      let registered = false
      const session = await launchDesktop({
        buildProfile: ctxBuildProfile,
        foreground: ctxForeground,
        ...opts,
        profileDir,
        logDir: opts.logDir || join(absRunDir, 'logs'),
        signal: linkSignal(opts.signal),
        onSpawn: (cleanupFn) => {
          registered = true
          trackCleanup(cleanupFn)
          if (typeof opts.onSpawn === 'function') opts.onSpawn(cleanupFn)
        }
      })
      if (!registered) trackCleanup(() => session.close())
      return session
    },
    async startServer(opts = {}) {
      const dataDir = opts.dataDir || allocateDir('server-data')
      let registered = false
      const server = await startServer({
        buildProfile: ctxBuildProfile,
        ...opts,
        dataDir,
        signal: linkSignal(opts.signal),
        onSpawn: (cleanupFn) => {
          registered = true
          trackCleanup(cleanupFn)
          if (typeof opts.onSpawn === 'function') opts.onSpawn(cleanupFn)
        }
      })
      if (!registered) trackCleanup(() => server.stop())
      return server
    }
  }

  const electron = {
    CdpClient,
    async launch(opts = {}) {
      const userDataDir = opts.userDataDir || allocateDir('electron-profile')
      let registered = false
      const session = await launchElectron({
        buildProfile: ctxBuildProfile,
        foreground: ctxForeground,
        ...opts,
        userDataDir,
        logDir: opts.logDir || join(absRunDir, 'logs'),
        signal: linkSignal(opts.signal),
        onSpawn: (cleanupFn) => {
          registered = true
          trackCleanup(cleanupFn)
          if (typeof opts.onSpawn === 'function') opts.onSpawn(cleanupFn)
        }
      })
      if (!registered) trackCleanup(() => session.close())
      return session
    }
  }

  const visual = {
    VISUAL_PRESETS,
    DESKTOP_1800X1200_144DPI_PRESET,
    NARROW_760X692_PRESET,
    resolveVisualPreset,
    resolveCaptureMethod,
    computePhysicalViewport,
    inspectPng,
    writeVisualManifest: (pairs) => writeVisualManifest(absVisualDir, pairs),
    compareDualEndPair: (opts) =>
      compareDualEndPair({
        feature: test.feature,
        title: test.title,
        manifestDir: absVisualDir,
        foreground: ctxForeground,
        ...opts
      }),
    captureDualEndPair: (opts) =>
      captureDualEndPair({
        feature: test.feature,
        title: test.title,
        manifestDir: absVisualDir,
        foreground: ctxForeground,
        pairDir: opts.pairDir || allocateDir(`visual-${opts.sceneId || 'pair'}`),
        ...opts
      })
  }

  const cleanup = async () => {
    if (signal) {
      signal.removeEventListener('abort', onExternalAbort)
    }
    if (!cleanupController.signal.aborted) {
      cleanupController.abort(new Error('Test cleanup started'))
    }
    const errors = []
    while (cleanups.length > 0) {
      const fn = cleanups.pop()
      try {
        await fn()
      } catch (err) {
        errors.push(err)
      }
    }
    return errors
  }

  return {
    test,
    runDir: absRunDir,
    outDir: absOutDir,
    visualDir: absVisualDir,
    target,
    foreground: ctxForeground,
    buildProfile: ctxBuildProfile,
    signal: cleanupController.signal,
    allocateDir,
    trackCleanup,
    defer: trackCleanup,
    cleanup,
    log,
    getLogs: () => [...logs],
    assert: createAssert(),
    fixtures,
    gpui,
    electron,
    visual
  }
}
