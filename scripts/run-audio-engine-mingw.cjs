const { spawnSync } = require('node:child_process')
const { existsSync } = require('node:fs')
const { join, resolve } = require('node:path')
const {
  prepareMingwCmakeEnvironment,
  prepareMingwBuildLayout,
  resolveMingwBuildJobs,
  resolveMingwEnvironment,
  validateMingwCTestRegistration,
  validateMingwBuildCommands
} = require('./audio-engine-toolchain.cjs')

const root = resolve(__dirname, '..')
const toolchainEnvironment = resolveMingwEnvironment()
const layout = prepareMingwBuildLayout({ root, env: toolchainEnvironment })
if (!layout.ok) {
  console.error(layout.message)
  process.exit(1)
}

const preflight = prepareMingwCmakeEnvironment({
  buildDir: layout.buildDir,
  env: toolchainEnvironment
})
if (!preflight.ok) {
  console.error(preflight.message)
  process.exit(1)
}

const action = process.argv[2]
const buildJobs = resolveMingwBuildJobs({ env: toolchainEnvironment })
const command =
  action === 'build'
    ? ['cmake', ['--build', layout.buildDir, '--parallel', String(buildJobs)]]
    : action === 'test'
      ? ['ctest', ['--test-dir', layout.buildDir, '--output-on-failure']]
      : null
if (action === 'build') {
  console.log(
    `Building with ${buildJobs} parallel compile job(s) (override with TAE_MINGW_BUILD_JOBS)`
  )
}
if (!command) {
  console.error('Usage: node scripts/run-audio-engine-mingw.cjs <build|test>')
  process.exit(1)
}

const buildToolPreflight = validateMingwBuildCommands({
  env: preflight.environment,
  commands: ['cmake', 'ctest']
})
if (!buildToolPreflight.ok) {
  console.error(buildToolPreflight.message)
  process.exit(1)
}

const ctestRegistration = validateMingwCTestRegistration({
  buildDir: layout.buildDir,
  env: preflight.environment,
  cwd: root
})
if (!ctestRegistration.ok) {
  console.error(ctestRegistration.message)
  if (ctestRegistration.output) console.error(ctestRegistration.output)
  process.exit(ctestRegistration.status || 1)
}

const result = spawnSync(command[0], command[1], {
  cwd: root,
  stdio: 'inherit',
  env: preflight.environment
})
if ((result.status ?? 1) !== 0) process.exit(result.status ?? 1)
if (action === 'build') {
  const stageArgs = [resolve(__dirname, 'stage-audio-engine.cjs'), '--build-dir', layout.buildDir]
  const asioX86BuildDir = resolve(
    process.env.TAE_ASIO_X86_BUILD_DIR ||
      join(root, 'audio-engine', 'build', 'asio-helper-msvc-x86')
  )
  if (process.argv.includes('--with-asio-x86')) {
    const { buildAsioHelper } = require('./build-asio-helper.cjs')
    buildAsioHelper({ arch: 'x86', buildDir: asioX86BuildDir, tests: false })
  }
  if (process.env.TAE_ASIO_X86_BUILD_DIR || existsSync(join(asioX86BuildDir, 'twilight-asio-helper-x86.exe'))) {
    stageArgs.push('--asio-x86-build-dir', asioX86BuildDir)
  }
  // Explicit isolated staging lets validation run while the app owns its DLL.
  // The default still stages into resources/audio-engine for normal builds.
  if (process.env.TAE_AUDIO_ENGINE_STAGE_DIR) {
    stageArgs.push('--output-dir', resolve(process.env.TAE_AUDIO_ENGINE_STAGE_DIR))
  }
  const stage = spawnSync(process.execPath, stageArgs, {
    cwd: root,
    stdio: 'inherit'
  })
  process.exit(stage.status ?? 1)
}
