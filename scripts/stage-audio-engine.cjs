const { archiveNativeSymbols, bindShippedSymbols } = require('./diagnostic-symbols.cjs')
const {
  copyFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  rmSync,
  statSync,
  writeFileSync
} = require('node:fs')
const { execFileSync } = require('node:child_process')
const { dirname, join, resolve } = require('node:path')
const { collectImportClosure } = require('./pe-imports.cjs')
const { createAudioCapabilityManifest } = require('./generate-audio-capability-manifest.cjs')
const { createReleaseCapabilityStatus } = require('./verify-release-capability-consistency.cjs')
const { readStagedAudioRuntimeObservation } = require('./staged-audio-runtime-observation.cjs')
const { bundleMacOSRuntimeDependencies } = require('./macos-audio-runtime.cjs')

const root = join(__dirname, '..')
function optionValue(flag) {
  const index = process.argv.indexOf(flag)
  if (index === -1) return { provided: false, value: '' }
  const raw = process.argv[index + 1]
  return { provided: true, value: raw ? resolve(raw) : '' }
}
const buildDirOption = optionValue('--build-dir')
const runtimeDirOption = optionValue('--runtime-dir')
const outputDirOption = optionValue('--output-dir')
const asioX86BuildDirOption = optionValue('--asio-x86-build-dir')
const outputDir = outputDirOption.provided
  ? outputDirOption.value
  : join(root, 'resources', 'audio-engine')
// Update just the engine in an already staged Windows payload.
const gpuiEngineOnly = process.argv.includes('--gpui-engine-only')
const identityPath = join(outputDir, 'native-build-identities.json')
if (
  gpuiEngineOnly &&
  (process.platform !== 'win32' ||
    !buildDirOption.provided ||
    !outputDirOption.provided ||
    !existsSync(identityPath) ||
    !existsSync(join(outputDir, 'twilight-asio-helper.exe')))
) {
  throw new Error(
    '--gpui-engine-only requires --build-dir and --output-dir pointing to a complete, copied Windows runtime'
  )
}
const keptIdentities = gpuiEngineOnly ? JSON.parse(readFileSync(identityPath, 'utf8')) : []
const selectedBuildDir = buildDirOption.value
if (
  (buildDirOption.provided && !selectedBuildDir) ||
  (runtimeDirOption.provided && !runtimeDirOption.value) ||
  (outputDirOption.provided && !outputDirOption.value) ||
  (asioX86BuildDirOption.provided && !asioX86BuildDirOption.value)
) {
  console.error(
    'Usage: node scripts/stage-audio-engine.cjs [--build-dir <path>] [--runtime-dir <toolchain bin>] [--output-dir <path>] [--asio-x86-build-dir <path>]'
  )
  process.exit(1)
}
const defaultMingwBuildDir = join(root, 'audio-engine', 'build', 'mingw-static')
const configuredMingwBuildDir = process.env.TAE_MINGW_BUILD_DIR
  ? resolve(process.env.TAE_MINGW_BUILD_DIR)
  : defaultMingwBuildDir
const buildDirs = selectedBuildDir
  ? [selectedBuildDir]
  : [
      configuredMingwBuildDir,
      defaultMingwBuildDir,
      join(root, 'audio-engine', 'build', 'windows-msvc'),
      join(root, 'audio-engine', 'build', 'default')
    ].filter((directory, index, directories) => directories.indexOf(directory) === index)
const nativeLibrary =
  process.platform === 'win32'
    ? 'twilight-audio-engine.dll'
    : process.platform === 'darwin'
      ? 'libtwilight-audio-engine.dylib'
      : 'libtwilight-audio-engine.so'
const runtimeFiles = [
  nativeLibrary,
  ...(process.platform === 'win32' && !gpuiEngineOnly ? ['twilight-asio-helper.exe'] : [])
]

function findBuildDir() {
  return buildDirs.find((dir) => runtimeFiles.every((file) => existsSync(join(dir, file))))
}

const buildDir = findBuildDir()
if (!buildDir) {
  if (selectedBuildDir) {
    console.error(
      `Selected audio-engine build directory does not contain runtime files: ${selectedBuildDir}`
    )
    process.exit(1)
  }
  console.error(
    `No audio-engine runtime files were found in:\n${buildDirs.join('\n')}\n` +
      'Run the matching audio-engine build first, or provide --build-dir for an explicitly selected build.'
  )
  process.exit(1)
}

if (!gpuiEngineOnly) {
  for (const addon of ['twilight_audio_node.node', 'twilight_image_node.node']) {
    if (existsSync(join(buildDir, addon))) runtimeFiles.push(addon)
  }
}

mkdirSync(outputDir, { recursive: true })

if (process.platform === 'darwin') {
  for (const name of readdirSync(outputDir)) {
    if (name.endsWith('.dylib')) rmSync(join(outputDir, name), { force: true })
  }
}

function findWindowsStripTool() {
  if (process.platform !== 'win32') return null
  for (const dir of toolchainRuntimeDirs()) {
    const candidate = join(dir, 'strip.exe')
    if (existsSync(candidate)) return candidate
  }
  const pathEntries = (process.env.PATH || '').split(';')
  for (const entry of pathEntries) {
    if (!entry) continue
    const candidate = join(entry.trim(), 'strip.exe')
    if (existsSync(candidate)) return candidate
  }
  return null
}

let cachedStripTool
function stripStagedWindowsBinary(target, file) {
  if (process.platform !== 'win32') return
  if (!/^(?:lib)?twilight[-_].*\.(?:dll|node|exe)$/i.test(file)) return
  if (cachedStripTool === undefined) cachedStripTool = findWindowsStripTool()
  if (!cachedStripTool) return
  try {
    execFileSync(cachedStripTool, ['--strip-debug', target], { stdio: 'ignore' })
  } catch {
    // Keep the unstripped binary if the strip utility does not recognize this PE dialect.
  }
}

const stagedSymbolIdentities = []
function stageFile(source, file) {
  const target = join(outputDir, file)
  try {
    copyFileSync(source, target)
  } catch (error) {
    const code = error && typeof error === 'object' && 'code' in error ? error.code : '未知'
    console.error(
      `暂存原生音频文件失败：${file}。请先关闭正在占用旧文件的播放器窗口或后台进程。错误码：${code}`
    )
    process.exit(1)
  }
  let symbols
  if (/^(?:lib)?twilight[-_].*\.(?:dll|node|exe|so|dylib)$/i.test(file)) {
    const tool = findWindowsStripTool()
    symbols = archiveNativeSymbols(source, {
      originalName: file,
      toolDirectory: tool ? require('node:path').dirname(tool) : undefined
    })
  }
  stripStagedWindowsBinary(target, file)
  if (symbols) stagedSymbolIdentities.push(bindShippedSymbols(target, symbols))
  const sizeMiB = (statSync(target).size / 1024 / 1024).toFixed(1)
  console.log(`已暂存原生音频文件：${file}（${sizeMiB} MiB）`)
  return target
}

for (const file of runtimeFiles) {
  stageFile(join(buildDir, file), file)
}

if (process.platform === 'win32' && asioX86BuildDirOption.provided) {
  stageFile(
    join(asioX86BuildDirOption.value, 'twilight-asio-helper-x86.exe'),
    'twilight-asio-helper-x86.exe'
  )
}

if (process.platform === 'darwin') {
  const bundled = bundleMacOSRuntimeDependencies(
    runtimeFiles.map((file) => join(outputDir, file)),
    outputDir
  )
  console.log(
    `已暂存 macOS 音频动态依赖：${bundled.copiedDependencies} 个；` +
      `已验证 ${bundled.verification.binaries} 个 Mach-O 文件`
  )
}

/**
 * Directories that may hold the GNU toolchain runtime DLLs. The compiler
 * recorded in CMakeCache comes first because it is the toolchain that actually
 * produced the artifacts — an unrelated MinGW earlier on PATH ships a different
 * libstdc++ and the addon then fails to load with "The specified procedure could
 * not be found".
 */
function toolchainRuntimeDirs() {
  const candidates = []
  if (runtimeDirOption.value) candidates.push(runtimeDirOption.value)
  if (process.env.TAE_MINGW_RUNTIME_DIR) candidates.push(resolve(process.env.TAE_MINGW_RUNTIME_DIR))
  const cache = join(buildDir, 'CMakeCache.txt')
  if (existsSync(cache)) {
    const compiler = readFileSync(cache, 'utf8').match(/^CMAKE_CXX_COMPILER(?::[^=]*)?=(.+)$/m)?.[1]
    if (compiler) candidates.push(dirname(resolve(compiler.trim())))
  }
  for (const devkitRoot of [process.env.TAE_W64DEVKIT_ROOT, process.env.W64DEVKIT_ROOT]) {
    if (devkitRoot) candidates.push(join(resolve(devkitRoot), 'bin'))
  }
  candidates.push(buildDir)
  return candidates.filter((dir, index, dirs) => dirs.indexOf(dir) === index && existsSync(dir))
}

/**
 * The MinGW build links libstdc++/libgcc/mcfgthread dynamically (the "static" in
 * the windows-mingw-static preset is only the vcpkg triplet), so those DLLs have
 * to sit beside the addon or nothing can dlopen it. Deriving them from the import
 * table keeps staging correct when the toolchain changes its threading model.
 */
function stageWindowsRuntimeDependencies() {
  const searchDirs = toolchainRuntimeDirs()
  const closure = collectImportClosure(
    runtimeFiles.map((file) => join(outputDir, file)),
    (name) => {
      // This is a project-built library, not a reusable toolchain runtime.
      // Refresh it even when a previous staging already contains the DLL.
      const projectSoxr = join(buildDir, name)
      if (name.toLowerCase() === 'libtwilight-soxr.dll' && existsSync(projectSoxr)) {
        return stageFile(projectSoxr, name)
      }
      const staged = join(outputDir, name)
      if (existsSync(staged)) return staged
      for (const dir of searchDirs) {
        const candidate = join(dir, name)
        if (existsSync(candidate)) return stageFile(candidate, name)
      }
      return null
    }
  )
  if (closure.missing.length > 0) {
    console.error(
      [
        '暂存原生音频运行时依赖失败，以下 DLL 在工具链目录里找不到：',
        ...closure.missing.map((entry) => `  ${entry.name}`),
        '已查找：',
        ...searchDirs.map((dir) => `  ${dir}`),
        '设置 W64DEVKIT_ROOT 或 --runtime-dir 指向构建所用工具链的 bin 目录后重试。'
      ].join('\n')
    )
    process.exit(1)
  }
}

if (process.platform === 'win32') {
  stageWindowsRuntimeDependencies()
  if (existsSync(join(outputDir, 'twilight-asio-helper-x86.exe'))) {
    const { verifyAsioHelperPair, testAsioHelpers } = require('./verify-asio-helper-artifacts.cjs')
    // GPUI builds without N-API check the engine via --check-installation.
    if (existsSync(join(outputDir, 'twilight_audio_node.node'))) verifyAsioHelperPair(outputDir)
    else testAsioHelpers(outputDir)
  }
}

// Windows follows PE imports; macOS follows Mach-O imports above. The Linux
// direct SoX target is a project-built sibling rather than a system dependency.
if (process.platform === 'linux' && existsSync(join(buildDir, 'libtwilight-soxr.so'))) {
  stageFile(join(buildDir, 'libtwilight-soxr.so'), 'libtwilight-soxr.so')
}
const soxrLibrary =
  process.platform === 'win32'
    ? 'libtwilight-soxr.dll'
    : process.platform === 'darwin'
      ? 'libtwilight-soxr.dylib'
      : 'libtwilight-soxr.so'
if (existsSync(join(outputDir, soxrLibrary))) {
  // Include the complete small, modified library source and local build wrapper
  // with the LGPL and embedded PFFFT/FFT4G notices, not just a repository link.
  cpSync(
    join(root, 'audio-engine', 'third_party', 'soxr'),
    join(outputDir, 'licenses', 'soxr-0.1.3'),
    { recursive: true }
  )
}

const capabilityManifestPath = join(outputDir, 'audio-capabilities.json')
const binaryCapabilityManifest = createAudioCapabilityManifest({ artifactDir: outputDir })
const runtimeStatus = readStagedAudioRuntimeObservation({
  artifactDir: outputDir,
  manifest: binaryCapabilityManifest
})
const capabilityManifest = createAudioCapabilityManifest({ artifactDir: outputDir, runtimeStatus })
require('node:fs').writeFileSync(
  capabilityManifestPath,
  `${JSON.stringify(capabilityManifest, null, 2)}\n`
)
console.log(`已暂存原生音频能力清单：${capabilityManifestPath}`)
const releaseCapabilityStatusPath = join(outputDir, 'release-capability-status.json')
require('node:fs').writeFileSync(
  releaseCapabilityStatusPath,
  `${JSON.stringify(
    createReleaseCapabilityStatus({ nativeDir: outputDir, manifest: capabilityManifest }),
    null,
    2
  )}\n`
)
console.log(`已暂存发布能力状态：${releaseCapabilityStatusPath}`)

const replaced = new Set(stagedSymbolIdentities.map((entry) => entry.binary))
writeFileSync(
  identityPath,
  JSON.stringify(
    [...keptIdentities.filter((entry) => !replaced.has(entry.binary)), ...stagedSymbolIdentities],
    null,
    2
  )
)
