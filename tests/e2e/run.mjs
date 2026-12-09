import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, readdirSync, statSync, writeFileSync } from 'node:fs'
import { dirname, join, relative, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import {
  ALL_FEATURES,
  VALID_GATES,
  VALID_TARGETS,
  VALID_TIERS,
  createTestContext,
  isRunnableGate,
  loadTestsFromFile,
  matchesGateFilter,
  normalizeFeatureId,
  validateCoverageThresholds
} from './lib/harness.mjs'
import { VALID_BUILD_PROFILES, isProcessAlive } from './lib/gpui-driver.mjs'
import { loadVisualManifestPairs } from './lib/visual-parity.mjs'

const __dirname = dirname(fileURLToPath(import.meta.url))
export const REPO_ROOT = resolve(__dirname, '..', '..')

function defaultOutDir() {
  const stamp = new Date().toISOString().replace(/[:.]/g, '-')
  return resolve(REPO_ROOT, '.cache', 'e2e-runs', stamp)
}

function printHelp() {
  console.log(`Usage: node tests/e2e/run.mjs [options]

Options:
  --tier <1|2|3|4|all>                 Filter by tier (comma-separated or repeatable)
  --feature <F01..F21|all>             Filter by feature ID (comma-separated or repeatable)
  --id <testId>                        Filter by exact test ID (comma-separated or repeatable)
  --tag <tag>                          Filter by tag (comma-separated or repeatable)
  --gate <prefix-or-exact>             Filter by gate (comma-separated or repeatable)
  --include-gated                      Include GATED_* tests in addition to RUNNABLE_NOW*
  --runnable-only                      Restrict to RUNNABLE_NOW* gates (default unless --gate/--include-gated/--id)
  --target <target>                    Filter by target: gpui|electron|both|server|installer|harness-selftest
  --build-profile <debug|release|auto> Preferred GPUI/server build profile (default: auto)
  --foreground                         Enable foreground focus, CopyFromScreen & SendInput hotkeys
  --out-dir <path>                     Output directory (default: .cache/e2e-runs/<timestamp>)
  --bail                               Stop after first failing test
  --json                               Emit machine-readable JSON to stdout
  --list                               List matching tests sorted by tier and exit 0
  --dry-run                            Discover and validate coverage thresholds without running tests
  --skip-thresholds                    Skip N=21 coverage threshold validation during --dry-run
  --suite <path>                       Suite file or directory (repeatable; default: tests/e2e/suites)
  --filter <substr>                    Substring match across id, title, tags, gate, feature, file
  --timeout <ms>                       Override per-test timeout in milliseconds
  --help, -h                           Show this help message`)
}

export function parseArgs(argv = []) {
  const opts = {
    tiers: new Set(),
    features: new Set(),
    ids: new Set(),
    tags: new Set(),
    gates: [],
    includeGated: false,
    runnableOnly: false,
    target: 'all',
    targetExplicit: false,
    buildProfile: process.env.TWILIGHT_E2E_BUILD_PROFILE || 'auto',
    foreground: process.env.TWILIGHT_E2E_FOREGROUND === '1',
    outDir: defaultOutDir(),
    outDirExplicit: false,
    bail: false,
    json: false,
    list: false,
    dryRun: false,
    skipThresholds: false,
    suites: [],
    filter: null,
    timeoutMs: null,
    help: false
  }

  const needValue = (flag, idx) => {
    if (idx + 1 >= argv.length) {
      throw new Error(`Missing value for ${flag}`)
    }
    return argv[idx + 1]
  }

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i]
    if (arg === '--help' || arg === '-h') {
      opts.help = true
    } else if (arg === '--include-gated') {
      opts.includeGated = true
      opts.runnableOnly = false
    } else if (arg === '--runnable-only') {
      opts.runnableOnly = true
      opts.includeGated = false
    } else if (arg === '--foreground') {
      opts.foreground = true
    } else if (arg === '--bail') {
      opts.bail = true
    } else if (arg === '--json') {
      opts.json = true
    } else if (arg === '--list') {
      opts.list = true
    } else if (arg === '--dry-run') {
      opts.dryRun = true
    } else if (arg === '--skip-thresholds') {
      opts.skipThresholds = true
    } else if (arg === '--tier') {
      const val = needValue(arg, i++)
      for (const token of val.split(',').map((s) => s.trim().toLowerCase()).filter(Boolean)) {
        if (token === 'all') {
          for (const t of VALID_TIERS) opts.tiers.add(t)
        } else {
          const num = Number(token)
          if (!VALID_TIERS.includes(num)) {
            throw new Error(`Invalid --tier value "${token}" (expected 1|2|3|4|all)`)
          }
          opts.tiers.add(num)
        }
      }
    } else if (arg === '--feature') {
      const val = needValue(arg, i++)
      for (const token of val.split(',').map((s) => s.trim()).filter(Boolean)) {
        if (token.toLowerCase() === 'all') {
          for (const f of ALL_FEATURES) opts.features.add(f)
        } else {
          opts.features.add(normalizeFeatureId(token))
        }
      }
    } else if (arg === '--id') {
      const val = needValue(arg, i++)
      for (const token of val.split(',').map((s) => s.trim()).filter(Boolean)) {
        opts.ids.add(token.toUpperCase())
      }
    } else if (arg === '--tag') {
      const val = needValue(arg, i++)
      for (const token of val.split(',').map((s) => s.trim().toLowerCase()).filter(Boolean)) {
        opts.tags.add(token)
      }
    } else if (arg === '--gate') {
      const val = needValue(arg, i++)
      for (const token of val.split(',').map((s) => s.trim()).filter(Boolean)) {
        opts.gates.push(token)
      }
    } else if (arg === '--target') {
      const val = needValue(arg, i++).toLowerCase()
      if (!VALID_TARGETS.includes(val)) {
        throw new Error(`Invalid --target value "${val}" (expected ${VALID_TARGETS.join('|')})`)
      }
      opts.target = val
      opts.targetExplicit = true
    } else if (arg === '--build-profile') {
      const val = needValue(arg, i++).toLowerCase()
      if (!VALID_BUILD_PROFILES.includes(val)) {
        throw new Error(
          `Invalid --build-profile value "${val}" (expected ${VALID_BUILD_PROFILES.join('|')})`
        )
      }
      opts.buildProfile = val
    } else if (arg === '--out-dir') {
      opts.outDir = resolve(REPO_ROOT, needValue(arg, i++))
      opts.outDirExplicit = true
    } else if (arg === '--suite') {
      opts.suites.push(resolve(REPO_ROOT, needValue(arg, i++)))
    } else if (arg === '--filter') {
      opts.filter = needValue(arg, i++)
    } else if (arg === '--timeout') {
      const raw = needValue(arg, i++)
      const num = Number(raw)
      if (!Number.isFinite(num) || num <= 0) {
        throw new Error(`Invalid --timeout value "${raw}"`)
      }
      opts.timeoutMs = num
    } else {
      throw new Error(`Unknown CLI option "${arg}". Pass --help for usage.`)
    }
  }

  return opts
}

function collectTestFiles(suitePaths = []) {
  const roots =
    suitePaths.length > 0 ? suitePaths : [resolve(REPO_ROOT, 'tests', 'e2e', 'suites')]
  const files = []

  const walk = (targetPath, explicit) => {
    if (!existsSync(targetPath)) {
      if (explicit) {
        throw new Error(`Suite path does not exist: ${targetPath}`)
      }
      return
    }
    const entries = readdirSync(targetPath, { withFileTypes: true })
    entries.sort((a, b) => a.name.localeCompare(b.name))
    for (const entry of entries) {
      const full = join(targetPath, entry.name)
      if (entry.isDirectory()) {
        walk(full, explicit)
      } else if (entry.isFile() && entry.name.endsWith('.test.mjs')) {
        files.push(full)
      }
    }
  }

  for (const p of roots) {
    if (!existsSync(p)) {
      if (suitePaths.length > 0) {
        throw new Error(`Suite path does not exist: ${p}`)
      }
      continue
    }
    if (statSync(p).isFile()) {
      files.push(p)
    } else {
      walk(p, suitePaths.length > 0)
    }
  }

  return [...new Set(files)].sort()
}

export async function discoverTests(suitePaths = []) {
  const files = collectTestFiles(suitePaths)
  const loaded = []
  const seenIds = new Set()
  for (const file of files) {
    const tests = await loadTestsFromFile(file)
    for (const test of tests) {
      if (seenIds.has(test.id)) {
        throw new Error(`Duplicate test ID "${test.id}" found in ${file}`)
      }
      seenIds.add(test.id)
      loaded.push(test)
    }
  }
  return sortTestsByTier(loaded)
}

export function sortTestsByTier(tests = []) {
  return [...tests].sort((a, b) => {
    if (a.tier !== b.tier) return a.tier - b.tier
    const fa = String(a.feature || '')
    const fb = String(b.feature || '')
    if (fa !== fb) return fa.localeCompare(fb)
    return String(a.id || '').localeCompare(String(b.id || ''))
  })
}

export function matchesBaseFilters(test, opts) {
  if (opts.tiers?.size > 0 && !opts.tiers.has(test.tier)) return false
  if (opts.features?.size > 0 && !test.features.some((f) => opts.features.has(f))) return false
  if (opts.ids?.size > 0 && !opts.ids.has(String(test.id || '').toUpperCase())) return false
  if (opts.tags?.size > 0) {
    const lowerTags = (test.tags || []).map((t) => String(t).toLowerCase())
    if (!lowerTags.some((t) => opts.tags.has(t))) return false
  }
  if (opts.targetExplicit) {
    if (opts.target === 'both') {
      if (!test.targets.includes('gpui') || !test.targets.includes('electron')) return false
    } else if (!test.targets.includes(opts.target)) {
      return false
    }
  }
  if (opts.filter) {
    const needle = opts.filter.toLowerCase()
    const hay = [
      test.id,
      test.title,
      test.gate,
      test.features.join(','),
      (test.tags || []).join(','),
      relative(REPO_ROOT, test.file)
    ]
      .join(' ')
      .toLowerCase()
    if (!hay.includes(needle)) return false
  }
  return true
}

export function matchesGateFilters(test, opts) {
  if (opts.gates?.length > 0) {
    return matchesGateFilter(test.gate, opts.gates)
  }
  if (opts.runnableOnly) {
    return isRunnableGate(test.gate)
  }
  if (opts.includeGated) {
    return true
  }
  // Explicit --id targets bypass default RUNNABLE_NOW gate restriction unless --runnable-only is set
  if (opts.ids?.size > 0) {
    return true
  }
  return isRunnableGate(test.gate)
}

function forceKillPidTree(pid) {
  if (!Number.isInteger(pid) || pid <= 0) return
  if (!isProcessAlive(pid)) return
  if (process.platform === 'win32') {
    spawnSync('taskkill', ['/PID', String(pid), '/T', '/F'], {
      stdio: 'ignore',
      windowsHide: true,
      timeout: 5000
    })
  } else {
    try {
      process.kill(pid, 'SIGKILL')
    } catch {}
  }
}

async function runWithTimeout(fn, timeoutMs, label, abortController) {
  let timer
  try {
    return await Promise.race([
      Promise.resolve().then(fn),
      new Promise((_, reject) => {
        timer = setTimeout(() => {
          const timeoutErr = new Error(`Test "${label}" timed out after ${timeoutMs}ms`)
          if (abortController && !abortController.signal.aborted) {
            abortController.abort(timeoutErr)
          }
          reject(timeoutErr)
        }, timeoutMs)
      })
    ])
  } finally {
    clearTimeout(timer)
  }
}

function buildMarkdownReport(summary) {
  const lines = [
    '# Twilight Echo GPUI E2E Run Summary',
    '',
    `- **Run ID**: \`${summary.runId}\``,
    `- **Started**: ${summary.startedAt}`,
    `- **Finished**: ${summary.finishedAt}`,
    `- **Duration**: ${summary.durationMs} ms`,
    `- **Build Profile**: \`${summary.filters.buildProfile}\``,
    `- **Foreground Mode**: \`${summary.filters.foreground}\``,
    `- **Summary**: **${summary.summary.passed} passed**, **${summary.summary.failed} failed**, ${summary.summary.skipped} skipped, ${summary.summary.executed} executed (${summary.summary.discovered} discovered)`,
    '',
    '## Breakdown by Tier',
    '',
    '| Tier | Total | Passed | Failed | Duration (ms) |',
    '|---|---:|---:|---:|---:|'
  ]
  for (const tier of VALID_TIERS) {
    const b = summary.byTier[String(tier)] || { total: 0, passed: 0, failed: 0, durationMs: 0 }
    lines.push(`| Tier ${tier} | ${b.total} | ${b.passed} | ${b.failed} | ${b.durationMs} |`)
  }
  lines.push(
    '',
    '## Breakdown by Gate',
    '',
    '| Gate | Executed | Passed | Failed | Skipped |',
    '|---|---:|---:|---:|---:|'
  )
  for (const g of Object.keys(summary.byGate)) {
    const b = summary.byGate[g]
    lines.push(`| \`${g}\` | ${b.total} | ${b.passed} | ${b.failed} | ${b.skipped} |`)
  }
  const failures = summary.results.filter((r) => r.status === 'failed')
  if (failures.length > 0) {
    lines.push('', '## Failures', '')
    for (const f of failures) {
      lines.push(`### ${f.id} — ${f.title}`)
      lines.push(`- **Tier**: ${f.tier} | **Gate**: \`${f.gate}\` | **File**: \`${f.file}\``)
      lines.push(`- **Error**: \`${f.error?.message || 'Unknown error'}\``)
      if (f.error?.stack) {
        lines.push('```text', f.error.stack, '```')
      }
      lines.push('')
    }
  }
  return `${lines.join('\n')}\n`
}

export async function runSuite(opts) {
  if (!process.env.NO_PROXY) process.env.NO_PROXY = 'localhost,127.0.0.1'
  if (!process.env.no_proxy) process.env.no_proxy = 'localhost,127.0.0.1'
  if (opts.foreground) process.env.TWILIGHT_E2E_FOREGROUND = '1'
  if (opts.buildProfile) process.env.TWILIGHT_E2E_BUILD_PROFILE = opts.buildProfile
  globalThis.__TWILIGHT_E2E_RUNNER_ACTIVE = true

  const loaded = await discoverTests(opts.suites)
  const baseMatched = sortTestsByTier(loaded.filter((t) => matchesBaseFilters(t, opts)))
  const selected = sortTestsByTier(baseMatched.filter((t) => matchesGateFilters(t, opts)))
  const skippedByGate = baseMatched.filter((t) => !matchesGateFilters(t, opts))

  if (opts.list) {
    const listing = selected.map((t) => ({
      id: t.id,
      feature: t.feature,
      features: t.features,
      tier: t.tier,
      gate: t.gate,
      foreground: t.foreground,
      targets: t.targets,
      tags: t.tags,
      title: t.title,
      file: relative(REPO_ROOT, t.file)
    }))
    if (opts.json) {
      console.log(
        JSON.stringify(
          {
            discovered: loaded.length,
            selected: listing.length,
            skippedByGate: skippedByGate.length,
            tests: listing
          },
          null,
          2
        )
      )
    } else {
      console.log(`Discovered ${loaded.length} test(s); ${listing.length} matching test(s):`)
      for (const item of listing) {
        console.log(
          `  [T${item.tier}][${item.features.join(',')}][${item.targets.join(',')}][${item.gate}] ${item.id} — ${item.title} (${item.file})`
        )
      }
    }
    return { exitCode: 0, summary: null }
  }

  if (opts.dryRun) {
    const isUnfiltered =
      opts.suites.length === 0 &&
      opts.features.size === 0 &&
      opts.tiers.size === 0 &&
      opts.ids.size === 0 &&
      opts.tags.size === 0 &&
      !opts.filter &&
      !opts.skipThresholds
    const thresholdCheck = isUnfiltered ? validateCoverageThresholds(loaded) : null
    if (thresholdCheck && !thresholdCheck.valid) {
      if (opts.json) {
        console.log(JSON.stringify({ valid: false, thresholdCheck, selected: selected.length }, null, 2))
      } else {
        console.error('[dry-run] N=21 coverage threshold validation FAILED:')
        for (const err of thresholdCheck.errors) console.error(`  - ${err}`)
      }
      return { exitCode: 1, summary: null }
    }
    if (opts.json) {
      console.log(
        JSON.stringify(
          {
            valid: true,
            discovered: loaded.length,
            selected: selected.length,
            skippedByGate: skippedByGate.length,
            thresholdCounts: thresholdCheck?.counts || null
          },
          null,
          2
        )
      )
    } else {
      if (thresholdCheck) {
        const c = thresholdCheck.counts
        console.log(
          `[dry-run] N=21 thresholds satisfied (T1=${c.tier1}, T2=${c.tier2}, T3=${c.tier3}, T4=${c.tier4}, total=${c.total}).`
        )
      }
      console.log(
        `[dry-run] Validated ${loaded.length} test(s); ${selected.length} selected (${skippedByGate.length} skipped by gate).`
      )
    }
    return { exitCode: 0, summary: null }
  }

  if (selected.length === 0) {
    const emptyPayload = {
      error: 'No tests matched active filters',
      discovered: loaded.length,
      selected: 0,
      skippedByGate: skippedByGate.length
    }
    if (opts.json) console.log(JSON.stringify(emptyPayload, null, 2))
    else console.error('No tests matched active filters. Pass --include-gated or --list to inspect.')
    return { exitCode: 1, summary: null }
  }

  const outDir = opts.outDir
  const profilesRoot = join(outDir, 'profiles')
  const visualDir = join(outDir, 'visual')
  mkdirSync(profilesRoot, { recursive: true })
  mkdirSync(visualDir, { recursive: true })

  const runId = new Date().toISOString().replace(/[:.]/g, '-')
  const startedAt = new Date().toISOString()
  const startedMs = Date.now()
  const results = []
  let bailed = false

  let activeTestCleanup = null
  const activePids = new Set()
  const onSignal = async (sig) => {
    if (!opts.json) {
      console.error(`\nReceived ${sig}, cleaning up active test resources...`)
    }
    if (activeTestCleanup) {
      try {
        await activeTestCleanup()
      } catch {}
    }
    for (const pid of activePids) {
      forceKillPidTree(pid)
    }
    process.exit(1)
  }
  process.once('SIGINT', onSignal)
  process.once('SIGTERM', onSignal)

  if (!opts.json) {
    console.log(`Running ${selected.length} E2E test(s) (runId=${runId}, outDir=${outDir})...`)
  }

  try {
    for (let idx = 0; idx < selected.length; idx += 1) {
      const test = selected[idx]
      const safeId = test.id.replace(/[^a-zA-Z0-9._-]+/g, '_')
      const testRunDir = join(profilesRoot, `${String(idx + 1).padStart(3, '0')}-${safeId}`)
      const abortController = new AbortController()
      const ctx = createTestContext({
        test,
        runDir: testRunDir,
        outDir,
        visualDir,
        target: opts.target,
        foreground: opts.foreground,
        buildProfile: opts.buildProfile,
        signal: abortController.signal
      })

      // Track spawned PIDs via ctx driver wrappers for orphan sweep safety net
      const origLaunchDesktop = ctx.gpui.launchDesktop
      ctx.gpui.launchDesktop = async (launchOpts = {}) => {
        const handle = await origLaunchDesktop(launchOpts)
        if (handle?.pid) activePids.add(handle.pid)
        return handle
      }
      const origStartServer = ctx.gpui.startServer
      ctx.gpui.startServer = async (srvOpts = {}) => {
        const handle = await origStartServer(srvOpts)
        if (handle?.pid) activePids.add(handle.pid)
        return handle
      }
      const origLaunchElectron = ctx.electron.launch
      ctx.electron.launch = async (elecOpts = {}) => {
        const handle = await origLaunchElectron(elecOpts)
        if (handle?.pid) activePids.add(handle.pid)
        return handle
      }

      activeTestCleanup = () => ctx.cleanup()
      const timeoutMs = opts.timeoutMs ?? test.timeoutMs
      const t0 = Date.now()
      let status = 'passed'
      let error = null

      try {
        await runWithTimeout(() => test.run(ctx), timeoutMs, test.id, abortController)
      } catch (err) {
        status = 'failed'
        error = {
          message: err?.message || String(err),
          stack: err?.stack || ''
        }
      } finally {
        if (!abortController.signal.aborted) {
          abortController.abort(new Error(`Test "${test.id}" finished`))
        }
        const cleanupErrors = await ctx.cleanup()
        for (const pid of activePids) {
          forceKillPidTree(pid)
        }
        activePids.clear()
        activeTestCleanup = null
        if (cleanupErrors.length > 0 && status === 'passed') {
          status = 'failed'
          error = {
            message: `Cleanup failed: ${cleanupErrors.map((e) => e.message).join('; ')}`,
            stack: cleanupErrors[0]?.stack || ''
          }
        }
      }

      const durationMs = Date.now() - t0
      results.push({
        id: test.id,
        feature: test.feature,
        features: test.features,
        tier: test.tier,
        gate: test.gate,
        foreground: ctx.foreground,
        title: test.title,
        targets: test.targets,
        tags: test.tags,
        file: relative(REPO_ROOT, test.file),
        runDir: testRunDir,
        status,
        durationMs,
        error,
        logs: ctx.getLogs()
      })

      if (!opts.json) {
        const badge = status === 'passed' ? 'PASS' : 'FAIL'
        console.log(
          `[${idx + 1}/${selected.length}] ${badge} ${test.id} [T${test.tier}][${test.gate}] (${durationMs}ms) — ${test.title}`
        )
        if (error) {
          console.error(`    -> ${error.message}`)
        }
      }

      if (status === 'failed' && opts.bail) {
        bailed = true
        break
      }
    }
  } finally {
    process.removeListener('SIGINT', onSignal)
    process.removeListener('SIGTERM', onSignal)
  }

  const finishedAt = new Date().toISOString()
  const durationMs = Date.now() - startedMs
  const passed = results.filter((r) => r.status === 'passed').length
  const failed = results.filter((r) => r.status === 'failed').length

  const byTier = {}
  for (const tier of VALID_TIERS) {
    byTier[String(tier)] = { total: 0, passed: 0, failed: 0, durationMs: 0 }
  }
  const byFeature = {}
  for (const f of ALL_FEATURES) {
    byFeature[f] = { total: 0, passed: 0, failed: 0 }
  }
  const byGate = {}
  for (const g of VALID_GATES) {
    byGate[g] = { total: 0, passed: 0, failed: 0, skipped: 0 }
  }
  for (const r of results) {
    const tBucket = byTier[String(r.tier)]
    if (tBucket) {
      tBucket.total += 1
      tBucket.durationMs += r.durationMs
      if (r.status === 'passed') tBucket.passed += 1
      else tBucket.failed += 1
    }
    for (const f of r.features) {
      const fBucket = byFeature[f]
      if (fBucket) {
        fBucket.total += 1
        if (r.status === 'passed') fBucket.passed += 1
        else fBucket.failed += 1
      }
    }
    if (!byGate[r.gate]) {
      byGate[r.gate] = { total: 0, passed: 0, failed: 0, skipped: 0 }
    }
    byGate[r.gate].total += 1
    if (r.status === 'passed') byGate[r.gate].passed += 1
    else byGate[r.gate].failed += 1
  }
  for (const sk of skippedByGate) {
    if (!byGate[sk.gate]) {
      byGate[sk.gate] = { total: 0, passed: 0, failed: 0, skipped: 0 }
    }
    byGate[sk.gate].skipped += 1
  }

  const visualPairs = loadVisualManifestPairs(visualDir)
  const summary = {
    schemaVersion: 1,
    runId,
    startedAt,
    finishedAt,
    durationMs,
    outDir,
    filters: {
      tiers: [...opts.tiers],
      features: [...opts.features],
      ids: [...opts.ids],
      tags: [...opts.tags],
      gates: [...opts.gates],
      includeGated: opts.includeGated,
      runnableOnly: opts.runnableOnly,
      target: opts.target,
      buildProfile: opts.buildProfile,
      foreground: opts.foreground,
      bail: opts.bail,
      filter: opts.filter
    },
    summary: {
      discovered: loaded.length,
      selected: selected.length,
      executed: results.length,
      passed,
      failed,
      skipped: skippedByGate.length + (selected.length - results.length),
      bailed
    },
    byTier,
    byFeature,
    byGate,
    visualManifestPath: join(visualDir, 'manifest.json'),
    visualPairs,
    results
  }

  writeFileSync(join(outDir, 'summary.json'), `${JSON.stringify(summary, null, 2)}\n`, 'utf8')
  writeFileSync(join(outDir, 'report.md'), buildMarkdownReport(summary), 'utf8')

  if (opts.json) {
    console.log(JSON.stringify(summary, null, 2))
  } else {
    console.log('\nPer-Tier Summary:')
    for (const tier of VALID_TIERS) {
      const b = byTier[String(tier)]
      if (b.total > 0) {
        console.log(
          `  Tier ${tier}: ${b.passed}/${b.total} passed, ${b.failed} failed (${b.durationMs}ms)`
        )
      }
    }
    console.log(
      `Completed ${results.length} test(s): ${passed} passed, ${failed} failed in ${durationMs}ms. Summary: ${join(outDir, 'summary.json')}`
    )
  }

  return {
    exitCode: failed === 0 && results.length > 0 ? 0 : 1,
    summary
  }
}

export async function main(argv = process.argv.slice(2)) {
  const opts = parseArgs(argv)
  if (opts.help) {
    printHelp()
    return 0
  }
  const { exitCode } = await runSuite(opts)
  return exitCode
}

async function flushAndExit(code) {
  const waitFlush = (stream) =>
    new Promise((resolveFlush) => {
      if (!stream || stream.writableEnded || stream.destroyed) {
        resolveFlush()
        return
      }
      stream.write('', () => resolveFlush())
    })
  await Promise.all([waitFlush(process.stdout), waitFlush(process.stderr)])
  process.exit(code)
}

const entryPath = process.argv[1] ? resolve(process.argv[1]) : ''
const selfPath = resolve(fileURLToPath(import.meta.url))
const isEntrypoint =
  Boolean(entryPath) &&
  (process.platform === 'win32'
    ? entryPath.toLowerCase() === selfPath.toLowerCase()
    : entryPath === selfPath)

if (isEntrypoint) {
  main()
    .then((exitCode) => flushAndExit(exitCode))
    .catch((err) => {
      console.error(err?.stack || err?.message || String(err))
      return flushAndExit(1)
    })
}
