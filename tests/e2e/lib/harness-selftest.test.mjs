import assert from 'node:assert/strict'
import { spawn, spawnSync } from 'node:child_process'
import { createHash, verify as cryptoVerify } from 'node:crypto'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, utimesSync, writeFileSync } from 'node:fs'
import http from 'node:http'
import { createRequire } from 'node:module'
import net from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { after, describe, it } from 'node:test'
import { DatabaseSync } from 'node:sqlite'
import tls from 'node:tls'
import {
  CdpClient,
  createCdpTargetWrapper,
  findCdpTargetByUrl,
  findWindowHandleMatch,
  launchElectron,
  parseNativeWindowHandle,
  resolveCompanionCapturePlan,
  validateCapturedWindowResult
} from './electron-driver.mjs'
import * as fixtures from './fixtures.mjs'
import {
  createGpuiElementHelpers,
  ensureSilentVolumeInSettings,
  isForegroundMode,
  isProcessAlive,
  isStaleTitleBarMenuRect,
  parseHotkeyCombo,
  pickElementRect,
  rectsMatchWithinTolerance,
  resolveGpuiBinaries,
  runCaptureClient,
  terminateChildProcess
} from './gpui-driver.mjs'
import * as loopback from './loopback.mjs'
import {
  ALL_FEATURES,
  FEATURE_COUNT,
  VALID_GATES,
  VALID_TARGETS,
  createAssert,
  createTestContext,
  normalizeFeatureId,
  normalizeTestDescriptor,
  validateCoverageThresholds
} from './harness.mjs'
import {
  DESKTOP_1800X1200_144DPI_PRESET,
  NARROW_760X692_PRESET,
  captureDualEndPair,
  compareDualEndPair,
  computePhysicalViewport,
  inspectPng,
  resolveCaptureMethod,
  resolveVisualPreset
} from './visual-parity.mjs'
import { matchesBaseFilters, parseArgs } from '../../../scripts/e2e/run-e2e.mjs'
import * as unifiedRunner from '../run.mjs'

const require = createRequire(import.meta.url)
const { PNG } = require('pngjs')

function makeTestPng(filePath, width, height, rgba = [64, 128, 255, 255]) {
  const png = new PNG({ width, height })
  for (let i = 0; i < png.data.length; i += 4) {
    png.data[i] = rgba[0]
    png.data[i + 1] = rgba[1]
    png.data[i + 2] = rgba[2]
    png.data[i + 3] = rgba[3]
  }
  writeFileSync(filePath, PNG.sync.write(png))
  return filePath
}

if (!globalThis.__TWILIGHT_E2E_RUNNER_ACTIVE) {
  const scratchRoot = mkdtempSync(join(tmpdir(), 'twilight-e2e-selftest-'))
  after(() => {
    rmSync(scratchRoot, { recursive: true, force: true })
  })

  describe('E2E Harness Offline Self-Tests', () => {
    it('enforces ALL_FEATURES N=21, VALID_TARGETS, VALID_GATES, and normalizeTestDescriptor', () => {
      assert.equal(FEATURE_COUNT, 21)
      assert.equal(ALL_FEATURES.length, 21)
      assert.equal(ALL_FEATURES[0], 'F01')
      assert.equal(ALL_FEATURES[20], 'F21')

      assert.equal(normalizeFeatureId('f1'), 'F01')
      assert.equal(normalizeFeatureId('F21'), 'F21')
      assert.throws(() => normalizeFeatureId('F00'), /out of range/i)
      assert.throws(() => normalizeFeatureId('F22'), /out of range/i)
      assert.throws(() => normalizeFeatureId('F30'), /out of range/i)

      for (const expectedTarget of ['gpui', 'electron', 'both', 'server', 'installer', 'harness-selftest']) {
        assert.ok(VALID_TARGETS.includes(expectedTarget), `Missing target ${expectedTarget}`)
      }
      for (const expectedGate of [
        'RUNNABLE_NOW (Reference/SelfCheck)',
        'RUNNABLE_NOW (GPUI Core)',
        'GATED_M1',
        'GATED_M2',
        'GATED_M3',
        'GATED_M4',
        'GATED_M5',
        'GATED_M6',
        'GATED_FINAL'
      ]) {
        assert.ok(VALID_GATES.includes(expectedGate), `Missing gate ${expectedGate}`)
      }

      assert.throws(
        () =>
          normalizeTestDescriptor({
            id: 'NO-GATE-01',
            feature: 'F01',
            tier: 1,
            title: 'Missing gate',
            async run() {}
          }),
        /missing or invalid gate/i
      )

      const norm = normalizeTestDescriptor({
        id: 'F01-T1-01',
        feature: 'F01',
        tier: 1,
        target: 'both',
        gate: 'RUNNABLE_NOW (GPUI Core)',
        foreground: true,
        title: 'Normalized descriptor',
        async fn() {}
      })
      assert.deepEqual(norm.targets, ['gpui', 'electron'])
      assert.equal(norm.gate, 'RUNNABLE_NOW (GPUI Core)')
      assert.equal(norm.foreground, true)
      assert.equal(typeof norm.run, 'function')
    })

    it('validates N=21 coverage thresholds (105 T1, 105 T2, 21 T3, 11 T4)', () => {
      const validSet = []
      for (const f of ALL_FEATURES) {
        for (let i = 1; i <= 5; i += 1) {
          validSet.push({ id: `${f}-T1-0${i}`, feature: f, features: [f], tier: 1 })
          validSet.push({ id: `${f}-T2-0${i}`, feature: f, features: [f], tier: 2 })
        }
        validSet.push({ id: `T3-${f}`, feature: f, features: [f], tier: 3 })
      }
      for (let i = 1; i <= 11; i += 1) {
        validSet.push({ id: `T4-${i}`, feature: 'F01', features: ['F01', 'F21'], tier: 4 })
      }

      const passRes = validateCoverageThresholds(validSet)
      assert.equal(passRes.valid, true, passRes.errors.join('; '))
      assert.equal(passRes.counts.tier1, 105)
      assert.equal(passRes.counts.tier2, 105)
      assert.equal(passRes.counts.tier3, 21)
      assert.equal(passRes.counts.tier4, 11)

      const missingT2 = validSet.filter((t) => t.id !== 'F21-T2-05')
      const failRes = validateCoverageThresholds(missingT2)
      assert.equal(failRes.valid, false)
      assert.ok(failRes.errors.some((e) => e.includes('F21') && e.includes('Tier 2')))

      const missingT4 = validSet.slice(0, validSet.length - 1)
      const failT4 = validateCoverageThresholds(missingT4)
      assert.equal(failT4.valid, false)
      assert.ok(failT4.errors.some((e) => e.includes('Tier 4')))
    })

    it('isolates context directories, UTF-8 no-BOM settings, and silent audio defaults', async () => {
      const runDir = join(scratchRoot, 'ctx-run')
      const outDir = join(scratchRoot, 'ctx-out')
      const ctx = createTestContext({
        test: { id: 'SELFTEST-CTX', feature: 'F01', tier: 1, gate: 'RUNNABLE_NOW (Reference/SelfCheck)' },
        runDir,
        outDir,
        foreground: false
      })
      const workDir = ctx.allocateDir('isolated-profile')
      assert.ok(workDir.startsWith(runDir), 'allocateDir must stay inside isolated runDir')

      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const gpuiSettings = ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir]
      })
      const electronSettings = ctx.fixtures.writeElectronSettings(
        profile.profileDir,
        { libraryFolders: [profile.musicDir] },
        { includeHiddenPages: true }
      )

      const gpuiBytes = readFileSync(gpuiSettings)
      assert.notEqual(gpuiBytes[0], 0xef, 'GPUI settings.json must not have UTF-8 BOM')
      const parsedGpui = JSON.parse(gpuiBytes.toString('utf8'))
      assert.equal(parsedGpui.softwareVolume, 0)
      assert.equal(parsedGpui.smtcEnabled, false)
      assert.equal(parsedGpui.watchLibrary, false)
      assert.equal(parsedGpui.launchAtLogin, false)
      assert.equal(parsedGpui.closeWindowBehavior, 'quit')

      const parsedElectron = JSON.parse(readFileSync(electronSettings, 'utf8'))
      assert.equal(parsedElectron.softwareVolume, 0)
      assert.ok(parsedElectron.navigationPages.order.includes('analytics'))
      assert.ok(parsedElectron.navigationPages.order.includes('network'))
      await ctx.cleanup()
    })

    it('enforces silent WAV guard and writes RIFF LIST/INFO tags accurately', () => {
      const wavDir = join(scratchRoot, 'wav')
      const clamped = fixtures.writeWavFixture(join(wavDir, 'clamped.wav'), {
        seconds: 0.1,
        freqHz: 440,
        amplitude: 0.8
      })
      assert.ok(
        readFileSync(clamped.filePath).subarray(44).every((b) => b === 0),
        'writeWavFixture must clamp non-zero PCM to 0 unless allowNonZeroOfflineOnly: true'
      )

      const nonZero = fixtures.writeWavFixture(join(wavDir, 'offline-only.wav'), {
        seconds: 0.1,
        freqHz: 440,
        amplitude: 0.5,
        allowNonZeroOfflineOnly: true
      })
      assert.ok(
        readFileSync(nonZero.filePath).subarray(44).some((b) => b !== 0),
        'allowNonZeroOfflineOnly: true should allow non-zero PCM for offline loudness analysis'
      )

      const tagged = fixtures.writeTaggedWavFixture(join(wavDir, 'tagged.wav'), {
        seconds: 0.1,
        title: 'Twilight Signal',
        artist: 'Echo Ensemble',
        album: 'Midnight Reference',
        genre: 'Ambient',
        year: 2026,
        trackNumber: 3
      })
      const buf = readFileSync(tagged.filePath)
      assert.equal(buf.subarray(0, 4).toString('ascii'), 'RIFF')
      assert.equal(buf.readUInt32LE(4), buf.length - 8)
      assert.ok(buf.includes(Buffer.from('LIST', 'ascii')))
      assert.ok(buf.includes(Buffer.from('INAM', 'ascii')))
      assert.ok(buf.includes(Buffer.from('Twilight Signal', 'utf8')))
      assert.ok(buf.subarray(44, 44 + 4410 * 4).every((b) => b === 0))
    })

    it('rejects blank/truncated/corrupt/mismatched PNGs in inspectPng & compareDualEndPair', () => {
      const pngDir = join(scratchRoot, 'png-guards')
      mkdirSync(pngDir, { recursive: true })

      const truncatedPath = join(pngDir, 'truncated.png')
      writeFileSync(truncatedPath, Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a]))
      assert.throws(() => inspectPng(truncatedPath), /truncated/i)

      const corruptPath = join(pngDir, 'corrupt.png')
      writeFileSync(corruptPath, Buffer.alloc(64, 0xaa))
      assert.throws(() => inspectPng(corruptPath), /Invalid PNG signature/i)

      const blackPath = makeTestPng(join(pngDir, 'black.png'), 32, 32, [0, 0, 0, 255])
      const blackInfo = inspectPng(blackPath)
      assert.equal(blackInfo.isBlankBlack, true)

      const validA = makeTestPng(join(pngDir, 'valid-a.png'), 32, 32, [20, 40, 80, 255])
      const validB = makeTestPng(join(pngDir, 'valid-b.png'), 32, 32, [20, 40, 82, 255])
      const diffSize = makeTestPng(join(pngDir, 'diff-size.png'), 40, 32, [20, 40, 80, 255])

      assert.throws(
        () =>
          compareDualEndPair({
            sceneId: 'blank-guard',
            electronPng: blackPath,
            gpuiPng: validA,
            diffOutDir: join(pngDir, 'diff-blank')
          }),
        /blank\/all-black/i
      )

      assert.throws(
        () =>
          compareDualEndPair({
            sceneId: 'dim-guard',
            electronPng: validA,
            gpuiPng: diffSize,
            diffOutDir: join(pngDir, 'diff-dim')
          }),
        /dimensions-differ/i
      )

      const manifestDir = join(pngDir, 'manifest')
      const pair = compareDualEndPair({
        sceneId: 'matched-pair',
        feature: 'F21',
        title: 'Matched Pair',
        electronPng: validA,
        gpuiPng: validB,
        diffOutDir: join(pngDir, 'diff-ok'),
        manifestDir,
        captureMethod: 'copyFromScreen',
        foreground: true
      })
      assert.equal(pair.dimensionsMatch, true)
      assert.equal(pair.changedPixels, 32 * 32)
      assert.ok(existsSync(pair.differencePng))
      assert.ok(existsSync(pair.overlayPng))
      assert.ok(existsSync(pair.resultJson))
      assert.ok(existsSync(join(manifestDir, 'manifest.json')))
      assert.ok(existsSync(join(manifestDir, 'manifest.md')))
      assert.ok(existsSync(join(manifestDir, 'index.html')))

      const vp144 = computePhysicalViewport(144, 1200, 800)
      assert.equal(vp144.width, DESKTOP_1800X1200_144DPI_PRESET.expectedPhysicalWidth)
      assert.equal(vp144.height, DESKTOP_1800X1200_144DPI_PRESET.expectedPhysicalHeight)
      assert.equal(resolveVisualPreset('760x692').logicalWidth, NARROW_760X692_PRESET.logicalWidth)
      assert.equal(resolveCaptureMethod({ captureMethod: 'auto', foreground: true }), 'copyFromScreen')
      assert.equal(resolveCaptureMethod({ captureMethod: 'auto', surfaceType: 'companion' }), 'copyFromScreen')
      assert.equal(resolveCaptureMethod({ captureMethod: 'auto', foreground: false }), 'printWindow')
    })

    it('rejects >=24-byte mid-IDAT truncated PNGs and missing-IEND PNGs across inspectPng, assertPngValid, and compareDualEndPair', () => {
      const truncDir = join(scratchRoot, 'png-truncation-guards')
      mkdirSync(truncDir, { recursive: true })

      const fullPath = join(truncDir, 'full-pattern.png')
      const png = new PNG({ width: 256, height: 256 })
      for (let y = 0; y < 256; y += 1) {
        for (let x = 0; x < 256; x += 1) {
          const idx = (y * 256 + x) * 4
          png.data[idx] = (x * 7 + y * 13) & 0xff
          png.data[idx + 1] = (x * 3 + 40) & 0xff
          png.data[idx + 2] = (y * 5 + 80) & 0xff
          png.data[idx + 3] = 255
        }
      }
      const fullBuf = PNG.sync.write(png)
      assert.ok(fullBuf.length > 512, 'Pattern PNG should exceed 512 bytes for mid-IDAT test')
      writeFileSync(fullPath, fullBuf)

      const trunc32Path = join(truncDir, 'trunc-32.png')
      writeFileSync(trunc32Path, fullBuf.subarray(0, 32))
      assert.throws(() => inspectPng(trunc32Path), /Truncated or corrupt PNG/i)

      const truncMidPath = join(truncDir, 'trunc-mid-idat.png')
      writeFileSync(truncMidPath, fullBuf.subarray(0, Math.floor(fullBuf.length / 2)))
      assert.throws(() => inspectPng(truncMidPath), /Truncated or corrupt PNG/i)

      const { assertPngValid } = createAssert()
      assert.throws(() => assertPngValid(truncMidPath, { width: 256, height: 256 }), /Truncated or corrupt PNG/i)
      assert.throws(
        () =>
          compareDualEndPair({
            sceneId: 'mid-idat-trunc',
            electronPng: fullPath,
            gpuiPng: truncMidPath,
            diffOutDir: join(truncDir, 'diff-mid-idat')
          }),
        /Truncated or corrupt PNG/i
      )

      const noIendPath = join(truncDir, 'missing-iend.png')
      writeFileSync(noIendPath, fullBuf.subarray(0, fullBuf.length - 12))
      assert.throws(() => inspectPng(noIendPath), /Truncated or corrupt PNG.*missing IEND/i)

      const trailingPath = join(truncDir, 'trailing-after-iend.png')
      writeFileSync(trailingPath, Buffer.concat([fullBuf, Buffer.from([1, 2, 3, 4])]))
      assert.throws(() => inspectPng(trailingPath), /Truncated or corrupt PNG.*trailing bytes after IEND/i)
    })

    it('enforces dual-end DPI equality and defaults strictPreset = Boolean(preset) in captureDualEndPair', async () => {
      const dpiDir = join(scratchRoot, 'dpi-guards')
      mkdirSync(dpiDir, { recursive: true })

      const makeMockSession = (dpi) => ({
        foreground: false,
        refreshWindow: () => ({ dpi, width: 1200, height: 800 }),
        async settleAnimations() {},
        async focusForeground() {},
        async captureWindow(outPath, { width, height }) {
          makeTestPng(outPath, width, height, [48, 96, 192, 255])
        }
      })

      await assert.rejects(
        () =>
          captureDualEndPair({
            sceneId: 'dpi-mismatch-ends',
            electronSession: makeMockSession(144),
            gpuiSession: makeMockSession(96),
            pairDir: join(dpiDir, 'pair-mismatch')
          }),
        /Dual-end DPI mismatch/i
      )

      await assert.rejects(
        () =>
          captureDualEndPair({
            sceneId: 'preset-strict-by-default',
            electronSession: makeMockSession(96),
            gpuiSession: makeMockSession(96),
            preset: DESKTOP_1800X1200_144DPI_PRESET,
            pairDir: join(dpiDir, 'pair-strict-default')
          }),
        /DPI mismatch/i
      )

      const optedOut = await captureDualEndPair({
        sceneId: 'preset-opt-out',
        electronSession: makeMockSession(96),
        gpuiSession: makeMockSession(96),
        preset: DESKTOP_1800X1200_144DPI_PRESET,
        strictPreset: false,
        pairDir: join(dpiDir, 'pair-opt-out')
      })
      assert.equal(optedOut.width, 1200)
      assert.equal(optedOut.height, 800)

      const matched144 = await captureDualEndPair({
        sceneId: 'preset-144-ok',
        electronSession: makeMockSession(144),
        gpuiSession: makeMockSession(144),
        preset: DESKTOP_1800X1200_144DPI_PRESET,
        pairDir: join(dpiDir, 'pair-144-ok')
      })
      assert.equal(matched144.width, 1800)
      assert.equal(matched144.height, 1200)
    })

    it('filters --target both to require both gpui and electron targets', () => {
      const bothOpts = parseArgs(['--target', 'both'])
      assert.equal(bothOpts.target, 'both')
      assert.equal(bothOpts.targetExplicit, true)

      const makeDesc = (id, target) =>
        normalizeTestDescriptor({
          id,
          feature: 'F21',
          tier: 4,
          gate: 'RUNNABLE_NOW (GPUI Core)',
          target,
          title: id,
          async run() {}
        })

      const gpuiOnly = makeDesc('T-GPUI', 'gpui')
      const electronOnly = makeDesc('T-ELEC', 'electron')
      const serverOnly = makeDesc('T-SRV', 'server')
      const dualBoth = makeDesc('T-BOTH', 'both')
      const dualArray = makeDesc('T-ARRAY', ['gpui', 'electron'])

      assert.equal(matchesBaseFilters(gpuiOnly, bothOpts), false)
      assert.equal(matchesBaseFilters(electronOnly, bothOpts), false)
      assert.equal(matchesBaseFilters(serverOnly, bothOpts), false)
      assert.equal(matchesBaseFilters(dualBoth, bothOpts), true)
      assert.equal(matchesBaseFilters(dualArray, bothOpts), true)

      const gpuiOpts = parseArgs(['--target', 'gpui'])
      assert.equal(matchesBaseFilters(gpuiOnly, gpuiOpts), true)
      assert.equal(matchesBaseFilters(dualBoth, gpuiOpts), true)
      assert.equal(matchesBaseFilters(electronOnly, gpuiOpts), false)
    })

    it('generates valid GPUI plugin.json v4 with experiences and PersonalBackup v2 11-domain schema', () => {
      const genDir = join(scratchRoot, 'plugins-backup')
      const plugin = fixtures.writeGpuiPluginFixture(
        join(genDir, 'exp-plugin'),
        { id: 'com.e2e.selftest.experience', name: 'Selftest Experience' },
        {
          experienceHtml: '<!doctype html><html><body>OK</body></html>',
          launch: 'sidebar',
          sidebarHeight: 160,
          tepOutPath: join(genDir, 'exp-plugin.tep')
        }
      )
      const manifest = JSON.parse(readFileSync(plugin.manifestPath, 'utf8'))
      assert.equal(manifest.apiVersion, 4)
      assert.equal(manifest.contributes.experiences.length, 1)
      assert.equal(manifest.contributes.experiences[0].bridgeVersion, 2)
      assert.equal(manifest.contributes.experiences[0].launch, 'sidebar')
      assert.ok(existsSync(plugin.experienceFiles[0]))
      assert.ok(existsSync(plugin.tepPath))
      assert.equal(readFileSync(plugin.tepPath).subarray(0, 2).toString('ascii'), 'PK')

      assert.throws(
        () => fixtures.writeGpuiPluginFixture(join(genDir, 'bad-ver'), { apiVersion: 9 }),
        /Invalid GPUI plugin apiVersion/i
      )

      const backup = fixtures.writePersonalBackupFixture(join(genDir, 'backup-v2.json'))
      assert.equal(backup.payload.format, 'twilight-personal-data')
      assert.equal(backup.payload.version, 2)
      for (const domain of fixtures.PERSONAL_BACKUP_DOMAINS) {
        assert.ok(domain in backup.payload.data, `Missing backup domain ${domain}`)
      }
      assert.equal(Object.keys(backup.payload.data).length, 11)
      for (const key of fixtures.MUSIC_BACKUP_REQUIRED_RECORD_KEYS) {
        assert.ok(Array.isArray(backup.payload.data.music.records[key]), `Missing music record key ${key}`)
      }
    })

    it('generates valid .tedsp archive, .cue sheet, and legacy Electron profile SQLite/KV fixtures', () => {
      const archDir = join(scratchRoot, 'tedsp-cue-legacy')
      const tedsp = fixtures.writeTedspFixture(join(archDir, 'profile.tedsp'), {
        name: 'Selftest DSP Scene',
        assets: [{ id: 'ir-1', fileName: 'hall.wav', content: 'RIFF-TEST-IR' }]
      })
      assert.equal(readFileSync(tedsp.filePath).subarray(0, 2).toString('ascii'), 'PK')
      assert.equal(tedsp.manifest.kind, 'twilight-echo-dsp-profile')
      assert.equal(tedsp.assets.length, 1)

      const cuePath = fixtures.writeCueFixture(join(archDir, 'album.cue'), {
        audioFile: 'album.wav',
        albumTitle: 'Cue Test'
      })
      assert.ok(readFileSync(cuePath, 'utf8').includes('FILE "album.wav" WAVE'))

      const legacy = fixtures.writeLegacyElectronProfileFixture(join(archDir, 'legacy-userdata'))
      assert.ok(existsSync(legacy.settingsPath))
      assert.ok(existsSync(legacy.dbPath))
      assert.ok(existsSync(legacy.coreDbPath))
      assert.ok(existsSync(legacy.playlistsPath))
      assert.ok(existsSync(legacy.pluginInfo.manifestPath))
      assert.ok(existsSync(legacy.themePath))

      const db = new DatabaseSync(legacy.dbPath, { open: true, readOnly: true })
      try {
        const count = db.prepare('SELECT COUNT(*) AS cnt FROM tracks').get()
        assert.equal(count.cnt, 2)
      } finally {
        db.close()
      }
    })

    it('respects buildProfile priority, blocks intrusive flags in background mode, and parses hotkeys', async () => {
      const mockRepo = join(scratchRoot, 'mock-repo')
      const relDir = join(mockRepo, 'target', 'release')
      const dbgDir = join(mockRepo, 'target', 'debug')
      const dbgExDir = join(dbgDir, 'examples')
      mkdirSync(relDir, { recursive: true })
      mkdirSync(dbgExDir, { recursive: true })

      const relGpui = join(relDir, 'twilight-echo-gpui.exe')
      const dbgGpui = join(dbgDir, 'twilight-echo-gpui.exe')
      const relServer = join(relDir, 'twilight-server.exe')
      const dbgServer = join(dbgDir, 'twilight-server.exe')
      const dbgCap = join(dbgExDir, 'capture_client.exe')
      for (const f of [
        relGpui,
        join(relDir, 'twilight-audio-engine.dll'),
        relServer,
        dbgGpui,
        join(dbgDir, 'twilight-audio-engine.dll'),
        dbgServer,
        dbgCap
      ]) {
        writeFileSync(f, 'stub')
      }
      // Make debug strictly newer than release to verify buildProfile beats mtimeMs
      const older = new Date('2026-01-01T00:00:00Z')
      const newer = new Date('2026-06-01T00:00:00Z')
      utimesSync(relGpui, older, older)
      utimesSync(relServer, older, older)
      utimesSync(dbgGpui, newer, newer)
      utimesSync(dbgServer, newer, newer)

      const autoBins = resolveGpuiBinaries({ repoRoot: mockRepo, buildProfile: 'auto' })
      assert.equal(autoBins.gpuiExe, relGpui, 'auto profile must prefer release over newer debug')
      assert.equal(autoBins.serverExe, relServer)

      const dbgBins = resolveGpuiBinaries({ repoRoot: mockRepo, buildProfile: 'debug' })
      assert.equal(dbgBins.gpuiExe, dbgGpui, 'debug profile must select debug binary')
      assert.equal(dbgBins.serverExe, dbgServer)

      assert.equal(isForegroundMode({ foreground: false }), false)
      for (const flag of ['--click', '--right-click', '--hover', '--hotkey']) {
        assert.throws(
          () => runCaptureClient(dbgCap, [flag, '0', '0'], { foreground: false }),
          /Refusing intrusive capture_client flag/
        )
      }

      assert.equal(parseHotkeyCombo('Ctrl+K').isCaptureClientSupported, true)
      assert.equal(parseHotkeyCombo('Ctrl+W').normalized, 'Ctrl+W')
      assert.equal(parseHotkeyCombo('Space').keys[0].vk, 0x20)
      assert.equal(parseHotkeyCombo('Esc').keys[0].vk, 0x1b)
      assert.equal(parseHotkeyCombo('MediaPlayPause').keys[0].vk, 0xb3)
      assert.throws(() => parseHotkeyCombo('Ctrl+UnknownKey999'), /Unsupported hotkey token/i)

      const cdp = new CdpClient('ws://127.0.0.1:0/selftest')
      cdp.ws = { readyState: 1, send() {}, close() {} }
      const pending = cdp.send('Runtime.evaluate', { expression: '1+1' }, 30000)
      cdp.close()
      await assert.rejects(pending, /CDP client closed/i)
    })

    it('parses Win32 native window handles from 8-byte/4-byte LE buffers and guards invalid inputs', () => {
      const buf8 = Buffer.alloc(8)
      buf8.writeBigUInt64LE(0x0000123456789abcn, 0)
      assert.equal(parseNativeWindowHandle(buf8), 0x123456789abc)

      const buf4 = Buffer.alloc(4)
      buf4.writeUInt32LE(0x00070420, 0)
      assert.equal(parseNativeWindowHandle(buf4), 0x00070420)

      assert.equal(parseNativeWindowHandle(new Uint8Array(buf4)), 0x00070420)
      assert.equal(parseNativeWindowHandle([0x20, 0x04, 0x07, 0x00]), 0x00070420)

      assert.throws(() => parseNativeWindowHandle(null), /Invalid native window handle/i)
      assert.throws(() => parseNativeWindowHandle(undefined), /Invalid native window handle/i)
      assert.throws(() => parseNativeWindowHandle(Buffer.alloc(0)), /Invalid native window handle/i)
      assert.throws(() => parseNativeWindowHandle(Buffer.alloc(3)), /Invalid native window handle/i)
      assert.throws(() => parseNativeWindowHandle(Buffer.alloc(8)), /Invalid native window handle value/i)
    })

    it('filters CDP targets by type=page, valid webSocketDebuggerUrl, and URL query substring', () => {
      const pages = [
        {
          type: 'background_page',
          url: 'file:///app/index.html?window=desktop-lyrics',
          webSocketDebuggerUrl: 'ws://127.0.0.1:9222/devtools/page/bg'
        },
        {
          type: 'devtools',
          url: 'devtools://devtools/bundled/inspector.html?window=desktop-lyrics',
          webSocketDebuggerUrl: 'ws://127.0.0.1:9222/devtools/page/dt'
        },
        {
          type: 'page',
          url: 'file:///app/index.html?window=desktop-lyrics',
          webSocketDebuggerUrl: ''
        },
        {
          type: 'page',
          url: 'file:///app/index.html',
          webSocketDebuggerUrl: 'ws://127.0.0.1:9222/devtools/page/main'
        },
        {
          type: 'page',
          url: 'file:///app/index.html?window=desktop-lyrics&experienceTheme=dark',
          webSocketDebuggerUrl: 'ws://127.0.0.1:9222/devtools/page/lyrics'
        }
      ]

      const matched = findCdpTargetByUrl(pages, 'window=desktop-lyrics')
      assert.equal(matched?.webSocketDebuggerUrl, 'ws://127.0.0.1:9222/devtools/page/lyrics')
      assert.equal(findCdpTargetByUrl(pages, 'window=tray-player'), null)
      assert.equal(findCdpTargetByUrl(null, 'window=desktop-lyrics'), null)
      assert.throws(() => findCdpTargetByUrl(pages, ''), /non-empty string/i)
    })

    it('matches Electron BrowserWindow handles with requireVisible, requireBounds, string, object, and predicate matchers', () => {
      const handles = [
        {
          id: 1,
          title: 'Twilight Echo',
          visible: true,
          bounds: { x: 0, y: 0, width: 1200, height: 800 },
          url: 'file:///app/index.html',
          hwnd: 1001
        },
        {
          id: 2,
          title: '',
          visible: false,
          bounds: { x: 10, y: 10, width: 960, height: 196 },
          url: 'file:///app/index.html?window=desktop-lyrics',
          hwnd: 1002
        },
        {
          id: 3,
          title: '',
          visible: true,
          bounds: { x: 10, y: 10, width: 0, height: 0 },
          url: 'file:///app/index.html?window=tray-player',
          hwnd: 1003
        },
        {
          id: 4,
          title: 'Twilight Echo Mini Player',
          visible: true,
          bounds: { x: 20, y: 20, width: 360, height: 88 },
          url: 'file:///app/index.html?window=mini-player',
          hwnd: 1004
        }
      ]

      assert.equal(findWindowHandleMatch(handles, 'window=desktop-lyrics'), null)
      assert.equal(
        findWindowHandleMatch(handles, 'window=desktop-lyrics', { requireVisible: false })?.hwnd,
        1002
      )

      assert.equal(findWindowHandleMatch(handles, 'window=tray-player'), null)
      assert.equal(
        findWindowHandleMatch(handles, 'window=tray-player', { requireBounds: false })?.hwnd,
        1003
      )

      assert.equal(findWindowHandleMatch(handles, 'Twilight Echo Mini Player')?.hwnd, 1004)
      assert.equal(findWindowHandleMatch(handles, 'window=mini-player')?.hwnd, 1004)
      assert.equal(
        findWindowHandleMatch(handles, (w) => w.id === 4 && w.bounds.width === 360)?.hwnd,
        1004
      )
      assert.equal(
        findWindowHandleMatch(handles, { titlePattern: /Mini Player$/, urlIncludes: 'mini-player' })
          ?.hwnd,
        1004
      )

      assert.throws(() => findWindowHandleMatch(handles, '   '), /non-empty/i)
      assert.throws(() => findWindowHandleMatch(handles, {}), /filter property/i)
    })

    it('resolves companion capture plans for copyFromScreen vs ownedSurface with DPI scaling', () => {
      const miniWin144 = {
        hwnd: '2001',
        visible: true,
        width: 540,
        height: 132,
        dpi: 144,
        logicalBounds: { x: 0, y: 0, width: 360, height: 88 }
      }

      const fgPlan = resolveCompanionCapturePlan(miniWin144, {
        foreground: true,
        width: 360,
        height: 88,
        logical: true,
        expectedDpi: 144,
        expectedLogicalBounds: { width: 360, height: 88 }
      })
      assert.equal(fgPlan.hwnd, 2001)
      assert.equal(fgPlan.captureMethod, 'copyFromScreen')
      assert.equal(fgPlan.focus, true)
      assert.equal(fgPlan.dpi, 144)
      assert.equal(fgPlan.scale, 1.5)
      assert.equal(fgPlan.expectedWidth, 540)
      assert.equal(fgPlan.expectedHeight, 132)

      const ownedPlan = resolveCompanionCapturePlan(miniWin144, {
        captureMethod: 'ownedSurface',
        width: 540,
        height: 132
      })
      assert.equal(ownedPlan.captureMethod, 'ownedSurface')
      assert.equal(ownedPlan.focus, false)
      assert.equal(ownedPlan.expectedWidth, 540)
      assert.equal(ownedPlan.expectedHeight, 132)

      const defaultPlan = resolveCompanionCapturePlan(miniWin144, {})
      assert.equal(defaultPlan.captureMethod, 'printWindow')
      assert.equal(defaultPlan.expectedWidth, null)
      assert.equal(defaultPlan.expectedHeight, null)

      assert.throws(
        () => resolveCompanionCapturePlan({ hwnd: '2002', visible: false, width: 100, height: 100 }),
        /not visible/i
      )
      assert.throws(
        () => resolveCompanionCapturePlan(miniWin144, { expectedDpi: 96 }),
        /DPI mismatch/i
      )
      assert.throws(
        () =>
          resolveCompanionCapturePlan(miniWin144, {
            expectedLogicalBounds: { width: 440, height: 184 }
          }),
        /logical width mismatch/i
      )
    })

    it('validates captured companion window results against expected dimensions and DPI', () => {
      const plan = { expectedWidth: 540, expectedHeight: 132, expectedDpi: 144 }
      const ok = { width: 540, height: 132, dpi: 144, pngPath: 'ok.png' }
      assert.equal(validateCapturedWindowResult(ok, plan), ok)

      assert.throws(() => validateCapturedWindowResult(null, plan), /empty result/i)
      assert.throws(
        () => validateCapturedWindowResult({ width: 360, height: 132, dpi: 144 }, plan),
        /width mismatch/i
      )
      assert.throws(
        () => validateCapturedWindowResult({ width: 540, height: 88, dpi: 144 }, plan),
        /height mismatch/i
      )
      assert.throws(
        () => validateCapturedWindowResult({ width: 540, height: 132, dpi: 96 }, plan),
        /DPI mismatch/i
      )
    })

    it('creates a CDP target wrapper whose waitForSelector and click work cleanly without recursion', async () => {
      const sentCalls = []
      let evalCalls = 0
      let closedCount = 0
      let onCloseCalled = 0
      const mockClient = {
        webSocketUrl: 'ws://127.0.0.1:0/mock-companion',
        async send(method, params) {
          sentCalls.push({ method, params })
          if (method === 'Runtime.evaluate') {
            evalCalls += 1
            if (params.expression.includes('document.querySelector')) {
              if (evalCalls === 1) {
                return { result: { value: null } }
              }
              return {
                result: {
                  value: { x: 10, y: 20, width: 100, height: 40, right: 110, bottom: 60 }
                }
              }
            }
            return { result: { value: true } }
          }
          return {}
        },
        on() {
          return () => {}
        },
        off() {},
        close() {
          closedCount += 1
        }
      }

      const wrapper = createCdpTargetWrapper(mockClient, {
        target: { id: 'comp-1', url: 'file:///app/index.html?window=mini-player' },
        onClose: () => {
          onCloseCalled += 1
        }
      })

      const rect = await wrapper.waitForSelector('.mini-player-root', 2000)
      assert.deepEqual(rect, { x: 10, y: 20, width: 100, height: 40, right: 110, bottom: 60 })
      assert.equal(evalCalls, 2)

      await assert.rejects(() => wrapper.waitForSelector('  ', 500), /non-empty selector/i)

      await wrapper.click('.mini-player-root', 2000)
      const mouseEvents = sentCalls
        .filter((c) => c.method === 'Input.dispatchMouseEvent')
        .map((c) => c.params.type)
      assert.deepEqual(mouseEvents, ['mouseMoved', 'mousePressed', 'mouseReleased'])

      wrapper.close()
      assert.equal(onCloseCalled, 1)
      assert.equal(closedCount, 1)
    })

    it('excludes devtools:// targets in findCdpTargetByUrl even when target.type is page', () => {
      const devtoolsOnly = [
        {
          type: 'page',
          url: 'devtools://devtools/bundled/inspector.html?window=tray-player',
          webSocketDebuggerUrl: 'ws://127.0.0.1:9222/devtools/page/dt-1'
        },
        {
          type: 'page',
          url: '  DEVTOOLS://devtools/bundled/inspector.html?window=tray-player',
          webSocketDebuggerUrl: 'ws://127.0.0.1:9222/devtools/page/dt-2'
        }
      ]
      assert.equal(findCdpTargetByUrl(devtoolsOnly, 'window=tray-player'), null)

      const mixed = [
        ...devtoolsOnly,
        {
          type: 'page',
          url: 'file:///app/out/renderer/index.html?window=tray-player',
          webSocketDebuggerUrl: 'ws://127.0.0.1:9222/devtools/page/real-tray'
        }
      ]
      const matched = findCdpTargetByUrl(mixed, 'window=tray-player')
      assert.equal(
        matched?.webSocketDebuggerUrl,
        'ws://127.0.0.1:9222/devtools/page/real-tray'
      )
    })

    it('strictly enforces expectedDpi when result.dpi is null unless allowMissingDpi is true', () => {
      const strictPlan = resolveCompanionCapturePlan(
        { hwnd: '2001', visible: true, width: 540, height: 132 },
        { requireVisible: false, expectedDpi: 144, width: 540, height: 132 }
      )
      assert.equal(strictPlan.expectedDpi, 144)
      assert.equal(strictPlan.allowMissingDpi, false)

      assert.throws(
        () => validateCapturedWindowResult({ width: 540, height: 132, dpi: null }, strictPlan),
        /DPI missing/i
      )
      assert.throws(
        () => validateCapturedWindowResult({ width: 540, height: 132 }, strictPlan),
        /DPI missing/i
      )
      assert.throws(
        () => validateCapturedWindowResult({ width: 540, height: 132, dpi: 'invalid' }, strictPlan),
        /DPI mismatch/i
      )
      assert.throws(
        () => validateCapturedWindowResult({ width: 540, height: 132, dpi: 146 }, strictPlan),
        /DPI mismatch/i
      )

      const within1Dpi = { width: 540, height: 132, dpi: 145 }
      assert.equal(validateCapturedWindowResult(within1Dpi, strictPlan), within1Dpi)

      const optOutPlan = resolveCompanionCapturePlan(
        { hwnd: '2001', visible: true, width: 540, height: 132 },
        {
          requireVisible: false,
          expectedDpi: 144,
          allowMissingDpi: true,
          width: 540,
          height: 132
        }
      )
      assert.equal(optOutPlan.allowMissingDpi, true)
      const missingDpiOk = { width: 540, height: 132, dpi: null }
      assert.equal(validateCapturedWindowResult(missingDpiOk, optOutPlan), missingDpiOk)
    })

    it('stabilizes waitForElement/clickElement across tb-menu layout shifts and supports rectIndex/pickRect', async () => {
      assert.equal(rectsMatchWithinTolerance([10, 20, 30, 40], [11.5, 19, 31, 39], 2), true)
      assert.equal(rectsMatchWithinTolerance([10, 20, 30, 40], [52.67, 4.67, 32, 30], 2), false)
      assert.deepEqual(
        pickElementRect(
          [
            [0, 0, 10, 10],
            [200, 10, 100, 40]
          ],
          { rectIndex: 1 }
        ),
        [200, 10, 100, 40]
      )
      assert.deepEqual(
        pickElementRect(
          [
            [0, 0, 10, 10],
            [200, 10, 100, 40]
          ],
          { pickRect: (rects) => rects.find((r) => r[2] >= 100) }
        ),
        [200, 10, 100, 40]
      )

      const makeMockDriver = (getUi) => {
        const clicks = []
        const waitUntil = async (fn, label, timeoutMs = 5000) => {
          const deadline = Date.now() + timeoutMs
          while (Date.now() < deadline) {
            const v = await fn()
            if (v) return v
            await new Promise((r) => setTimeout(r, 100))
          }
          throw new Error(`Timed out after ${timeoutMs}ms waiting for: ${label}`)
        }
        const helpers = createGpuiElementHelpers({
          readUi: getUi,
          waitUntil,
          logicalToPhysical: (x, y) => ({ x: Math.round(x), y: Math.round(y), scale: 1 }),
          dispatchClick: async (pt, _opts, elementId) => {
            clicks.push({ elementId, x: pt.x, y: pt.y })
            return { retry: false }
          },
          dispatchRightClick: async () => {},
          dispatchHover: async () => null,
          dispatchScroll: async () => {}
        })
        return { helpers, clicks }
      }

      // Case 1: tb-back disappears mid-reverify (after waitForElement stabilizes on stale [52.67, 4.67])
      let reads1 = 0
      const d1 = makeMockDriver(() => {
        reads1 += 1
        if (reads1 <= 3) {
          return {
            tool: null,
            page: 'local-home',
            elements: {
              'tb-back': [[6.67, 4.67, 32, 30]],
              'tb-menu': [[52.67, 4.67, 32, 30]],
              'tb-login': [[98.67, 4.67, 32, 30]]
            }
          }
        }
        return {
          tool: null,
          page: 'local-home',
          elements: {
            'tb-menu': [[6.67, 4.67, 32, 30]],
            'tb-login': [[52.67, 4.67, 32, 30]]
          }
        }
      })
      const clickedRect1 = await d1.helpers.clickElement('tb-menu', 4000)
      assert.deepEqual(clickedRect1, [6.67, 4.67, 32, 30])
      assert.equal(d1.clicks.length, 1)
      assert.deepEqual(d1.clicks[0], { elementId: 'tb-menu', x: 23, y: 20 })

      // Case 2: Legitimate tb-back (non-empty history_back) remains stable -> must click without deadlocking
      const d2 = makeMockDriver(() => ({
        tool: null,
        page: 'local-home',
        elements: {
          'tb-back': [[6.67, 4.67, 32, 30]],
          'tb-menu': [[52.67, 4.67, 32, 30]]
        }
      }))
      const clickedRect2 = await d2.helpers.clickElement('tb-menu', 4000)
      assert.deepEqual(clickedRect2, [52.67, 4.67, 32, 30])
      assert.deepEqual(d2.clicks[0], { elementId: 'tb-menu', x: 69, y: 20 })

      // Case 3: rectIndex selects title cell on multi-rect row element (like sl-row-0)
      const d3 = makeMockDriver(() => ({
        tool: null,
        page: 'allSongs',
        elements: {
          'sl-row-0': [
            [74.66, 402.66, 54, 23.33],
            [196.66, 390, 703.33, 48.66]
          ]
        }
      }))
      await d3.helpers.clickElement('sl-row-0', 4000, { rectIndex: 1 })
      assert.deepEqual(d3.clicks[0], { elementId: 'sl-row-0', x: 548, y: 414 })

      // Case 4: continuously shifting bounds must reject on timeout rather than clicking unstable target
      let reads4 = 0
      const d4 = makeMockDriver(() => {
        reads4 += 1
        return {
          tool: null,
          page: 'local-home',
          elements: {
            'tb-menu': [[10 + reads4 * 5, 4.67, 32, 30]]
          }
        }
      })
      await assert.rejects(() => d4.helpers.clickElement('tb-menu', 450), /Timed out/i)
      assert.equal(d4.clicks.length, 0)
    })

    it('rejects stale tb-menu rect on non-home pages such as allSongs when tb-back and tb-forward are absent', async () => {
      const staleUi = {
        tool: null,
        page: 'allSongs',
        elements: {
          'tb-menu': [[52.67, 4.67, 32, 30]]
        }
      }
      assert.equal(isStaleTitleBarMenuRect('tb-menu', staleUi, [52.67, 4.67, 32, 30]), true)
      assert.equal(
        isStaleTitleBarMenuRect(
          'tb-menu',
          {
            tool: null,
            page: 'allSongs',
            elements: {
              'tb-back': [[6.67, 4.67, 32, 30]],
              'tb-menu': [[52.67, 4.67, 32, 30]]
            }
          },
          [52.67, 4.67, 32, 30]
        ),
        false
      )
      assert.equal(isStaleTitleBarMenuRect('tb-menu', staleUi, [6.67, 4.67, 32, 30]), false)

      let polls = 0
      const clicks = []
      const helpers = createGpuiElementHelpers({
        readUi: () => {
          polls += 1
          if (polls <= 2) {
            return staleUi
          }
          return {
            tool: null,
            page: 'allSongs',
            elements: {
              'tb-menu': [[6.67, 4.67, 32, 30]]
            }
          }
        },
        waitUntil: async (fn, label, timeoutMs = 4000) => {
          const deadline = Date.now() + timeoutMs
          while (Date.now() < deadline) {
            const v = await fn()
            if (v) return v
            await new Promise((r) => setTimeout(r, 80))
          }
          throw new Error(`Timed out after ${timeoutMs}ms waiting for: ${label}`)
        },
        logicalToPhysical: (x, y) => ({ x: Math.round(x), y: Math.round(y), scale: 1 }),
        dispatchClick: async (pt, _opts, elementId) => {
          clicks.push({ elementId, x: pt.x, y: pt.y })
          return { retry: false }
        },
        dispatchRightClick: async () => {},
        dispatchHover: async () => null,
        dispatchScroll: async () => {}
      })

      const clickedRect = await helpers.clickElement('tb-menu', 4000)
      assert.deepEqual(clickedRect, [6.67, 4.67, 32, 30])
      assert.deepEqual(clicks, [{ elementId: 'tb-menu', x: 23, y: 20 }])
    })

    it('falls back to finite defaults in waitForElement when minStableCount or minStableMs are non-finite', async () => {
      let reads = 0
      const helpers = createGpuiElementHelpers({
        readUi: () => {
          reads += 1
          return {
            tool: null,
            page: 'local-home',
            elements: {
              'sl-row-0': [[20, 40, 200, 48]]
            }
          }
        },
        waitUntil: async (fn, label, timeoutMs = 4000) => {
          const deadline = Date.now() + timeoutMs
          while (Date.now() < deadline) {
            const v = await fn()
            if (v) return v
            await new Promise((r) => setTimeout(r, 65))
          }
          throw new Error(`Timed out after ${timeoutMs}ms waiting for: ${label}`)
        },
        logicalToPhysical: (x, y) => ({ x: Math.round(x), y: Math.round(y), scale: 1 }),
        dispatchClick: async () => ({ retry: false }),
        dispatchRightClick: async () => {},
        dispatchHover: async () => null,
        dispatchScroll: async () => {}
      })

      const start = Date.now()
      const rect = await helpers.waitForElement('sl-row-0', 4000, {
        minStableCount: 'bad',
        minStableMs: 'bad'
      })
      const elapsed = Date.now() - start
      assert.deepEqual(rect, [20, 40, 200, 48])
      assert.ok(reads >= 3, `Expected fallback minStableCount=3, observed reads=${reads}`)
      assert.ok(elapsed >= 170, `Expected fallback minStableMs=180ms, observed elapsed=${elapsed}ms`)

      const settled = await helpers.waitForSettledElement('sl-row-0', 4000, {
        minStableCount: Number.NaN,
        minStableMs: Number.POSITIVE_INFINITY,
        reverifyMs: 'bad',
        shiftTolerancePx: 'bad'
      })
      assert.deepEqual(settled, [20, 40, 200, 48])
      assert.equal(rectsMatchWithinTolerance([10, 20, 30, 40], [100, 20, 30, 40], Infinity), false)
    })

    it('falls back to expectedDpi in resolveCompanionCapturePlan when winEntry.dpi is null and logical is true', () => {
      const plan = resolveCompanionCapturePlan(
        { hwnd: '100', visible: true, width: 540, height: 132, dpi: null },
        { width: 360, height: 88, logical: true, expectedDpi: 144 }
      )
      assert.equal(plan.dpi, 144)
      assert.equal(plan.scale, 1.5)
      assert.equal(plan.expectedWidth, 540)
      assert.equal(plan.expectedHeight, 132)
    })

    it('awaits full child process termination and OS PID teardown in terminateChildProcess', async () => {
      const child = spawn(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], {
        stdio: 'ignore',
        windowsHide: true
      })
      assert.ok(child.pid > 0)
      assert.equal(isProcessAlive(child.pid), true)

      await terminateChildProcess(child, { killWaitMs: 5000, settleMs: 60 })
      assert.ok(child.exitCode !== null || child.signalCode !== null)
      assert.equal(isProcessAlive(child.pid), false)

      const exitedFast = spawn(process.execPath, ['-e', 'process.exit(0)'], {
        stdio: 'ignore',
        windowsHide: true
      })
      await new Promise((r) => exitedFast.once('exit', r))
      await terminateChildProcess(exitedFast, { killWaitMs: 2000, settleMs: 20 })
      assert.equal(exitedFast.exitCode, 0)
      assert.equal(isProcessAlive(exitedFast.pid), false)
    })

    it('enforces bridge-pcm defaults, explicit overrides, and ensureSilentVolumeInSettings flags', async () => {
      assert.equal(fixtures.DEFAULT_E2E_SETTINGS.audioOutput, 'bridge-pcm')
      assert.equal(fixtures.DEFAULT_E2E_SETTINGS.audioDevice, '48000/2')
      assert.equal(fixtures.DEFAULT_E2E_SETTINGS.softwareVolume, 0)

      const defPayload = fixtures.buildSettingsPayload()
      assert.equal(defPayload.audioOutput, 'bridge-pcm')
      assert.equal(defPayload.audioDevice, '48000/2')
      assert.equal(defPayload.softwareVolume, 0)

      const undefGuard = fixtures.buildSettingsPayload({
        audioOutput: undefined,
        audioDevice: undefined,
        softwareVolume: undefined
      })
      assert.equal(undefGuard.audioOutput, 'bridge-pcm')
      assert.equal(undefGuard.audioDevice, '48000/2')
      assert.equal(undefGuard.softwareVolume, 0)

      const customPayload = fixtures.buildSettingsPayload({
        audioOutput: 'asio',
        audioDevice: 'asio://mock',
        softwareVolume: 0.4
      })
      assert.equal(customPayload.audioOutput, 'asio')
      assert.equal(customPayload.audioDevice, 'asio://mock')
      assert.equal(customPayload.softwareVolume, 0.4)

      const hwOptOut = fixtures.buildSettingsPayload({}, { allowHardwareAudio: true })
      assert.equal('audioOutput' in hwOptOut, false)
      assert.equal('audioDevice' in hwOptOut, false)
      assert.equal(hwOptOut.softwareVolume, 0)

      const sDir = join(scratchRoot, 'settings-guard')
      mkdirSync(sDir, { recursive: true })

      const missingPreserved = join(sDir, 'missing-preserved.json')
      ensureSilentVolumeInSettings(missingPreserved, { preserveMissingSettings: true })
      assert.equal(existsSync(missingPreserved), false)

      const createdDefault = join(sDir, 'created-default.json')
      ensureSilentVolumeInSettings(createdDefault)
      const parsedCreated = JSON.parse(readFileSync(createdDefault, 'utf8'))
      assert.deepEqual(parsedCreated, {
        softwareVolume: 0,
        audioOutput: 'bridge-pcm',
        audioDevice: '48000/2'
      })

      const partialFile = join(sDir, 'partial.json')
      writeFileSync(partialFile, JSON.stringify({ theme: 'dark', audioOutput: 'wasapi' }))
      ensureSilentVolumeInSettings(partialFile)
      const parsedPartial = JSON.parse(readFileSync(partialFile, 'utf8'))
      assert.equal(parsedPartial.softwareVolume, 0)
      assert.equal(parsedPartial.audioOutput, 'wasapi')
      assert.equal(parsedPartial.audioDevice, '48000/2')

      const preservedAudioFile = join(sDir, 'preserve-audio.json')
      writeFileSync(preservedAudioFile, JSON.stringify({ theme: 'dark' }))
      ensureSilentVolumeInSettings(preservedAudioFile, { preserveAudioOutput: true })
      const parsedPreserve = JSON.parse(readFileSync(preservedAudioFile, 'utf8'))
      assert.equal(parsedPreserve.softwareVolume, 0)
      assert.equal(parsedPreserve.audioOutput, undefined)
      assert.equal(parsedPreserve.audioDevice, undefined)

      const ctx = createTestContext({
        test: { id: 'DEFER-TEST', feature: 'F01', tier: 1, gate: 'RUNNABLE_NOW (GPUI Core)' },
        runDir: join(sDir, 'ctx-defer'),
        outDir: sDir
      })
      assert.equal(ctx.defer, ctx.trackCleanup)
      let deferredRan = false
      ctx.defer(() => {
        deferredRan = true
      })
      await ctx.cleanup()
      assert.equal(deferredRan, true)
    })

    it('builds valid FLAC streams and exercises loopback HTTP/Radio/Podcast/WebDAV/FTP/FTPS/SSH/DLNA/Cast/PluginIndex/Telemetry servers with clean teardown', async () => {
      const flacBuf = fixtures.buildMinimalFlacBuffer({ sampleRate: 44100, channels: 2, seconds: 0.2 })
      assert.equal(flacBuf.subarray(0, 4).toString('ascii'), 'fLaC')
      assert.equal(flacBuf[4] & 0x7f, 0)
      assert.equal((flacBuf[4] & 0x80) !== 0, true)

      const loopDir = join(scratchRoot, 'loopback-ctx')
      const ctx = createTestContext({
        test: { id: 'LOOPBACK-SELFTEST', feature: 'F13', tier: 1, gate: 'RUNNABLE_NOW (GPUI Core)' },
        runDir: loopDir,
        outDir: loopDir
      })

      try {
        // 1. HTTP Audio + Range + Faults
      const httpSrv = await loopback.createHttpAudioServer(ctx, {
        faults: {
          '/auth.wav': { status: 401 },
          '/expired.wav': { status: 403 }
        }
      })
      assert.equal(httpSrv.env.NO_PROXY, 'localhost,127.0.0.1')
      const wavRes = await fetch(`${httpSrv.baseUrl}/tone.wav`)
      assert.equal(wavRes.status, 200)
      assert.equal(wavRes.headers.get('accept-ranges'), 'bytes')
      const wavFull = Buffer.from(await wavRes.arrayBuffer())
      assert.equal(wavFull.subarray(0, 4).toString('ascii'), 'RIFF')

      const rangeRes = await fetch(`${httpSrv.baseUrl}/tone.flac`, { headers: { Range: 'bytes=0-15' } })
      assert.equal(rangeRes.status, 206)
      assert.match(rangeRes.headers.get('content-range') || '', /^bytes 0-15\//)
      assert.equal((await rangeRes.arrayBuffer()).byteLength, 16)

      const badRangeRes = await fetch(`${httpSrv.baseUrl}/tone.wav`, { headers: { Range: 'bytes=99999999-' } })
      assert.equal(badRangeRes.status, 416)
      assert.equal((await fetch(`${httpSrv.baseUrl}/auth.wav`)).status, 401)
      assert.equal((await fetch(`${httpSrv.baseUrl}/missing.wav`)).status, 404)

      httpSrv.setFault('/drop1000.wav', { dropAfterBytes: 1000 })
      httpSrv.setFault('/drop0.wav', { dropAfterBytes: 0 })
      const readDrop = (pathname) =>
        new Promise((resolveDrop, rejectDrop) => {
          const timer = setTimeout(() => rejectDrop(new Error(`Timed out waiting for ${pathname}`)), 5000)
          const req = http.get(`${httpSrv.baseUrl}${pathname}`, (res) => {
            const chunks = []
            let aborted = false
            res.on('data', (c) => chunks.push(c))
            res.on('aborted', () => {
              aborted = true
            })
            res.on('error', () => {})
            res.on('close', () => {
              clearTimeout(timer)
              resolveDrop({
                status: res.statusCode,
                contentLength: Number(res.headers['content-length']),
                acceptRanges: res.headers['accept-ranges'],
                body: Buffer.concat(chunks),
                complete: res.complete,
                aborted
              })
            })
          })
          req.on('error', (err) => {
            clearTimeout(timer)
            rejectDrop(err)
          })
        })
      const drop1000 = await readDrop('/drop1000.wav')
      assert.equal(drop1000.status, 200)
      assert.equal(drop1000.acceptRanges, 'bytes')
      assert.equal(drop1000.contentLength, wavFull.length)
      assert.equal(drop1000.body.length, 1000)
      assert.deepEqual(drop1000.body, wavFull.subarray(0, 1000))
      assert.equal(drop1000.complete, false)
      assert.equal(drop1000.aborted, true)

      const drop0 = await readDrop('/drop0.wav')
      assert.equal(drop0.status, 200)
      assert.equal(drop0.contentLength, wavFull.length)
      assert.equal(drop0.body.length, 0)
      assert.equal(drop0.complete, false)

      const requestHttp = (method, pathname) =>
        new Promise((resolveReq, rejectReq) => {
          const timer = setTimeout(
            () => rejectReq(new Error(`Timed out waiting for ${method} ${pathname}`)),
            5000
          )
          const req = http.request(`${httpSrv.baseUrl}${pathname}`, { method }, (res) => {
            const chunks = []
            res.on('data', (c) => chunks.push(c))
            res.on('error', (err) => {
              clearTimeout(timer)
              rejectReq(err)
            })
            res.on('end', () => {
              clearTimeout(timer)
              resolveReq({
                status: res.statusCode,
                connection: res.headers.connection,
                contentLength: Number(res.headers['content-length']),
                acceptRanges: res.headers['accept-ranges'],
                body: Buffer.concat(chunks),
                complete: res.complete
              })
            })
          })
          req.on('error', (err) => {
            clearTimeout(timer)
            rejectReq(err)
          })
          req.end()
        })

      const headDrop1000 = await requestHttp('HEAD', '/drop1000.wav')
      assert.equal(headDrop1000.status, 200)
      assert.equal(headDrop1000.connection, 'close')
      assert.equal(headDrop1000.acceptRanges, 'bytes')
      assert.equal(headDrop1000.contentLength, wavFull.length)
      assert.equal(headDrop1000.body.length, 0)
      assert.equal(headDrop1000.complete, true)

      const afterHeadDrop1000 = await requestHttp('GET', '/tone.wav')
      assert.equal(afterHeadDrop1000.status, 200)
      assert.equal(afterHeadDrop1000.body.length, wavFull.length)
      assert.equal(afterHeadDrop1000.complete, true)

      const headDrop0 = await requestHttp('HEAD', '/drop0.wav')
      assert.equal(headDrop0.status, 200)
      assert.equal(headDrop0.connection, 'close')
      assert.equal(headDrop0.body.length, 0)
      assert.equal(headDrop0.complete, true)

      const afterHeadDrop0 = await requestHttp('GET', '/tone.wav')
      assert.equal(afterHeadDrop0.status, 200)
      assert.equal(afterHeadDrop0.body.length, wavFull.length)
      assert.equal(afterHeadDrop0.complete, true)

      // 2. Radio Browser + ICY StreamTitle
      const radioSrv = await loopback.createRadioIcyServer(ctx, {
        initialStreamTitle: 'Initial Radio Track',
        metaint: 1024,
        icyChunkCount: 2,
        chunkIntervalMs: 5
      })
      assert.equal(radioSrv.env.TWILIGHT_RADIO_BROWSER_MIRRORS, radioSrv.baseUrl)
      const stations = await (await fetch(`${radioSrv.baseUrl}/json/stations/byname/jazz`)).json()
      assert.ok(Array.isArray(stations) && stations.length >= 1)
      const m3uText = await (await fetch(`${radioSrv.baseUrl}/playlist.m3u`)).text()
      assert.ok(m3uText.includes('#EXTM3U'))
      radioSrv.setStreamTitle('Updated ICY Track')
      const icyRes = await fetch(`${radioSrv.baseUrl}/live.wav`, { headers: { 'Icy-MetaData': '1' } })
      assert.equal(icyRes.headers.get('icy-metaint'), '1024')
      const icyBody = Buffer.from(await icyRes.arrayBuffer())
      assert.ok(icyBody.includes(Buffer.from("StreamTitle='Updated ICY Track';", 'utf8')))

      // 3. Podcast RSS + 304 + bad XML
      const podSrv = await loopback.createPodcastServer(ctx)
      const feedRes = await fetch(podSrv.feedUrl)
      assert.equal(feedRes.status, 200)
      const feedEtag = feedRes.headers.get('etag')
      assert.ok((await feedRes.text()).includes('<rss'))
      const notMod = await fetch(podSrv.feedUrl, { headers: { 'If-None-Match': feedEtag } })
      assert.equal(notMod.status, 304)
      podSrv.addEpisode({ title: 'Episode 2', fileName: 'ep2.wav' })
      const feedRes2 = await fetch(podSrv.feedUrl, { headers: { 'If-None-Match': feedEtag } })
      assert.equal(feedRes2.status, 200)
      assert.ok((await feedRes2.text()).includes('Episode 2'))

      // 4. WebDAV OPTIONS / PROPFIND / Basic 401 / Range
      const davSrv = await loopback.createWebDavServer(ctx, { username: 'u', password: 'p' })
      assert.equal((await fetch(`${davSrv.baseUrl}/`, { method: 'PROPFIND' })).status, 401)
      const davAuth = `Basic ${Buffer.from('u:p').toString('base64')}`
      const davProp = await fetch(`${davSrv.baseUrl}/`, {
        method: 'PROPFIND',
        headers: { Authorization: davAuth, Depth: '1' }
      })
      assert.equal(davProp.status, 207)
      assert.ok((await davProp.text()).includes('/Music/'))
      const davMusicProp = await fetch(`${davSrv.baseUrl}/Music`, {
        method: 'PROPFIND',
        headers: { Authorization: davAuth, Depth: '1' }
      })
      assert.equal(davMusicProp.status, 207)
      assert.ok((await davMusicProp.text()).includes('webdav-track.wav'))
      const davRange = await fetch(`${davSrv.baseUrl}/Music/webdav-track.wav`, {
        headers: { Authorization: davAuth, Range: 'bytes=0-15' }
      })
      assert.equal(davRange.status, 206)

      // 5. Explicit-TLS FTPS + SSH banner probe
      const tlsCreds = loopback.generateSelfSignedLoopbackPem(ctx.allocateDir('tls-certs'))
      const ftpsSrv = await loopback.createFtpServer(ctx, {
        tls: true,
        tlsCreds,
        username: 'ftpuser',
        password: 'ftppass'
      })
      const ftpGreeting = await new Promise((resolveFtp, rejectFtp) => {
        const sock = net.connect(ftpsSrv.port, '127.0.0.1')
        let lines = ''
        let sentAuth = false
        sock.setTimeout(5000)
        sock.on('data', (chunk) => {
          lines += chunk.toString('utf8')
          if (lines.includes('234 ')) {
            sock.removeAllListeners('data')
            const tlsSock = tls.connect({ socket: sock, rejectUnauthorized: false }, () => {
              tlsSock.write('USER ftpuser\r\n')
            })
            let tlsBuf = ''
            tlsSock.on('data', (d) => {
              tlsBuf += d.toString('utf8')
              if (tlsBuf.includes('230 ')) {
                tlsSock.write('QUIT\r\n')
                tlsSock.end()
                resolveFtp(tlsBuf)
              } else if (tlsBuf.includes('331 ')) {
                tlsSock.write('PASS ftppass\r\n')
              }
            })
            tlsSock.on('error', rejectFtp)
          } else if (lines.includes('220 ') && !sentAuth) {
            sentAuth = true
            sock.write('AUTH TLS\r\n')
          }
        })
        sock.on('error', rejectFtp)
      })
      assert.ok(ftpGreeting.includes('230 '))

      const sshSrv = await loopback.createSshProbeServer(ctx)
      const sshBanner = await new Promise((resolveSsh, rejectSsh) => {
        const sock = net.connect(sshSrv.port, '127.0.0.1')
        sock.once('data', (d) => {
          sock.destroy()
          resolveSsh(d.toString('utf8'))
        })
        sock.once('error', rejectSsh)
      })
      assert.ok(sshBanner.startsWith('SSH-2.0-'))

      // 6. DLNA MediaServer + Chromecast TLS protobuf
      const dlnaSrv = await loopback.createDlnaServer(ctx)
      assert.ok((await (await fetch(dlnaSrv.deviceUrl)).text()).includes('ContentDirectory:1'))
      const soapRes = await fetch(`${dlnaSrv.baseUrl}/ctl/ContentDir`, {
        method: 'POST',
        headers: { SOAPAction: '"urn:schemas-upnp-org:service:ContentDirectory:1#Browse"' },
        body: '<Browse/>'
      })
      assert.equal(soapRes.status, 200)
      assert.ok((await soapRes.text()).includes('DIDL-Lite'))

      const castSrv = await loopback.createChromecastTlsServer(ctx, { tlsCreds })
      const pongMsg = await new Promise((resolveCast, rejectCast) => {
        const sock = tls.connect(castSrv.port, '127.0.0.1', { rejectUnauthorized: false }, () => {
          const ping = loopback.encodeCastMessage({
            sourceId: 'sender-0',
            destinationId: 'receiver-0',
            namespace: 'urn:x-cast:com.google.cast.tp.heartbeat',
            payloadUtf8: JSON.stringify({ type: 'PING' })
          })
          const frame = Buffer.alloc(4 + ping.length)
          frame.writeUInt32BE(ping.length, 0)
          ping.copy(frame, 4)
          sock.write(frame)
        })
        let rx = Buffer.alloc(0)
        sock.on('data', (chunk) => {
          rx = Buffer.concat([rx, chunk])
          if (rx.length >= 4) {
            const len = rx.readUInt32BE(0)
            if (rx.length >= 4 + len) {
              const decoded = loopback.decodeCastMessage(rx.subarray(4, 4 + len))
              sock.end()
              resolveCast(decoded)
            }
          }
        })
        sock.once('error', rejectCast)
      })
      assert.equal(JSON.parse(pongMsg.payloadUtf8).type, 'PONG')

      // 7. Ed25519 Signed Plugin Index + Trusted Publishers + Telemetry + Streaming + Update
      const pluginSrv = await loopback.createPluginIndexServer(ctx)
      const indexJson = await (await fetch(pluginSrv.indexUrl)).json()
      const entry = indexJson.plugins[0]
      assert.equal(entry.publisherSignature.algorithm, 'ed25519')
      const signedPayload = loopback.buildSignedEntryPayload(entry, pluginSrv.baseUrl)
      const sigOk = cryptoVerify(
        null,
        Buffer.from(signedPayload, 'utf8'),
        pluginSrv.keyPair.publicKeyPem,
        Buffer.from(entry.publisherSignature.value, 'base64')
      )
      assert.equal(sigOk, true, 'Ed25519 plugin index signature must verify against SPKI PEM')
      const tepRes = await fetch(entry.sourceUrl)
      const tepBuf = Buffer.from(await tepRes.arrayBuffer())
      assert.equal(createHash('sha256').update(tepBuf).digest('hex'), entry.checksumSha256)

      const telSrv = await loopback.createTelemetryServer(ctx)
      const telPost = await fetch(telSrv.endpointUrl, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ schemaVersion: 1, events: [{ type: 'app_start' }] })
      })
      assert.equal(telPost.status, 202)
      assert.equal(telSrv.receivedEvents.length, 1)

      const provSrv = await loopback.createStreamingProviderServer(ctx)
      assert.equal((await fetch(`${provSrv.baseUrl}/api/ncm/login/status`)).status, 200)
      const updSrv = await loopback.createUpdateFeedServer(ctx)
      assert.equal((await fetch(updSrv.feedUrl)).status, 200)

      const tClean = Date.now()
      const errs = await ctx.cleanup()
      assert.deepEqual(errs, [])
      assert.ok(Date.now() - tClean < 2000, 'Loopback cleanup should complete promptly')
      } finally {
        await ctx.cleanup()
      }
    })

    it('supports tests/e2e/run.mjs tier ordering, --list --json, and non-zero exit code on failing tests', () => {
      const parsed = unifiedRunner.parseArgs([
        '--tier',
        '2,4',
        '--feature',
        'F01,F20',
        '--id',
        'F01-T2-01',
        '--tag',
        'smoke',
        '--include-gated',
        '--build-profile',
        'debug',
        '--bail',
        '--json',
        '--list'
      ])
      assert.deepEqual([...parsed.tiers], [2, 4])
      assert.deepEqual([...parsed.features], ['F01', 'F20'])
      assert.deepEqual([...parsed.ids], ['F01-T2-01'])
      assert.deepEqual([...parsed.tags], ['smoke'])
      assert.equal(parsed.includeGated, true)
      assert.equal(parsed.buildProfile, 'debug')
      assert.equal(parsed.bail, true)
      assert.equal(parsed.json, true)
      assert.equal(parsed.list, true)

      const sorted = unifiedRunner.sortTestsByTier([
        { id: 'T4-01', tier: 4, feature: 'F01' },
        { id: 'F02-T1-01', tier: 1, feature: 'F02' },
        { id: 'F01-T2-01', tier: 2, feature: 'F01' },
        { id: 'F01-T1-02', tier: 1, feature: 'F01' }
      ])
      assert.deepEqual(
        sorted.map((t) => t.id),
        ['F01-T1-02', 'F02-T1-01', 'F01-T2-01', 'T4-01']
      )

      const runmjsPath = join(unifiedRunner.REPO_ROOT, 'tests', 'e2e', 'run.mjs')
      const listRes = spawnSync(process.execPath, [runmjsPath, '--list', '--json'], {
        cwd: unifiedRunner.REPO_ROOT,
        encoding: 'utf8',
        windowsHide: true
      })
      assert.equal(listRes.status, 0, listRes.stderr)
      const listJson = JSON.parse(listRes.stdout)
      assert.equal(listJson.discovered, 255)
      assert.equal(listJson.selected, 255)
      assert.equal(listJson.skippedByGate, 0)
      assert.equal(listJson.tests.length, 255)
      for (let i = 1; i < listJson.tests.length; i += 1) {
        assert.ok(
          listJson.tests[i - 1].tier <= listJson.tests[i].tier,
          'Listed tests must be sorted by tier 1 -> 2 -> 3 -> 4'
        )
      }

      const dryRunRes = spawnSync(
        process.execPath,
        [runmjsPath, '--dry-run', '--include-gated', '--json'],
        {
          cwd: unifiedRunner.REPO_ROOT,
          encoding: 'utf8',
          windowsHide: true
        }
      )
      assert.equal(dryRunRes.status, 0, dryRunRes.stderr)
      const dryRunJson = JSON.parse(dryRunRes.stdout)
      assert.equal(dryRunJson.valid, true)
      assert.equal(dryRunJson.discovered, 255)
      assert.equal(dryRunJson.selected, 255)
      assert.equal(dryRunJson.skippedByGate, 0)
      assert.equal(dryRunJson.thresholdCounts.total, 255)
      assert.ok(dryRunJson.thresholdCounts.tier1 >= 105)
      assert.ok(dryRunJson.thresholdCounts.tier2 >= 105)
      assert.ok(dryRunJson.thresholdCounts.tier3 >= 21)
      assert.ok(dryRunJson.thresholdCounts.tier4 >= 11)

      const tempSuiteDir = join(scratchRoot, 'runner-temp-suite')
      mkdirSync(tempSuiteDir, { recursive: true })
      const tempSuiteFile = join(tempSuiteDir, 'dummy.test.mjs')
      const harnessUrl = new URL('./harness.mjs', import.meta.url).href
      writeFileSync(
        tempSuiteFile,
        `import { normalizeTestDescriptor } from ${JSON.stringify(harnessUrl)}\n` +
          `export function registerTests(suite) {\n` +
          `  suite.test({ id: 'TMP-T3-01', feature: 'F01', tier: 3, gate: 'RUNNABLE_NOW (GPUI Core)', title: 'T3 fail', async run(ctx) { ctx.assert.equal(1, 2, 'deliberate failure'); } })\n` +
          `  suite.test({ id: 'TMP-T2-GATED', feature: 'F01', tier: 2, gate: 'GATED_M1', title: 'T2 gated', async run(ctx) { ctx.assert.ok(true); } })\n` +
          `  suite.test({ id: 'TMP-T1-01', feature: 'F01', tier: 1, gate: 'RUNNABLE_NOW (GPUI Core)', title: 'T1 pass', async run(ctx) { ctx.assert.ok(true); } })\n` +
          `}\n`
      )
      const tempOutDir = join(scratchRoot, 'runner-temp-out')
      const failRun = spawnSync(
        process.execPath,
        [runmjsPath, '--suite', tempSuiteFile, '--out-dir', tempOutDir, '--json'],
        {
          cwd: unifiedRunner.REPO_ROOT,
          encoding: 'utf8',
          windowsHide: true
        }
      )
      assert.equal(failRun.status, 1, 'Runner must exit non-zero when any test fails')
      const summary = JSON.parse(readFileSync(join(tempOutDir, 'summary.json'), 'utf8'))
      assert.equal(summary.summary.discovered, 3)
      assert.equal(summary.summary.selected, 2)
      assert.equal(summary.summary.passed, 1)
      assert.equal(summary.summary.failed, 1)
      assert.equal(summary.summary.skipped, 1)
      assert.equal(summary.byGate.GATED_M1.skipped, 1)
      assert.deepEqual(
        summary.results.map((r) => r.id),
        ['TMP-T1-01', 'TMP-T3-01'],
        'Runner must execute tests in tier order 1 -> 3'
      )
    })

    it('resolves capture_client.exe lazily in launchElectron unless requireCaptureClient is true', async () => {
      const refDir = join(scratchRoot, 'electron-lazy-ref')
      mkdirSync(join(refDir, 'out', 'main'), { recursive: true })
      writeFileSync(join(refDir, 'out', 'main', 'index.js'), '// stub\n')
      const spawnMarker = join(refDir, 'spawned.txt')
      writeFileSync(
        join(refDir, 'index.js'),
        `const fs = require('node:fs'); fs.writeFileSync(${JSON.stringify(spawnMarker)}, 'spawned'); process.exit(7);\n`
      )
      const missingCapture = join(scratchRoot, 'missing-capture_client.exe')
      const strictUserDir = join(scratchRoot, 'electron-lazy-strict')
      await assert.rejects(
        () =>
          launchElectron({
            referenceRoot: refDir,
            electronExe: process.execPath,
            userDataDir: strictUserDir,
            captureExe: missingCapture,
            requireCaptureClient: true
          }),
        /capture_client\.exe not found/
      )
      assert.equal(existsSync(spawnMarker), false)

      const lazyUserDir = join(scratchRoot, 'electron-lazy-ok')
      await assert.rejects(
        () =>
          launchElectron({
            referenceRoot: refDir,
            electronExe: process.execPath,
            userDataDir: lazyUserDir,
            captureExe: missingCapture
          }),
        /exited \(code 7\) while waiting for: Electron main inspector URL/
      )
      assert.equal(existsSync(spawnMarker), true)
      const injected = JSON.parse(readFileSync(join(lazyUserDir, 'settings.json'), 'utf8'))
      assert.equal(injected.softwareVolume, 0)
      assert.equal(injected.audioOutput, 'bridge-pcm')
      assert.equal(injected.audioDevice, '48000/2')
    })
  })
}

export function registerTests(suite) {
  suite.test({
    id: 'SELFTEST-01',
    feature: 'F02',
    tier: 1,
    gate: 'RUNNABLE_NOW (Reference/SelfCheck)',
    targets: ['harness-selftest'],
    tags: ['selftest', 'fixtures'],
    title: 'Generate isolated profile, UTF-8 no-BOM settings, WAV, M3U, PLS, LRC, TTML, theme, and plugin fixtures',
    async run(ctx) {
      const workDir = ctx.allocateDir('fixtures')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)

      const gpuiSettings = ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir]
      })
      const electronSettings = ctx.fixtures.writeElectronSettings(
        profile.profileDir,
        { libraryFolders: [profile.musicDir] },
        { includeHiddenPages: true }
      )

      const gpuiBytes = readFileSync(gpuiSettings)
      ctx.assert.notEqual(gpuiBytes[0], 0xef, 'GPUI settings.json must not have UTF-8 BOM')
      const parsedGpui = JSON.parse(gpuiBytes.toString('utf8'))
      ctx.assert.deepEqual(parsedGpui.libraryFolders, [profile.musicDir])
      ctx.assert.equal(parsedGpui.softwareVolume, 0, 'GPUI E2E settings must default softwareVolume=0')

      const electronBytes = readFileSync(electronSettings)
      ctx.assert.notEqual(electronBytes[0], 0xef, 'Electron settings.json must not have UTF-8 BOM')
      const parsedElectron = JSON.parse(electronBytes.toString('utf8'))
      ctx.assert.equal(parsedElectron.softwareVolume, 0)
      ctx.assert.includes(parsedElectron.navigationPages.order, 'analytics')
      ctx.assert.includes(parsedElectron.navigationPages.order, 'radio')
      ctx.assert.includes(parsedElectron.navigationPages.order, 'network')

      const wav = ctx.fixtures.writeWavFixture(join(profile.musicDir, 'tone-440.wav'), {
        seconds: 1,
        freqHz: 440
      })
      const wavBuf = readFileSync(wav.filePath)
      ctx.assert.equal(wavBuf.subarray(0, 4).toString('ascii'), 'RIFF')
      ctx.assert.equal(wavBuf.subarray(8, 12).toString('ascii'), 'WAVE')
      ctx.assert.ok(wavBuf.subarray(44).every((b) => b === 0))

      const plugin = ctx.fixtures.writeGpuiPluginFixture(join(workDir, 'sample-gpui-plugin'))
      ctx.assert.ok(existsSync(plugin.manifestPath))
      ctx.assert.ok(existsSync(plugin.entryPath))
    }
  })

  suite.test({
    id: 'SELFTEST-02',
    feature: 'F19',
    tier: 1,
    gate: 'RUNNABLE_NOW (GPUI Core)',
    targets: ['server'],
    tags: ['selftest', 'server'],
    title: 'Verify twilight-server.exe init, start, health, remote-status, and clean stop in isolated dir',
    timeoutMs: 45000,
    async run(ctx) {
      const server = await ctx.gpui.startServer({ timeoutMs: 25000 })
      ctx.log('Started twilight-server', { pid: server.pid, remotePort: server.remotePort })
      ctx.assert.equal(server.status.phase, 'ready')
      ctx.assert.ok(
        Number.isFinite(server.remotePort) && server.remotePort > 0,
        `Expected valid remotePort, got ${server.remotePort}`
      )

      const health = server.health()
      ctx.assert.equal(health.status, 0, `server health failed: ${health.stderr}`)
      ctx.assert.equal(health.json?.phase, 'ready')

      const remoteStatus = server.cli('remote-status')
      ctx.assert.equal(remoteStatus.status, 0, `remote-status failed: ${remoteStatus.stderr}`)

      await server.stop()
      const lockFile = join(server.dataDir, 'server.lock')
      ctx.assert.ok(!existsSync(lockFile), `server.lock should be removed after stop: ${lockFile}`)
    }
  })

  suite.test({
    id: 'SELFTEST-03',
    feature: 'F01',
    tier: 1,
    gate: 'RUNNABLE_NOW (GPUI Core)',
    targets: ['gpui'],
    tags: ['selftest', 'gpui-live'],
    title: 'Launch live GPUI, inspect audit & dynamic DPI, inject safe click/hotkey/key, and capture PNG',
    timeoutMs: 90000,
    async run(ctx) {
      const profileDir = ctx.allocateDir('gpui-selftest')
      ctx.fixtures.writeGpuiSettings(profileDir, { theme: 'dark', language: 'zh-CN' })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir,
        visualDate: '2026-04-01T12:00:00Z',
        visualFrameSeconds: 0
      })

      const ui = gpui.readUi()
      const sess = gpui.readSession()
      ctx.assert.assertAuditContains(ui, { pid: gpui.pid })
      ctx.assert.assertAuditContains(sess, { pid: gpui.pid, ready: true })
      ctx.assert.equal(sess.volume, 0, 'GPUI isolated E2E launch must default volume to 0')
      ctx.assert.ok(gpui.win?.dpi >= 96, `Expected valid DPI >= 96, got ${gpui.win?.dpi}`)

      await gpui.hotkey('Ctrl+K')
      const paletteOpenUi = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur?.dialog === '命令面板' ? cur : null
      }, 'CommandPalette open via Ctrl+K')
      ctx.assert.equal(paletteOpenUi.dialog, '命令面板')

      await gpui.pressKey('escape')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === null, 'CommandPalette closed via escape')

      const capturePath = join(ctx.runDir, 'gpui-selftest.png')
      const cap = gpui.captureWindow(capturePath, { width: 1200, height: 800, logical: true })
      ctx.assert.assertPngValid(capturePath, {
        width: cap.width,
        height: cap.height
      })
    }
  })

  suite.test({
    id: 'SELFTEST-04',
    feature: 'F21',
    tier: 4,
    gate: 'RUNNABLE_NOW (GPUI Core)',
    targets: ['both'],
    tags: ['selftest', 'visual-parity', 'dual-end'],
    title: 'Dual-end live Electron CDP + GPUI capture at matched dynamic DPI dimensions & visual-parity manifest',
    timeoutMs: 120000,
    async run(ctx) {
      const electronDir = ctx.allocateDir('electron-profile')
      const gpuiDir = ctx.allocateDir('gpui-profile')
      const fixedDate = '2026-04-01T12:00:00Z'

      ctx.fixtures.writeElectronSettings(
        electronDir,
        { theme: 'dark', language: 'zh-CN' },
        { includeHiddenPages: true }
      )
      ctx.fixtures.writeGpuiSettings(gpuiDir, { theme: 'dark', language: 'zh-CN' })

      const electron = await ctx.electron.launch({
        userDataDir: electronDir,
        fixedDate
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: gpuiDir,
        visualDate: fixedDate,
        visualFrameSeconds: 0
      })

      const pair = await ctx.visual.captureDualEndPair({
        sceneId: 'selftest-home-dark',
        feature: 'F21',
        title: 'Selftest Home Dark Dual-End Parity',
        electronSession: electron,
        gpuiSession: gpui,
        logicalWidth: 1200,
        logicalHeight: 800
      })

      ctx.assert.assertPngValid(pair.electronPng)
      ctx.assert.assertPngValid(pair.gpuiPng)
      ctx.assert.assertDimensionsMatch(pair.electronPng, pair.gpuiPng)
      ctx.assert.ok(pair.dimensionsMatch)
      ctx.assert.ok(existsSync(join(ctx.visualDir, 'manifest.json')))
      ctx.assert.ok(existsSync(join(ctx.visualDir, 'manifest.md')))
      ctx.assert.ok(existsSync(join(ctx.visualDir, 'index.html')))
    }
  })
}
