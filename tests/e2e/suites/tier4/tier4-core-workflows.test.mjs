import { spawnSync } from 'node:child_process'
import { copyFileSync, mkdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

function findAudioHostChildPids(parentPid) {
  const ps = `
$procs = Get-CimInstance Win32_Process -Filter "ParentProcessId = ${Number(parentPid)}" |
  Where-Object { $_.Name -like 'twilight-audio-host*' -and ($_.CommandLine -notlike '*analysis-worker*') } |
  Select-Object -ExpandProperty ProcessId
if ($procs) { $procs -join ',' }
`
  const res = spawnSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', ps], {
    encoding: 'utf8',
    windowsHide: true,
    timeout: 10000
  })
  if (res.status !== 0) return []
  return String(res.stdout || '')
    .trim()
    .split(',')
    .map((s) => Number(s.trim()))
    .filter((n) => Number.isInteger(n) && n > 0 && n !== Number(parentPid))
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

async function openSidebarPage(gpui, pageId) {
  const ui = gpui.readUi()
  if (ui?.page === pageId) return ui
  if (ui?.tool === 'Settings') {
    await closeSettingsAndSettle(gpui)
  }
  if (!gpui.readUi()?.menuOpen) {
    await gpui.waitForElement('tb-menu', 10000)
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'SideMenu opened')
  }
  const childId = `nav-child-${pageId}`
  const itemId = `nav-item-${pageId}`
  await gpui.waitUntil(
    () => gpui.readUi()?.elements?.['nav-group-local-library'] || gpui.readUi()?.elements?.[itemId],
    'SideMenu navigation entries mounted'
  )
  const curUi = gpui.readUi()
  const expanded = Array.isArray(curUi?.expandedGroups) ? curUi.expandedGroups : []
  if (!curUi?.elements?.[itemId] && !expanded.includes('local-library')) {
    await gpui.clickElement('nav-group-local-library')
    await gpui.waitUntil(
      () => (gpui.readUi()?.expandedGroups || []).includes('local-library'),
      'local-library group expanded'
    )
  }
  const targetId = gpui.readUi()?.elements?.[itemId] ? itemId : childId
  await gpui.waitForElement(targetId, 10000)
  await gpui.clickElement(targetId)
  return gpui.waitUntil(() => (gpui.readUi()?.page === pageId ? gpui.readUi() : null), `page === ${pageId}`)
}

async function scanLibrary(gpui, minCount, opts = {}) {
  const { closeSettings = true } = opts
  if ((gpui.readUi()?.libraryCount ?? 0) >= minCount) return gpui.readUi()
  await gpui.clickElement('tb-settings')
  await gpui.waitForElement('settings-nav-library', 10000)
  await gpui.clickElement('settings-nav-library')
  await gpui.waitForElement('settings-scan-toggle', 10000)
  if (!gpui.readUi()?.diagnosticsOpen) {
    await gpui.clickElement('settings-scan-toggle')
    await gpui.waitUntil(() => gpui.readUi()?.diagnosticsOpen === true, 'Diagnostics expanded')
  }
  await gpui.waitForElement('settings-scan-library', 10000)
  for (let i = 0; i < 8; i += 1) {
    const u = gpui.readUi()
    const rect = u?.elements?.['settings-scan-library']?.[0]
    if (rect && rect[1] >= 48 && rect[1] + rect[3] <= (u.height || 880) - 16) break
    await gpui.scrollLogical(Math.round((u?.width || 1200) * 0.65), Math.round((u?.height || 800) * 0.5), -360)
    await sleep(140)
  }
  await gpui.clickElement('settings-scan-library')
  const ready = await gpui.waitUntil(() => {
    const u = gpui.readUi()
    const busy = u?.scan && ['running', 'pauseRequested', 'paused', 'cancelling'].includes(u.scan.state)
    return !busy && (u?.libraryCount ?? 0) >= minCount ? u : null
  }, `libraryCount >= ${minCount}`)
  if (closeSettings && gpui.readUi()?.tool === 'Settings') {
    await closeSettingsAndSettle(gpui)
  }
  return ready
}

const widestRect = (rects) => rects.reduce((a, b) => (b[2] > a[2] ? b : a))

async function playRow(gpui, rowIdx = 0) {
  await openSidebarPage(gpui, 'allSongs')
  if (gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
    await sleep(150)
  }
  const rowId = `sl-row-${rowIdx}`
  await gpui.waitForElement(rowId, 15000, { pickRect: widestRect })
  await gpui.clickElement(rowId, 15000, { pickRect: widestRect })
  return gpui.waitUntil(() => (gpui.readSession()?.transport === 'Playing' ? gpui.readSession() : null), 'Playing')
}

export function registerTests(suite) {
  suite.test({
    id: 'T4-01',
    feature: ['F01', 'F02', 'F03', 'F07', 'F10', 'F15'],
    tier: 4,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['journey', 'onboarding', 'scan', 'consent', 'lyrics', 'resume'],
    title: 'Fresh User First-Launch Journey: 8-step Onboarding, library scan, metadata consent, PlayingMusic stage + visualizer, and resume',
    timeoutMs: 120000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('t4-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Stage Symphony.wav'), {
        title: 'Stage Symphony',
        artist: 'Twilight Orchestra',
        album: 'First Launch Suite',
        seconds: 18
      })
      ctx.fixtures.writeLrcFixture(join(profile.musicDir, 'Stage Symphony.lrc'), [
        '[00:00.50]Opening movement',
        '[00:03.00]Second lyric stanza',
        '[00:06.00]Third lyric climax',
        '[00:10.00]Closing resolution'
      ])

      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        {
          onboardingCompleted: false,
          libraryFolders: [],
          trackActivationMode: 'singleClick',
          nowPlayingBackground: 'solid',
          softwareVolume: 0,
          musicIdentification: { setup: 'pending', newImports: false, history: false }
        },
        { includeHiddenPages: true, onboarding: true }
      )

      const gpuiOnb = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const waitOnbScene = (scene) =>
        gpuiOnb.waitUntil(() => {
          const u = gpuiOnb.readUi()
          return u?.onboarding?.flow?.scene === scene ? u : null
        }, `Onboarding scene "${scene}"`)

      await waitOnbScene('welcome')
      await gpuiOnb.clickElement('onb-primary')
      await waitOnbScene('usage')
      await gpuiOnb.clickElement('onb-usage-both')
      await gpuiOnb.clickElement('onb-primary')
      for (const scene of ['local', 'streaming', 'player', 'audio', 'system']) {
        await waitOnbScene(scene)
        await gpuiOnb.clickElement('onb-primary')
      }
      await waitOnbScene('finish')
      await gpuiOnb.clickElement('onb-primary')
      await gpuiOnb.waitUntil(
        () => gpuiOnb.readUi()?.dialog === null && !gpuiOnb.readUi()?.onboarding,
        'Onboarding completed'
      )
      const afterOnb = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
      ctx.assert.equal(afterOnb.onboardingCompleted, true)
      await gpuiOnb.close()

      ctx.fixtures.writeJsonNoBom(profile.settingsPath, {
        ...afterOnb,
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        playbackResumeMode: 'trackAndPosition',
        nowPlayingBackground: 'solid',
        softwareVolume: 0,
        musicIdentification: { setup: 'pending', newImports: false, history: false }
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await scanLibrary(gpui, 1, { closeSettings: false })
      await gpui.waitUntil(() => {
        const u = gpui.readUi()
        return u?.metadataConsent?.visible === true && u?.elements?.['consent-enable'] ? u : null
      }, 'Metadata consent dialog visible after scan', 12000)
      await gpui.clickElement('consent-enable')
      await gpui.waitUntil(() => gpui.readUi()?.metadataConsent?.visible === false, 'Metadata consent accepted')
      await closeSettingsAndSettle(gpui)

      const started = await playRow(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      const playedTitle = started.track?.title
      await gpui.clickElement('pb-cover')
      await gpui.waitForElement('playing-cover-column', 15000)
      await gpui.waitUntil(() => (gpui.readUi()?.playingStage?.lineCount ?? 0) >= 4, 'Lyrics loaded on stage')
      await gpui.waitForElement('pm-vis-btn', 10000)
      await gpui.clickElement('pm-vis-btn')
      await gpui.waitUntil(() => Boolean(gpui.readUi()?.instrument), 'Visualizer opened on stage')
      await gpui.waitForElement('vis-close', 10000)
      await gpui.clickElement('vis-close')
      await gpui.waitUntil(() => !gpui.readUi()?.instrument, 'Visualizer closed to expose PlayerBar')

      const seekRect = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return els['pb-standard-seek']?.[0] || els['pb-compact-seek']?.[0] || null
      }, 'PlayerBar seek rail visible on PlayingMusic stage', 10000)
      await gpui.clickLogical(seekRect[0] + seekRect[2] * 0.35, seekRect[1] + seekRect[3] / 2)
      await gpui.waitUntil(() => (gpui.readSession()?.position ?? 0) >= 4, 'Seeked >= 4s before restart')
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui2.waitUntil(() => Boolean(gpui2.readSession()?.track?.title), 'Resumed track across restart')
      ctx.assert.equal(gpui2.readSession()?.track?.title, playedTitle)
      if (gpui2.readSession()?.transport !== 'Playing') {
        await gpui2.clickElement('pb-play-pause')
        await gpui2.waitUntil(() => gpui2.readSession()?.transport === 'Playing', 'Resumed playback started')
      }
      await gpui2.verifyBridgePcm({ timeoutMs: 8000 })
    }
  })

  suite.test({
    id: 'T4-02',
    feature: ['F02', 'F03', 'F04', 'F05', 'F06'],
    tier: 4,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['journey', 'collector', 'duplicates', 'versions', 'focus', 'analytics'],
    title: 'HiFi Collector Library Curation: duplicates, versions, 5-star track & album ratings, tags, focus, playlists, and analytics',
    timeoutMs: 120000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('t4-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const dirA = join(profile.musicDir, 'master-a')
      const dirB = join(profile.musicDir, 'master-b')
      const masterA = ctx.fixtures.writeTaggedWavFixture(join(dirA, 'Collector Master A.wav'), {
        title: 'Collector Work',
        artist: 'Master Ensemble',
        album: 'Master Edition',
        genre: 'Classical',
        seconds: 4
      })
      mkdirSync(dirB, { recursive: true })
      copyFileSync(masterA.filePath, join(dirB, 'Collector Master B.wav'))
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Collector Live.wav'), {
        title: 'Collector Work',
        artist: 'Master Ensemble',
        album: 'Master Edition (Live)',
        genre: 'Classical',
        seconds: 5
      })
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'disc.wav'), { seconds: 6 })
      ctx.fixtures.writeCueFixture(join(profile.musicDir, 'collector.cue'), {
        audioFile: 'disc.wav',
        albumTitle: 'Collector CUE Set',
        tracks: [
          { number: 1, title: 'CUE Prelude', index01: '00:00:00' },
          { number: 2, title: 'CUE Finale', index01: '00:03:00' }
        ]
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
      await scanLibrary(gpui, 5)
      await openSidebarPage(gpui, 'allSongs')

      // 1. Deduplicate identical tracks in LibraryHealthPanel
      await gpui.waitForElement('library-duplicates-open', 10000)
      await gpui.clickElement('library-duplicates-open')
      await gpui.waitForElement('library-duplicates-scan', 10000)
      await gpui.clickElement('library-duplicates-scan')
      const excludeKey = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return Object.keys(els).find((k) => /^library-duplicates-exclude-\d+-\d+$/.test(k)) || null
      }, 'Duplicate group rendered with exclude action', 15000)
      await gpui.clickElement(excludeKey)
      await gpui.waitUntil(() => (gpui.readUi()?.libraryCount ?? 5) <= 4, 'Duplicate excluded')
      if (gpui.readUi()?.elements?.['dlg-cancel']) {
        await gpui.clickElement('dlg-cancel')
        await gpui.waitUntil(() => gpui.readUi()?.dialog === null, 'Duplicates dialog closed')
      }

      // 2. Link versions in MusicVersionsPanel
      await gpui.waitForElement('sl-open-versions', 10000)
      await gpui.clickElement('sl-open-versions')
      await gpui.waitForElement('sl-versions-open-dialog', 10000)
      await gpui.clickElement('sl-versions-open-dialog')
      await gpui.waitUntil(
        () => gpui.readUi()?.dialog === '歌曲与专辑版本' && gpui.readUi()?.versions?.loading === false,
        'MusicVersionsPanel loaded'
      )
      await gpui.clickElement('versions-scope')
      await gpui.waitForElement('versions-scope-tracks', 10000)
      await gpui.clickElement('versions-scope-tracks')
      await gpui.waitUntil(
        () => gpui.readUi()?.versions?.scope === 'tracks' && (gpui.readUi()?.versions?.rows?.length ?? 0) >= 2,
        'Track versions loaded'
      )
      await gpui.clickElement('versions-check-0')
      await gpui.clickElement('versions-check-1')
      await gpui.clickElement('versions-op-1')
      await gpui.waitForElement('versions-confirm', 10000)
      await gpui.clickElement('versions-confirm')
      await gpui.waitUntil(
        () => gpui.readUi()?.versions && !gpui.readUi().versions.saving && !gpui.readUi().versions.preview,
        'Version family saved'
      )
      if (gpui.readUi()?.elements?.['versions-close']) {
        await gpui.clickElement('versions-close')
      } else if (gpui.readUi()?.elements?.['dlg-cancel']) {
        await gpui.clickElement('dlg-cancel')
      } else {
        throw new Error('Missing versions close control')
      }
      await gpui.waitUntil(() => gpui.readUi()?.dialog === null, 'MusicVersions dialog closed')

      // 3. Rate album 5 stars, apply tag, and rate track via TrackInfoDialog
      await openSidebarPage(gpui, 'albums')
      const albumKey = await gpui.waitUntil(() => {
        const keys = Object.keys(gpui.readUi()?.elements || {}).filter((k) => k.startsWith('sl-open-album:'))
        return keys[0] || null
      }, 'Album card visible')
      await gpui.clickElement(albumKey)
      await gpui.waitUntil(
        () => gpui.readUi()?.detailSection === 'albumDetail' && gpui.readUi()?.albumRating?.ready === true,
        'AlbumDetail ready'
      )
      await gpui.waitForElement('album-rating-step-10', 10000)
      await gpui.clickElement('album-rating-step-10')
      await gpui.clickElement('album-rating-tags-toggle')
      await gpui.waitForElement('album-rating-tags-create-input', 10000)
      await gpui.clickElement('album-rating-tags-create-input')
      await gpui.typeText('CollectorGem')
      await gpui.clickElement('album-rating-tags-create')
      await gpui.waitForElement('album-rating-tags-assign-0', 10000)
      await gpui.clickElement('album-rating-tags-assign-0')

      await openSidebarPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) await gpui.clickElement('tb-menu')
      await gpui.waitForElement('sl-toggle-focus', 10000)
      await gpui.clickElement('sl-toggle-focus')
      await gpui.waitForElement('focus-facet-tag-0', 10000)
      await gpui.clickElement('focus-facet-tag-0')
      await gpui.waitForElement('focus-play', 10000)
      await gpui.clickElement('focus-play')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Focus filtered tracks playing')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await sleep(2200)

      // 4. Rate track in TrackInfoDialog, verify PersonalRatings panel playback, and verify AggregatePlaylist controls
      await gpui.waitForElement('sl-row-0', 10000, { pickRect: widestRect })
      await gpui.rightClickElement('sl-row-0', 10000, { pickRect: widestRect })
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
      await gpui.waitForElement('ti-rating-choice-10', 10000)
      await gpui.clickElement('ti-rating-choice-10')
      await gpui.waitForElement('ti-rating-save', 10000)
      await gpui.clickElement('ti-rating-save')
      await gpui.clickElement('ti-close')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === null, 'TrackInfoDialog closed')

      await gpui.waitForElement('sl-open-ratings', 10000)
      await gpui.clickElement('sl-open-ratings')
      await gpui.waitForElement('ratings-item-0', 10000)
      await gpui.waitForElement('ratings-filter-kind-recording', 10000)
      await gpui.clickElement('ratings-filter-kind-recording')
      await gpui.waitForElement('ratings-play-0', 10000)
      await gpui.clickElement('ratings-play-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'PersonalRatings track playing')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      await openSidebarPage(gpui, 'playlists')
      await gpui.waitForElement('pl-new-btn', 10000)
      await gpui.clickElement('pl-new-btn')
      await gpui.waitForElement('dlg-text-input', 10000)
      await gpui.clickElement('dlg-text-input')
      await gpui.typeText('Collector Manual')
      await gpui.clickElement('dlg-confirm')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === null, 'Manual playlist created')

      await gpui.waitForElement('pl-new-agg-btn', 10000)
      await gpui.clickElement('pl-new-agg-btn')
      await gpui.waitForElement('dlg-text-input', 10000)
      await gpui.clickElement('dlg-text-input')
      await gpui.typeText('Collector Aggregate')
      await gpui.clickElement('dlg-confirm')
      const aggCard = await gpui.waitUntil(
        () => (gpui.readUi()?.playlists || []).find((p) => p.title === 'Collector Aggregate') || null,
        'Aggregate playlist created'
      )
      await gpui.clickElement(`pl-card-${aggCard.id}`)
      await gpui.waitForElement('aggregate-play-all', 10000)

      // 5. Verify analytics totals and SQLite version persistence
      await openSidebarPage(gpui, 'analytics')
      await gpui.waitUntil(() => Boolean(gpui.readUi()?.analytics?.footprint), 'Analytics populated')
      const dbCheck = new DatabaseSync(profile.dbPath, { open: true })
      try {
        const vers = dbCheck.prepare('SELECT COUNT(*) AS c FROM catalog_versions').get().c
        ctx.assert.ok(vers >= 1, 'Expected persisted version link in SQLite')
      } finally {
        dbCheck.close()
      }
    }
  })

  suite.test({
    id: 'T4-03',
    feature: ['F07', 'F08', 'F09', 'F15'],
    tier: 4,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['journey', 'audiophile', 'dsp', 'device-profile', 'recovery', 'bridge-pcm'],
    title: 'Audiophile DSP & Output Tuning: EQ/Audition A/B, out-of-process audio-host kill, and Bridge PCM recovery',
    timeoutMs: 120000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('t4-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Audiophile Ref.wav'), {
        sampleRate: 48000,
        seconds: 15,
        freqHz: 440,
        amplitude: 0.4,
        allowNonZeroOfflineOnly: true
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await scanLibrary(gpui, 1)
      await playRow(gpui, 0)
      await gpui.verifyBridgePcm({ expectedRate: 48000, timeoutMs: 8000 })

      await gpui.clickElement('tb-dsp')
      await gpui.waitUntil(() => gpui.readUi()?.tool === 'Dsp', 'AudioWorkspace opened')
      await gpui.waitForElement('dsp-workspace-tab-eq', 10000)
      await gpui.clickElement('dsp-workspace-tab-eq')
      await gpui.waitForElement('dsp-workspace-audition-btn', 10000)
      await gpui.clickElement('dsp-workspace-audition-btn')
      await gpui.waitForElement('dsp-workspace-aud-measure', 10000)
      await gpui.clickElement('dsp-workspace-aud-measure')
      await gpui.waitUntil(
        () => gpui.readUi()?.dspRack?.audition?.active === true && !gpui.readUi()?.dspRack?.audition?.busy,
        'DspAuditionPanel calibrated and active',
        25000
      )
      await gpui.waitForElement('dsp-workspace-aud-exit', 10000)
      await gpui.clickElement('dsp-workspace-aud-exit')
      await gpui.clickElement('tb-dsp')
      await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'DSP closed')

      // Locate child twilight-audio-host.exe PID via OS ParentProcessId inspection and simulate host crash
      const hostPids = await gpui.waitUntil(() => {
        const pids = findAudioHostChildPids(gpui.pid)
        return pids.length > 0 ? pids : null
      }, 'twilight-audio-host.exe child PID discovered', 10000)
      const oldHostPid = hostPids[0]
      spawnSync('taskkill', ['/PID', String(oldHostPid), '/F'], {
        stdio: 'ignore',
        windowsHide: true,
        timeout: 10000
      })

      await gpui.waitUntil(
        () => !findAudioHostChildPids(gpui.pid).includes(oldHostPid),
        'Killed audio-host PID exited',
        10000
      )

      // Trigger recovery via Settings -> Playback -> Restart Audio Engine (or verify auto-respawn)
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-playback', 10000)
      await gpui.clickElement('settings-nav-playback')
      await gpui.waitForElement('settings-recovery-engine', 10000)
      await gpui.clickElement('settings-recovery-engine')
      await closeSettingsAndSettle(gpui)

      const respawnedPids = await gpui.waitUntil(() => {
        const pids = findAudioHostChildPids(gpui.pid)
        return pids.some((p) => p !== oldHostPid) ? pids : null
      }, 'New twilight-audio-host.exe respawned cleanly', 15000)
      ctx.assert.ok(respawnedPids.some((p) => p !== oldHostPid))

      if (gpui.readSession()?.transport !== 'Playing') {
        await playRow(gpui, 0)
      }
      await gpui.verifyBridgePcm({ expectedRate: 48000, timeoutMs: 10000 })
      ctx.assert.equal(gpui.readUi()?.pid, gpui.pid)
    }
  })

  suite.test({
    id: 'T4-04',
    feature: ['F10', 'F11', 'F16'],
    tier: 4,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['journey', 'companions', 'tray', 'smtc', 'thumbbar', 'close-to-tray', 'bridge-pcm'],
    title: 'Desktop Companion & Native OS Control Session: MiniPlayer, DesktopLyrics, TrayPlayer, Thumbar, SMTC, and Close-to-Tray',
    timeoutMs: 120000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('t4-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Companion Session.wav'), {
        title: 'Companion Session',
        artist: 'Desktop Band',
        album: 'OS Control',
        seconds: 18
      })
      ctx.fixtures.writeLrcFixture(join(profile.musicDir, 'Companion Session.lrc'), [
        '[00:00.50]Companion session synced line'
      ])
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        closeWindowBehavior: 'tray',
        smtcEnabled: true,
        taskbarThumbarButtonsEnabled: true,
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await scanLibrary(gpui, 1)
      await playRow(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      // 1. Open MiniPlayerWindow, DesktopLyricsWindow, and TrayPlayerWindow & capture valid PNGs
      await gpui.waitForElement('pb-mini', 10000)
      await gpui.clickElement('pb-mini')
      const miniWin = await gpui.waitUntil(
        () =>
          gpui
            .listWindows()
            .find((w) => w.hwnd !== gpui.hwnd && w.visible !== false) || null,
        'MiniPlayerWindow opened',
        12000
      )
      await gpui.waitForElement('pb-dlyrics', 10000)
      await gpui.clickElement('pb-dlyrics')
      const dlWin = await gpui.waitUntil(
        () =>
          gpui
            .listWindows()
            .find((w) => w.hwnd !== gpui.hwnd && w.hwnd !== miniWin.hwnd && w.visible !== false) ||
          null,
        'DesktopLyricsWindow opened',
        12000
      )
      await gpui.trayEvent('click')
      const trayWin = await gpui.waitUntil(
        () =>
          gpui
            .listWindows()
            .find(
              (w) =>
                w.hwnd !== gpui.hwnd &&
                w.hwnd !== miniWin.hwnd &&
                w.hwnd !== dlWin.hwnd &&
                w.visible !== false
            ) || null,
        'TrayPlayerWindow opened',
        12000
      )
      ctx.assert.ok(miniWin && dlWin && trayWin)

      const miniPng = join(workDir, 't4-mini.png')
      gpui.captureOwnedSurface(miniWin.hwnd, miniPng)
      ctx.assert.assertPngValid(miniPng)
      const dlPng = join(workDir, 't4-dlyrics.png')
      gpui.captureOwnedSurface(dlWin.hwnd, dlPng)
      ctx.assert.assertPngValid(dlPng)
      const trayPng = join(workDir, 't4-tray.png')
      gpui.captureOwnedSurface(trayWin.hwnd, trayPng)
      ctx.assert.assertPngValid(trayPng)

      // 2. Verify SMTC & Thumbar play-pause integration
      const smtcSess = await gpui.waitUntil(() => {
        const s = gpui.readSession()
        return s?.smtc?.supported === true && s?.smtc?.active === true ? s : null
      }, 'SMTC active during playback')
      ctx.assert.equal(smtcSess.smtc.lastError ?? null, null)

      await gpui.thumbbar('play-pause')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Paused', 'Thumbar play-pause -> Paused')
      await gpui.thumbbar('play-pause')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Thumbar play-pause -> Playing')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      // 3. Verify non-intrusive Ctrl+K hotkey opens & Esc dismisses CommandPalette
      await gpui.hotkey('Ctrl+K')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === '命令面板', 'Hotkey Ctrl+K opened CommandPalette')
      await gpui.pressKey('escape')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === null, 'Esc closed CommandPalette')

      // 4. Close main window to tray via tb-close, then restore via tray double-click
      await gpui.waitForElement('tb-close', 10000)
      await gpui.clickElement('tb-close')
      await gpui.waitUntil(
        () => !gpui.listWindows().some((w) => w.hwnd === gpui.hwnd && w.visible !== false),
        'Main window hidden to tray'
      )
      await gpui.trayEvent('double-click')
      await gpui.waitUntil(
        () => gpui.listWindows().some((w) => w.hwnd === gpui.hwnd && w.visible !== false),
        'Main window restored from tray'
      )
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
    }
  })
}
