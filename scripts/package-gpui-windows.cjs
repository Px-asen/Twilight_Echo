'use strict'

// Build a side-by-side candidate from a freshly built Windows profile, then smoke-test
// the extracted archive with neither the repository nor the toolchain on PATH.
const fs = require('node:fs')
const path = require('node:path')
const os = require('node:os')
const { spawn, spawnSync } = require('node:child_process')
const { prepareStemZipDecoder } = require('./prepare-automix-stem-zip-decoder.cjs')
const {
  ASIO_HELPERS,
  verifyAsioHelperFiles,
  testAsioHelpers
} = require('./verify-asio-helper-artifacts.cjs')

const root = path.resolve(__dirname, '..')
const product = 'TwilightEcho-GPUI'
const executable = 'twilight-echo-gpui.exe'
const host = 'twilight-audio-host.exe'
const pluginHost = 'twilight-plugin-host.exe'
const server = 'twilight-server.exe'
const native = [
  'twilight-audio-engine.dll',
  'libtwilight-soxr.dll',
  'msvcp140.dll',
  'vcruntime140.dll',
  'vcruntime140_1.dll',
  ...ASIO_HELPERS.map(([file]) => file),
  'twilight-vst3-scanner.exe',
  'twilight-vst3-host.exe',
  'twilight-crash-helper.exe',
  'twilight-crash-helper-x86.exe'
]
const models = ['manifest.json', 'beat-this.tamg', 'yamnet.tamg']
const fonts = {
  'OFL-Inter.txt': 'Inter-OFL.txt',
  'OFL-SpaceGrotesk.txt': 'SpaceGrotesk-OFL.txt',
  'OFL-Lora.txt': 'ArchiveSerif-OFL.txt',
  'OFL-JetBrainsMono.txt': 'JetBrainsMono-OFL.txt',
  'misans/LICENSE': 'MiSans-Apache-2.0.txt',
  'PrimeIcons-LICENSE': 'PrimeIcons-MIT.txt',
  'Phosphor-LICENSE': 'Phosphor-MIT.txt'
}
function versionFromCargo() {
  const manifest = fs.readFileSync(path.join(root, 'Cargo.toml'), 'utf8')
  const workspace = /^\[workspace\.package\]\s*\n([^[]+)/m.exec(manifest)?.[1]
  const version = /^version\s*=\s*"([^"]+)"/m.exec(workspace || '')?.[1]
  if (!version || !/^\d+\.\d+\.\d+(?:[-+][\w.-]+)*$/.test(version))
    throw new Error('Expected a SemVer workspace.package.version in Cargo.toml.')
  return version
}
function requireFile(file) {
  const stat = fs.statSync(file, { throwIfNoEntry: false })
  if (!stat?.isFile() || !stat.size) throw new Error(`Missing required file: ${file}`)
}
function copyFile(src, dest) {
  requireFile(src)
  fs.mkdirSync(path.dirname(dest), { recursive: true })
  fs.copyFileSync(src, dest, fs.constants.COPYFILE_EXCL)
}
function run(file, args, options = {}) {
  const result = spawnSync(file, args, { encoding: 'utf8', windowsHide: true, ...options })
  if (result.error) throw result.error
  if (result.status !== 0)
    throw new Error(
      `${path.basename(file)} exited ${result.status}: ${result.stderr || result.stdout}`
    )
  return result.stdout
}

// Reads `SizeOfStackReserve` from the PE optional header. The desktop executable
// builds the GPUI element tree recursively on the entry thread, so the default
// 1 MiB reserve exits with STATUS_STACK_OVERFLOW (0xC00000FD) before the first
// window is shown. `crates/twilight-app/build.rs` raises it for every bin.
function stackReserveBytes(file) {
  const header = Buffer.alloc(0x400)
  const fd = fs.openSync(file, 'r')
  try {
    fs.readSync(fd, header, 0, header.length, 0)
  } finally {
    fs.closeSync(fd)
  }
  if (header.readUInt16LE(0) !== 0x5a4d) throw new Error(`${file} is not a PE image`)
  const peOffset = header.readUInt32LE(0x3c)
  const optional = peOffset + 24
  return header.readUInt16LE(optional) === 0x20b
    ? Number(header.readBigUInt64LE(optional + 72))
    : header.readUInt32LE(optional + 72)
}

function stageNativeAudio(audio, dest) {
  verifyAsioHelperFiles(audio)
  const manifest = JSON.parse(fs.readFileSync(path.join(audio, 'audio-capabilities.json'), 'utf8'))
  for (const [file] of ASIO_HELPERS) {
    const entry = manifest.nativeArtifacts.find((item) => item.path === file)
    if (entry?.bytes !== fs.statSync(path.join(audio, file)).size)
      throw new Error(`Missing or stale audio capability entry: ${file}`)
  }
  // Use the same staged runtime as the manifest, not older profile-root copies.
  const files = new Set([...native, ...fs.readdirSync(audio).filter((n) => /\.(dll|exe)$/i.test(n))])
  for (const name of files) copyFile(path.join(audio, name), path.join(dest, name))
}

async function stage(profile, dest, { portable = true } = {}) {
  const res = path.join(root, 'resources')
  const audio = path.join(profile, 'resources', 'audio-engine')
  // Models must stay next to the loaded DLL, not beside the shortcut or the CWD.
  for (const name of models) requireFile(path.join(profile, 'automix-native', name))
  stageNativeAudio(audio, dest)
  for (const name of [executable, host, pluginHost, server])
    copyFile(path.join(profile, name), path.join(dest, name))
  const reserve = stackReserveBytes(path.join(dest, executable))
  if (reserve < 8 * 1024 * 1024)
    throw new Error(
      `${executable} reserves only ${Math.round(reserve / 1024)} KiB of entry-thread stack; ` +
        'the release build exits with STATUS_STACK_OVERFLOW before its first window. ' +
        'Rebuild so crates/twilight-app/build.rs can apply /STACK:33554432.'
    )
  fs.cpSync(path.join(profile, 'automix-native'), path.join(dest, 'automix-native'), {
    recursive: true
  })
  fs.cpSync(path.join(audio, 'licenses'), path.join(dest, 'resources/audio-engine/licenses'), {
    recursive: true
  })
  for (const name of [
    'audio-capabilities.json',
    'release-capability-status.json',
    'native-build-identities.json'
  ])
    copyFile(path.join(audio, name), path.join(dest, 'resources/audio-engine', name))
  for (const name of [
    'index.html',
    'remote.css',
    'remote.js',
    'plugins.json',
    'trusted-publishers.json'
  ]) {
    const dir = name.endsWith('.json') ? 'plugin-index' : 'remote'
    copyFile(path.join(res, dir, name), path.join(dest, 'resources', dir, name))
  }
  requireFile(path.join(res, 'plugins/ncm-provider/plugin.json'))
  fs.cpSync(path.join(res, 'plugins'), path.join(dest, 'resources/plugins'), {
    recursive: true,
    filter: (p) => !/\.test\.[cm]?js$/i.test(p)
  })
  const stems = path.join(dest, 'resources/automix-stems')
  for (const name of ['worker.py', 'probe.py', 'arrangement.py'])
    copyFile(path.join(res, 'automix-stems', name), path.join(stems, name))
  await prepareStemZipDecoder({ root, destination: stems })
  for (const [src, name] of Object.entries(fonts))
    copyFile(path.join(res, 'font', src), path.join(dest, 'resources/font/licenses', name))
  for (const name of ['LICENSE', 'THIRD-PARTY-NOTICES.txt'])
    copyFile(path.join(root, name), path.join(dest, name))
  copyFile(
    path.join(root, 'patches/gpui-0.3.0/gpui/LICENSE-APACHE'),
    path.join(dest, 'resources/licenses/GPUI-Apache-2.0.txt')
  )
  if (portable)
    copyFile(path.join(root, 'docs/GPUI_PORTABLE.md'), path.join(dest, 'gpui-preview.txt'))
}
async function checkExtractedServer(tested, clean, out, cwd, env) {
  const binary = path.join(tested, server)
  const data = path.join(clean, 'server-profile')
  const call = (args) => JSON.parse(run(binary, args, { cwd, env, timeout: 30000 }))
  const initialized = call(['init', '--data', data])
  const daemon = spawn(binary, ['start', '--data', data, '--bridge-only', '--remote-port', '0'], {
    cwd,
    env,
    windowsHide: true,
    stdio: ['ignore', 'pipe', 'pipe']
  })
  let output = ''
  let failure
  daemon.stdout.on('data', (chunk) => {
    output += chunk.toString()
  })
  daemon.stderr.on('data', (chunk) => {
    output += chunk.toString()
  })
  const exited = new Promise((resolve) => {
    daemon.once('error', (error) => {
      failure = error
      resolve()
    })
    daemon.once('close', resolve)
  })
  const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
  let status
  try {
    const deadline = Date.now() + 30000
    while (!status) {
      if (failure || daemon.exitCode !== null)
        throw failure || new Error(`Extracted server exited: ${output}`)
      if (fs.existsSync(path.join(data, 'server-run.json'))) {
        const next = call(['status', '--data', data])
        if (next.phase === 'ready') status = next
      }
      if (Date.now() > deadline) throw new Error(`Extracted server did not become ready: ${output}`)
      if (!status) await pause(100)
    }
    if (!status.bridgeOnly) throw new Error('Package server check must use Bridge PCM')
    call(['health', '--data', data])
    call(['stop', '--data', data])
    await Promise.race([exited, pause(20000)])
    if (daemon.exitCode !== 0) throw new Error(`Extracted server did not stop cleanly: ${output}`)
    const backup = path.join(clean, 'server-backup')
    const restored = path.join(clean, 'server-restored')
    const saved = call(['backup', '--data', data, '--to', backup])
    const recovered = call(['restore', '--from', backup, '--to', restored])
    if (
      !saved.files.length ||
      saved.profileId !== initialized.id ||
      recovered.profileId !== saved.profileId
    )
      throw new Error('Packaged server backup/restore identity mismatch')
    fs.writeFileSync(
      path.join(out, 'server-check.json'),
      JSON.stringify(
        {
          executable: binary,
          ready: true,
          bridgeOnly: true,
          stopped: true,
          exitCode: 0,
          backupFiles: saved.files.length,
          restoredIdentity: true,
          systemOnlyPath: true
        },
        null,
        2
      )
    )
  } finally {
    if (daemon.exitCode === null && !failure) {
      try {
        call(['stop', '--data', data])
      } catch {
        /* Preserve diagnostic output below. */
      }
      await Promise.race([exited, pause(2000)])
      if (daemon.exitCode === null) {
        daemon.kill()
        await exited
      }
    }
    fs.writeFileSync(path.join(out, 'server-runtime.txt'), output)
  }
}
async function checkExtractedApplication(tested, clean, out) {
  const system32 = path.join(process.env.SystemRoot, 'System32')
  const cwd = path.join(clean, 'unrelated working directory')
  fs.mkdirSync(cwd)
  const env = Object.fromEntries(
    Object.entries(process.env).filter(([k]) => !/^(TWILIGHT_|TAE_|PATH$|RUST_LOG$)/i.test(k))
  )
  env.Path = system32 + ';' + process.env.SystemRoot
  env.LOCALAPPDATA = path.join(clean, 'local')
  env.APPDATA = path.join(clean, 'roaming')
  fs.mkdirSync(env.LOCALAPPDATA)
  fs.mkdirSync(env.APPDATA)
  const asio = testAsioHelpers(tested, { cwd, env })
  const vst3 = ['twilight-vst3-scanner', 'twilight-vst3-host'].map(
    (name) => {
      const reply = JSON.parse(
        run(path.join(tested, name + '.exe'), ['--self-test'], { cwd, env, timeout: 10000 })
      )
      if (
        reply.kind !== name ||
        reply.status !== 'ready' ||
        !Number.isInteger(reply.protocolVersion)
      ) {
        throw new Error(`Unexpected self-test from ${name}: ${JSON.stringify(reply)}`)
      }
      return reply
    }
  )
  // Refuse older binaries that would interpret the diagnostic argument as a normal
  // interactive launch. The packager never starts the UI of an unverified build.
  run(path.join(tested, executable), ['--check-installation', out, '--screenshot-tour='], {
    cwd,
    env,
    timeout: 120000
  })
  const receipt = JSON.parse(fs.readFileSync(path.join(out, 'installation-check.json'), 'utf8'))
  if (receipt.asioHelperProtocolVersion !== asio[0].protocolVersion)
    throw new Error('The extracted audio engine and ASIO helpers use different protocols')
  verifyShaderDelivery(receipt)
  if (
    !receipt.hiddenWindowDrawn ||
    receipt.audioRoute !== 'bridge-pcm' ||
    !receipt.audioHostPid ||
    !receipt.pluginHostPid ||
    receipt.pluginIsolation !== 'subprocess' ||
    path.resolve(receipt.executable).toLowerCase() !== path.join(tested, executable).toLowerCase()
  ) {
    throw new Error('The extracted application did not complete the installation check.')
  }
  if (receipt.screenshot) requireFile(path.join(out, receipt.screenshot))
  await checkExtractedServer(tested, clean, out, cwd, env)
  return { helpers: [...asio, ...vst3], receipt }
}
function verifyShaderDelivery(receipt) {
  if (receipt.shaderDelivery !== 'embedded-dxbc') {
    throw new Error(
      'The application does not confirm embedded Windows shaders. Rebuild without runtime_shaders; a successful launch on the developer machine is insufficient.'
    )
  }
}
function verifyExtractedPayload(staged, extracted) {
  const filesUnder = (dir) =>
    fs
      .readdirSync(dir, { recursive: true, withFileTypes: true })
      .filter((entry) => entry.isFile())
      .map((entry) => path.relative(dir, path.join(entry.parentPath, entry.name)))
      .sort()
  const expected = filesUnder(staged)
  const actual = filesUnder(extracted)
  if (actual.length !== expected.length || actual.some((name, index) => name !== expected[index]))
    throw new Error('Extracted archive inventory differs from staged native payload')
  for (const name of expected) {
    if (
      !fs.readFileSync(path.join(staged, name)).equals(fs.readFileSync(path.join(extracted, name)))
    )
      throw new Error(`Extracted archive content differs from staging: ${name}`)
  }
  return expected.length
}
async function packageWindows(profile, output, { manualAcceptance = false } = {}) {
  if (process.platform !== 'win32') throw new Error('This package smoke test requires Windows x64.')
  if (process.arch !== 'x64') throw new Error('The staged audio runtime requires x64.')
  if (fs.existsSync(output)) throw new Error(`Choose a new output directory: ${output}`)
  const parent = path.dirname(output)
  fs.mkdirSync(parent, { recursive: true })
  const work = fs.mkdtempSync(path.join(parent, '.gpui-package-'))
  const appDir = path.join(work, product)
  const version = versionFromCargo()
  const zip = path.join(
    work,
    path.basename(profile) === 'release'
      ? `${product}-${version}-x64-portable.zip`
      : `${product}-windows-x64-preview.zip`
  )
  const system32 = path.join(process.env.SystemRoot, 'System32')
  const tar = path.join(system32, 'tar.exe')
  await stage(profile, appDir)
  run(tar, ['-a', '-cf', zip, '-C', work, product])
  const clean = fs.mkdtempSync(path.join(os.tmpdir(), 'Twilight GPUI unpack '))
  // The candidate is actually extracted and run outside the checkout. Retain this directory
  // on failure so loader messages and partial reports remain diagnosable.
  try {
    run(tar, ['-xf', zip, '-C', clean])
    const tested = path.join(clean, product)
    const payloadFiles = verifyExtractedPayload(appDir, tested)
    const out = path.join(work, 'verification')
    // In the normal check, --check-installation creates its own fresh directory.
    if (manualAcceptance) fs.mkdirSync(out)
    const checked = manualAcceptance
      ? null
      : await checkExtractedApplication(tested, clean, out)
    if (checked && (checked.receipt.appVersion !== version || !checked.receipt.previewPackage))
      throw new Error('Extracted portable application version or profile mode does not match the package')
    fs.writeFileSync(
      path.join(out, 'archive.json'),
      JSON.stringify(
        {
          profile: path.basename(profile),
          version,
          archive: path.basename(zip),
          sizeBytes: fs.statSync(zip).size,
          files: payloadFiles,
          payloadMatchesStaging: true,
          executable: executable,
          extractedInSeparateDirectory: true,
          acceptance: manualAcceptance ? 'pending-manual' : 'development-check-passed',
          applicationExecuted: !manualAcceptance,
          systemOnlyPath: !manualAcceptance,
          helpers: checked?.helpers ?? null
        },
        null,
        2
      )
    )
  } catch (error) {
    throw new Error(
      `Package check failed; extracted files: ${clean}; stage: ${work}. ${error.message}`,
      { cause: error }
    )
  }
  // 'clean' is the exact directory returned by mkdtemp in this invocation.
  if (path.dirname(fs.realpathSync(clean)) !== fs.realpathSync(os.tmpdir()))
    throw new Error('Unexpected extracted directory location')
  fs.rmSync(clean, { recursive: true })
  fs.renameSync(work, output)
  console.log(path.join(output, path.basename(zip)))
}
if (require.main === module) {
  const [, , profile = 'release', output, mode] = process.argv
  if (
    !['debug', 'release'].includes(profile) ||
    !output ||
    (mode && mode !== '--manual-acceptance')
  ) {
    console.error(
      'Usage: node scripts/package-gpui-windows.cjs <release|debug> <new-delivery-directory> [--manual-acceptance]'
    )
    process.exitCode = 2
  } else {
    packageWindows(path.join(root, 'target', profile), path.resolve(output), {
      manualAcceptance: mode === '--manual-acceptance'
    }).catch((error) => {
      console.error(error)
      process.exitCode = 1
    })
  }
}

module.exports = {
  versionFromCargo,
  stage,
  stageNativeAudio,
  checkExtractedApplication,
  checkExtractedServer,
  run,
  executable,
  verifyShaderDelivery,
  verifyExtractedPayload,
  packageWindows
}
