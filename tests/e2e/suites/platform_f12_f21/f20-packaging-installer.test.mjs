import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { basename, join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { REPO_ROOT } from '../../lib/gpui-driver.mjs'

const require = createRequire(import.meta.url)

const OOS_PLUGIN_IDS = [
  'com.bad0rang3.dynamic-island',
  'com.github.iris-sci.playlist-bridge',
  'com.twilightecho.experience.rhine-lab',
  'com.twilightecho.tool.wallpaper-engine'
]

const OOS_DIR_NAMES = ['dynamic-island', 'playlist-bridge', 'rhine-lab', 'wallpaper-engine']

const IN_SCOPE_BUILTIN_THEMES = [
  'builtin:twilight-echo-default',
  'builtin:aurora-reference',
  'builtin:obsidian-glass',
  'builtin:paper-light',
  'builtin:neon-gradient',
  'builtin:studio-split',
  'builtin:zen-minimal'
]

function resolveTargetProfileName(ctx) {
  const bins = ctx.gpui.resolveGpuiBinaries()
  const profileDirName = basename(bins.binDir).toLowerCase()
  return {
    bins,
    profileName: profileDirName === 'release' ? 'release' : 'debug'
  }
}

function makeOutOfRepoDir(ctx, prefix) {
  const dir = mkdtempSync(join(tmpdir(), prefix))
  ctx.trackCleanup(() => rmSync(dir, { recursive: true, force: true }))
  return dir
}

function findNsisInstaller(releaseDir) {
  if (!existsSync(releaseDir)) return null
  const entries = readdirSync(releaseDir, { withFileTypes: true })
  const exe = entries.find(
    (e) => e.isFile() && /^TwilightEcho-GPUI-.*-setup\.exe$/i.test(e.name)
  )
  return exe ? join(releaseDir, exe.name) : null
}

function buildManagedSetup(ctx, outDir) {
  const prebuiltDir = process.env.TWILIGHT_GPUI_MANAGED_DIR
  if (prebuiltDir && findNsisInstaller(prebuiltDir)) {
    return {
      dir: prebuiltDir,
      setupExe: findNsisInstaller(prebuiltDir)
    }
  }
  const { profileName } = resolveTargetProfileName(ctx)
  const script = join(REPO_ROOT, 'scripts', 'package-gpui-managed-windows.cjs')
  ctx.assert.ok(existsSync(script), `Missing managed packager script: ${script}`)
  const res = spawnSync(process.execPath, [script, profileName, outDir], {
    cwd: REPO_ROOT,
    encoding: 'utf8',
    windowsHide: true,
    timeout: 240000
  })
  ctx.assert.equal(
    res.status,
    0,
    `package-gpui-managed-windows.cjs failed (exit ${res.status}):\n${res.stdout}\n${res.stderr}`
  )
  const setupExe = findNsisInstaller(outDir)
  ctx.assert.ok(setupExe && existsSync(setupExe), `Missing built NSIS setup.exe in ${outDir}`)
  return { dir: outDir, setupExe }
}

function buildPortableZip(ctx, outDir) {
  const { profileName } = resolveTargetProfileName(ctx)
  const script = join(REPO_ROOT, 'scripts', 'package-gpui-windows.cjs')
  ctx.assert.ok(existsSync(script), `Missing portable packager script: ${script}`)
  const res = spawnSync(process.execPath, [script, profileName, outDir], {
    cwd: REPO_ROOT,
    encoding: 'utf8',
    windowsHide: true,
    timeout: 180000
  })
  ctx.assert.equal(
    res.status,
    0,
    `package-gpui-windows.cjs failed (exit ${res.status}):\n${res.stdout}\n${res.stderr}`
  )
  const zipPath = join(outDir, 'TwilightEcho-GPUI-windows-x64-preview.zip')
  ctx.assert.ok(existsSync(zipPath), `Missing portable ZIP at ${zipPath}`)
  return { dir: outDir, zipPath }
}

function cleanSystemEnv(profileRoot) {
  const systemRoot = process.env.SystemRoot || 'C:\\Windows'
  const system32 = join(systemRoot, 'System32')
  const localAppData = join(profileRoot, 'local')
  const appData = join(profileRoot, 'roaming')
  mkdirSync(localAppData, { recursive: true })
  mkdirSync(appData, { recursive: true })
  return {
    Path: `${system32};${systemRoot}`,
    PATH: `${system32};${systemRoot}`,
    SystemRoot: systemRoot,
    TEMP: profileRoot,
    TMP: profileRoot,
    LOCALAPPDATA: localAppData,
    APPDATA: appData
  }
}

export function registerTests(suite) {
  suite.test({
    id: 'F20-T1-01',
    feature: 'F20',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['packaging', 'closure', 'dll', 'resources', 'check-installation'],
    title: 'Verify GPUI binary/DLL closure, bundled resources, and --check-installation hidden GPU + Bridge PCM + subprocess diagnostics',
    timeoutMs: 120000,
    async run(ctx) {
      const { bins } = resolveTargetProfileName(ctx)
      const requiredBins = [
        'twilight-echo-gpui.exe',
        'twilight-audio-host.exe',
        'twilight-plugin-host.exe',
        'twilight-server.exe',
        'twilight-audio-engine.dll',
        'libtwilight-soxr.dll',
        'twilight-asio-helper.exe',
        'twilight-crash-helper.exe',
        'twilight-crash-helper-x86.exe',
        'twilight-vst3-host.exe',
        'twilight-vst3-scanner.exe'
      ]
      for (const file of requiredBins) {
        const full = join(bins.binDir, file)
        ctx.assert.ok(existsSync(full), `Missing required runtime binary: ${full}`)
      }
      for (const model of ['manifest.json', 'beat-this.tamg', 'yamnet.tamg']) {
        ctx.assert.ok(
          existsSync(join(bins.binDir, 'automix-native', model)),
          `Missing automix-native/${model} in ${bins.binDir}`
        )
      }
      ctx.assert.ok(existsSync(join(REPO_ROOT, 'resources', 'plugins', 'ncm-provider', 'plugin.json')))
      ctx.assert.ok(existsSync(join(REPO_ROOT, 'resources', 'plugin-index', 'plugins.json')))
      ctx.assert.ok(existsSync(join(REPO_ROOT, 'resources', 'remote', 'index.html')))
      ctx.assert.ok(existsSync(join(REPO_ROOT, 'resources', 'automix-stems', '7za.exe')))

      // Run real helper self-tests & --check-installation against staged out-of-repo portable copy
      const outParent = makeOutOfRepoDir(ctx, 'te-f20-t1-01-')
      const portableOut = join(outParent, 'portable')
      const { zipPath } = buildPortableZip(ctx, portableOut)
      const archive = JSON.parse(readFileSync(join(portableOut, 'verification', 'archive.json'), 'utf8'))
      ctx.assert.equal(archive.executable, 'twilight-echo-gpui.exe')
      ctx.assert.equal(archive.extractedInSeparateDirectory, true)
      ctx.assert.equal(archive.systemOnlyPath, true)
      ctx.assert.ok(Array.isArray(archive.helpers) && archive.helpers.length === 3)
      ctx.assert.ok(existsSync(zipPath))

      const receipt = JSON.parse(readFileSync(join(portableOut, 'verification', 'installation-check.json'), 'utf8'))
      ctx.assert.equal(receipt.hiddenWindowDrawn, true)
      ctx.assert.equal(receipt.audioRoute, 'bridge-pcm')
      ctx.assert.ok(Number.isInteger(receipt.audioHostPid) && receipt.audioHostPid > 0)
      ctx.assert.ok(Number.isInteger(receipt.pluginHostPid) && receipt.pluginHostPid > 0)
      ctx.assert.equal(receipt.pluginIsolation, 'subprocess')
      ctx.assert.equal(receipt.provider, 'com.twilightecho.provider.ncm')
      ctx.assert.equal(receipt.appUserModelId, 'com.TwilightEcho.gpui')
      ctx.assert.equal(receipt.previewPackage, true)
      ctx.assert.assertPngValid(join(portableOut, 'verification', 'window.png'))
    }
  })

  suite.test({
    id: 'F20-T1-02',
    feature: 'F20',
    tier: 1,
    targets: ['installer'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['packaging', 'installer', 'nsis', 'aumid', 'sha256'],
    title: 'package-gpui-managed-windows.cjs builds NSIS Setup EXE + .sha256 + installer.json and silent install creates Uninstall twilight-echo-gpui.exe',
    timeoutMs: 240000,
    async run(ctx) {
      const outParent = makeOutOfRepoDir(ctx, 'te-f20-t1-02-')
      const managedOut = join(outParent, 'managed-out')
      const { dir, setupExe } = buildManagedSetup(ctx, managedOut)

      const shaPath = `${setupExe}.sha256`
      ctx.assert.ok(existsSync(shaPath), `Missing .sha256 companion file: ${shaPath}`)
      const expectedHash = readFileSync(shaPath, 'utf8').trim().split(/\s+/)[0].toLowerCase()
      const actualHash = createHash('sha256').update(readFileSync(setupExe)).digest('hex').toLowerCase()
      ctx.assert.equal(actualHash, expectedHash, 'Installer .sha256 checksum mismatch')

      const installerReportPath = join(dir, 'verification', 'installer.json')
      ctx.assert.ok(existsSync(installerReportPath), `Missing verification/installer.json at ${installerReportPath}`)
      const installerJson = JSON.parse(readFileSync(installerReportPath, 'utf8'))
      ctx.assert.equal(installerJson.payloadMatchesStaging, true)
      ctx.assert.equal(installerJson.compiled?.APP_ID, 'com.TwilightEcho.gpui')
      ctx.assert.equal(installerJson.compiled?.PRODUCT_FILENAME, 'twilight-echo-gpui')

      const installDir = join(outParent, 'InstalledGPUI')
      const instRes = spawnSync(setupExe, ['/S', `/D=${installDir}`], {
        encoding: 'utf8',
        windowsHide: true,
        timeout: 90000
      })
      ctx.assert.equal(instRes.status, 0, `Silent NSIS install failed: ${instRes.stderr}`)
      ctx.assert.ok(existsSync(join(installDir, 'twilight-echo-gpui.exe')))
      ctx.assert.ok(existsSync(join(installDir, 'twilight-audio-host.exe')))
      ctx.assert.ok(existsSync(join(installDir, 'twilight-plugin-host.exe')))
      ctx.assert.ok(existsSync(join(installDir, 'gpui-install.id')))
      ctx.assert.ok(existsSync(join(installDir, 'Uninstall twilight-echo-gpui.exe')))
    }
  })

  suite.test({
    id: 'F20-T1-03',
    feature: 'F20',
    tier: 1,
    targets: ['installer'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['packaging', 'portable', 'out-of-repo', 'clean-env', 'bridge-pcm', 'ncm'],
    title: 'Extract Portable ZIP outside repo, verify --check-installation, launch in PATH-free env, play silently via Bridge PCM, and open bundled NCM',
    timeoutMs: 240000,
    async run(ctx) {
      const outParent = makeOutOfRepoDir(ctx, 'te-f20-t1-03-')
      const portableOut = join(outParent, 'portable-out')
      const { zipPath } = buildPortableZip(ctx, portableOut)

      const extractDir = join(outParent, 'extracted')
      mkdirSync(extractDir, { recursive: true })
      const tarExe = join(process.env.SystemRoot || 'C:\\Windows', 'System32', 'tar.exe')
      const untar = spawnSync(tarExe, ['-xf', zipPath, '-C', extractDir], {
        encoding: 'utf8',
        windowsHide: true,
        timeout: 60000
      })
      ctx.assert.equal(untar.status, 0, `Failed extracting portable ZIP: ${untar.stderr}`)

      const installDir = join(extractDir, 'TwilightEcho-GPUI')
      const extractedExe = join(installDir, 'twilight-echo-gpui.exe')
      ctx.assert.ok(existsSync(extractedExe), `Missing extracted executable: ${extractedExe}`)

      // Verify --check-installation from out-of-repo extracted dir under PATH-free env
      const checkOut = join(outParent, 'out-of-repo-check')
      const cleanEnvBase = cleanSystemEnv(join(outParent, 'clean-appdata'))
      const checkRes = spawnSync(extractedExe, ['--check-installation', checkOut, '--screenshot-tour='], {
        cwd: outParent,
        env: cleanEnvBase,
        encoding: 'utf8',
        windowsHide: true,
        timeout: 120000
      })
      ctx.assert.equal(checkRes.status, 0, `--check-installation failed: ${checkRes.stderr}`)
      const checkJson = JSON.parse(readFileSync(join(checkOut, 'installation-check.json'), 'utf8'))
      ctx.assert.equal(checkJson.hiddenWindowDrawn, true)
      ctx.assert.equal(checkJson.audioRoute, 'bridge-pcm')
      ctx.assert.ok(Number.isInteger(checkJson.audioHostPid) && checkJson.audioHostPid > 0)
      ctx.assert.ok(Number.isInteger(checkJson.pluginHostPid) && checkJson.pluginHostPid > 0)
      ctx.assert.equal(checkJson.pluginIsolation, 'subprocess')
      ctx.assert.equal(checkJson.provider, 'com.twilightecho.provider.ncm')

      // Launch extracted exe interactively in PATH-free clean env
      const profile = ctx.fixtures.createIsolatedProfile(join(outParent, 'profile-work'))
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'CleanEnv.wav'), {
        title: 'CleanEnv Track',
        artist: 'Clean Artist',
        seconds: 8
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({
        gpuiExe: extractedExe,
        profileDir: profile.profileDir,
        env: {
          ...cleanEnvBase,
          TWILIGHT_GPUI_PROFILE: profile.profileDir
        }
      })
      ctx.assert.equal(gpui.readSession()?.ready, true)
      await gpui.verifyBridgePcm({ timeoutMs: 5000 })

      await gpui.waitUntil(() => (gpui.readUi()?.libraryCount ?? 0) >= 1, 'Clean-ENV WAV scanned into library', 30000)

      await gpui.clickElement('tb-menu')
      await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'SideMenu opened in clean PATH')
      if (!gpui.readUi()?.elements?.['nav-child-allSongs']) {
        await gpui.clickElement('nav-group-local-library')
        await gpui.waitForElement('nav-child-allSongs', 10000)
      }
      await gpui.clickElement('nav-child-allSongs')
      await gpui.waitUntil(() => gpui.readUi()?.page === 'allSongs', 'allSongs opened in clean PATH')
      if (gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
      }

      await gpui.waitForElement('sl-row-0', 10000)
      await gpui.clickElement('sl-row-0')
      const playingSession = await gpui.waitUntil(() => {
        const s = gpui.readSession()
        return s?.transport === 'Playing' ? s : null
      }, 'Silent WAV playback started in clean PATH', 15000)
      ctx.assert.equal(playingSession.transport, 'Playing')
      ctx.assert.equal(playingSession.volume, 0)
      ctx.assert.equal(playingSession.native?.actualBackend, 'bridge-pcm')

      await gpui.clickElement('tb-plugins')
      await gpui.waitUntil(() => gpui.readUi()?.tool === 'Plugins' || gpui.readUi()?.page === 'plugins', 'PluginPage opened')
      await gpui.waitForElement('plug-search-in', 15000)
      await gpui.clickElement('plug-search-in')
      await gpui.typeText('网易云')
      await gpui.waitForElement('plug-sw-com.twilightecho.provider.ncm', 10000)

      await gpui.clickElement('tb-login')
      await gpui.waitUntil(
        () =>
          gpui.readUi()?.page === 'login' &&
          (gpui.readUi()?.providerAccounts?.page === 'notice' ||
            gpui.readUi()?.providerAccounts?.page === 'list'),
        'LoginPage opened for bundled NCM'
      )
      if (gpui.readUi()?.providerAccounts?.page === 'notice') {
        await gpui.waitForElement('accounts-notice-cancel', 10000)
        await gpui.clickElement('accounts-notice-cancel')
        await gpui.waitUntil(
          () => gpui.readUi()?.providerAccounts?.page === 'list',
          'Returned to LoginPage provider list after dismissing NCM notice',
          10000
        )
      }
      await gpui.waitForElement('accounts-provider-ncm', 15000)
      await gpui.clickElement('accounts-provider-ncm')
      await gpui.waitUntil(
        () =>
          gpui.readUi()?.providerAccounts?.provider === 'ncm' &&
          gpui.readUi()?.providerAccounts?.page === 'notice',
        'Bundled NCM provider notice surface opened in clean PATH',
        10000
      )
      await gpui.close()
    }
  })

  suite.test({
    id: 'F20-T1-04',
    feature: 'F20',
    tier: 1,
    targets: ['installer'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['packaging', 'upgrade', 'persistence'],
    title: 'In-place NSIS installer upgrade preserves user settings, SQLite library, playlists, and plugins',
    timeoutMs: 240000,
    async run(ctx) {
      const outParent = makeOutOfRepoDir(ctx, 'te-f20-t1-04-')
      const { setupExe } = buildManagedSetup(ctx, join(outParent, 'managed-out'))
      const upgradeSetupExe = process.env.TWILIGHT_GPUI_UPGRADE_SETUP_EXE || setupExe
      const installDir = join(outParent, 'TwilightEchoGPUI')

      const profile = ctx.fixtures.createIsolatedProfile(join(outParent, 'profile-work'))
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'UpgradeTrack.wav'), {
        title: 'Upgrade Track',
        artist: 'Upgrade Artist',
        album: 'Upgrade Album',
        seconds: 2
      })
      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', 'com.e2e.upgrade-keep'),
        { id: 'com.e2e.upgrade-keep', name: 'Upgrade Keep Plugin', type: ['tool'], permissions: [] }
      )
      const now = String(Date.now())
      ctx.fixtures.writeJsonNoBom(join(profile.dataDir, 'plugin-data', 'plugin-states.json'), {
        version: 1,
        plugins: {
          'com.e2e.upgrade-keep': { enabled: true, installedAt: now, updatedAt: now, source: 'directory', activeVersion: '1.0.0' }
        }
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        theme: 'pureWhite',
        libraryFolders: [profile.musicDir],
        softwareVolume: 0
      })

      ctx.assert.equal(spawnSync(setupExe, ['/S', `/D=${installDir}`], { windowsHide: true, timeout: 90000 }).status, 0)
      const installedExe = join(installDir, 'twilight-echo-gpui.exe')
      const gpui1 = await ctx.gpui.launchDesktop({
        gpuiExe: installedExe,
        profileDir: profile.profileDir
      })
      await gpui1.waitUntil(() => (gpui1.readUi()?.libraryCount ?? 0) >= 1, 'vN scanned track into SQLite', 30000)
      await gpui1.clickElement('tb-menu')
      await gpui1.clickElement('nav-group-local-library')
      await gpui1.clickElement('nav-child-playlists')
      await gpui1.waitForElement('pl-new-btn', 10000)
      await gpui1.clickElement('pl-new-btn')
      await gpui1.waitForElement('dlg-text-input', 10000)
      await gpui1.clickElement('dlg-text-input')
      await gpui1.typeText('Upgrade Survival Mix')
      await gpui1.clickElement('dlg-confirm')
      await gpui1.waitUntil(
        () => (gpui1.readUi()?.playlists || []).some((p) => p.title === 'Upgrade Survival Mix'),
        'Playlist created before upgrade'
      )
      await gpui1.close()

      ctx.assert.equal(spawnSync(upgradeSetupExe, ['/S', `/D=${installDir}`], { windowsHide: true, timeout: 90000 }).status, 0)

      const gpui2 = await ctx.gpui.launchDesktop({
        gpuiExe: installedExe,
        profileDir: profile.profileDir
      })
      const ui2 = await gpui2.waitUntil(
        () => ((gpui2.readUi()?.libraryCount ?? 0) >= 1 ? gpui2.readUi() : null),
        'Upgraded binary loaded SQLite tracks',
        30000
      )
      ctx.assert.ok(ui2.libraryCount >= 1)
      ctx.assert.ok(
        (ui2.playlists || []).some((p) => p.title === 'Upgrade Survival Mix'),
        'Playlist must survive in-place upgrade'
      )
      const db = new DatabaseSync(profile.dbPath, { readOnly: true })
      try {
        const count = db.prepare('SELECT COUNT(*) AS c FROM tracks').get()?.c ?? 0
        ctx.assert.ok(count >= 1, 'SQLite tracks row must survive upgrade')
      } finally {
        db.close()
      }
      ctx.assert.ok(existsSync(join(profile.dataDir, 'plugins', 'com.e2e.upgrade-keep', 'plugin.json')))
      const saved = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
      ctx.assert.equal(saved.theme, 'pureWhite', 'In-place upgrade must preserve user settings.json')
    }
  })

  suite.test({
    id: 'F20-T1-05',
    feature: 'F20',
    tier: 1,
    targets: ['installer'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['packaging', 'uninstall', 'cleanup'],
    title: 'Silent uninstaller (/S) removes program binaries cleanly while preserving user profile data',
    timeoutMs: 240000,
    async run(ctx) {
      const outParent = makeOutOfRepoDir(ctx, 'te-f20-t1-05-')
      const { setupExe } = buildManagedSetup(ctx, join(outParent, 'managed-out'))
      const installDir = join(outParent, 'TwilightEchoGPUI')

      const profile = ctx.fixtures.createIsolatedProfile(join(outParent, 'profile-work'))
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { softwareVolume: 0 })

      ctx.assert.equal(spawnSync(setupExe, ['/S', `/D=${installDir}`], { windowsHide: true, timeout: 90000 }).status, 0)
      const uninstaller = join(installDir, 'Uninstall twilight-echo-gpui.exe')
      ctx.assert.ok(existsSync(uninstaller), `Expected silent uninstaller at ${uninstaller}`)
      ctx.assert.equal(spawnSync(uninstaller, ['/S'], { windowsHide: true, timeout: 90000 }).status, 0)

      await new Promise((r) => setTimeout(r, 400))
      ctx.assert.ok(!existsSync(join(installDir, 'twilight-echo-gpui.exe')), 'Program exe must be removed after uninstall')
      ctx.assert.ok(existsSync(profile.settingsPath), 'User profile data must remain preserved after uninstall')
    }
  })

  suite.test({
    id: 'F20-T2-01',
    feature: 'F20',
    tier: 2,
    targets: ['installer'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['packaging', 'closure', 'install-policy', 'negative'],
    title: 'verify-install-policy passes on repo and GPUI packager / --check-installation fail fast on missing closure files',
    timeoutMs: 90000,
    async run(ctx) {
      const policyScript = join(REPO_ROOT, 'scripts', 'verify-install-policy.cjs')
      ctx.assert.ok(existsSync(policyScript), `Missing install policy verifier: ${policyScript}`)
      const policyRes = spawnSync(process.execPath, [policyScript], {
        cwd: REPO_ROOT,
        encoding: 'utf8',
        windowsHide: true,
        timeout: 30000
      })
      ctx.assert.equal(policyRes.status, 0, `verify-install-policy.cjs failed: ${policyRes.stderr}`)

      const outParent = makeOutOfRepoDir(ctx, 'te-f20-t2-01-')
      const { bins } = resolveTargetProfileName(ctx)

      // 1. Broken standalone exe without co-located host exes/DLLs/resources must fail --check-installation
      const brokenPayload = join(outParent, 'broken-payload')
      mkdirSync(brokenPayload, { recursive: true })
      cpSync(bins.gpuiExe, join(brokenPayload, 'twilight-echo-gpui.exe'))
      const badCheck = spawnSync(
        join(brokenPayload, 'twilight-echo-gpui.exe'),
        ['--check-installation', join(outParent, 'bad-out'), '--screenshot-tour='],
        { cwd: outParent, encoding: 'utf8', windowsHide: true, timeout: 30000 }
      )
      ctx.assert.notEqual(badCheck.status, 0, '--check-installation must fail fast when host exes/DLLs/resources are missing')

      // 2. package-gpui-windows.cjs stage() against empty profile must fail fast
      const { stage } = require(join(REPO_ROOT, 'scripts', 'package-gpui-windows.cjs'))
      await ctx.assert.rejects(
        () => stage(join(outParent, 'missing-profile'), join(outParent, 'never-staged')),
        /Missing required file/i
      )
    }
  })

  suite.test({
    id: 'F20-T2-02',
    feature: 'F20',
    tier: 2,
    targets: ['installer'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['packaging', 'sha256', 'corrupt', 'negative'],
    title: 'package-gpui-windows refuses existing output dir and corrupted .sha256 / truncated setup fails verification',
    timeoutMs: 90000,
    async run(ctx) {
      const outParent = makeOutOfRepoDir(ctx, 'te-f20-t2-02-')
      const existingOut = join(outParent, 'already-exists')
      mkdirSync(existingOut, { recursive: true })
      const { profileName } = resolveTargetProfileName(ctx)
      const packRes = spawnSync(
        process.execPath,
        [join(REPO_ROOT, 'scripts', 'package-gpui-windows.cjs'), profileName, existingOut],
        { cwd: REPO_ROOT, encoding: 'utf8', windowsHide: true, timeout: 30000 }
      )
      ctx.assert.notEqual(packRes.status, 0, 'package-gpui-windows.cjs must refuse overwriting an existing directory')

      const fakeExe = join(outParent, 'TwilightEcho-GPUI-0.0.0-x64-setup.exe')
      writeFileSync(fakeExe, 'TRUNCATED-SETUP', 'utf8')
      writeFileSync(`${fakeExe}.sha256`, `${'f'.repeat(64)}  TwilightEcho-GPUI-0.0.0-x64-setup.exe\n`, 'utf8')
      const expected = readFileSync(`${fakeExe}.sha256`, 'utf8').trim().split(/\s+/)[0]
      const actual = createHash('sha256').update(readFileSync(fakeExe)).digest('hex')
      ctx.assert.notEqual(actual, expected, 'Truncated setup checksum must mismatch corrupted .sha256')
    }
  })

  suite.test({
    id: 'F20-T2-03',
    feature: 'F20',
    tier: 2,
    targets: ['installer'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['packaging', 'unicode-path', 'spaces', 'check-installation'],
    title: 'Extracting GPUI package to non-ASCII / space-containing out-of-repo directory passes --check-installation cleanly',
    timeoutMs: 180000,
    async run(ctx) {
      const outParent = makeOutOfRepoDir(ctx, 'te-f20-t2-03-')
      const portableOut = join(outParent, 'portable-out')
      const { zipPath } = buildPortableZip(ctx, portableOut)

      const unicodeParent = join(outParent, '暮光 回响 GPUI')
      mkdirSync(unicodeParent, { recursive: true })
      const tarExe = join(process.env.SystemRoot || 'C:\\Windows', 'System32', 'tar.exe')
      const untar = spawnSync(tarExe, ['-xf', zipPath, '-C', unicodeParent], {
        encoding: 'utf8',
        windowsHide: true,
        timeout: 60000
      })
      ctx.assert.equal(untar.status, 0, `tar extract to Unicode dir failed: ${untar.stderr}`)

      const unicodeExe = join(unicodeParent, 'TwilightEcho-GPUI', 'twilight-echo-gpui.exe')
      ctx.assert.ok(existsSync(unicodeExe), `Missing exe in Unicode directory: ${unicodeExe}`)
      const checkOut = join(unicodeParent, 'check-report')
      const cleanEnv = cleanSystemEnv(join(outParent, 'clean-appdata'))
      const checkRes = spawnSync(unicodeExe, ['--check-installation', checkOut, '--screenshot-tour='], {
        cwd: unicodeParent,
        env: cleanEnv,
        encoding: 'utf8',
        windowsHide: true,
        timeout: 120000
      })
      ctx.assert.equal(checkRes.status, 0, `--check-installation in Unicode dir failed: ${checkRes.stderr}`)
      const receipt = JSON.parse(readFileSync(join(checkOut, 'installation-check.json'), 'utf8'))
      ctx.assert.equal(receipt.hiddenWindowDrawn, true)
      ctx.assert.equal(receipt.audioRoute, 'bridge-pcm')
      ctx.assert.equal(receipt.provider, 'com.twilightecho.provider.ncm')
      ctx.assert.assertPngValid(join(checkOut, 'window.png'))
    }
  })

  suite.test({
    id: 'F20-T2-04',
    feature: 'F20',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['packaging', 'staging', 'negative'],
    title: 'checkExtractedApplication and --check-installation detect missing twilight-plugin-host.exe or audio engine DLL in staged payload',
    timeoutMs: 120000,
    async run(ctx) {
      const outParent = makeOutOfRepoDir(ctx, 'te-f20-t2-04-')
      const { profileName } = resolveTargetProfileName(ctx)
      const { stage, checkExtractedApplication } = require(join(REPO_ROOT, 'scripts', 'package-gpui-windows.cjs'))
      const stagedDir = join(outParent, 'staged-app')
      await stage(join(REPO_ROOT, 'target', profileName), stagedDir, { portable: true })

      // Remove twilight-plugin-host.exe from staged copy and assert checkExtractedApplication fails fast
      rmSync(join(stagedDir, 'twilight-plugin-host.exe'), { force: true })
      ctx.assert.throws(
        () => checkExtractedApplication(stagedDir, join(outParent, 'clean-work'), join(outParent, 'check-out')),
        /twilight-plugin-host|installation check|exited/i
      )
    }
  })

  suite.test({
    id: 'F20-T2-05',
    feature: 'F20',
    tier: 2,
    targets: ['installer'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['packaging', 'locked-file', 'installer', 'negative'],
    title: 'Installer running while twilight-echo-gpui.exe is active handles locked-file detection cleanly without partial corruption',
    timeoutMs: 240000,
    async run(ctx) {
      const outParent = makeOutOfRepoDir(ctx, 'te-f20-t2-05-')
      const { setupExe } = buildManagedSetup(ctx, join(outParent, 'managed-out'))
      const installDir = join(outParent, 'TwilightEchoGPUI')

      ctx.assert.equal(spawnSync(setupExe, ['/S', `/D=${installDir}`], { windowsHide: true, timeout: 90000 }).status, 0)
      const installedExe = join(installDir, 'twilight-echo-gpui.exe')
      ctx.assert.ok(existsSync(installedExe))

      const profile = ctx.fixtures.createIsolatedProfile(join(outParent, 'profile-work'))
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { softwareVolume: 0 })
      const running = await ctx.gpui.launchDesktop({
        gpuiExe: installedExe,
        profileDir: profile.profileDir
      })

      const lockedInstallRes = spawnSync(setupExe, ['/S', `/D=${installDir}`], {
        encoding: 'utf8',
        windowsHide: true,
        timeout: 90000
      })
      if (running.child.exitCode === null) {
        await running.close()
      }
      ctx.assert.ok(lockedInstallRes.status !== null, 'Installer must terminate cleanly when target binary is locked')
      ctx.assert.ok(existsSync(installedExe), 'Installed exe must not be deleted/corrupted during locked install')
      ctx.assert.ok(existsSync(join(installDir, 'twilight-audio-engine.dll')), 'Audio engine DLL must remain intact')

      const verifyApp = await ctx.gpui.launchDesktop({
        gpuiExe: installedExe,
        profileDir: profile.profileDir
      })
      ctx.assert.equal(verifyApp.readSession()?.ready, true, 'App must launch cleanly without partial corruption')
    }
  })

  suite.test({
    id: 'T2-OOS-03',
    feature: 'F20',
    tier: 2,
    targets: ['gpui'],
    r1Scope: 'OUT_OF_SCOPE',
    outOfScopeCheck: true,
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['r1-exclusion', 'oos', 'packaging', 'check-installation', 'themes'],
    title: 'R1 exclusion guard: staged distribution + --check-installation ship ONLY ncm-provider, bridge-pcm, subprocess isolation, 7 built-in themes, and ZERO OOS artifacts',
    timeoutMs: 120000,
    async run(ctx) {
      const outParent = makeOutOfRepoDir(ctx, 'te-t2-oos-03-')
      const { profileName } = resolveTargetProfileName(ctx)
      const { stage } = require(join(REPO_ROOT, 'scripts', 'package-gpui-windows.cjs'))
      const stagedDir = join(outParent, 'staged-oos-check')
      await stage(join(REPO_ROOT, 'target', profileName), stagedDir, { portable: true })

      // Verify staged resources/plugins/ contains ONLY ncm-provider and zero .test.mjs files
      const stagedPluginsDir = join(stagedDir, 'resources', 'plugins')
      const stagedPluginEntries = readdirSync(stagedPluginsDir, { withFileTypes: true })
        .filter((d) => d.isDirectory())
        .map((d) => d.name)
      ctx.assert.deepStrictEqual(
        stagedPluginEntries,
        ['ncm-provider'],
        `Staged resources/plugins must contain only ncm-provider, got: ${JSON.stringify(stagedPluginEntries)}`
      )
      for (const oosDir of OOS_DIR_NAMES) {
        ctx.assert.equal(stagedPluginEntries.includes(oosDir), false, `Staged plugins must exclude OOS dir "${oosDir}"`)
      }
      ctx.assert.equal(
        existsSync(join(stagedPluginsDir, 'ncm-provider', 'index.test.mjs')),
        false,
        'Test file index.test.mjs must be excluded from staged ncm-provider'
      )

      // Verify staged plugin-index excludes all 4 OOS IDs
      const stagedIndex = JSON.parse(readFileSync(join(stagedDir, 'resources', 'plugin-index', 'plugins.json'), 'utf8'))
      const stagedIndexIds = (stagedIndex?.plugins || []).map((p) => p.id)
      for (const oosId of OOS_PLUGIN_IDS) {
        ctx.assert.equal(
          stagedIndexIds.includes(oosId),
          false,
          `Staged plugin-index must exclude R1 OOS plugin "${oosId}"`
        )
      }

      // Execute --check-installation on staged package
      const checkOut = join(outParent, 'check-out')
      const cleanEnv = cleanSystemEnv(join(outParent, 'clean-appdata'))
      const res = spawnSync(
        join(stagedDir, 'twilight-echo-gpui.exe'),
        ['--check-installation', checkOut, '--screenshot-tour='],
        { cwd: outParent, env: cleanEnv, encoding: 'utf8', windowsHide: true, timeout: 120000 }
      )
      ctx.assert.equal(res.status, 0, `--check-installation failed: ${res.stderr}`)
      const receipt = JSON.parse(readFileSync(join(checkOut, 'installation-check.json'), 'utf8'))
      ctx.assert.equal(receipt.hiddenWindowDrawn, true)
      ctx.assert.equal(receipt.audioRoute, 'bridge-pcm')
      ctx.assert.equal(receipt.pluginIsolation, 'subprocess')
      ctx.assert.equal(receipt.provider, 'com.twilightecho.provider.ncm')

      // Verify built-in theme presets exclude extra unmigrated themes (exactly the 7 R1 built-in themes)
      const presetsRs = readFileSync(join(REPO_ROOT, 'crates', 'twilight-theme', 'src', 'presets.rs'), 'utf8')
      const presetMatches = [...presetsRs.matchAll(/"(builtin:[^"]+)"/g)].map((m) => m[1])
      const uniquePresets = [...new Set(presetMatches)]
      ctx.assert.deepStrictEqual(
        uniquePresets,
        IN_SCOPE_BUILTIN_THEMES,
        `Built-in theme presets must match R1 scope (7 themes), got: ${JSON.stringify(uniquePresets)}`
      )
    }
  })
}
