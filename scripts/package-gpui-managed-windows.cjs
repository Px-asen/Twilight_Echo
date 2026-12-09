'use strict'

const assert = require('node:assert/strict')
const crypto = require('node:crypto')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { build, Platform, Arch } = require('electron-builder')
const { stage, checkExtractedApplication, run, executable } = require('./package-gpui-windows.cjs')

const { writeOwnedInventory, exerciseRetentionPolicy } = require('./gpui-managed-files.cjs')

const root = path.resolve(__dirname, '..')
const appId = 'com.TwilightEcho.gpui'
const displayName = 'Twilight Echo GPUI'
const appName = path.basename(executable, '.exe')
const hook = path.join(__dirname, 'gpui-managed-installer.nsh')
const icon = path.join(root, 'build/icon.ico')

function versionFromCargo() {
  const manifest = fs.readFileSync(path.join(root, 'Cargo.toml'), 'utf8')
  const workspace = /^\[workspace\.package\]\s*\n([^[]+)/m.exec(manifest)?.[1]
  const version = /^version\s*=\s*"([^"]+)"/m.exec(workspace || '')?.[1]
  if (!version || require('semver').valid(version) !== version)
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

// The entire native inventory comes from the portable stage, not from packaging globs.
// Keep builder away from the Electron application manifest, custom installer and signing.
async function makeInstaller(profile, scratch, delivery) {
  const projectDir = path.join(scratch, 'builder')
  const prepackaged = path.join(scratch, 'payload')
  const version = versionFromCargo()
  const filename = `TwilightEcho-GPUI-${version}-x64-setup.exe`
  fs.mkdirSync(projectDir)
  fs.writeFileSync(
    path.join(projectDir, 'package.json'),
    JSON.stringify({
      name: appName,
      version,
      description: 'Twilight Echo GPUI music player',
      author: 'Twilight Echo Team'
    })
  )
  await stage(path.join(root, 'target', profile), prepackaged, { portable: false })
  fs.writeFileSync(path.join(prepackaged, 'gpui-install.id'), appId, { flag: 'wx' })
  assert(!fs.existsSync(path.join(prepackaged, 'gpui-preview.txt')))
  writeOwnedInventory(
    path.join(projectDir, 'gpui-owned-files.nsh'),
    filesUnder(prepackaged),
    'Uninstall ' + appName + '.exe'
  )
  let compiled
  await build({
    projectDir,
    prepackaged,
    publish: 'never',
    targets: Platform.WINDOWS.createTarget(['nsis'], Arch.x64),
    config: {
      appId,
      productName: appName,
      electronVersion: require('electron/package.json').version,
      directories: { output: delivery, buildResources: path.join(projectDir, 'no-electron-hooks') },
      compression: profile === 'release' ? 'normal' : 'store',
      artifactName: filename,
      publish: null,
      win: { icon, signAndEditExecutable: false, signExts: ['!.exe'] },
      nsis: {
        include: hook,
        oneClick: true,
        perMachine: false,
        allowElevation: false,
        packElevateHelper: false,
        differentialPackage: false,
        runAfterFinish: true,
        shortcutName: displayName,
        uninstallDisplayName: displayName,
        createDesktopShortcut: false,
        createStartMenuShortcut: true,
        menuCategory: false,
        deleteAppDataOnUninstall: false
      }
    },
    effectiveOptionComputed: async ([d]) => {
      assert.equal(d.APP_ID, appId)
      assert.equal(d.APP_FILENAME, appName)
      assert.equal(d.PRODUCT_FILENAME + '.exe', executable)
      assert.equal(d.SHORTCUT_NAME, displayName)
      assert.equal(d.UNINSTALL_DISPLAY_NAME, displayName)
      assert(d.APP_64 && !d.APP_32 && !d.APP_ARM64 && 'ONE_CLICK' in d && 'RUN_AFTER_FINISH' in d)
      for (const key of [
        'INSTALL_MODE_PER_ALL_USERS',
        'INSTALL_MODE_PER_ALL_USERS_REQUIRED',
        'DELETE_APP_DATA_ON_UNINSTALL',
        'MENU_FILENAME'
      ])
        assert(!(key in d), key)
      compiled = Object.fromEntries(
        [
          'APP_ID',
          'APP_GUID',
          'APP_FILENAME',
          'PRODUCT_FILENAME',
          'UNINSTALL_APP_KEY',
          'UNINSTALL_DISPLAY_NAME',
          'SHORTCUT_NAME',
          'VERSION'
        ].map((k) => [k, d[k]])
      )
      return false
    }
  })
  assert(compiled)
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
  // NSIS target is explicitly unsigned. Never let machine credentials or .env signing hooks participate.
  for (const k of Object.keys(process.env))
    if (/^(?:(?:WIN_)?CSC_|AZURE_|GH_TOKEN$|GITHUB_TOKEN$)/i.test(k)) delete process.env[k]
  process.env.CSC_IDENTITY_AUTO_DISCOVERY = 'false'
  const parent = path.dirname(delivery)
  fs.mkdirSync(parent, { recursive: true })
  const scratch = fs.mkdtempSync(path.join(os.tmpdir(), 'Twilight GPUI managed '))
  const out = fs.mkdtempSync(path.join(parent, '.gpui-setup-'))
  try {
    const { version, filename, prepackaged, compiled, projectDir } = await makeInstaller(
      profile,
      scratch,
      out
    )
    const setup = path.join(out, filename)
    const container = path.join(scratch, 'nsis')
    const installed = path.join(scratch, 'per-user Programs', appName)
    run(seven, ['x', '-y', '-bsp0', `-o${container}`, setup])
    const entries = filesUnder(container)
    const inner = entries.filter((f) => /^app-64\.(7z|zip)$/i.test(path.basename(f)))
    assert.equal(inner.length, 1, 'Missing embedded Windows x64 payload')
    const uninstallName = 'Uninstall ' + appName + '.exe'
    const uninstaller = entries.find((f) => path.basename(f) === uninstallName)
    assert(uninstaller, 'Missing managed uninstaller')
    run(seven, ['x', '-y', '-bsp0', `-o${installed}`, path.join(container, inner[0])])
    const expected = filesUnder(prepackaged)
    assert.deepEqual(
      filesUnder(installed),
      expected,
      'Installed contents differ from staged native payload'
    )
    for (const f of expected) {
      assert(
        fs.readFileSync(path.join(installed, f)).equals(fs.readFileSync(path.join(prepackaged, f))),
        f
      )
    }
    const reportDir = path.join(out, 'verification')
    if (manualAcceptance) fs.mkdirSync(reportDir)
    const { helpers, receipt } = manualAcceptance
      ? { helpers: null, receipt: null }
      : await checkExtractedApplication(installed, scratch, reportDir)
    fs.copyFileSync(path.join(container, uninstaller), path.join(installed, uninstallName))
    const compiler = path.join(
      await require('app-builder-lib/out/targets/nsis/nsisUtil').NSIS_PATH(),
      'Bin',
      'makensis.exe'
    )
    const preservation = manualAcceptance
      ? null
      : exerciseRetentionPolicy({
          scratch,
          installed,
          projectDir,
          hook,
          appId,
          appName,
          owned: [...expected, uninstallName],
          referenceFile: (name) =>
            name === uninstallName
              ? path.join(container, uninstaller)
              : path.join(prepackaged, name),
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
          payload: inner[0],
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
    const compilerLog = path.join(out, 'builder-debug.yml')
    if (fs.existsSync(compilerLog))
      fs.renameSync(compilerLog, path.join(reportDir, 'builder-debug.yml'))
    removeScratch(scratch, os.tmpdir())
    assert(path.dirname(fs.realpathSync(out)) === fs.realpathSync(parent))
    fs.renameSync(out, delivery)
    console.log(path.join(delivery, filename))
  } catch (e) {
    throw new Error(
      `Managed package failed; retained builder output ${out} and scratch ${scratch}: ${e.message}`,
      { cause: e }
    )
  }
}

if (require.main === module)
  main(process.argv[2], process.argv[3], process.argv[4]).catch((e) => {
    console.error(e)
    process.exit(1)
  })
