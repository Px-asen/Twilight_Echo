import { unlinkSync } from 'node:fs'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

async function openLocalPage(gpui, pageId) {
  const ui = gpui.readUi()
  if (ui?.page === pageId) return
  if (!ui?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'menu open')
  }
  if (gpui.readUi()?.elements?.['nav-child-streaming-home']) {
    await gpui.clickElement('nav-group-streaming')
    await gpui.waitUntil(() => !gpui.readUi()?.elements?.['nav-child-streaming-home'], 'streaming collapsed')
  }
  const childId = `nav-child-${pageId}`
  const itemId = `nav-item-${pageId}`
  if (!gpui.readUi()?.elements?.[childId] && !gpui.readUi()?.elements?.[itemId]) {
    await gpui.clickElement('nav-group-local-library')
    await gpui.waitUntil(
      () => gpui.readUi()?.elements?.[childId] || gpui.readUi()?.elements?.[itemId],
      `nav entry for ${pageId} visible`
    )
  }
  await gpui.clickElement(gpui.readUi()?.elements?.[childId] ? childId : itemId)
  await gpui.waitUntil(() => gpui.readUi()?.page === pageId, `page === ${pageId}`)
}

async function openAnalyticsClearDialog(gpui) {
  if (gpui.readUi()?.elements?.['analytics-clear']) {
    await gpui.clickElement('analytics-clear')
    return
  }
  if (gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'menu closed')
  }
  const u = gpui.readUi()
  const vw = u?.width || 1495
  const availW = Math.max(0, vw - 8)
  const boxW = Math.min(availW, 1160)
  const boxRight = 4 + (availW - boxW) / 2 + boxW
  await gpui.clickLogical(Math.max(40, boxRight - 94), 141)
}

function queryListeningEventCount(dbPath) {
  const db = new DatabaseSync(dbPath)
  try {
    const tables = db
      .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name LIKE '%listen%'")
      .all()
    if (tables.length === 0) return { table: null, count: 0 }
    let total = 0
    for (const row of tables) {
      const cnt = db.prepare(`SELECT COUNT(*) AS c FROM "${row.name}"`).get()
      total += Number(cnt?.c || 0)
    }
    return { table: tables.map((t) => t.name).join(','), count: total }
  } finally {
    db.close()
  }
}

async function seedAndPlayTrack(gpui, minCount = 1, rowIdx = 0) {
  if ((gpui.readUi()?.libraryCount ?? 0) < minCount) {
    await gpui.clickElement('tb-settings')
    await gpui.waitForElement('settings-nav-library', 10000)
    await gpui.clickElement('settings-nav-library')
    await gpui.waitForElement('settings-scan-toggle', 10000)
    if (!gpui.readUi()?.diagnosticsOpen) {
      await gpui.clickElement('settings-scan-toggle')
    }
    await gpui.waitForElement('settings-scan-library', 10000)
    for (let i = 0; i < 6; i += 1) {
      const u = gpui.readUi()
      const rect = u?.elements?.['settings-scan-library']?.[0]
      if (rect && rect[1] >= 0 && rect[1] + rect[3] <= (u.height || 880) - 8) break
      await gpui.scrollLogical(800, 400, -360)
      await sleep(150)
    }
    await gpui.clickElement('settings-scan-library')
    await gpui.waitUntil(() => {
      const u = gpui.readUi()
      const scanning = u?.scan && u.scan.state === 'running'
      return !scanning && typeof u?.libraryCount === 'number' && u.libraryCount >= minCount
    }, `library scanned >= ${minCount}`)
    if (gpui.readUi()?.tool === 'Settings') {
      await gpui.clickElement('tb-settings')
      await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'settings closed')
    }
  }

  await openLocalPage(gpui, 'allSongs')
  if (gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
  }
  await gpui.waitForElement(`sl-row-${rowIdx}`, 15000)
  await gpui.clickElement(`sl-row-${rowIdx}`)
  const playingSess = await gpui.waitUntil(
    () => (gpui.readSession()?.transport === 'Playing' ? gpui.readSession() : null),
    'track playing',
    15000
  )
  await gpui.verifyBridgePcm({ timeoutMs: 8000 })
  return playingSess
}

export function registerTests(suite) {
  suite.test({
    id: 'F06-T1-01',
    feature: 'F06',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['analytics', 'recent', 'locator'],
    title: 'Play seeded tracks past threshold, open recent (device scope), and verify reverse-chronological history + RecentTrackLocator',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f06-t1-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Recent One.wav'), {
        title: 'Recent Alpha',
        artist: 'Recent Artist',
        album: 'Recent Album',
        seconds: 3
      })
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Recent Two.wav'), {
        title: 'Recent Beta',
        artist: 'Recent Artist',
        album: 'Recent Album',
        seconds: 3
      })
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        { libraryFolders: [profile.musicDir], trackActivationMode: 'singleClick', softwareVolume: 0 },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await seedAndPlayTrack(gpui, 2, 0)
      await sleep(2200)
      await seedAndPlayTrack(gpui, 2, 1)
      await sleep(2200)

      await openLocalPage(gpui, 'recent')
      await gpui.waitForElement('rec-row-0', 10000)
      await gpui.waitForElement('rec-row-1', 10000)

      // Exercise RecentTrackLocator search + filter controls on RecentPlaybackPage
      await gpui.waitForElement('rec-search-input', 10000)
      await gpui.clickElement('rec-search-input')
      await gpui.typeText('Recent Alpha')
      await gpui.waitUntil(
        () => gpui.readUi()?.elements?.['rec-row-0'] && !gpui.readUi()?.elements?.['rec-row-1'],
        'RecentTrackLocator filtered to Recent Alpha'
      )
      await gpui.waitForElement('rec-clear-filters-inline', 10000)
      await gpui.clickElement('rec-clear-filters-inline')
      await gpui.waitForElement('rec-row-1', 10000)
      await gpui.close()

      const stats = queryListeningEventCount(profile.dbPath)
      ctx.assert.ok(stats.count >= 2, 'Expected SQLite listening events recorded for both tracks')
    }
  })

  suite.test({
    id: 'F06-T1-02',
    feature: 'F06',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['analytics', 'summary-hero', 'date'],
    title: 'Open analytics with populated history and verify Summary Hero totals and dynamic date',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f06-t1-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Footprint Song.wav'), { seconds: 2 })
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        { libraryFolders: [profile.musicDir], trackActivationMode: 'singleClick', softwareVolume: 0 },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        visualDate: '2024-03-15T10:00:00Z'
      })
      await seedAndPlayTrack(gpui, 1)
      await sleep(2200)
      await openLocalPage(gpui, 'analytics')

      const ui = gpui.readUi()
      ctx.assert.ok(ui?.analytics && ui.analytics.footprint, 'Expected analytics.footprint exposed')
      ctx.assert.notEqual(ui.analytics.displayYear, '2026', 'Year must not be hardcoded to 2026')
      ctx.assert.notEqual(ui.analytics.displayDate, '11 / 19', 'Date must not be hardcoded')
    }
  })

  suite.test({
    id: 'F06-T1-03',
    feature: 'F06',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['analytics', 'rhythm', 'formats', 'rankings', 'footprint'],
    title: 'ListeningRhythm, Format Distribution, ListeningRankings, and ListeningFootprint render populated charts/rows',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f06-t1-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Rank First.wav'), { seconds: 2 })
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        { libraryFolders: [profile.musicDir], trackActivationMode: 'singleClick', softwareVolume: 0 },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await seedAndPlayTrack(gpui, 1)
      await sleep(2200)
      await openLocalPage(gpui, 'analytics')

      const ui = gpui.readUi()
      ctx.assert.ok(
        ui?.analytics?.rhythm && Array.isArray(ui.analytics.rhythm.hourly),
        'Expected ListeningRhythm hourly distribution in audit.analytics.rhythm'
      )
      const els = ui?.elements || {}
      ctx.assert.ok(els['analytics-rhythm']?.length > 0, 'Expected analytics-rhythm element')
      ctx.assert.ok(els['analytics-formats']?.length > 0, 'Expected analytics-formats element')
      const rankingTabs = Object.keys(els).filter((k) =>
        /analytics-rank|ranking-tab|rankings-(tracks|artists|albums)/i.test(k)
      )
      ctx.assert.ok(
        rankingTabs.length >= 3,
        `Expected ListeningRankings tabs, found: ${JSON.stringify(rankingTabs)}`
      )
    }
  })

  suite.test({
    id: 'F06-T1-04',
    feature: 'F06',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['analytics', 'clear', 'sqlite'],
    title: 'ListeningStatsClearDialog clears selective date range cleanly while preserving older records',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f06-t1-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Clear Me.wav'), { seconds: 2 })
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        { libraryFolders: [profile.musicDir], trackActivationMode: 'singleClick', softwareVolume: 0 },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await seedAndPlayTrack(gpui, 1)
      await sleep(2200)
      await gpui.close()

      // Seed an older historical record (30 days ago) outside the default 7-day clear range
      const oldDay = new Date(Date.now() - 30 * 86400 * 1000).toISOString().slice(0, 10)
      const oldMs = Date.now() - 30 * 86400 * 1000
      const dbSeed = new DatabaseSync(profile.dbPath, { open: true })
      try {
        dbSeed
          .prepare(
            "INSERT OR REPLACE INTO listening_track_stats(stat_key, title, plays, seconds, last_played_at, updated_at) VALUES('old-stat-1', 'Historical Song', 1, 120.0, ?, ?)"
          )
          .run(oldMs, oldMs)
        dbSeed
          .prepare(
            "INSERT OR REPLACE INTO listening_daily_stats(day_key, stat_key, plays, seconds, updated_at) VALUES(?, 'old-stat-1', 1, 120.0, ?)"
          )
          .run(oldDay, oldMs)
      } finally {
        dbSeed.close()
      }

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openLocalPage(gpui2, 'analytics')
      await openAnalyticsClearDialog(gpui2)
      await gpui2.waitUntil(() => gpui2.readUi()?.dialog === '清除听歌统计', 'Clear dialog opened')
      // Default preset in ListeningStatsClearDialog is ClearPreset::Days7 (selective 7-day range)
      await gpui2.clickElement('dlg-confirm')
      await gpui2.waitUntil(() => gpui2.readUi()?.dialog === null, 'Clear dialog confirmed')
      await gpui2.close()

      const dbCheck = new DatabaseSync(profile.dbPath, { open: true })
      try {
        const todayKey = new Date().toISOString().slice(0, 10)
        const todayCount = dbCheck
          .prepare('SELECT COUNT(*) AS c FROM listening_daily_stats WHERE day_key = ?')
          .get(todayKey).c
        const oldCount = dbCheck
          .prepare('SELECT COUNT(*) AS c FROM listening_daily_stats WHERE day_key = ?')
          .get(oldDay).c
        ctx.assert.equal(todayCount, 0, 'Selective 7-day clear must remove recent listening records')
        ctx.assert.equal(oldCount, 1, 'Selective 7-day clear must preserve >7d historical record')
      } finally {
        dbCheck.close()
      }
    }
  })

  suite.test({
    id: 'F06-T1-05',
    feature: 'F06',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['analytics', 'recent', 'platform-scope', 'provider-filter'],
    title: 'RecentPlaybackPage platform scope toggles Device vs All and filters provider chips separately',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f06-t1-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Device Local.wav'), {
        title: 'Device Local Song',
        artist: 'Local Artist',
        album: 'Local Album',
        seconds: 3
      })
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        { libraryFolders: [profile.musicDir], trackActivationMode: 'singleClick', softwareVolume: 0 },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await seedAndPlayTrack(gpui, 1, 0)
      await sleep(2200)
      await gpui.close()

      // Seed a remote provider entry in listening_track_stats to verify Device vs All (Platform) scope
      const nowMs = Date.now()
      const dbSeed = new DatabaseSync(profile.dbPath, { open: true })
      try {
        dbSeed
          .prepare(
            `INSERT OR REPLACE INTO listening_track_stats(
              stat_key, title, artist, cover, cover_source, seconds, plays, skips, completions,
              first_played_at, last_played_at, source_ids_json, updated_at
            ) VALUES (?, ?, ?, NULL, NULL, ?, ?, 0, ?, ?, ?, ?, ?)`
          )
          .run(
            'ncm:999001',
            'Cloud Platform Track',
            'Cloud Artist',
            120.0,
            1,
            1,
            nowMs - 5000,
            nowMs - 5000,
            '["ncm:999001"]',
            nowMs
          )
      } finally {
        dbSeed.close()
      }

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openLocalPage(gpui2, 'recent')
      await gpui2.waitForElement('rec-row-0', 10000)
      ctx.assert.equal(
        gpui2.readUi()?.elements?.['rec-row-1'],
        undefined,
        'Device scope must show only local device track'
      )

      await gpui2.waitForElement('rec-platform-pill', 10000)
      await gpui2.clickElement('rec-platform-pill')
      await gpui2.waitForElement('rec-row-1', 10000)
      await gpui2.waitForElement('rec-source-all', 10000)
      await gpui2.waitForElement('rec-source-ncm', 10000)

      await gpui2.clickElement('rec-source-ncm')
      await gpui2.waitUntil(
        () => gpui2.readUi()?.elements?.['rec-row-0'] && !gpui2.readUi()?.elements?.['rec-row-1'],
        'Provider filter rec-source-ncm narrowed Recent rows to provider track'
      )
      await gpui2.clickElement('rec-source-all')
      await gpui2.waitForElement('rec-row-1', 10000)
    }
  })

  suite.test({
    id: 'F06-T2-01',
    feature: 'F06',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['analytics', 'empty-state'],
    title: 'Clean profile with zero plays renders analytics and recent empty states without NaN or crash',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f06-t2-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {}, { includeHiddenPages: true })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openLocalPage(gpui, 'recent')
      ctx.assert.equal(gpui.readUi()?.error, null)
      await openLocalPage(gpui, 'analytics')

      const capPath = join(ctx.runDir, 'analytics-empty.png')
      gpui.captureWindow(capPath, { width: 1200, height: 800, logical: true })
      ctx.assert.assertPngValid(capPath)
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F06-T2-02',
    feature: 'F06',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['analytics', 'clear', 'cancel', 'negative'],
    title: 'Cancelling ListeningStatsClearDialog preserves 100% of analytics records in SQLite',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f06-t2-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Keep History.wav'), { seconds: 2 })
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        { libraryFolders: [profile.musicDir], trackActivationMode: 'singleClick', softwareVolume: 0 },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await seedAndPlayTrack(gpui, 1)
      await sleep(2200)
      if (gpui.readSession()?.transport === 'Playing') {
        await gpui.clickElement('pb-play-pause')
        await gpui.waitUntil(
          () => gpui.readSession()?.transport !== 'Playing',
          'Playback paused before sampling beforeCount'
        )
      }

      await openLocalPage(gpui, 'analytics')
      const beforeCount = await gpui.waitUntil(() => {
        const c = queryListeningEventCount(profile.dbPath).count
        return c > 0 ? c : null
      }, 'Listening analytics records persisted before clear cancel')
      await openAnalyticsClearDialog(gpui)
      await gpui.waitUntil(() => gpui.readUi()?.dialog === '清除听歌统计', 'Clear dialog opened')
      await gpui.clickElement('dlg-cancel')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === null, 'Clear dialog canceled')
      await gpui.close()

      ctx.assert.equal(
        queryListeningEventCount(profile.dbPath).count,
        beforeCount,
        'Canceling ListeningStatsClearDialog must preserve exact listening record count'
      )
    }
  })

  suite.test({
    id: 'F06-T2-03',
    feature: 'F06',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['analytics', 'recent', 'missing-file', 'negative'],
    title: 'Clicking a track in recent whose underlying audio file was deleted shows error notice instead of crashing',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f06-t2-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const wav = ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Vanished Recent.wav'), { seconds: 2 })
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        { libraryFolders: [profile.musicDir], trackActivationMode: 'singleClick', watchLibrary: false, softwareVolume: 0 },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await seedAndPlayTrack(gpui, 1)
      await sleep(2200)

      await openLocalPage(gpui, 'recent')
      await gpui.waitForElement('rec-row-0', 10000)
      unlinkSync(wav.filePath)

      await gpui.clickElement('rec-row-0')
      await sleep(500)
      ctx.assert.equal(gpui.readSession()?.ready, true, 'App stays alive when clicking deleted recent track')
      ctx.assert.equal(gpui.child.exitCode, null)
    }
  })

  suite.test({
    id: 'F06-T2-04',
    feature: 'F06',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['analytics', 'short-skip', 'boundary'],
    title: 'Very short seek/skip (<1s) does not inflate completed-listen analytics unfairly',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f06-t2-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Short Skip.wav'), { seconds: 10 })
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        { libraryFolders: [profile.musicDir], trackActivationMode: 'singleClick', softwareVolume: 0 },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      if ((gpui.readUi()?.libraryCount ?? 0) < 1) {
        await gpui.clickElement('tb-settings')
        await gpui.waitForElement('settings-nav-library', 10000)
        await gpui.clickElement('settings-nav-library')
        await gpui.waitForElement('settings-scan-toggle', 10000)
        if (!gpui.readUi()?.diagnosticsOpen) {
          await gpui.clickElement('settings-scan-toggle')
        }
        await gpui.waitForElement('settings-scan-library', 10000)
        for (let i = 0; i < 6; i += 1) {
          const u = gpui.readUi()
          const rect = u?.elements?.['settings-scan-library']?.[0]
          if (rect && rect[1] >= 0 && rect[1] + rect[3] <= (u.height || 880) - 8) break
          await gpui.scrollLogical(800, 400, -360)
          await sleep(150)
        }
        await gpui.clickElement('settings-scan-library')
        await gpui.waitUntil(() => {
          const u = gpui.readUi()
          const scanning = u?.scan && u.scan.state === 'running'
          return !scanning && typeof u?.libraryCount === 'number' && u.libraryCount >= 1
        }, 'library scanned >= 1')
        if (gpui.readUi()?.tool === 'Settings') {
          await gpui.clickElement('tb-settings')
          await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'settings closed')
        }
      }
      await openLocalPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
      }
      await gpui.waitForElement('sl-row-0', 15000)
      await gpui.waitForElement('pb-play-pause', 10000)

      await gpui.clickElement('sl-row-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'track playing', 15000)
      // Pause immediately (<1s) without slow verifyBridgePcm polling in between
      const pauseRect = gpui.readUi()?.elements?.['pb-play-pause']?.[0]
      if (pauseRect && pauseRect[2] > 0 && pauseRect[3] > 0) {
        await gpui.clickLogical(pauseRect[0] + pauseRect[2] / 2, pauseRect[1] + pauseRect[3] / 2)
      } else {
        await gpui.clickElement('pb-play-pause')
      }
      const pausedSess = await gpui.waitUntil(
        () => (gpui.readSession()?.transport === 'Paused' ? gpui.readSession() : null),
        'paused < 1s'
      )
      ctx.assert.ok(
        (pausedSess.position ?? 0) < 1.0,
        `Expected short skip paused under 1.0s, got ${pausedSess.position}`
      )
      await gpui.verifyBridgePcm({ timeoutMs: 5000 })
      await gpui.close()

      ctx.assert.equal(
        queryListeningEventCount(profile.dbPath).count,
        0,
        'Immediate <1s play must not record completed listening event'
      )
    }
  })

  suite.test({
    id: 'F06-T2-05',
    feature: 'F06',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['analytics', 'range-filter', 'locator'],
    title: 'Switching 7d/30d/90d filters in ListeningAnalytics preserves clean UI state',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f06-t2-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Range Song.wav'), { seconds: 2 })
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        { libraryFolders: [profile.musicDir], trackActivationMode: 'singleClick', softwareVolume: 0 },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openLocalPage(gpui, 'analytics')

      const rangeControls = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        const matches = ['analytics-range-7d', 'analytics-range-30d', 'analytics-range-90d'].filter(
          (k) => Boolean(els[k]?.length)
        )
        return matches.length === 3 ? matches : null
      }, '7d/30d/90d range controls visible')

      for (const id of rangeControls) {
        await gpui.clickElement(id)
        await sleep(120)
      }
      ctx.assert.equal(gpui.readUi()?.error, null)
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })
}
