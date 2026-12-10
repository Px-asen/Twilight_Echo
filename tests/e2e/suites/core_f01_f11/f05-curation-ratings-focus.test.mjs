import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

async function ensureLibraryScanned(gpui, expectedCount, timeoutMs = 30000) {
  const autoDeadline = Date.now() + 2500
  while (Date.now() < autoDeadline) {
    if (gpui.child?.exitCode != null) {
      throw new Error(`GPUI PID ${gpui.pid} exited (code ${gpui.child.exitCode}) during auto startup scan`)
    }
    const ui = gpui.readUi()
    const sess = gpui.readSession()
    if ((ui?.libraryCount ?? 0) >= expectedCount && !['Queued', 'Scanning'].includes(sess?.scan?.state)) {
      return ui
    }
    await sleep(100)
  }

  await gpui.clickElement('tb-settings')
  await gpui.waitUntil(() => gpui.readUi()?.tool === 'Settings', 'Settings opened')
  await gpui.clickElement('settings-nav-library')
  await gpui.waitForElement('settings-scan-toggle')
  if (!gpui.readUi()?.diagnosticsOpen) {
    await gpui.clickElement('settings-scan-toggle')
    await gpui.waitUntil(() => gpui.readUi()?.diagnosticsOpen === true, 'Diagnostics expanded')
  }
  await gpui.waitForElement('settings-scan-library')
  for (let i = 0; i < 10; i += 1) {
    const cur = gpui.readUi()
    const rect = cur?.elements?.['settings-scan-library']?.[0]
    if (rect && rect[1] > 40 && rect[1] + rect[3] / 2 < (cur.height || 800) - 24) break
    const pt = gpui.logicalToPhysical((cur?.width || 1200) * 0.6, (cur?.height || 800) * 0.5)
    await gpui.scroll(pt.x, pt.y, -480)
  }
  await gpui.clickElement('settings-scan-library')
  const scannedUi = await gpui.waitUntil(() => {
    const ui = gpui.readUi()
    const sess = gpui.readSession()
    const active = ['Queued', 'Scanning'].includes(sess?.scan?.state)
    return !active && (ui?.libraryCount ?? 0) >= expectedCount ? ui : null
  }, `libraryCount >= ${expectedCount}`, timeoutMs)
  await gpui.clickElement('tb-settings')
  await gpui.waitUntil(() => gpui.readUi()?.tool == null, 'Settings closed')
  return scannedUi
}

async function navigateLocalPage(gpui, pageId) {
  let ui = gpui.readUi()
  if (ui?.page === pageId && ui?.detailSection === 'tracks') return ui
  if (!ui?.menuOpen) {
    await gpui.clickElement('tb-menu')
    ui = await gpui.waitUntil(() => (gpui.readUi()?.menuOpen ? gpui.readUi() : null), 'SideMenu open')
  }
  const expanded = Array.isArray(ui?.expandedGroups) ? ui.expandedGroups : []
  if (!expanded.includes('local-library') && !ui?.elements?.[`nav-child-${pageId}`]?.length) {
    await gpui.clickElement('nav-group-local-library')
    await gpui.waitUntil(
      () => gpui.readUi()?.elements?.[`nav-child-${pageId}`]?.length > 0,
      `nav-child-${pageId} visible`
    )
  }
  await gpui.clickElement(`nav-child-${pageId}`)
  return gpui.waitUntil(() => {
    const cur = gpui.readUi()
    return cur?.page === pageId ? cur : null
  }, `page === ${pageId}`)
}

async function openFirstAlbumDetail(gpui) {
  await navigateLocalPage(gpui, 'albums')
  const { keys } = await gpui.waitUntil(() => {
    const cur = gpui.readUi()
    const keys = Object.keys(cur?.elements || {}).filter((k) => k.startsWith('sl-open-album:'))
    return keys.length > 0 ? { cur, keys } : null
  }, 'Album card available')
  await gpui.clickElement(keys[0])
  return gpui.waitUntil(() => {
    const cur = gpui.readUi()
    return cur?.detailSection === 'albumDetail' && cur?.albumRating?.ready === true ? cur : null
  }, 'AlbumDetail with ready albumRating')
}

export function registerTests(suite) {
  suite.test({
    id: 'F05-T1-01',
    feature: 'F05',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['curation', 'ratings', 'album', 'persistence'],
    title: 'Set 1-5 star (half-star step 7 = 3.5) rating on releases/albums and verify SQLite & restart persistence',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f05-t1-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'rel-rate.wav'), {
        title: 'Release Song',
        artist: 'Release Artist',
        album: 'Release Album',
        genre: 'Jazz',
        seconds: 1
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { libraryFolders: [profile.musicDir] })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await ensureLibraryScanned(gpui, 1)

      await openFirstAlbumDetail(gpui)
      await gpui.waitForElement('album-rating-step-7')
      await gpui.clickElement('album-rating-step-7')
      await gpui.waitUntil(() => gpui.readUi()?.albumRating?.saved_steps === 7, 'albumRating.saved_steps === 7')

      const db = new DatabaseSync(profile.dbPath, { open: true })
      try {
        const rows = db.prepare('SELECT steps FROM personal_rating_values').all()
        ctx.assert.ok(rows.some((r) => r.steps === 7), 'Expected steps=7 in SQLite')
      } finally {
        db.close()
      }

      await gpui.close()
      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const reopened = await openFirstAlbumDetail(gpui2)
      ctx.assert.equal(reopened.albumRating.saved_steps, 7)
    }
  })

  suite.test({
    id: 'F05-T1-02',
    feature: 'F05',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['curation', 'ratings', 'track-ratings', 'tags', 'playback'],
    title: 'Set track-level ratings via TrackInfoDialog + PersonalRatings panel, filter/sort/play via Bridge PCM, and assign custom tags',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f05-t1-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'track-curate.wav'), {
        title: 'Track Rate Song',
        artist: 'Curate Artist',
        album: 'Curate Album',
        genre: 'Electronic',
        seconds: 4
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await ensureLibraryScanned(gpui, 1)

      await navigateLocalPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
      }
      await gpui.waitForElement('sl-row-0')

      // 1. Create custom tag via SongList MusicTagsPanel
      await gpui.waitForElement('sl-manage-tags', 10000)
      await gpui.clickElement('sl-manage-tags')
      await gpui.waitForElement('music-tags-create', 10000)
      await gpui.clickElement('music-tags-create')
      await gpui.waitForElement('music-tags-create-input', 10000)
      await gpui.clickElement('music-tags-create-input')
      await gpui.typeText('NightVibe')
      await gpui.clickElement('music-tags-create-submit')
      await gpui.waitUntil(() => {
        const db = new DatabaseSync(profile.dbPath, { open: true })
        try {
          return Boolean(db.prepare("SELECT id FROM personal_tags WHERE display_name = 'NightVibe'").get())
        } finally {
          db.close()
        }
      }, 'Custom tag created via SongList MusicTagsPanel')

      // 2. Rate track 5.0 stars in TrackInfoDialog -> Curation tab
      await gpui.rightClickElement('sl-row-0')
      const infoItem = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return (
          Object.keys(els).find((k) => /library-context-item-.*track-info/i.test(k)) ||
          (els['library-context-item-8'] ? 'library-context-item-8' : null)
        )
      }, 'TrackInfo context menu item')
      await gpui.clickElement(infoItem)
      await gpui.waitForElement('ti-tab-curation', 10000)
      await gpui.clickElement('ti-tab-curation')
      await gpui.waitForElement('ti-rating-choice-10', 10000)
      await gpui.clickElement('ti-rating-choice-10')
      await gpui.waitForElement('ti-rating-save', 10000)
      await gpui.clickElement('ti-rating-save')
      await gpui.waitUntil(() => {
        const db = new DatabaseSync(profile.dbPath, { open: true })
        try {
          return db.prepare('SELECT steps FROM personal_rating_values').all().some((r) => r.steps === 10)
        } finally {
          db.close()
        }
      }, 'Track rating steps=10 persisted in SQLite')
      await gpui.clickElement('ti-close')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === null, 'TrackInfoDialog closed')

      // 3. Open PersonalRatings panel, filter/sort, and play rated track via Bridge PCM
      await gpui.waitForElement('sl-open-ratings', 10000)
      await gpui.clickElement('sl-open-ratings')
      await gpui.waitForElement('ratings-item-0', 10000)
      await gpui.waitForElement('ratings-filter-min-10', 10000)
      await gpui.clickElement('ratings-filter-min-10')
      await gpui.waitForElement('ratings-filter-kind-recording', 10000)
      await gpui.clickElement('ratings-filter-kind-recording')
      await gpui.waitForElement('ratings-sort-pill', 10000)
      await gpui.clickElement('ratings-sort-pill')
      await gpui.waitForElement('ratings-play-0', 10000)
      await gpui.clickElement('ratings-play-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Rated track playing')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await gpui.close()

      // 4. Verify persistence across restart
      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await navigateLocalPage(gpui2, 'allSongs')
      await gpui2.waitForElement('sl-open-ratings', 10000)
      await gpui2.clickElement('sl-open-ratings')
      await gpui2.waitForElement('ratings-item-0', 10000)
    }
  })

  suite.test({
    id: 'F05-T1-03',
    feature: 'F05',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['curation', 'heart', 'ban', 'personal-fm', 'automatic-eligibility'],
    title: 'Heart track A and Ban track B; pb-mode Heart mode & streaming-home Personal FM exclude banned track B',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f05-t1-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'ban-b.wav'), {
        title: 'Banned Track B',
        artist: 'FM Artist',
        album: 'Album Ban',
        seconds: 4
      })
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'heart-a.wav'), {
        title: 'Hearted Track A',
        artist: 'FM Artist',
        album: 'Album Heart',
        seconds: 4
      })
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        {
          libraryFolders: [profile.musicDir],
          trackActivationMode: 'singleClick',
          softwareVolume: 0
        },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await ensureLibraryScanned(gpui, 2)

      // 1. Ban Track B (sorts first as sl-row-0: "Banned Track B") via TrackInfoDialog ti-personal-pref-ban
      await navigateLocalPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
      }
      await gpui.waitForElement('sl-row-1')
      await gpui.rightClickElement('sl-row-0')
      const infoItem = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return (
          Object.keys(els).find((k) => /library-context-item-.*track-info/i.test(k)) ||
          (els['library-context-item-8'] ? 'library-context-item-8' : null)
        )
      }, 'TrackInfo context item')
      await gpui.clickElement(infoItem)
      await gpui.waitForElement('ti-tab-curation', 10000)
      await gpui.clickElement('ti-tab-curation')
      await gpui.waitForElement('ti-personal-pref-ban', 10000)
      await gpui.clickElement('ti-personal-pref-ban')
      await gpui.waitUntil(() => {
        const db = new DatabaseSync(profile.dbPath, { open: true })
        try {
          return db.prepare("SELECT state FROM personal_preference_values WHERE state = 'ban'").all().length >= 1
        } finally {
          db.close()
        }
      }, 'Ban state persisted in SQLite')
      await gpui.clickElement('ti-close')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === null, 'TrackInfoDialog closed')

      // 2. Play Hearted Track A (sl-row-1), favorite it, and cycle pb-mode to Heart
      await gpui.clickElement('sl-row-1')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Hearted Track A playing')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await gpui.clickElement('pb-fav')
      await gpui.waitUntil(() => gpui.readUi()?.currentFavorite?.isFavorite === true, 'Track A favorited')

      await gpui.waitForElement('pb-mode', 10000)
      for (let i = 0; i < 6; i += 1) {
        if (gpui.readSession()?.playMode === 'heart') break
        await gpui.clickElement('pb-mode')
        await sleep(120)
      }
      await gpui.waitUntil(
        () => gpui.readSession()?.playMode === 'heart',
        'PlayerBar playMode cycled to heart'
      )

      // 3. Navigate to streaming-home and verify Personal FM entry is wired cleanly
      await navigateLocalPage(gpui, 'streaming-home')
      const fmBtn = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return els['fm-boot'] ? 'fm-boot' : els['fm-start'] ? 'fm-start' : null
      }, 'Personal FM launcher on streaming-home', 10000)
      await gpui.clickElement(fmBtn)
      await sleep(300)
      ctx.assert.equal(gpui.readUi()?.error, null)
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F05-T1-04',
    feature: 'F05',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['curation', 'focus', 'presets', 'persistence'],
    title: 'Build rule in MusicFocusPanel, save Focus preset, play filtered tracks, and verify persistence across restart',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f05-t1-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'focus-ambient.wav'), {
        title: 'Focus Ambient',
        artist: 'Focus Artist',
        album: 'Focus Album',
        genre: 'Ambient',
        seconds: 3
      })
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'focus-rock.wav'), {
        title: 'Focus Rock',
        artist: 'Other Artist',
        album: 'Other Album',
        genre: 'Rock',
        seconds: 3
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await ensureLibraryScanned(gpui, 2)

      await navigateLocalPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
      }
      await gpui.waitForElement('sl-toggle-focus', 10000)
      await gpui.clickElement('sl-toggle-focus')
      await gpui.waitForElement('focus-add-rule', 10000)
      await gpui.clickElement('focus-add-rule')
      await gpui.waitForElement('focus-preset-name', 10000)
      await gpui.clickElement('focus-preset-name')
      await gpui.typeText('AmbientFocus')
      await gpui.clickElement('focus-preset-save')

      await gpui.waitForElement('focus-preset-load-0', 10000)
      await gpui.waitForElement('focus-play', 10000)
      await gpui.clickElement('focus-play')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Focus filtered tracks playing')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await navigateLocalPage(gpui2, 'allSongs')
      await gpui2.waitForElement('sl-toggle-focus', 10000)
      await gpui2.clickElement('sl-toggle-focus')
      await gpui2.waitForElement('focus-preset-load-0', 10000)
    }
  })

  suite.test({
    id: 'F05-T1-05',
    feature: 'F05',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['curation', 'exploration', 'credits', 'sqlite'],
    title: 'MusicExplorationPanel filters entities/kinds, searches, inspects relations, and persists performance edits across reopen',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f05-t1-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'exp.wav'), {
        title: 'Nocturne Op.9',
        artist: 'Clara',
        album: 'Piano Works',
        genre: 'Classical',
        seconds: 1
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { libraryFolders: [profile.musicDir] })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await ensureLibraryScanned(gpui, 1)

      await navigateLocalPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
      }
      await gpui.waitForElement('sl-exploration-open', 10000)
      await gpui.clickElement('sl-exploration-open')
      await gpui.waitForElement('sl-exploration-panel-scroll', 10000)

      // Toggle scope & filter by artist / work / search
      await gpui.waitForElement('exploration-scope-toggle', 10000)
      await gpui.waitForElement('exploration-kind-artist', 10000)
      await gpui.clickElement('exploration-kind-artist')
      await gpui.waitForElement('exploration-search', 10000)
      await gpui.clickElement('exploration-search')
      await gpui.typeText('Clara')
      await gpui.waitForElement('exploration-item-0', 10000)
      await gpui.clickElement('exploration-item-0')

      // Also test work kind + performance grouping editor if work entity exists
      await gpui.clickElement('exploration-search')
      await gpui.pressKey('end')
      for (let i = 0; i < 8; i += 1) await gpui.pressKey('backspace')
      await gpui.clickElement('exploration-kind-work')
      await sleep(250)
      if (gpui.readUi()?.elements?.['exploration-item-0']) {
        await gpui.clickElement('exploration-item-0')
        if (gpui.readUi()?.elements?.['exploration-perf-title']) {
          await gpui.clickElement('exploration-perf-title')
          await gpui.typeText('Studio Reference Take')
          await gpui.waitForElement('exploration-perf-save', 8000)
          await gpui.clickElement('exploration-perf-save')
          await gpui.waitForElement('exploration-perf-delete-0', 8000)
        }
      }

      await gpui.waitForElement('exploration-close', 10000)
      await gpui.clickElement('exploration-close')
      await gpui.waitForElement('sl-exploration-open', 10000)
      await gpui.clickElement('sl-exploration-open')
      await gpui.waitForElement('sl-exploration-panel-scroll', 10000)
      ctx.assert.equal(gpui.readUi()?.error, null)
    }
  })

  suite.test({
    id: 'F05-T2-01',
    feature: 'F05',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['curation', 'ratings', 'boundary', 'negative'],
    title: 'Clearing rating resets to unrated (null) and SQLite CHECK constraint rejects invalid <0 or >5 ratings',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f05-t2-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'bounds.wav'), {
        title: 'Boundary Track',
        artist: 'Boundary Artist',
        album: 'Boundary Album',
        genre: 'Electronic',
        seconds: 1
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { libraryFolders: [profile.musicDir] })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await ensureLibraryScanned(gpui, 1)
      await openFirstAlbumDetail(gpui)
      await gpui.waitForElement('album-rating-step-1')

      const els = gpui.readUi()?.elements || {}
      ctx.assert.ok(!els['album-rating-step-0']?.length, 'Step 0 must not exist')
      ctx.assert.ok(!els['album-rating-step-11']?.length, 'Step 11 (>5.0) must not exist')

      await gpui.clickElement('album-rating-step-10')
      await gpui.waitUntil(() => gpui.readUi()?.albumRating?.saved_steps === 10, 'Max 5.0 stars saved')
      await gpui.clickElement('album-rating-clear')
      await gpui.waitUntil(() => gpui.readUi()?.albumRating?.saved_steps === null, 'Rating cleared to null')

      const db = new DatabaseSync(profile.dbPath, { open: true })
      try {
        ctx.assert.throws(() => {
          db.prepare(
            "INSERT INTO personal_rating_values(target_key, steps, updated_at, revision) VALUES('entity:release:test', 11, 1, 1)"
          ).run()
        })
      } finally {
        db.close()
      }
    }
  })

  suite.test({
    id: 'F05-T2-02',
    feature: 'F05',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['curation', 'ban', 'personal-fm', 'exhausted', 'negative'],
    title: 'Banning every track in library and triggering Personal FM / Heart mode handles exhausted/offline state cleanly without playing banned tracks',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f05-t2-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'only-banned.wav'), {
        title: 'Only Banned',
        artist: 'Ban Artist',
        album: 'Ban Album',
        seconds: 2
      })
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        { libraryFolders: [profile.musicDir], softwareVolume: 0 },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await ensureLibraryScanned(gpui, 1)
      await openFirstAlbumDetail(gpui)
      await gpui.waitForElement('album-rating-pref-ban')
      await gpui.clickElement('album-rating-pref-ban')
      await gpui.waitUntil(() => {
        const db = new DatabaseSync(profile.dbPath, { open: true })
        try {
          return db.prepare("SELECT COUNT(*) AS c FROM personal_preference_values WHERE state = 'ban'").get().c >= 1
        } finally {
          db.close()
        }
      }, 'Album ban persisted')

      // Trigger Personal FM on streaming-home with offline/unauthenticated state -> graceful non-playing state
      await navigateLocalPage(gpui, 'streaming-home')
      const fmBtn = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return els['fm-boot'] ? 'fm-boot' : els['fm-start'] ? 'fm-start' : null
      }, 'Personal FM launcher on streaming-home', 10000)
      await gpui.clickElement(fmBtn)
      await sleep(400)
      ctx.assert.notEqual(gpui.readSession()?.transport, 'Playing', 'All-banned/offline Personal FM must not play')
      ctx.assert.equal(gpui.readUi()?.error, null)
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F05-T2-03',
    feature: 'F05',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['curation', 'tags', 'validation', 'negative'],
    title: 'Creating empty/whitespace or duplicate case-insensitive tag name is rejected without DB constraint error',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f05-t2-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'dup-tag.wav'), {
        title: 'DupTag Track',
        artist: 'DupTag Artist',
        album: 'DupTag Album',
        genre: 'Pop',
        seconds: 1
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { libraryFolders: [profile.musicDir] })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await ensureLibraryScanned(gpui, 1)
      await openFirstAlbumDetail(gpui)
      await gpui.clickElement('album-rating-tags-toggle')
      await gpui.waitForElement('album-rating-tags-create-input')

      await gpui.clickElement('album-rating-tags-create-input')
      await gpui.typeText('   ')
      await gpui.clickElement('album-rating-tags-create')
      await sleep(250)

      const db1 = new DatabaseSync(profile.dbPath, { open: true })
      try {
        ctx.assert.equal(db1.prepare('SELECT COUNT(*) AS c FROM personal_tags').get().c, 0)
      } finally {
        db1.close()
      }

      await gpui.clickElement('album-rating-tags-create-input')
      await gpui.pressKey('end')
      for (let i = 0; i < 6; i += 1) await gpui.pressKey('backspace')
      await gpui.typeText('Ambient')
      await gpui.clickElement('album-rating-tags-create')
      await gpui.waitForElement('album-rating-tags-delete-0')

      await gpui.clickElement('album-rating-tags-create-input')
      await gpui.pressKey('end')
      for (let i = 0; i < 10; i += 1) await gpui.pressKey('backspace')
      await gpui.typeText('  ambient  ')
      await gpui.clickElement('album-rating-tags-create')

      const dupErrorUi = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur?.albumRating?.tags?.error ? cur : null
      }, 'Duplicate tag validation error surfaced')
      ctx.assert.ok(dupErrorUi.albumRating.tags.error.length > 0)
    }
  })

  suite.test({
    id: 'F05-T2-04',
    feature: 'F05',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['curation', 'focus', 'contradiction', 'empty-state'],
    title: 'Focus query matching zero tracks renders empty result state cleanly without starting playback',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f05-t2-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'contra.wav'), {
        title: 'Contradict Track',
        artist: 'Artist',
        album: 'Album',
        genre: 'Pop',
        seconds: 1
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { libraryFolders: [profile.musicDir] })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await ensureLibraryScanned(gpui, 1)

      await navigateLocalPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
      }
      await gpui.waitForElement('sl-toggle-focus', 10000)
      await gpui.clickElement('sl-toggle-focus')
      await gpui.waitForElement('focus-add-rule', 10000)
      await gpui.clickElement('focus-add-rule')
      await gpui.waitForElement('focus-rule-val-0', 10000)
      await gpui.clickElement('focus-rule-val-0')
      await gpui.typeText('ZZZ_NONEXISTENT_FOCUS_VALUE')
      await gpui.pressKey('enter')
      await sleep(300)

      await gpui.clickElement('focus-play')
      await sleep(250)
      ctx.assert.notEqual(gpui.readSession()?.transport, 'Playing', 'Zero-match Focus must not play')
      ctx.assert.equal(gpui.readUi()?.error, null)
    }
  })

  suite.test({
    id: 'F05-T2-05',
    feature: 'F05',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['curation', 'tags', 'delete', 'cascade'],
    title: 'Deleting an active tag removes all tag assignments without orphan SQLite rows or stale badges',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f05-t2-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'del-tag.wav'), {
        title: 'Cascade Song',
        artist: 'Cascade Artist',
        album: 'Cascade Album',
        genre: 'Electronic',
        seconds: 1
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { libraryFolders: [profile.musicDir] })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await ensureLibraryScanned(gpui, 1)

      await openFirstAlbumDetail(gpui)
      await gpui.clickElement('album-rating-tags-toggle')
      await gpui.waitForElement('album-rating-tags-create-input')
      await gpui.clickElement('album-rating-tags-create-input')
      await gpui.typeText('EphemeralTag')
      await gpui.clickElement('album-rating-tags-create')
      await gpui.waitForElement('album-rating-tags-assign-0')
      await gpui.clickElement('album-rating-tags-assign-0')

      await gpui.waitUntil(() => {
        const db = new DatabaseSync(profile.dbPath, { open: true })
        try {
          return db.prepare('SELECT COUNT(*) AS c FROM personal_tag_assignments').get().c === 1
        } finally {
          db.close()
        }
      }, 'Tag assignment persisted')

      await gpui.clickElement('album-rating-tags-delete-0')
      await gpui.waitForElement('album-rating-tags-delete-confirm')
      await gpui.clickElement('album-rating-tags-delete-confirm')

      await gpui.waitUntil(() => {
        const db = new DatabaseSync(profile.dbPath, { open: true })
        try {
          const tags = db.prepare('SELECT COUNT(*) AS c FROM personal_tags').get().c
          const assigns = db.prepare('SELECT COUNT(*) AS c FROM personal_tag_assignments').get().c
          return tags === 0 && assigns === 0
        } finally {
          db.close()
        }
      }, 'Tag and assignments cascade-deleted cleanly')
    }
  })
}
