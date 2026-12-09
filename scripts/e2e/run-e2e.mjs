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
} from '../../tests/e2e/lib/harness.mjs'
import { VALID_BUILD_PROFILES } from '../../tests/e2e/lib/gpui-driver.mjs'
import { loadVisualManifestPairs } from '../../tests/e2e/lib/visual-parity.mjs'

const __dirname = dirname(fileURLToPath(import.meta.url))
const REPO_ROOT = resolve(__dirname, '..', '..')

function printHelp() {
  console.log(`Usage: node scripts/e2e/run-e2e.mjs [options]

Options:
  --tier <1|2|3|4|all>              Filter by tier (comma-separated or repeatable; default: all)
  --feature <F01..F21>              Filter by feature ID (comma-separated or repeatable; default: all)
  --target <target>                 Filter by target: gpui|electron|both|server|installer|harness-selftest
  --runnable-only                   Run only tests whose gate starts with RUNNABLE_NOW
  --gate <prefix-or-exact>          Filter by gate (repeatable or comma-separated, e.g. GATED_M1)
  --foreground                      Enable foreground window focus, CopyFromScreen & SendInput hotkeys
  --build-profile <release|debug|auto> Preferred GPUI/server build profile (default: auto)
  --skip-thresholds                 Skip full N=21 coverage threshold validation during --dry-run
  --format <json|md|both>           Report output format (default: both)
  --dry-run                         Discover and validate tests without executing (exit 0)
  --list                            List matching tests without executing (exit 0)
  --suite <path>                    Test file or directory (repeatable; default: tests/e2e/suites)
  --filter <substr>                 Substring match against id, title, tags, gate, or file path
  --timeout <ms>                    Override per-test timeout in milliseconds
  --out-dir <path>                  Output directory for reports & artifacts (default: .cache/e2e)
  --help, -h                        Show this help message`)
}

export function parseArgs(argv) {
  const opts = {
    tiers: new Set(),
    features: new Set(),
    target: 'all',
    targetExplicit: false,
    runnableOnly: false,
    gates: [],
    foreground: process.env.TWILIGHT_E2E_FOREGROUND === '1',
    buildProfile: process.env.TWILIGHT_E2E_BUILD_PROFILE || 'auto',
    skipThresholds: false,
    format: 'both',
    dryRun: false,
    list: false,
    suites: [],
    filter: null,
    timeoutMs: null,
    outDir: resolve(REPO_ROOT, '.cache', 'e2e'),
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
    } else if (arg === '--dry-run') {
      opts.dryRun = true
    } else if (arg === '--list') {
      opts.list = true
    } else if (arg === '--runnable-only') {
      opts.runnableOnly = true
    } else if (arg === '--foreground') {
      opts.foreground = true
    } else if (arg === '--skip-thresholds') {
      opts.skipThresholds = true
    } else if (arg === '--gate') {
      const val = needValue(arg, i++)
      for (const token of val.split(',').map((s) => s.trim()).filter(Boolean)) {
        opts.gates.push(token)
      }
    } else if (arg === '--build-profile') {
      const val = needValue(arg, i++).toLowerCase()
      if (!VALID_BUILD_PROFILES.includes(val)) {
        throw new Error(
          `Invalid --build-profile value "${val}" (expected ${VALID_BUILD_PROFILES.join('|')})`
        )
      }
      opts.buildProfile = val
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
    } else if (arg === '--target') {
      const val = needValue(arg, i++).toLowerCase()
      if (!VALID_TARGETS.includes(val)) {
        throw new Error(
          `Invalid --target value "${val}" (expected ${VALID_TARGETS.join('|')})`
        )
      }
      opts.target = val
      opts.targetExplicit = true
    } else if (arg === '--format') {
      const val = needValue(arg, i++).toLowerCase()
      if (!['json', 'md', 'both'].includes(val)) {
        throw new Error(`Invalid --format value "${val}" (expected json|md|both)`)
      }
      opts.format = val
    } else if (arg === '--suite') {
      const val = needValue(arg, i++)
      opts.suites.push(resolve(REPO_ROOT, val))
    } else if (arg === '--filter') {
      opts.filter = needValue(arg, i++)
    } else if (arg === '--timeout') {
      const raw = needValue(arg, i++)
      const num = Number(raw)
      if (!Number.isFinite(num) || num <= 0) {
        throw new Error(`Invalid --timeout value "${raw}"`)
      }
      opts.timeoutMs = num
    } else if (arg === '--out-dir') {
      opts.outDir = resolve(REPO_ROOT, needValue(arg, i++))
    } else {
      throw new Error(`Unknown CLI option "${arg}". Pass --help for usage.`)
    }
  }

  return opts
}

function collectTestFiles(suitePaths) {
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

export function matchesBaseFilters(test, opts) {
  if (opts.tiers.size > 0 && !opts.tiers.has(test.tier)) return false
  if (opts.features.size > 0 && !test.features.some((f) => opts.features.has(f))) return false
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
      test.tags.join(','),
      relative(REPO_ROOT, test.file)
    ]
      .join(' ')
      .toLowerCase()
    if (!hay.includes(needle)) return false
  }
  return true
}

function matchesGateFilters(test, opts) {
  if (opts.runnableOnly && !isRunnableGate(test.gate)) return false
  if (opts.gates.length > 0 && !matchesGateFilter(test.gate, opts.gates)) return false
  return true
}

function buildMarkdownReport(report) {
  const lines = [
    '# Twilight Echo GPUI E2E Test Report',
    '',
    `- **Run ID**: \`${report.runId}\``,
    `- **Started**: ${report.startedAt}`,
    `- **Finished**: ${report.finishedAt}`,
    `- **Duration**: ${report.durationMs} ms`,
    `- **Target Filter**: \`${report.filters.target}\``,
    `- **Build Profile**: \`${report.filters.buildProfile}\``,
    `- **Foreground Mode**: \`${report.filters.foreground}\``,
    `- **Summary**: **${report.summary.passed} passed**, **${report.summary.failed} failed**, ${report.summary.skipped} skipped (gated), ${report.summary.total} executed (${report.summary.discovered} discovered)`,
    '',
    '## Breakdown by Gate',
    '',
    '| Gate | Executed | Passed | Failed | Skipped (Gated) |',
    '|---|---:|---:|---:|---:|'
  ]
  for (const gate of VALID_GATES) {
    const bucket = report.byGate[gate] || { total: 0, passed: 0, failed: 0, skipped: 0 }
    lines.push(
      `| \`${gate}\` | ${bucket.total} | ${bucket.passed} | ${bucket.failed} | ${bucket.skipped} |`
    )
  }

  lines.push(
    '',
    '## Breakdown by Tier',
    '',
    '| Tier | Total | Passed | Failed |',
    '|---|---:|---:|---:|'
  )
  for (const tier of VALID_TIERS) {
    const bucket = report.byTier[String(tier)] || { total: 0, passed: 0, failed: 0 }
    lines.push(`| Tier ${tier} | ${bucket.total} | ${bucket.passed} | ${bucket.failed} |`)
  }

  lines.push('', '## Breakdown by Feature (F01–F21)', '', '| Feature | Total | Passed | Failed |', '|---|---:|---:|---:|')
  for (const f of ALL_FEATURES) {
    const bucket = report.byFeature[f] || { total: 0, passed: 0, failed: 0 }
    if (bucket.total > 0 || report.filters.features.includes(f)) {
      lines.push(`| ${f} | ${bucket.total} | ${bucket.passed} | ${bucket.failed} |`)
    }
  }

  if (report.visualPairs.length > 0) {
    lines.push(
      '',
      '## Visual Parity Manifest Summary',
      '',
      `Manifest: \`${report.visualManifestPath}\``,
      '',
      '| Scene ID | Feature | Size | Dimensions Match | Changed Pixels | Changed Ratio |',
      '|---|---|---|---|---:|---:|'
    )
    for (const pair of report.visualPairs) {
      const size = pair.width && pair.height ? `${pair.width}x${pair.height}` : 'mismatch'
      const ratio = pair.changedRatio != null ? `${(pair.changedRatio * 100).toFixed(2)}%` : 'n/a'
      lines.push(
        `| \`${pair.sceneId}\` | ${pair.feature || '-'} | ${size} | ${pair.dimensionsMatch ? 'yes' : 'NO'} | ${pair.changedPixels ?? 'n/a'} | ${ratio} |`
      )
    }
  }

  const failures = report.results.filter((r) => r.status === 'failed')
  if (failures.length > 0) {
    lines.push('', '## Failures', '')
    for (const fail of failures) {
      lines.push(`### ${fail.id} — ${fail.title}`)
      lines.push(
        `- **Feature**: ${fail.features.join(', ')} | **Tier**: ${fail.tier} | **Gate**: \`${fail.gate}\` | **File**: \`${fail.file}\``
      )
      lines.push(`- **Error**: \`${fail.error?.message || 'Unknown error'}\``)
      if (fail.error?.stack) {
        lines.push('```text', fail.error.stack, '```')
      }
      lines.push('')
    }
  }

  return `${lines.join('\n')}\n`
}

async function runWithTimeout(fn, timeoutMs, label, abortController = null) {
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

async function main() {
  const opts = parseArgs(process.argv.slice(2))
  if (opts.help) {
    printHelp()
    return 0
  }

  if (opts.foreground) {
    process.env.TWILIGHT_E2E_FOREGROUND = '1'
  }
  if (opts.buildProfile) {
    process.env.TWILIGHT_E2E_BUILD_PROFILE = opts.buildProfile
  }
  globalThis.__TWILIGHT_E2E_RUNNER_ACTIVE = true

  const files = collectTestFiles(opts.suites)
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

  const baseMatched = loaded.filter((t) => matchesBaseFilters(t, opts))
  const selected = baseMatched.filter((t) => matchesGateFilters(t, opts))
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
    if (opts.format === 'json') {
      console.log(JSON.stringify(listing, null, 2))
    } else {
      console.log(`Discovered ${listing.length} matching test(s):`)
      for (const item of listing) {
        console.log(
          `  [T${item.tier}][${item.features.join(',')}][${item.targets.join(',')}][${item.gate}] ${item.id} — ${item.title} (${item.file})`
        )
      }
    }
    return 0
  }

  if (opts.dryRun) {
    const isFullDryRun =
      opts.suites.length === 0 &&
      opts.features.size === 0 &&
      opts.tiers.size === 0 &&
      !opts.filter &&
      !opts.runnableOnly &&
      opts.gates.length === 0 &&
      !opts.skipThresholds

    if (isFullDryRun) {
      const check = validateCoverageThresholds(loaded)
      if (!check.valid) {
        console.error('[dry-run] N=21 coverage threshold validation FAILED:')
        for (const err of check.errors) {
          console.error(`  - ${err}`)
        }
        return 1
      }
      console.log(
        `[dry-run] N=21 thresholds satisfied (T1=${check.counts.tier1}, T2=${check.counts.tier2}, T3=${check.counts.tier3}, T4=${check.counts.tier4}, total=${check.counts.total}).`
      )
    }

    console.log(
      `[dry-run] Validated ${loaded.length} test(s); ${selected.length} match active filters (${skippedByGate.length} skipped by gate filter).`
    )
    for (const item of selected) {
      console.log(
        `  [T${item.tier}][${item.features.join(',')}][${item.gate}] ${item.id} — ${item.title} (timeout=${opts.timeoutMs ?? item.timeoutMs}ms)`
      )
    }
    return 0
  }

  mkdirSync(opts.outDir, { recursive: true })
  const runId = new Date().toISOString().replace(/[:.]/g, '-')
  const runRoot = join(opts.outDir, 'runs', runId)
  const visualDir = join(opts.outDir, 'visual')
  mkdirSync(runRoot, { recursive: true })

  const startedAt = new Date().toISOString()
  const startedMs = Date.now()
  const results = []

  console.log(`Running ${selected.length} E2E test(s) (runId=${runId})...`)

  for (let idx = 0; idx < selected.length; idx += 1) {
    const test = selected[idx]
    const safeId = test.id.replace(/[^a-zA-Z0-9._-]+/g, '_')
    const testRunDir = join(runRoot, `${String(idx + 1).padStart(3, '0')}-${safeId}`)
    const abortController = new AbortController()
    const ctx = createTestContext({
      test,
      runDir: testRunDir,
      outDir: opts.outDir,
      visualDir,
      target: opts.target,
      foreground: opts.foreground,
      buildProfile: opts.buildProfile,
      signal: abortController.signal
    })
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
      status,
      durationMs,
      error,
      logs: ctx.getLogs()
    })

    const badge = status === 'passed' ? 'PASS' : 'FAIL'
    console.log(
      `[${idx + 1}/${selected.length}] ${badge} ${test.id} [${test.gate}] (${durationMs}ms) — ${test.title}`
    )
    if (error) {
      console.error(`    -> ${error.message}`)
    }
  }

  const finishedAt = new Date().toISOString()
  const durationMs = Date.now() - startedMs
  const passed = results.filter((r) => r.status === 'passed').length
  const failed = results.filter((r) => r.status === 'failed').length

  const byTier = {}
  for (const tier of VALID_TIERS) {
    byTier[String(tier)] = { total: 0, passed: 0, failed: 0 }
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
  const report = {
    schemaVersion: 2,
    runId,
    startedAt,
    finishedAt,
    durationMs,
    filters: {
      tiers: [...opts.tiers],
      features: [...opts.features],
      target: opts.target,
      runnableOnly: opts.runnableOnly,
      gates: [...opts.gates],
      foreground: opts.foreground,
      buildProfile: opts.buildProfile,
      filter: opts.filter
    },
    summary: {
      total: results.length,
      passed,
      failed,
      skipped: skippedByGate.length,
      discovered: loaded.length
    },
    byGate,
    byTier,
    byFeature,
    visualManifestPath: join(visualDir, 'manifest.json'),
    visualPairs,
    results
  }

  if (opts.format === 'json' || opts.format === 'both') {
    writeFileSync(join(opts.outDir, 'report.json'), `${JSON.stringify(report, null, 2)}\n`, 'utf8')
  }
  if (opts.format === 'md' || opts.format === 'both') {
    writeFileSync(join(opts.outDir, 'report.md'), buildMarkdownReport(report), 'utf8')
  }

  console.log(
    `Completed ${results.length} test(s): ${passed} passed, ${failed} failed in ${durationMs}ms.`
  )
  return failed === 0 && results.length > 0 ? 0 : 1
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
