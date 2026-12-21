'use strict'

const assert = require('node:assert/strict')
const crypto = require('node:crypto')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { stage, checkExtractedApplication, run, executable } = require('./package-gpui-windows.cjs')

const { writeOwnedInventory, exerciseRetentionPolicy } = require('./gpui-managed-files.cjs')

const root = path.resolve(__dirname, '..')
const appId = 'com.TwilightEcho.gpui'
const appName = path.basename(executable, '.exe')
const uninstaller = `Uninstall ${appName}.exe`
const hook = path.join(__dirname, 'gpui-managed-installer.nsh')
const icon = path.join(root, 'build/icon.ico')

function versionFromCargo() {
  const manifest = fs.readFileSync(path.join(root, 'Cargo.toml'), 'utf8')
  const workspace = /^\[workspace\.package\]\s*\n([^[]+)/m.exec(manifest)?.[1]
  const version = /^version\s*=\s*"([^"]+)"/m.exec(workspace || '')?.[1]
  if (!version || !/^\d+\.\d+\.\d+(?:[-+][\w.-]+)*$/.test(version))
    throw new Error('Expected a SemVer workspace.package.version in Cargo.toml.')
  return version
}

function full7zip() {
  const candidates = [
    process.env.SEVENZIP_EXE,
    path.join(process.env.ProgramFiles, '7-Zip/7z.exe'),
    '7z.exe'
  ]
  for (const candidate of candidates.filter(Boolean)) {
    try {
      if (/\bNsis\b/i.test(run(candidate, ['i']))) return candidate
    } catch {
      /* Try the next known location. */
    }
  }
  throw new Error(
    'Set SEVENZIP_EXE to a full Windows 7z.exe with NSIS support (7za is not sufficient).'
  )
}

async function makeInstaller(profile, scratch, delivery, compiler) {
  const projectDir = path.join(scratch, 'nsis-build')
  const prepackaged = path.join(scratch, 'payload')
  const version = versionFromCargo()
  const filename = `TwilightEcho-GPUI-${version}-x64-setup.exe`
  fs.mkdirSync(projectDir)
  await stage(path.join(root, 'target', profile), prepackaged, { portable: false })
  fs.writeFileSync(path.join(prepackaged, 'gpui-install.id'), appId, { flag: 'wx' })
  writeOwnedInventory(
    path.join(projectDir, 'gpui-owned-files.nsh'),
    filesUnder(prepackaged),
    uninstaller
  )
  const compiled = {
    APP_ID: appId,
    PRODUCT_FILENAME: appName,
    APP_FILENAME: appName,
    APP_EXECUTABLE_FILENAME: executable,
    VERSION: version
  }
  const definitions = {
    ...compiled,
    PROJECT_DIR: projectDir,
    PAYLOAD: prepackaged,
    APP_ICON: icon,
    SETUP_EXE: path.join(delivery, filename)
  }
  run(compiler, [
    '-V2',
    '-INPUTCHARSET',
    'UTF8',
    ...(profile === 'debug' ? ['-DSTORE_PAYLOAD'] : []),
    ...Object.entries(definitions).map(([key, value]) => `-D${key}=${value}`),
    path.join(__dirname, 'gpui-managed-setup.nsi')
  ])
  return { version, filename, prepackaged, compiled, projectDir }
}

function filesUnder(dir) {
  return fs
    .readdirSync(dir, { recursive: true, withFileTypes: true })
    .filter((d) => d.isFile())
    .map((d) => path.relative(dir, path.join(d.parentPath, d.name)))
    .sort()
}

function removeScratch(dir, parent) {
  if (path.dirname(fs.realpathSync(dir)) !== fs.realpathSync(parent))
    throw new Error(`Unexpected temp directory location: ${dir}`)
  fs.rmSync(dir, { recursive: true })
}

async function main(profile, delivery, mode) {
  if (mode && mode !== '--manual-acceptance') throw new Error('Unknown packaging mode')
  const manualAcceptance = mode === '--manual-acceptance'
  assert(process.platform === 'win32' && process.arch === 'x64', 'Requires Windows x64.')
  assert(
    ['debug', 'release'].includes(profile) && delivery,
    'Use: node scripts/package-gpui-managed-windows.cjs <release|debug> <new-output-directory>'
  )
  delivery = path.resolve(delivery)
  const seven = full7zip()
  assert(!fs.existsSync(delivery), `Choose a new output directory: ${delivery}`)
  const compiler = process.env.MAKENSIS_EXE || 'makensis.exe'
  const parent = path.dirname(delivery)
  fs.mkdirSync(parent, { recursive: true })
  const scratch = fs.mkdtempSync(path.join(os.tmpdir(), 'Twilight GPUI managed '))
  const out = fs.mkdtempSync(path.join(parent, '.gpui-setup-'))
  try {
    const { version, filename, prepackaged, compiled, projectDir } = await makeInstaller(
      profile,
      scratch,
      out,
      compiler
    )
    const setup = path.join(out, filename)
    const container = path.join(scratch, 'nsis')
    const installed = path.join(scratch, 'per-user Programs', appName)
    run(seven, ['x', '-y', '-bsp0', `-o${container}`, setup])
    const expected = filesUnder(prepackaged)
    const payload = fs.existsSync(path.join(container, '$_OUTDIR'))
      ? path.join(container, '$_OUTDIR')
      : container
    fs.mkdirSync(installed, { recursive: true })
    // 7-Zip can expose WriteUninstaller under its installed name or a generic alias.
    const members = filesUnder(payload).filter(
      (name) =>
        !name.startsWith('$PLUGINSDIR' + path.sep) &&
        name !== uninstaller &&
        !/^uninstall(?:er)?\.exe$/i.test(name)
    )
    assert.deepEqual(members, expected, 'Setup contents differ from staged native payload')
    for (const file of members) {
      const source = path.join(payload, file)
      const destination = path.join(installed, file)
      fs.mkdirSync(path.dirname(destination), { recursive: true })
      fs.copyFileSync(source, destination, fs.constants.COPYFILE_EXCL)
    }
    for (const f of expected)
      assert(fs.readFileSync(path.join(installed, f)).equals(fs.readFileSync(path.join(prepackaged, f))), f)
    const reportDir = path.join(out, 'verification')
    if (manualAcceptance) fs.mkdirSync(reportDir)
    const { helpers, receipt } = manualAcceptance
      ? { helpers: null, receipt: null }
      : await checkExtractedApplication(installed, scratch, reportDir)
    const preservation = manualAcceptance
      ? null
      : exerciseRetentionPolicy({
          scratch,
          installed,
          projectDir,
          hook,
          appId,
          appName,
          owned: expected,
          referenceFile: (name) => path.join(prepackaged, name),
          compiler
        })
    if (receipt) {
      assert.equal(receipt.previewPackage, false, 'Binary must report managed mode')
      assert.equal(receipt.appVersion, version, 'Native version must match the install package')
      assert.equal(
        receipt.appUserModelId,
        compiled.APP_ID,
        'Native and installed Windows identities must agree'
      )
    }
    const checksum = crypto.createHash('sha256')
    for await (const chunk of fs.createReadStream(setup)) checksum.update(chunk)
    fs.writeFileSync(setup + '.sha256', `${checksum.digest('hex')}  ${filename}\n`)
    fs.writeFileSync(
      path.join(reportDir, 'installer.json'),
      JSON.stringify(
        {
          profile,
          version,
          filename,
          sizeBytes: fs.statSync(setup).size,
          compiled,
          payloadFiles: expected.length,
          payloadMatchesStaging: true,
          helpers,
          preservation,
          acceptance: manualAcceptance ? 'pending-manual' : 'development-check-passed',
          applicationExecuted: !manualAcceptance,
          extractedFromActualSetup: true,
          installedInWindows: false,
          signed: false,
          windowsRegistrationTested: false,
          upgradeAndRollbackInVmTested: false
        },
        null,
        2
      )
    )
    removeScratch(scratch, os.tmpdir())
    assert(path.dirname(fs.realpathSync(out)) === fs.realpathSync(parent))
    fs.renameSync(out, delivery)
    console.log(path.join(delivery, filename))
  } catch (e) {
    throw new Error(
      `Managed package failed in ${out} (NSIS files in ${scratch}): ${e.message}`,
      { cause: e }
    )
  }
}

if (require.main === module)
  main(process.argv[2], process.argv[3], process.argv[4]).catch((e) => {
    console.error(e)
    process.exit(1)
  })
