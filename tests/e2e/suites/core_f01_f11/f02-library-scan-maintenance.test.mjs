import { spawnSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, readFileSync, renameSync, unlinkSync, writeFileSync } from 'node:fs'
import { mkdir, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

function isScanSettled(scan) {
  if (!scan) return false
  return !['running', 'pauseRequested', 'paused', 'cancelling', 'interrupting'].includes(
    scan.state
  )
}

async function openLibrarySettingsDiagnostics(gpui) {
  if (gpui.readUi()?.tool !== 'Settings') {
    await gpui.clickElement('tb-settings')
    await gpui.waitUntil(() => gpui.readUi()?.tool === 'Settings', 'Settings opened')
  }
  await gpui.clickElement('settings-nav-library')
  await gpui.waitForElement('settings-scan-toggle')
  if (!gpui.readUi()?.diagnosticsOpen) {
    await gpui.clickElement('settings-scan-toggle')
    await gpui.waitUntil(() => gpui.readUi()?.diagnosticsOpen === true, 'Library diagnostics expanded')
  }
  await gpui.waitForElement('settings-scan-library')
  for (let i = 0; i < 8; i += 1) {
    const cur = gpui.readUi()
    const rect = cur?.elements?.['settings-scan-library']?.[0]
    if (rect && rect[1] >= 48 && rect[1] + rect[3] <= (cur.height || 880) - 120) break
    await gpui.scrollLogical(
      Math.round((cur?.width || 1200) * 0.65),
      Math.round((cur?.height || 800) * 0.5),
      -360
    )
  }
}

async function triggerAndWaitScan(gpui, minCount = 0, timeoutMs = 45000) {
  await openLibrarySettingsDiagnostics(gpui)
  const nextJobId = (gpui.readUi()?.scan?.jobId ?? 0) + 1
  await gpui.clickElement('settings-scan-library')
  return gpui.waitUntil(() => {
    const cur = gpui.readUi()
    if (!cur?.scan || (cur.scan.jobId ?? 0) < nextJobId) return null
    if (!isScanSettled(cur.scan)) return null
    if ((cur.libraryCount ?? 0) < minCount) return null
    return cur
  }, `Scan job >= ${nextJobId} settled with libraryCount >= ${minCount}`, timeoutMs)
}

async function closeSettingsAndSettle(gpui) {
  if (gpui.readUi()?.tool !== 'Settings') return
  await gpui.clickElement('tb-settings')
  await gpui.waitUntil(() => {
    const u = gpui.readUi()
    if (u?.tool !== null) return false
    if (Object.keys(u?.elements || {}).some((k) => k.startsWith('settings-nav-'))) return false
    if (
      u?.page === 'local-home' &&
      (u?.elements?.['tb-back'] || (u?.elements?.['tb-menu']?.[0]?.[0] ?? 99) >= 30)
    ) {
      return false
    }
    return true
  }, 'Settings closed and titlebar settled')
  await sleep(150)
}

async function navigateLocalPage(gpui, pageId) {
  let ui = gpui.readUi()
  if (ui?.page === pageId && ui?.detailSection === 'tracks') return ui
  if (ui?.tool === 'Settings') {
    await closeSettingsAndSettle(gpui)
  }
  if (!gpui.readUi()?.menuOpen) {
    await gpui.waitForElement('tb-menu', 10000)
    await gpui.clickElement('tb-menu')
    ui = await gpui.waitUntil(() => (gpui.readUi()?.menuOpen ? gpui.readUi() : null), 'SideMenu open')
  }
  await gpui.waitUntil(
    () => gpui.readUi()?.elements?.['nav-group-local-library'] || gpui.readUi()?.elements?.[`nav-item-${pageId}`],
    'SideMenu local-library group mounted'
  )
  ui = gpui.readUi()
  const expanded = Array.isArray(ui?.expandedGroups) ? ui.expandedGroups : []
  if (!ui?.elements?.[`nav-item-${pageId}`] && !expanded.includes('local-library')) {
    await gpui.clickElement('nav-group-local-library')
    await gpui.waitUntil(
      () => (gpui.readUi()?.expandedGroups || []).includes('local-library'),
      'local-library group expanded'
    )
  }
  await gpui.waitUntil(
    () => gpui.readUi()?.elements?.[`nav-child-${pageId}`]?.length > 0,
    `nav-child-${pageId} visible`
  )
  await gpui.clickElement(`nav-child-${pageId}`)
  return gpui.waitUntil(() => {
    const cur = gpui.readUi()
    return cur?.page === pageId ? cur : null
  }, `page === ${pageId}`)
}

export function registerTests(suite) {
  suite.test({
    id: 'F02-T1-01',
    feature: 'F02',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['library', 'scan', 'cue', 'sqlite'],
    title: 'Configure libraryFolders, scan tagged WAVs + multi-track CUE sheet, and verify SQLite persistence across restart',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f02-t1-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'alpha.wav'), {
        title: 'Alpha Wave',
        artist: 'Scan Artist',
        album: 'Scan Album',
        genre: 'Electronic',
        seconds: 1
      })
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'disc.wav'), { seconds: 6 })
      ctx.fixtures.writeCueFixture(join(profile.musicDir, 'album.cue'), {
        audioFile: 'disc.wav',
        albumTitle: 'CUE Test Disc',
        tracks: [
          { number: 1, title: 'Opening Movement', index01: '00:00:00' },
          { number: 2, title: 'Second Movement', index01: '00:03:00' }
        ]
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir]
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const scanned = await triggerAndWaitScan(gpui, 3)
      ctx.assert.equal(scanned.libraryCount, 3, '1 WAV + 2 CUE tracks should index as 3 tracks')
      await gpui.close()

      const db = new DatabaseSync(profile.dbPath, { open: true })
      try {
        const count = db.prepare('SELECT COUNT(*) AS c FROM tracks').get().c
        ctx.assert.equal(count, 3, 'SQLite tracks table must persist all 3 scanned tracks')
      } finally {
        db.close()
      }

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      ctx.assert.equal(gpui2.readUi()?.libraryCount, 3, 'libraryCount persists across restart')
    }
  })

  suite.test({
    id: 'F02-T1-02',
    feature: 'F02',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['library', 'scan', 'pause', 'resume', 'cancel'],
    title: 'Pause, resume, and cancel an active multi-file library scan cleanly without corrupting SQLite',
    timeoutMs: 120000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f02-t1-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const TOTAL_WAVS = 1400
      const PAD_DIRS = 40
      const PAD_FILES_PER_DIR = 10
      const PAD_CUES = 400
      const seedWav = ctx.fixtures.writeWavFixture(
        join(profile.musicDir, 'aaa-tracks', 'track-0000.wav'),
        { seconds: 0.01 }
      )
      const wavBytes = readFileSync(seedWav.filePath)
      await Promise.all(
        Array.from({ length: 19 }, (_, idx) =>
          writeFile(
            join(profile.musicDir, 'aaa-tracks', `track-${String(idx + 1).padStart(4, '0')}.wav`),
            wavBytes
          )
        )
      )
      const emptyBuf = Buffer.alloc(0)
      for (let batchStart = 0; batchStart < PAD_DIRS; batchStart += 20) {
        const batchLen = Math.min(20, PAD_DIRS - batchStart)
        await Promise.all(
          Array.from({ length: batchLen }, async (_, offset) => {
            const d = batchStart + offset
            const padDir = join(profile.musicDir, `mid-pad-${String(d).padStart(3, '0')}`)
            await mkdir(padDir, { recursive: true })
            await Promise.all(
              Array.from({ length: PAD_FILES_PER_DIR }, (_, f) =>
                writeFile(join(padDir, `n-${f}.txt`), emptyBuf)
              )
            )
          })
        )
      }
      const cuePadDir = join(profile.musicDir, 'mid-pad-cues')
      await mkdir(cuePadDir, { recursive: true })
      const cuePadBuf = Buffer.from(
        `FILE "sub/pad.wav" WAVE\n  TRACK 01 AUDIO\n    TITLE "Pad"\n    INDEX 01 00:00:00\n${'REM COMMENT pad\n'.repeat(1500)}`,
        'utf8'
      )
      for (let i = 0; i < PAD_CUES; i += 40) {
        const batchLen = Math.min(40, PAD_CUES - i)
        await Promise.all(
          Array.from({ length: batchLen }, (_, offset) =>
            writeFile(join(cuePadDir, `pad-${String(i + offset).padStart(3, '0')}.cue`), cuePadBuf)
          )
        )
      }
      const zzzDir = join(profile.musicDir, 'zzz-tracks')
      await mkdir(zzzDir, { recursive: true })
      for (let i = 20; i < TOTAL_WAVS; i += 64) {
        const batchLen = Math.min(64, TOTAL_WAVS - i)
        await Promise.all(
          Array.from({ length: batchLen }, (_, offset) =>
            writeFile(join(zzzDir, `track-${String(i + offset).padStart(4, '0')}.wav`), wavBytes)
          )
        )
      }
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir]
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openLibrarySettingsDiagnostics(gpui)
      const prevJobId = gpui.readUi()?.scan?.jobId ?? 0
      const startBtnRect = gpui.readUi()?.elements?.['settings-scan-library']?.[0]
      ctx.assert.ok(startBtnRect, 'settings-scan-library rect must exist')
      const preStartY = startBtnRect[1]
      const startPt = gpui.logicalToPhysical(
        startBtnRect[0] + startBtnRect[2] / 2,
        startBtnRect[1] + startBtnRect[3] / 2
      )
      const clickFast = (pt) => {
        const res = spawnSync(
          gpui.binaries.captureExe,
          ['--client-click', String(gpui.hwnd), String(gpui.pid), String(pt.x), String(pt.y)],
          {
            encoding: 'utf8',
            windowsHide: true,
            timeout: 5000,
            env: { ...process.env, TWILIGHT_CAPTURE_KEEP_POINTER: '1' }
          }
        )
        if (res.status !== 0) {
          throw new Error(`--client-click failed (${res.status}): ${res.stderr || res.stdout}`)
        }
      }
      clickFast(startPt)

      let pausedObserved = false
      let lastPauseClickAt = 0
      let lastClickedPauseRect = null
      const deadline = Date.now() + 25000
      while (Date.now() < deadline) {
        const cur = gpui.readUi()
        if (
          cur?.scan?.jobId > prevJobId &&
          cur?.scan?.state === 'paused' &&
          cur?.elements?.['settings-scan-resume']?.length > 0 &&
          cur?.elements?.['settings-scan-cancel']?.length > 0
        ) {
          pausedObserved = true
          break
        }
        const pauseRect = cur?.elements?.['settings-scan-pause']?.[0]
        const pauseRectKey = pauseRect ? JSON.stringify(pauseRect.map((v) => Math.round(v))) : null
        const hasPath = Boolean(cur?.scan?.progress?.currentPath)
        const postWrapLayout = Boolean(pauseRect && pauseRect[1] > preStartY + 40)
        if (
          hasPath &&
          postWrapLayout &&
          pauseRect[2] > 0 &&
          pauseRect[3] > 0 &&
          (cur?.scan?.jobId ?? 0) > prevJobId &&
          cur?.scan?.state === 'running' &&
          cur?.scan?.progress?.phase !== 'writing' &&
          !cur?.elements?.['settings-scan-resume']?.length &&
          (pauseRectKey !== lastClickedPauseRect || Date.now() - lastPauseClickAt >= 3000)
        ) {
          lastPauseClickAt = Date.now()
          lastClickedPauseRect = pauseRectKey
          clickFast(
            gpui.logicalToPhysical(
              pauseRect[0] + pauseRect[2] / 2,
              pauseRect[1] + pauseRect[3] / 2
            )
          )
        } else if (isScanSettled(cur?.scan) && (cur?.scan?.jobId ?? 0) > prevJobId) {
          break
        }
        await sleep(10)
      }
      ctx.assert.equal(pausedObserved, true, 'Must pause active scan before completion')

      // Resume briefly then cancel
      const resumeRect = await gpui.waitForElement('settings-scan-resume', 10000)
      clickFast(
        gpui.logicalToPhysical(resumeRect[0] + resumeRect[2] / 2, resumeRect[1] + resumeRect[3] / 2)
      )
      const cancelRect = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        if (cur?.scan?.state !== 'running') return null
        return cur?.elements?.['settings-scan-cancel']?.find((r) => r[2] > 0 && r[3] > 0) || null
      }, 'Scan resumed into running state with cancel control visible')
      clickFast(
        gpui.logicalToPhysical(cancelRect[0] + cancelRect[2] / 2, cancelRect[1] + cancelRect[3] / 2)
      )
      const settledUi = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur?.scan?.jobId > prevJobId && isScanSettled(cur?.scan) ? cur : null
      }, 'Scan settled after resume/cancel')
      ctx.assert.equal(settledUi.scan?.state, 'cancelled', 'Resumed scan must settle as cancelled')
      ctx.assert.equal(settledUi.error, null)

      // Subsequent full rescan reconciles cleanly back to all tracks
      await openLibrarySettingsDiagnostics(gpui)
      const rescanJobId = (gpui.readUi()?.scan?.jobId ?? settledUi.scan.jobId) + 1
      await gpui.clickElement('settings-scan-library')
      const rescanned = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur?.scan?.jobId >= rescanJobId &&
          isScanSettled(cur.scan) &&
          (cur.libraryCount ?? 0) >= TOTAL_WAVS
          ? cur
          : null
      }, 'Full rescan completed', 90000)
      ctx.assert.equal(rescanned.libraryCount, TOTAL_WAVS)
      await gpui.close()

      const db = new DatabaseSync(profile.dbPath, { open: true })
      try {
        const check = db.prepare('PRAGMA integrity_check').get()
        ctx.assert.equal(check?.integrity_check, 'ok')
      } finally {
        db.close()
      }
    }
  })

  suite.test({
    id: 'F02-T1-03',
    feature: 'F02',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['library', 'watcher', 'fs-sync'],
    title: 'Enabling watchLibrary automatically syncs added, renamed, and deleted WAV files without manual rescan',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f02-t1-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const initialWav = join(profile.musicDir, 'watch-init.wav')
      ctx.fixtures.writeTaggedWavFixture(initialWav, {
        title: 'Watch Initial',
        artist: 'Watch Artist',
        album: 'Watch Album',
        seconds: 1
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        watchLibrary: true,
        libraryFolders: [profile.musicDir]
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await triggerAndWaitScan(gpui, 1)
      await closeSettingsAndSettle(gpui)

      // 1. Add new WAV
      const addedWav = join(profile.musicDir, 'watch-added.wav')
      ctx.fixtures.writeTaggedWavFixture(addedWav, {
        title: 'Watch Added',
        artist: 'Watch Artist',
        album: 'Watch Album',
        seconds: 1
      })
      await gpui.waitUntil(() => (gpui.readUi()?.libraryCount ?? 0) === 2, 'Watcher synced added WAV', 20000)

      // 2. Rename WAV and verify SQLite updated path before deleting
      const renamedWav = join(profile.musicDir, 'watch-renamed.wav')
      renameSync(addedWav, renamedWav)
      await gpui.waitUntil(() => {
        const db = new DatabaseSync(profile.dbPath, { open: true })
        try {
          const rows = db.prepare('SELECT portable_path FROM tracks').all()
          return rows.some((r) => /watch-renamed\.wav$/i.test(String(r.portable_path || '')))
        } finally {
          db.close()
        }
      }, 'Watcher updated renamed WAV path in SQLite', 20000)

      // 3. Delete WAV
      unlinkSync(renamedWav)
      await gpui.waitUntil(
        () => (gpui.readUi()?.libraryCount ?? 0) === 1,
        'Watcher pruned deleted renamed WAV back to 1',
        20000
      )
      ctx.assert.equal(gpui.readUi()?.libraryCount, 1)
    }
  })

  suite.test({
    id: 'F02-T1-04',
    feature: 'F02',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['library', 'maintenance', 'duplicates'],
    title: 'Duplicate detection (LibraryHealthPanel) identifies duplicate tracks across directories and allows excluding duplicate while retaining original',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f02-t1-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const dirA = join(profile.musicDir, 'dir-a')
      const dirB = join(profile.musicDir, 'dir-b')
      const orig = ctx.fixtures.writeTaggedWavFixture(join(dirA, 'dup-a.wav'), {
        title: 'Duplicate Song',
        artist: 'Dup Artist',
        album: 'Dup Album',
        seconds: 1.0
      })
      mkdirSync(dirB, { recursive: true })
      copyFileSync(orig.filePath, join(dirB, 'dup-b.wav'))
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir]
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await triggerAndWaitScan(gpui, 2)
      await closeSettingsAndSettle(gpui)

      await navigateLocalPage(gpui, 'allSongs')
      await gpui.waitForElement('library-duplicates-open', 10000)
      await gpui.clickElement('library-duplicates-open')

      const dupScanId = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return els['library-duplicates-scan']?.length ? 'library-duplicates-scan' : null
      }, 'Duplicates scan button visible')
      await gpui.clickElement(dupScanId)

      const excludeKey = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return Object.keys(els).find((k) => /^library-duplicates-exclude-\d+-\d+$/.test(k)) || null
      }, 'Duplicate group rendered with exclude action', 20000)
      ctx.assert.ok(excludeKey, 'Expected at least one duplicate group entry')

      await gpui.clickElement(excludeKey)
      await gpui.waitUntil(() => {
        const db = new DatabaseSync(profile.dbPath, { open: true })
        try {
          const trackCount = db.prepare('SELECT COUNT(*) AS c FROM tracks').get().c
          const exclCount = db.prepare('SELECT COUNT(*) AS c FROM library_exclusions').get().c
          return trackCount === 1 && exclCount === 1
        } finally {
          db.close()
        }
      }, 'Excluded duplicate reduced SQLite tracks to 1 and recorded 1 library_exclusion', 20000)

      await gpui.waitForElement('maint-back-tracks', 10000)
      await gpui.clickElement('maint-back-tracks')
      await gpui.waitUntil(
        () => gpui.readUi()?.detailSection === 'tracks' && (gpui.readUi()?.libraryCount ?? 2) === 1,
        'Exiting maintenance refreshed active libraryCount to 1 while retaining original track'
      )
      ctx.assert.equal(gpui.readUi()?.libraryCount, 1)
    }
  })

  suite.test({
    id: 'F02-T1-05',
    feature: 'F02',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['library', 'loudness', 'ebur128', 'task-archive', 'sqlite'],
    title: 'Run offline EBU R128 loudness analysis via Maintenance panel and verify TaskArchive + SQLite loudness persistence',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f02-t1-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'loud-tone.wav'), {
        title: 'Loudness Tone',
        artist: 'R128 Artist',
        album: 'R128 Album',
        sampleRate: 48000,
        seconds: 2.0,
        freqHz: 440,
        amplitude: 0.5,
        allowNonZeroOfflineOnly: true
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir]
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await triggerAndWaitScan(gpui, 1)
      await closeSettingsAndSettle(gpui)

      await navigateLocalPage(gpui, 'allSongs')
      await gpui.waitForElement('library-loudness-open', 10000)
      await gpui.clickElement('library-loudness-open')
      await gpui.waitForElement('library-loudness-start', 10000)
      await gpui.clickElement('library-loudness-start')

      await gpui.waitUntil(() => {
        const ui = gpui.readUi()
        const els = ui?.elements || {}
        const m = ui?.maintenance
        return Boolean(els['library-loudness-row-0']?.length) &&
          m?.loudnessRunning === false &&
          (m?.loudnessMeasured ?? 0) >= 1
      }, 'Loudness analysis row-0 computed and settled', 30000)

      // Verify TaskArchive records loudness completion without errors
      await gpui.clickElement('tb-notifications')
      const tcUi = await gpui.waitUntil(
        () => (gpui.readUi()?.taskArchive && !gpui.readUi().taskArchive.loading ? gpui.readUi() : null),
        'TaskArchive opened'
      )
      const hasLoudnessTask = /loudness|响度/i.test(JSON.stringify(tcUi.taskArchive || {}))
      ctx.assert.ok(hasLoudnessTask, 'TaskArchive must record loudness analysis state')
      ctx.assert.equal(tcUi.error, null)
      await gpui.close()

      // Verify EBU R128 loudness metrics persisted in SQLite physical_files
      const db = new DatabaseSync(profile.dbPath, { open: true })
      try {
        const row = db
          .prepare(
            'SELECT lufs_integrated, true_peak_db, replaygain_track_db FROM physical_files WHERE lufs_integrated IS NOT NULL LIMIT 1'
          )
          .get()
        ctx.assert.ok(row, 'SQLite physical_files must persist lufs_integrated after loudness scan')
        ctx.assert.ok(
          Number.isFinite(row.lufs_integrated) && Number.isFinite(row.true_peak_db),
          `Expected finite LUFS/dBTP, got ${JSON.stringify(row)}`
        )
      } finally {
        db.close()
      }
    }
  })

  suite.test({
    id: 'F02-T2-01',
    feature: 'F02',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['library', 'empty-folder', 'boundary'],
    title: 'Scan with empty libraryFolders or 0 audio files settles cleanly with libraryCount === 0 and zero errors',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f02-t2-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir]
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const ui = await triggerAndWaitScan(gpui, 0)
      ctx.assert.equal(ui.libraryCount, 0)
      ctx.assert.equal(ui.scan?.progress?.failedFiles ?? 0, 0)
      ctx.assert.equal(ui.error, null)
    }
  })

  suite.test({
    id: 'F02-T2-02',
    feature: 'F02',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['library', 'corrupt-files', 'negative'],
    title: 'Directory with zero-byte/corrupt FLAC and WAV skips corrupt files, records failures, and indexes valid sibling track',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f02-t2-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'valid.wav'), { seconds: 1 })
      writeFileSync(join(profile.musicDir, 'zero-byte.wav'), Buffer.alloc(0))
      writeFileSync(join(profile.musicDir, 'corrupt.flac'), Buffer.from('NOT_A_FLAC_FILE'))
      ctx.fixtures.writeCueFixture(join(profile.musicDir, 'broken.cue'), {
        audioFile: 'missing-disc.wav',
        albumTitle: 'Broken CUE'
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir]
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const ui = await triggerAndWaitScan(gpui, 1)
      ctx.assert.equal(ui.libraryCount, 1)
      ctx.assert.equal(ui.scan?.state, 'completed')
      ctx.assert.ok((ui.scan?.progress?.failedFiles ?? 0) >= 3)
      ctx.assert.equal(ui.error, null)
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F02-T2-03',
    feature: 'F02',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['library', 'missing-root', 'negative'],
    title: 'Non-existent folder in libraryFolders reports recoverable missing-root warning without crashing watcher or scan',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f02-t2-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const bogusRoot = join(workDir, 'nonexistent_music_root_12345')
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        watchLibrary: true,
        libraryFolders: [bogusRoot]
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const settled = await triggerAndWaitScan(gpui, 0)
      ctx.assert.equal(settled.libraryCount, 0)
      ctx.assert.equal(settled.scan?.state, 'failed')
      ctx.assert.ok(
        typeof settled.scan?.error === 'string' && settled.scan.error.includes('无法读取音乐文件夹'),
        `Expected missing-root warning in scan.error, got: ${settled.scan?.error}`
      )
      ctx.assert.equal(settled.error, null)
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F02-T2-04',
    feature: 'F02',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['library', 'exclusions', 'negative'],
    title: 'Excluded track path is skipped on subsequent full rescan until restored from exclusion list',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f02-t2-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const keptWav = ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'keep.wav'), {
        title: 'Kept Track',
        artist: 'A',
        album: 'B',
        seconds: 1
      })
      const skipWav = ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'skip.wav'), {
        title: 'Excluded Track',
        artist: 'A',
        album: 'B',
        seconds: 1
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir]
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const initialScan = await triggerAndWaitScan(gpui, 2)
      ctx.assert.equal(initialScan.libraryCount, 2)
      await closeSettingsAndSettle(gpui)

      // Exclude "Excluded Track" (sorts before "Kept Track" as sl-row-0) via track context menu
      await navigateLocalPage(gpui, 'allSongs')
      const showFirstRow = async () => {
        for (let i = 0; i < 5; i++) {
          const rect = await gpui.waitForElement('sl-row-0', 10000)
          const { width, height } = gpui.readUi()
          if (rect[1] + rect[3] < height - 100) return
          await gpui.scrollLogical(Math.round(width / 2), Math.round(height / 2), -240)
        }
        throw new Error('First library row is covered by the player')
      }
      await showFirstRow()
      await gpui.rightClickElement('sl-row-0')
      await gpui.waitForElement('library-context-item-reveal', 10000)
      await gpui.waitForElement('library-context-item-remove-from-library', 10000)
      await gpui.clickElement('library-context-item-remove-from-library')
      await gpui.waitForElement('removal-accept', 10000)
      ctx.assert.equal(gpui.readUi().libraryCount, 2, 'Opening confirmation must not remove a track')
      ctx.assert.equal(existsSync(skipWav.filePath), true)
      await gpui.clickElement('removal-accept')

      await gpui.waitUntil(() => {
        const ui = gpui.readUi()
        if (ui?.libraryCount !== 1 || !ui.elements?.['sl-row-0']?.length || ui.elements['sl-row-1']?.length) return false
        const db = new DatabaseSync(profile.dbPath, { open: true })
        try {
          const trackRows = db.prepare('SELECT portable_path FROM tracks').all()
          const exclRows = db.prepare('SELECT path FROM library_exclusions').all()
          return (
            trackRows.length === 1 &&
            exclRows.length === 1 &&
            /keep\.wav$/i.test(String(trackRows[0].portable_path || '')) &&
            /skip\.wav$/i.test(String(exclRows[0].path || ''))
          )
        } finally {
          db.close()
        }
      }, 'Track excluded non-destructively into library_exclusions', 20000)
      ctx.assert.equal(existsSync(skipWav.filePath), true, 'Exclusion must not delete audio file on disk')
      ctx.assert.equal(existsSync(keptWav.filePath), true)

      // Subsequent full rescan must continue skipping the excluded path
      const ui1 = await triggerAndWaitScan(gpui, 1)
      ctx.assert.equal(ui1.libraryCount, 1, 'Excluded track must be skipped on subsequent full rescan')
      await closeSettingsAndSettle(gpui)

      // Restore via Manage Library > Removed and verify the automatic rescan.
      await navigateLocalPage(gpui, 'allSongs')
      await showFirstRow()
      await gpui.clickElement('catalog-tools-trigger')
      await gpui.clickElement('catalog-tools-已移除')
      await gpui.clickElement('removal-restore-0')

      await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        if ((cur?.libraryCount ?? 0) !== 2 || !isScanSettled(cur?.scan)) return false
        const db = new DatabaseSync(profile.dbPath, { open: true })
        try {
          const trackCount = db.prepare('SELECT COUNT(*) AS c FROM tracks').get().c
          const exclCount = db.prepare('SELECT COUNT(*) AS c FROM library_exclusions').get().c
          return trackCount === 2 && exclCount === 0
        } finally {
          db.close()
        }
      }, 'Restoring from exclusion list allows rescan to re-index track', 30000)

      await gpui.waitForElement('sl-row-1', 10000)

      const ui2 = await triggerAndWaitScan(gpui, 2)
      ctx.assert.equal(ui2.libraryCount, 2, 'Full rescan after restore indexes both tracks')
    }
  })

  suite.test({
    id: 'F02-T2-05',
    feature: 'F02',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['library', 'enrichment', 'cancel', 'task-archive'],
    title: 'Cancelling active metadata enrichment via TaskArchive halts queued/running jobs cleanly with SQLite intact',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f02-t2-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      for (let i = 1; i <= 3; i += 1) {
        ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, `enrich-stop-${i}.wav`), {
          title: `Enrich Stop Song ${i}`,
          artist: 'Enrich Artist',
          album: 'Enrich Album',
          seconds: 1
        })
      }
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        musicIdentification: {
          setup: 'accepted',
          newImports: true,
          history: true
        }
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await triggerAndWaitScan(gpui, 3)
      await closeSettingsAndSettle(gpui)

      // Seed a queued metadata job if offline enrichment settled immediately, so stop-all-enrichment exercises real DB job cancellation
      const dbSeed = new DatabaseSync(profile.dbPath, { open: true })
      try {
        const activeCount = dbSeed
          .prepare("SELECT COUNT(*) AS c FROM metadata_jobs WHERE state IN ('queued','running','retry_wait')")
          .get().c
        if (activeCount === 0) {
          const track = dbSeed.prepare('SELECT id FROM tracks LIMIT 1').get()
          const now = Date.now()
          dbSeed
            .prepare(
              `INSERT OR REPLACE INTO metadata_jobs(
                id, scope, entity_kind, entity_id, track_id, priority, state, attempts,
                next_attempt_at, lease_until, payload_json, last_error, created_at, updated_at
              ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, ?, NULL, ?, ?)`
            )
            .run(
              'e2e-enrich-job-1',
              'album',
              'track',
              track?.id || 'e2e-track-1',
              track?.id || null,
              10,
              'queued',
              0,
              now + 60000,
              '{}',
              now,
              now
            )
        }
      } finally {
        dbSeed.close()
      }

      await gpui.clickElement('tb-notifications')
      await gpui.waitUntil(
        () => gpui.readUi()?.taskArchive != null && !gpui.readUi().taskArchive.loading,
        'TaskArchive opened'
      )

      const cancelId = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return els['stop-all-enrichment']
          ? 'stop-all-enrichment'
          : els['enrichment-cancel']
            ? 'enrichment-cancel'
            : null
      }, 'TaskArchive enrichment cancel button visible', 12000)

      await gpui.clickElement(cancelId)
      await gpui.waitUntil(() => {
        const tc = gpui.readUi()?.taskArchive
        return tc && !tc.stoppingAll && !tc.writing
      }, 'Enrichment cancellation settled in TaskArchive', 15000)
      await gpui.close()

      const dbCheck = new DatabaseSync(profile.dbPath, { open: true })
      try {
        const remainingActive = dbCheck
          .prepare("SELECT COUNT(*) AS c FROM metadata_jobs WHERE state IN ('queued','running','retry_wait')")
          .get().c
        const integrity = dbCheck.prepare('PRAGMA integrity_check').get()
        ctx.assert.equal(remainingActive, 0, 'Active enrichment jobs must be halted after cancellation')
        ctx.assert.equal(integrity?.integrity_check, 'ok')
      } finally {
        dbCheck.close()
      }
    }
  })
}
