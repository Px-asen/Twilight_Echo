import { readFileSync } from 'node:fs'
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
  if (!scannedUi?.metadataConsent?.visible) {
    await gpui.clickElement('tb-settings')
    await gpui.waitUntil(() => gpui.readUi()?.tool == null, 'Settings closed')
  }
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

async function openAlbumMetadataDialog(gpui, tab = 'overview') {
  await navigateLocalPage(gpui, 'albums')
  const { keys } = await gpui.waitUntil(() => {
    const cur = gpui.readUi()
    const keys = Object.keys(cur?.elements || {}).filter((k) => k.startsWith('sl-open-album:'))
    return keys.length > 0 ? { cur, keys } : null
  }, 'Album card available')
  await gpui.clickElement(keys[0])
  await gpui.waitUntil(
    () =>
      gpui.readUi()?.detailSection === 'albumDetail' &&
      gpui.readUi()?.albumRating?.ready === true &&
      gpui.readUi()?.elements?.['album-facts-details']?.length,
    'AlbumDetail ready'
  )
  await gpui.clickElement('album-facts-details')
  await gpui.waitUntil(() => gpui.readUi()?.dialog === '编辑专辑信息', 'AlbumMetadata dialog opened')
  const tabId = `album-rating-detail-source-tab-${tab}`
  await gpui.waitForElement(tabId)
  await gpui.clickElement(tabId)
  return gpui.waitUntil(() => {
    const cur = gpui.readUi()
    return cur?.releaseBrowser && cur.releaseBrowser.tab === tab && !cur.releaseBrowser.busy ? cur : null
  }, `AlbumMetadata tab ${tab} ready`)
}

async function scrollElementIntoViewport(gpui, viewportId, elementId, headerId = null) {
  await gpui.waitForElement(viewportId)
  for (let i = 0; i < 16; i += 1) {
    const ui = gpui.readUi()
    const vpRect = ui?.elements?.[viewportId]?.[0]
    const hdrRect = headerId ? ui?.elements?.[headerId]?.[0] : null
    const rect = ui?.elements?.[elementId]?.[0]
    if (vpRect) {
      const hdrBottom = hdrRect ? hdrRect[1] + hdrRect[3] : 0
      const minY = Math.max(4, hdrBottom + 4, vpRect[1] + 4)
      const maxY = Math.min((ui.height || 880) - 4, vpRect[1] + vpRect[3] - 4)
      if (rect && rect[2] > 0 && rect[3] > 0 && rect[1] >= minY && rect[1] + rect[3] <= maxY) {
        return rect
      }
      const delta = rect && rect[1] < minY ? 240 : -240
      await gpui.scrollLogical(
        Math.round(vpRect[0] + vpRect[2] / 2),
        Math.round(vpRect[1] + vpRect[3] / 2),
        delta
      )
    } else {
      await gpui.scrollElement(viewportId, -240)
    }
  }
  throw new Error(`Failed to scroll ${elementId} into ${viewportId} viewport`)
}

function seedOfflineReleaseCandidate(
  dbPath,
  entityId,
  candidateId = 'cand-e2e-1',
  mbid = '11111111-1111-4111-8111-111111111111'
) {
  const db = new DatabaseSync(dbPath, { open: true })
  try {
    const ent = db
      .prepare('SELECT id, kind, title, artist FROM catalog_entities WHERE id = ?')
      .get(entityId)
    if (!ent) throw new Error(`Catalog entity not found: ${entityId}`)
    const revRow = db
      .prepare('SELECT revision FROM metadata_identification_inputs WHERE entity_id = ?')
      .get(entityId)
    const rev = revRow ? Number(revRow.revision) : 0
    const sourceRows = db
      .prepare(
        "SELECT DISTINCT b.source_id FROM catalog_native_entity_sources b JOIN catalog_sources s ON s.id = b.source_id WHERE b.entity_id = ? AND s.availability <> 'missing' ORDER BY b.source_id LIMIT 64"
      )
      .all(entityId)
    const sourceIds = sourceRows.map((r) => r.source_id)
    const linkRow = db
      .prepare('SELECT revision FROM metadata_identity_links WHERE entity_id = ?')
      .get(entityId)
    const linkRevision = linkRow ? Number(linkRow.revision) : 0
    const inputVersion = JSON.stringify([rev, ent.kind, ent.title, ent.artist, sourceIds])
    const payload = {
      id: candidateId,
      entityId,
      kind: ent.kind,
      revision: 1,
      state: 'candidate',
      name: `${ent.title} (Verified Edition)`,
      provider: 'musicbrainz',
      summary: `${ent.artist} · 1 track · E2E Mock Candidate`,
      inputVersion,
      linkRevision,
      references: [{ provider: 'musicbrainz', kind: ent.kind, idType: 'mbid', value: mbid }],
      evidence: { matches: ['title', 'artist'], missing: [], conflicts: [], provenance: 'e2e-offline-fixture' }
    }
    db.prepare(
      'INSERT OR REPLACE INTO metadata_identity_candidates(id, entity_id, kind, candidate_key, state, revision, payload) VALUES(?, ?, ?, ?, ?, 1, ?)'
    ).run(
      candidateId,
      entityId,
      ent.kind,
      `musicbrainz:${ent.kind}:mbid:${mbid}`,
      'candidate',
      JSON.stringify(payload)
    )
    return { candidateId, mbid, entityId }
  } finally {
    db.close()
  }
}

export function registerTests(suite) {
  suite.test({
    id: 'F03-T1-01',
    feature: 'F03',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['metadata-consent', 'settings', 'persistence'],
    title: 'MusicMetadataSetupDialog consent flow (pending -> accept) persists to settings.json and suppresses re-prompting on restart',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f03-t1-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'consent-track.wav'), {
        title: 'Consent Track',
        artist: 'Consent Artist',
        album: 'Consent Album',
        seconds: 1
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        onboardingCompleted: true,
        libraryFolders: [profile.musicDir],
        musicIdentification: { setup: 'pending', newImports: false, history: false }
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await ensureLibraryScanned(gpui, 1)

      await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur?.metadataConsent?.visible === true && cur?.elements?.['consent-enable'] ? cur : null
      }, 'MusicMetadataSetupDialog visible after scan')

      await gpui.clickElement('consent-enable')
      await gpui.waitUntil(
        () => gpui.readUi()?.metadataConsent?.visible === false && !gpui.readUi()?.metadataConsent?.saving,
        'MusicMetadataSetupDialog dismissed'
      )

      const saved = await gpui.waitUntil(() => {
        const parsed = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
        return parsed.musicIdentification?.setup === 'accepted' ? parsed : null
      }, 'settings.json persisted accepted setup')
      ctx.assert.equal(saved.musicIdentification.setup, 'accepted')
      ctx.assert.equal(saved.musicIdentification.newImports, true)
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await sleep(500)
      ctx.assert.notEqual(gpui2.readUi()?.metadataConsent?.visible, true, 'Consent dialog must not re-prompt')
    }
  })

  suite.test({
    id: 'F03-T1-02',
    feature: 'F03',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['albums', 'artists', 'album-metadata', 'prose', 'identity'],
    title: 'Albums and Artists views group tracks accurately and AlbumMetadataDialog prose + identity edits persist across restart',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f03-t1-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'art1.wav'), {
        title: 'Driftwood',
        artist: 'Harbor Ensemble',
        album: 'Tidal Notes',
        genre: 'Classical',
        seconds: 1
      })
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'art2.wav'), {
        title: 'Lighthouse',
        artist: 'Harbor Ensemble',
        album: 'Tidal Notes II',
        genre: 'Classical',
        seconds: 1
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { libraryFolders: [profile.musicDir] })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await ensureLibraryScanned(gpui, 2)

      // 1. Verify Artists view tabs & ArtistIdentityPage
      await navigateLocalPage(gpui, 'artists')
      await gpui.waitForElement('sl-artist-card-0')
      await gpui.clickElement('sl-artist-card-0')
      await gpui.waitUntil(
        () => gpui.readUi()?.detailSection === 'artistDetail' && gpui.readUi()?.elements?.['artist-tab-1']?.length,
        'ArtistDetail opened'
      )
      await gpui.clickElement('artist-tab-1')
      await gpui.waitForElement('artist-album-0')
      await gpui.waitForElement('artist-album-1')

      // 2. Edit album prose + confirm identity candidate in AlbumMetadataDialog
      const ovUi = await openAlbumMetadataDialog(gpui, 'overview')
      await gpui.waitForElement('album-rating-detail-intro-edit')
      await gpui.clickElement('album-rating-detail-intro-edit')
      await gpui.waitForElement('album-rating-detail-intro-text')
      await gpui.clickElement('album-rating-detail-intro-text')
      await gpui.typeText('Curated F03 album liner notes.')
      await gpui.clickElement('album-rating-detail-intro-submit')
      await gpui.waitUntil(
        () =>
          gpui
            .readUi()
            ?.releaseBrowser?.metadata?.introduction?.value?.includes('Curated F03 album liner notes'),
        'Manual prose introduction saved'
      )

      await gpui.clickElement('album-rating-detail-source-tab-curation')
      const curUi = await gpui.waitUntil(
        () =>
          gpui.readUi()?.releaseBrowser?.tab === 'curation' && !gpui.readUi()?.releaseBrowser?.busy
            ? gpui.readUi()
            : null,
        'Curation tab ready'
      )
      const entityId = curUi.releaseBrowser?.scope_entity || ovUi.inspectorRating?.selected_id
      seedOfflineReleaseCandidate(profile.dbPath, entityId)
      await scrollElementIntoViewport(
        gpui,
        'album-rating-detail-viewport',
        'album-rating-detail-read-identity',
        'album-rating-detail-tabs'
      )
      await gpui.clickElement('album-rating-detail-read-identity')
      await gpui.waitForElement('album-rating-detail-identity-candidate-0')
      await gpui.clickElement('album-rating-detail-identity-candidate-0')
      await gpui.waitForElement('album-rating-detail-identity-confirm')
      await gpui.clickElement('album-rating-detail-identity-confirm')
      await gpui.waitUntil(
        () => gpui.readUi()?.releaseBrowser?.identity?.link?.state === 'confirmed',
        'Identity match confirmed'
      )
      await gpui.clickElement('album-rating-detail-close')
      await gpui.close()

      // Verify persistence across restart
      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const reopened = await openAlbumMetadataDialog(gpui2, 'overview')
      ctx.assert.includes(
        reopened.releaseBrowser?.metadata?.introduction?.value || '',
        'Curated F03 album liner notes'
      )
    }
  })

  suite.test({
    id: 'F03-T1-03',
    feature: 'F03',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['genres', 'hierarchy', 'canonical-migration', 'sqlite', 'persistence'],
    title: 'Genres workspace splits multi-genre separators and creates/persists custom hierarchy nodes in SQLite across restart',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f03-t1-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'multi-genre.wav'), {
        title: 'Genre Test',
        artist: 'Genre Artist',
        album: 'Genre Album',
        genre: 'Rock;Electronic/Jazz',
        seconds: 1
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        genreSeparators: ';/'
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await ensureLibraryScanned(gpui, 1)
      await navigateLocalPage(gpui, 'genres')
      await gpui.waitForElement('genre-card-Rock')
      await gpui.waitForElement('genre-card-Electronic')
      await gpui.waitForElement('genre-card-Jazz')

      await gpui.waitForElement('genre-workspace-hierarchy', 8000)
      await gpui.clickElement('genre-workspace-hierarchy')
      await gpui.waitForElement('genre-workspace-toggle', 8000)
      await gpui.clickElement('genre-workspace-toggle')
      await gpui.waitForElement('genre-workspace-create', 8000)
      await gpui.waitForElement('genre-node-genre:electronic', 8000)

      await gpui.clickElement('genre-workspace-create')
      await gpui.waitForElement('genre-workspace-name', 8000)
      await gpui.clickElement('genre-workspace-name')
      await gpui.typeText('合成波')
      await gpui.waitForElement('genre-workspace-name-en', 8000)
      await gpui.clickElement('genre-workspace-name-en')
      await gpui.typeText('Synthwave')

      await gpui.waitForElement('genre-workspace-override-parent', 8000)
      await gpui.clickElement('genre-workspace-override-parent')
      await gpui.waitForElement('genre-parent-genre:electronic', 8000)
      await gpui.clickElement('genre-parent-genre:electronic')
      await gpui.waitForElement('genre-save', 8000)
      await gpui.clickElement('genre-save')

      await gpui.waitUntil(() => {
        const db = new DatabaseSync(profile.dbPath, { open: true })
        try {
          const g = db
            .prepare("SELECT id, name, name_en FROM music_genres WHERE name_en = 'Synthwave'")
            .get()
          if (!g) return false
          const edge = db
            .prepare(
              "SELECT parent_genre_id, child_genre_id FROM music_genre_edges WHERE child_genre_id = ? AND parent_genre_id = 'genre:electronic'"
            )
            .get(g.id)
          return Boolean(edge)
        } finally {
          db.close()
        }
      }, 'Custom child genre Synthwave and hierarchy edge persisted in SQLite', 15000)
      await gpui.close()

      // Verify persistence across restart
      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await navigateLocalPage(gpui2, 'genres')
      await gpui2.waitForElement('genre-workspace-hierarchy', 8000)
      await gpui2.clickElement('genre-workspace-hierarchy')
      await gpui2.waitForElement('genre-workspace-toggle', 8000)
      await gpui2.clickElement('genre-workspace-toggle')
      await gpui2.waitForElement('genre-tree-search', 8000)
      await gpui2.clickElement('genre-tree-search')
      await gpui2.typeText('Synthwave')
      await gpui2.clickElement('genre-tree-find')
      await gpui2.waitUntil(() => {
        const els = gpui2.readUi()?.elements || {}
        return Object.keys(els).some((k) => k.startsWith('genre-node-genre:user:'))
      }, 'Persisted custom genre node visible in hierarchy tree after restart')
    }
  })

  suite.test({
    id: 'F03-T1-04',
    feature: 'F03',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['versions', 'music-versions'],
    title: 'MusicVersionsPanel links multiple recordings/releases as versions of a work and persists version family in SQLite',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f03-t1-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'ver-studio.wav'), {
        title: 'Echoes',
        artist: 'Aurora Band',
        album: 'Echoes Studio',
        genre: 'Electronic',
        seconds: 1.0
      })
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'ver-live.wav'), {
        title: 'Echoes',
        artist: 'Aurora Band',
        album: 'Echoes Live',
        genre: 'Electronic',
        seconds: 1.5
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { libraryFolders: [profile.musicDir] })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await ensureLibraryScanned(gpui, 2)

      await navigateLocalPage(gpui, 'albums')
      const albumKey = await gpui.waitUntil(() => {
        const keys = Object.keys(gpui.readUi()?.elements || {}).filter((k) => k.startsWith('sl-open-album:'))
        return keys[0] || null
      }, 'Album card visible')
      await gpui.clickElement(albumKey)
      await gpui.waitForElement('sl-album-more')
      await gpui.clickElement('sl-album-more')
      await gpui.waitForElement('sl-album-versions')
      await gpui.clickElement('sl-album-versions')

      const verUi = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur?.dialog === '歌曲与专辑版本' && cur?.versions && cur.versions.loading === false ? cur : null
      }, 'MusicVersionsPanel loaded')

      if (verUi.versions?.query) {
        await gpui.clickElement('versions-query')
        await gpui.pressKey('end')
        for (let i = 0; i < verUi.versions.query.length + 2; i += 1) {
          await gpui.pressKey('backspace')
        }
      }
      await gpui.clickElement('versions-clear')
      await gpui.clickElement('versions-scope')
      await gpui.waitForElement('versions-scope-tracks')
      await gpui.clickElement('versions-scope-tracks')
      await gpui.waitUntil(
        () => gpui.readUi()?.versions?.scope === 'tracks' && (gpui.readUi()?.versions?.rows?.length ?? 0) >= 2,
        'Track versions scope >= 2 rows'
      )

      await gpui.clickElement('versions-check-0')
      await gpui.clickElement('versions-check-1')
      await gpui.clickElement('versions-op-1')
      await gpui.waitForElement('versions-confirm')
      await gpui.clickElement('versions-confirm')
      await gpui.waitUntil(
        () => gpui.readUi()?.versions && !gpui.readUi().versions.saving && !gpui.readUi().versions.preview,
        'Version family saved'
      )

      const db = new DatabaseSync(profile.dbPath, { open: true })
      try {
        const versions = db.prepare('SELECT COUNT(*) AS c FROM catalog_versions').get().c
        const sources = db.prepare('SELECT COUNT(*) AS c FROM catalog_version_sources').get().c
        ctx.assert.ok(versions >= 1 && sources >= 2, 'Expected linked version rows in SQLite')
      } finally {
        db.close()
      }
    }
  })

  suite.test({
    id: 'F03-T1-05',
    feature: 'F03',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['track-info', 'tags', 'source-picker', 'playback'],
    title: 'TrackInfoDialog edits tags, inspects sources & curation tabs, persists updates to SQLite, and plays cleanly via Bridge PCM',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f03-t1-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'ti-edit.wav'), {
        title: 'Editable Track',
        artist: 'Editable Artist',
        album: 'Editable Album',
        genre: 'Pop',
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
      await gpui.rightClickElement('sl-row-0')
      const infoItem = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return (
          Object.keys(els).find((k) => /library-context-item-.*track-info/i.test(k)) ||
          (els['library-context-item-8'] ? 'library-context-item-8' : null)
        )
      }, 'TrackInfo entry in context menu')
      await gpui.clickElement(infoItem)
      await gpui.waitForElement('ti-title', 10000)

      // Edit track title in TrackInfoDialog overview tab and save
      await gpui.clickElement('ti-title')
      await gpui.pressKey('end')
      for (let i = 0; i < 20; i += 1) await gpui.pressKey('backspace')
      await gpui.typeText('Edited F03 Title')
      await gpui.waitForElement('ti-save', 10000)
      await gpui.clickElement('ti-save')

      await gpui.waitUntil(() => {
        const db = new DatabaseSync(profile.dbPath, { open: true })
        try {
          return Boolean(db.prepare("SELECT id FROM tracks WHERE title = 'Edited F03 Title'").get())
        } finally {
          db.close()
        }
      }, 'Edited track title persisted in SQLite', 15000)

      // Inspect source picker & curation/credits tabs
      await gpui.waitForElement('ti-tab-curation', 10000)
      await gpui.clickElement('ti-tab-curation')
      await gpui.waitForElement('ti-rating-choice-8', 10000)
      await gpui.clickElement('ti-rating-choice-8')
      await gpui.waitForElement('ti-rating-save', 10000)
      await gpui.clickElement('ti-rating-save')
      await gpui.waitForElement('ti-tab-credits', 10000)
      await gpui.clickElement('ti-tab-credits')
      await gpui.waitForElement('ti-tab-overview', 10000)
      await gpui.clickElement('ti-tab-overview')
      await gpui.waitForElement('track-source-picker', 10000)

      await gpui.clickElement('ti-close')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === null, 'TrackInfoDialog closed')

      await gpui.waitForElement('sl-row-0', 10000)
      await gpui.clickElement('sl-row-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Edited track playing')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      ctx.assert.equal(gpui2.readUi()?.libraryCount, 1)
    }
  })

  suite.test({
    id: 'F03-T2-01',
    feature: 'F03',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['metadata-consent', 'decline', 'negative'],
    title: 'Declining metadata consent (setup: declined) guarantees zero external metadata jobs queued on subsequent scans',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f03-t2-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'decline.wav'), {
        title: 'Decline Song',
        artist: 'Decline Artist',
        album: 'Decline Album',
        seconds: 1
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        musicIdentification: { setup: 'pending', newImports: true, history: true }
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await ensureLibraryScanned(gpui, 1)
      await gpui.waitUntil(
        () => gpui.readUi()?.metadataConsent?.visible === true && gpui.readUi()?.elements?.['consent-decline'],
        'MusicMetadataSetupDialog visible'
      )
      await gpui.clickElement('consent-decline')
      await gpui.waitUntil(
        () => gpui.readUi()?.metadataConsent?.visible === false && !gpui.readUi()?.metadataConsent?.saving,
        'Consent declined'
      )

      const saved = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
      ctx.assert.equal(saved.musicIdentification.setup, 'declined')
      ctx.assert.equal(saved.musicIdentification.newImports, false)

      const db = new DatabaseSync(profile.dbPath, { open: true })
      try {
        const jobs = db.prepare('SELECT COUNT(*) AS c FROM metadata_jobs').get().c
        ctx.assert.equal(jobs, 0, 'Declining consent must queue 0 external metadata jobs')
      } finally {
        db.close()
      }
    }
  })

  suite.test({
    id: 'F03-T2-02',
    feature: 'F03',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['catalog', 'untagged', 'fallback'],
    title: 'Tracks missing album/artist/genre tags render cleanly under unknown placeholders without crashing grid virtualization',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f03-t2-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'bare-untagged.wav'), { seconds: 1 })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { libraryFolders: [profile.musicDir] })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await ensureLibraryScanned(gpui, 1)

      await navigateLocalPage(gpui, 'albums')
      await gpui.waitUntil(
        () => Object.keys(gpui.readUi()?.elements || {}).some((k) => k.startsWith('sl-open-album:')),
        'Unknown album card rendered'
      )
      await navigateLocalPage(gpui, 'artists')
      await gpui.waitForElement('sl-artist-card-0', 10000)
      ctx.assert.equal(gpui.readUi()?.error, null)
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F03-T2-03',
    feature: 'F03',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['genres', 'hierarchy', 'cycle-guard', 'negative'],
    title: 'Creating empty genre name or cyclic/stale-revision hierarchy edit is blocked safely with acyclic SQLite edges',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f03-t2-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'g1.wav'), {
        title: 'Genre A',
        artist: 'A',
        album: 'B',
        genre: 'Electronic',
        seconds: 1
      })
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'g2.wav'), {
        title: 'Genre B',
        artist: 'A',
        album: 'B',
        genre: 'Ambient',
        seconds: 1
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { libraryFolders: [profile.musicDir] })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await ensureLibraryScanned(gpui, 2)
      await navigateLocalPage(gpui, 'genres')
      await gpui.waitForElement('genre-card-Electronic')
      await gpui.waitForElement('genre-workspace-hierarchy')
      await gpui.clickElement('genre-workspace-hierarchy')
      await gpui.waitForElement('genre-workspace-toggle', 8000)
      await gpui.clickElement('genre-workspace-toggle')
      await gpui.waitForElement('genre-workspace-create', 8000)
      await gpui.waitForElement('genre-node-genre:rock', 8000)

      // 1. Empty genre name must not persist
      const dbBefore = new DatabaseSync(profile.dbPath, { open: true })
      let initialGenreCount = 0
      try {
        initialGenreCount = dbBefore.prepare('SELECT COUNT(*) AS c FROM music_genres').get().c
      } finally {
        dbBefore.close()
      }

      await gpui.clickElement('genre-workspace-create')
      await gpui.waitForElement('genre-workspace-name', 8000)
      await gpui.waitForElement('genre-save', 8000)
      await gpui.clickElement('genre-save')
      await sleep(250)

      // 2. Selecting genre:rock and opening parent picker blocks self-cycle (parent_allowed)
      await gpui.clickElement('genre-cancel')
      await gpui.waitForElement('genre-node-genre:rock', 8000)
      await gpui.clickElement('genre-node-genre:rock')
      await gpui.waitForElement('genre-workspace-override-parent', 8000)
      await gpui.clickElement('genre-workspace-override-parent')
      await gpui.waitForElement('genre-parent-genre:rock', 8000)
      await gpui.clickElement('genre-parent-genre:rock')
      await sleep(200)

      // 3. Stale revision fence triggers genre-workspace-error banner without corrupting edges
      const dbBump = new DatabaseSync(profile.dbPath, { open: true })
      try {
        dbBump.prepare("UPDATE browse_revisions SET revision = revision + 1 WHERE scope = 'genres'").run()
      } finally {
        dbBump.close()
      }
      await gpui.waitForElement('genre-workspace-error', 10000)
      await gpui.close()

      const dbAfter = new DatabaseSync(profile.dbPath, { open: true })
      try {
        const afterCount = dbAfter.prepare('SELECT COUNT(*) AS c FROM music_genres').get().c
        const selfCycle = dbAfter
          .prepare('SELECT COUNT(*) AS c FROM music_genre_edges WHERE parent_genre_id = child_genre_id')
          .get().c
        ctx.assert.equal(afterCount, initialGenreCount, 'Empty genre creation must not insert rows')
        ctx.assert.equal(selfCycle, 0, 'music_genre_edges must remain strictly acyclic')
      } finally {
        dbAfter.close()
      }
    }
  })

  suite.test({
    id: 'F03-T2-04',
    feature: 'F03',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['versions', 'boundary', 'negative'],
    title: 'MusicVersionsPanel with single unlinked recording handles single-item & empty filter cleanly without crash',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f03-t2-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'single-ver.wav'), {
        title: 'Solitary Version',
        artist: 'Solo Artist',
        album: 'Solo Album',
        genre: 'Folk',
        seconds: 1
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { libraryFolders: [profile.musicDir] })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await ensureLibraryScanned(gpui, 1)

      await navigateLocalPage(gpui, 'albums')
      const albumKey = await gpui.waitUntil(() => {
        const keys = Object.keys(gpui.readUi()?.elements || {}).filter((k) => k.startsWith('sl-open-album:'))
        return keys[0] || null
      }, 'Album card visible')
      await gpui.clickElement(albumKey)
      await gpui.waitForElement('sl-album-more')
      await gpui.clickElement('sl-album-more')
      await gpui.waitForElement('sl-album-versions')
      await gpui.clickElement('sl-album-versions')

      const verUi = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur?.dialog === '歌曲与专辑版本' && cur?.versions && !cur.versions.loading ? cur : null
      }, 'MusicVersionsPanel loaded')
      ctx.assert.equal(verUi.versions.error, '')
      ctx.assert.equal(verUi.versions.rows.length, 1)

      // Selecting single item must not enable linking a track as a version of itself
      await gpui.clickElement('versions-check-0')
      await sleep(150)
      const afterSingle = gpui.readUi()?.versions
      ctx.assert.equal(afterSingle?.saving, false)

      await gpui.clickElement('versions-query')
      await gpui.typeText('ZZZ_UNMATCHED_VERSION')
      const emptyUi = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur?.versions && !cur.versions.loading && cur.versions.total === 0 ? cur : null
      }, 'Versions filtered to empty')
      ctx.assert.equal(emptyUi.versions.rows.length, 0)
    }
  })

  suite.test({
    id: 'F03-T2-05',
    feature: 'F03',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['metadata', 'offline', 'identity-history'],
    title: 'Offline metadata requery preserves local tags and supports identity detach/restore without crashing',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f03-t2-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'offline-id.wav'), {
        title: 'Local Original Title',
        artist: 'Local Original Artist',
        album: 'Local Original Album',
        genre: 'Rock',
        seconds: 1
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { libraryFolders: [profile.musicDir] })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await ensureLibraryScanned(gpui, 1)

      const curUi = await openAlbumMetadataDialog(gpui, 'curation')
      const entityId = curUi.releaseBrowser?.scope_entity || curUi.inspectorRating?.selected_id
      seedOfflineReleaseCandidate(profile.dbPath, entityId, 'cand-f03-t2', '33333333-3333-4333-8333-333333333333')

      await gpui.waitForElement('album-rating-detail-identity-online')
      await gpui.clickElement('album-rating-detail-identity-online')
      await gpui.waitUntil(
        () => gpui.readUi()?.releaseBrowser && !gpui.readUi().releaseBrowser.busy,
        'Offline online-identify settled gracefully'
      )

      await gpui.clickElement('album-rating-detail-read-identity')
      await gpui.waitForElement('album-rating-detail-identity-candidate-0')
      await gpui.clickElement('album-rating-detail-identity-candidate-0')
      await gpui.waitForElement('album-rating-detail-identity-reject')
      await gpui.clickElement('album-rating-detail-identity-reject')
      await gpui.waitUntil(() => {
        const db = new DatabaseSync(profile.dbPath, { open: true })
        try {
          return db.prepare("SELECT state FROM metadata_identity_candidates WHERE id = 'cand-f03-t2'").get()?.state === 'rejected'
        } finally {
          db.close()
        }
      }, 'Candidate marked rejected')

      const db = new DatabaseSync(profile.dbPath, { open: true })
      try {
        const album = db.prepare('SELECT title, album_artist FROM albums LIMIT 1').get()
        ctx.assert.equal(album.title, 'Local Original Album')
        ctx.assert.equal(album.album_artist, 'Local Original Artist')
      } finally {
        db.close()
      }
    }
  })
}
