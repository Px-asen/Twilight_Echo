'use strict'

const { spawnSync } = require('node:child_process')
const { existsSync } = require('node:fs')
const path = require('node:path')

const REPO_ROOT = path.resolve(__dirname, '..')
const RUNNER_MJS = path.resolve(REPO_ROOT, 'tests', 'e2e', 'run.mjs')
const SELFTEST_MJS = path.resolve(REPO_ROOT, 'tests', 'e2e', 'lib', 'harness-selftest.test.mjs')

function extractWrapperFlags(argv) {
  const out = {
    help: false,
    list: false,
    dryRun: false,
    json: false,
    target: 'all',
    buildProfile: process.env.TWILIGHT_E2E_BUILD_PROFILE || 'auto',
    hasSuiteSelectors: false
  }
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i]
    if (arg === '--help' || arg === '-h') out.help = true
    else if (arg === '--list') out.list = true
    else if (arg === '--dry-run') out.dryRun = true
    else if (arg === '--json') out.json = true
    else if (arg === '--target' && i + 1 < argv.length) {
      out.target = String(argv[++i]).trim().toLowerCase()
    } else if (arg === '--build-profile' && i + 1 < argv.length) {
      out.buildProfile = String(argv[++i]).trim().toLowerCase()
    } else if (arg === '--id' || arg === '--feature' || arg === '--tier' || arg === '--suite') {
      out.hasSuiteSelectors = true
      if (i + 1 < argv.length) i += 1
    }
  }
  return out
}

function checkBinaries(buildProfile) {
  const orderedProfiles =
    buildProfile === 'debug' ? ['debug', 'release'] : ['release', 'debug']

  const findFirst = (relParts) => {
    for (const prof of orderedProfiles) {
      const candidate = path.join(REPO_ROOT, 'target', prof, ...relParts)
      if (existsSync(candidate)) {
        return { found: true, path: candidate, profile: prof }
      }
    }
    const preferred = path.join(REPO_ROOT, 'target', orderedProfiles[0], ...relParts)
    return { found: false, path: preferred, profile: orderedProfiles[0] }
  }

  const gpui = findFirst(['twilight-echo-gpui.exe'])
  const activeProfile = gpui.profile
  const activeDir = path.join(REPO_ROOT, 'target', activeProfile)

  const checkInActiveOrFallback = (relParts, buildCmd) => {
    const primary = path.join(activeDir, ...relParts)
    if (existsSync(primary)) {
      return { found: true, path: primary, buildCmd }
    }
    const fallback = findFirst(relParts)
    return {
      found: fallback.found,
      path: fallback.found ? fallback.path : primary,
      buildCmd
    }
  }

  return {
    activeProfile,
    items: [
      {
        name: 'twilight-echo-gpui.exe',
        required: true,
        ...gpui,
        buildCmd: 'cargo build --locked --offline -p twilight-app --bin twilight-echo-gpui'
      },
      {
        name: 'twilight-audio-engine.dll',
        required: true,
        found: existsSync(path.join(path.dirname(gpui.path), 'twilight-audio-engine.dll')),
        path: path.join(path.dirname(gpui.path), 'twilight-audio-engine.dll'),
        buildCmd: 'Build/copy twilight-audio-engine.dll next to twilight-echo-gpui.exe'
      },
      {
        name: 'twilight-audio-host.exe',
        required: true,
        ...checkInActiveOrFallback(
          ['twilight-audio-host.exe'],
          'cargo build --locked --offline -p tae --bin twilight-audio-host'
        )
      },
      {
        name: 'twilight-plugin-host.exe',
        required: true,
        ...checkInActiveOrFallback(
          ['twilight-plugin-host.exe'],
          'cargo build --locked --offline -p twilight-plugins --bin twilight-plugin-host'
        )
      },
      {
        name: 'twilight-server.exe',
        required: false,
        ...checkInActiveOrFallback(
          ['twilight-server.exe'],
          'cargo build --locked --offline -p twilight-server --bin twilight-server'
        )
      },
      {
        name: 'examples/capture_client.exe',
        required: true,
        ...findFirst(['examples', 'capture_client.exe']),
        buildCmd: 'cargo build --locked --offline -p twilight-app --example capture_client'
      }
    ]
  }
}

function main() {
  const argv = process.argv.slice(2)
  const flags = extractWrapperFlags(argv)
  const env = {
    ...process.env,
    NO_PROXY: process.env.NO_PROXY || 'localhost,127.0.0.1',
    no_proxy: process.env.no_proxy || 'localhost,127.0.0.1'
  }

  // Dedicated offline self-test shortcut when --target harness-selftest is requested directly
  if (flags.target === 'harness-selftest' && !flags.hasSuiteSelectors && !flags.list && !flags.dryRun) {
    const res = spawnSync(process.execPath, ['--test', SELFTEST_MJS], {
      cwd: REPO_ROOT,
      stdio: 'inherit',
      windowsHide: true,
      env
    })
    process.exit(res.status ?? 1)
  }

  const skipPreflight =
    flags.help ||
    flags.list ||
    flags.dryRun ||
    flags.target === 'harness-selftest' ||
    flags.target === 'electron'

  if (!skipPreflight) {
    const diag = checkBinaries(flags.buildProfile)
    if (flags.target === 'server') {
      const srv = diag.items.find((x) => x.name === 'twilight-server.exe')
      if (srv) srv.required = true
    }
    const missingRequired = diag.items.filter((x) => x.required && !x.found)
    const logFn = flags.json ? console.error : console.log
    logFn(`[preflight] Build profile="${flags.buildProfile}" (active=${diag.activeProfile}):`)
    for (const item of diag.items) {
      const tag = item.found ? 'OK     ' : item.required ? 'MISSING' : 'WARN   '
      logFn(`  [${tag}] ${item.name} -> ${item.path}`)
    }
    if (missingRequired.length > 0) {
      console.error('\n[preflight] Missing required GPUI binaries:')
      for (const m of missingRequired) {
        console.error(`  - ${m.name}: ${m.buildCmd}`)
      }
      process.exit(1)
    }
  }

  const res = spawnSync(process.execPath, [RUNNER_MJS, ...argv], {
    cwd: REPO_ROOT,
    stdio: 'inherit',
    windowsHide: true,
    env
  })
  process.exit(res.status ?? 1)
}

main()
