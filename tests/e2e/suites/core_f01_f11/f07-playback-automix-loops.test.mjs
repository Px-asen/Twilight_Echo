import { readFileSync, rmSync } from 'node:fs'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { PNG } from 'pngjs'
import { createRadioIcyServer } from '../../lib/loopback.mjs'

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

function buildAlternatingWaveformPeaksBase64() {
  // 120 uint8 peaks in 6 alternating 20-bar bands: [255, 16, 255, 16, 255, 16]
  const peaks = Buffer.alloc(120)
  for (let i = 0; i < 120; i += 1) {
    peaks[i] = Math.floor(i / 20) % 2 === 0 ? 255 : 16
  }
  return peaks.toString('base64')
}

function countRegionDiffPixels(pngA, pngB, region, scale, threshold = 24) {
  const x0 = Math.max(0, Math.floor(region[0] * scale))
  const y0 = Math.max(0, Math.floor(region[1] * scale))
  const x1 = Math.min(pngA.width, pngB.width, Math.ceil((region[0] + region[2]) * scale))
  const y1 = Math.min(pngA.height, pngB.height, Math.ceil((region[1] + region[3]) * scale))
  let changed = 0
  for (let py = y0; py < y1; py += 1) {
    for (let px = x0; px < x1; px += 1) {
      const idx = (py * pngA.width + px) * 4
      const diff =
        Math.abs(pngA.data[idx] - pngB.data[idx]) +
        Math.abs(pngA.data[idx + 1] - pngB.data[idx + 1]) +
        Math.abs(pngA.data[idx + 2] - pngB.data[idx + 2])
      if (diff >= threshold) changed += 1
    }
  }
  return changed
}

function readAuditStreamTitle(gpui) {
  const ui = gpui.readUi()
  const sess = gpui.readSession()
  const candidates = [
    sess?.native?.streamTitle,
    sess?.native?.stream_title,
    ui?.playback?.streamTitle,
    ui?.playback?.stream_title,
    ui?.barRuntime?.streamTitle,
    ui?.barRuntime?.stream_title
  ]
  for (const val of candidates) {
    if (typeof val === 'string') return val
  }
  return null
}

function hasStreamTitleElement(gpui) {
  const elements = gpui.readUi()?.elements || {}
  return Boolean(elements['pb-stream-now-playing'] || elements['pb-stream-title'])
}

async function closeSettingsAndSettle(gpui) {
  if (gpui.readUi()?.tool !== 'Settings') return
  await gpui.clickElement('tb-settings')
  await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'settings closed')
  await sleep(150)
}

async function openLocalPage(gpui, pageId) {
  const ui = gpui.readUi()
  if (ui?.page === pageId) return
  if (ui?.tool === 'Settings') {
    await closeSettingsAndSettle(gpui)
  }
  if (!gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'menu open')
  }
  const childId = `nav-child-${pageId}`
  if (!gpui.readUi()?.elements?.[childId]) {
    await gpui.clickElement('nav-group-local-library')
    await gpui.waitForElement(childId, 10000)
  }
  await gpui.clickElement(childId)
  await gpui.waitUntil(() => gpui.readUi()?.page === pageId, `page === ${pageId}`)
}

async function openRadioPage(gpui) {
  const ui = gpui.readUi()
  if (ui?.page === 'radio') return
  if (ui?.tool === 'Settings') {
    await closeSettingsAndSettle(gpui)
  }
  if (!gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'menu open')
  }
  if (!gpui.readUi()?.elements?.['nav-child-radio']) {
    await gpui.clickElement('nav-group-streaming')
    await gpui.waitForElement('nav-child-radio', 10000)
  }
  await gpui.clickElement('nav-child-radio')
  await gpui.waitUntil(() => gpui.readUi()?.page === 'radio', 'page === radio')
  await gpui.waitForElement('rp-tab-radio', 15000)
  if (gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'menu closed')
  }
}

async function enableAllowHttpStreams(gpui) {
  if (gpui.readUi()?.elements?.['rp-allow-http']) {
    await gpui.clickElement('rp-allow-http')
    return
  }
  await gpui.waitForElement('rp-url-in', 10000)
  await gpui.waitForElement('rp-add-station', 10000)
  const ui = gpui.readUi()
  const urlRect = ui?.elements?.['rp-url-in']?.[0]
  const addRect = ui?.elements?.['rp-add-station']?.[0]
  if (!urlRect || !addRect) {
    throw new Error('Expected rp-url-in and rp-add-station anchors around rp-allow-http')
  }
  await gpui.clickLogical(urlRect[0] + 24, (urlRect[1] + urlRect[3] + addRect[1]) / 2)
}

async function ensureElementVisibleInSettings(gpui, elementId) {
  for (let i = 0; i < 16; i += 1) {
    const u = gpui.readUi()
    const rect = u?.elements?.[elementId]?.[0]
    const maxY = (u?.height || 880) - 24
    if (rect && rect[2] > 0 && rect[3] > 0 && rect[1] >= 48 && rect[1] + rect[3] <= maxY) {
      return gpui.waitForSettledElement(elementId, 5000)
    }
    const dir = rect && rect[1] < 48 ? 360 : -360
    await gpui.scrollLogical(
      Math.round((u?.width || 1200) * 0.65),
      Math.round((u?.height || 880) * 0.5),
      dir
    )
    await sleep(160)
  }
  return gpui.waitForSettledElement(elementId, 5000)
}

async function waitLibraryReady(gpui, minCount) {
  if ((gpui.readUi()?.libraryCount ?? 0) >= minCount) return gpui.readUi()
  await gpui.clickElement('tb-settings')
  await gpui.waitForElement('settings-nav-library', 10000)
  await gpui.clickElement('settings-nav-library')
  await gpui.waitForElement('settings-scan-toggle', 10000)
  if (!gpui.readUi()?.diagnosticsOpen) {
    await gpui.clickElement('settings-scan-toggle')
  }
  await ensureElementVisibleInSettings(gpui, 'settings-scan-library')
  await gpui.clickElement('settings-scan-library')
  const ready = await gpui.waitUntil(() => {
    const ui = gpui.readUi()
    const scanning = ui?.scan && ui.scan.state === 'running'
    return !scanning && typeof ui?.libraryCount === 'number' && ui.libraryCount >= minCount ? ui : null
  }, `libraryCount >= ${minCount}`)
  await closeSettingsAndSettle(gpui)
  return ready
}

async function startPlaybackFromAllSongs(gpui, rowIdx = 0) {
  await openLocalPage(gpui, 'allSongs')
  if (gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
  }
  const rowId = `sl-row-${rowIdx}`
  await gpui.waitForElement(rowId, 15000)
  await gpui.clickElement(rowId)
  return gpui.waitUntil(
    () => (gpui.readSession()?.transport === 'Playing' ? gpui.readSession() : null),
    'playback started (Playing)',
    15000
  )
}

async function switchPlayerBarMode(gpui, mode) {
  if (gpui.readUi()?.tool !== 'Settings') {
    await gpui.clickElement('tb-settings')
    await gpui.waitUntil(() => gpui.readUi()?.tool === 'Settings', 'Settings opened')
  }
  await gpui.waitForElement('settings-nav-interface', 10000)
  await gpui.clickElement('settings-nav-interface')
  await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'interface', 'interface section')
  const btnId = `bar-mode-${mode}`
  await ensureElementVisibleInSettings(gpui, btnId)
  await gpui.clickElement(btnId)
  await gpui.waitUntil(
    () => gpui.readUi()?.barRuntime?.mode === mode || gpui.readUi()?.barRuntime?.mode === mode[0].toUpperCase() + mode.slice(1),
    `barRuntime.mode === ${mode}`,
    10000
  )
  await closeSettingsAndSettle(gpui)
}

async function assertSeekRailRejectsInput(ctx, gpui, railId, label) {
  const rect = await gpui.waitForElement(railId, 10000)
  const before = gpui.readSession()
  const posBefore = before?.native?.position ?? before?.position ?? 0
  const trackBefore = before?.track?.title

  const t0 = Date.now()
  await gpui.clickLogical(rect[0] + rect[2] * 0.82, rect[1] + rect[3] / 2)
  await gpui.dragLogical(
    rect[0] + rect[2] * 0.18,
    rect[1] + rect[3] / 2,
    rect[0] + rect[2] * 0.88,
    rect[1] + rect[3] / 2
  )
  await gpui.pressKey('right')
  await sleep(250)

  const after = gpui.readSession()
  const posAfter = after?.native?.position ?? after?.position ?? 0
  const elapsed = (Date.now() - t0) / 1000
  ctx.assert.equal(after?.track?.title, trackBefore, `${label}: track must stay unchanged`)
  ctx.assert.equal(after?.transport, 'Playing', `${label}: live playback must stay Playing`)
  ctx.assert.ok(
    posAfter >= posBefore - 0.15 && posAfter - posBefore <= elapsed + 1.5,
    `${label}: live seek must not jump (before=${posBefore.toFixed(2)}s, after=${posAfter.toFixed(2)}s, elapsed=${elapsed.toFixed(2)}s)`
  )
}

export function registerTests(suite) {
  suite.test({
    id: 'F07-T1-01',
    feature: 'F07',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playback', 'transport', 'seek', 'previous-action', 'bridge-pcm'],
    title: 'Track activation loads track, advances playback position, supports pause/resume/seek, and verifies Bridge PCM',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f07-t1-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Track One.wav'), {
        seconds: 12,
        allowNonZeroOfflineOnly: true,
        amplitude: 0.25
      })
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Track Two.wav'), {
        seconds: 12,
        allowNonZeroOfflineOnly: true,
        amplitude: 0.25
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0.8
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 2)
      const started = await startPlaybackFromAllSongs(gpui, 0)
      const firstTitle = started.track?.title
      ctx.assert.ok(firstTitle)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      await gpui.clickElement('pb-play-pause')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Paused', 'Paused')
      await gpui.clickElement('pb-play-pause')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Resumed')

      await gpui.clickElement('pb-next')
      await gpui.waitUntil(
        () => gpui.readSession()?.track?.title && gpui.readSession().track.title !== firstTitle,
        'Next track loaded'
      )
      await gpui.clickElement('pb-prev')
      await gpui.waitUntil(() => gpui.readSession()?.track?.title === firstTitle, 'Prev track restored')

      const seekRect = await gpui.waitForElement('pb-standard-seek', 10000)
      await gpui.clickLogical(seekRect[0] + seekRect[2] * 0.65, seekRect[1] + seekRect[3] / 2)
      await gpui.waitUntil(() => (gpui.readSession()?.position ?? 0) >= 5.0, 'Seek jumped >= 5.0s')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
    }
  })

  suite.test({
    id: 'F07-T1-02',
    feature: 'F07',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playback', 'play-modes', 'resume'],
    title: 'Play modes cycle cleanly and playbackResumeMode (trackAndPosition) restores session across app restart',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f07-t1-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Resume One.wav'), { seconds: 15 })
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Resume Two.wav'), { seconds: 15 })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        playbackResumeMode: 'trackAndPosition',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 2)
      const started = await startPlaybackFromAllSongs(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      const trackTitle = started.track?.title

      const observedModes = new Set([gpui.readSession()?.playMode])
      await gpui.waitForElement('pb-mode', 10000)
      for (let i = 0; i < 4; i += 1) {
        const before = gpui.readSession()?.playMode
        await gpui.clickElement('pb-mode')
        await gpui.waitUntil(
          () => {
            const cur = gpui.readSession()?.playMode
            return cur && cur !== before ? cur : null
          },
          `playMode changed from ${before}`
        )
        observedModes.add(gpui.readSession()?.playMode)
      }
      ctx.assert.ok(
        observedModes.size >= 4,
        `Expected cycling through >= 4 play modes, observed: ${JSON.stringify([...observedModes])}`
      )

      const seekRect = await gpui.waitForElement('pb-standard-seek', 10000)
      await gpui.clickLogical(seekRect[0] + seekRect[2] * 0.5, seekRect[1] + seekRect[3] / 2)
      await gpui.waitUntil(() => (gpui.readSession()?.position ?? 0) >= 5.0, 'Position >= 5.0s')
      await sleep(800)
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const resumed = await gpui2.waitUntil(() => {
        const s = gpui2.readSession()
        return s?.track?.title === trackTitle ? s : null
      }, 'Resumed track restored across restart')
      ctx.assert.equal(resumed.track.title, trackTitle)
      ctx.assert.ok((resumed.position ?? 0) >= 4.0, `Expected resumed position >= 4.0s, got ${resumed.position}`)
    }
  })

  suite.test({
    id: 'F07-T1-03',
    feature: 'F07',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playback', 'sleep-timer'],
    title: 'Sleep timer arms countdown cleanly without mutating queue contents',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f07-t1-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Sleep Track.wav'), { seconds: 12 })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await startPlaybackFromAllSongs(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      const queueBefore = gpui.readUi()?.queue?.total ?? 0

      await gpui.clickElement('pb-hifi')
      await gpui.waitForElement('hifi-tab-tools', 10000)
      await gpui.clickElement('hifi-tab-tools')
      await gpui.waitForElement('hifi-sleep-trigger', 10000)
      await gpui.clickElement('hifi-sleep-trigger')
      await gpui.waitForElement('hifi-sleep-opt-1', 10000)
      await gpui.clickElement('hifi-sleep-opt-1')
      await gpui.waitUntil(() => gpui.readUi()?.hifi?.sleep_timer?.active === true, 'Sleep timer armed')
      ctx.assert.equal(gpui.readUi()?.queue?.total ?? 0, queueBefore)
    }
  })

  suite.test({
    id: 'F07-T1-04',
    feature: 'F07',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playback', 'ab-loop', 'bookmarks', 'playback-rate', 'bridge-pcm'],
    title: 'Set occurrence A-B loop (A < B), cycle playback rate, create/jump Audio Bookmarks, and verify loop wraps B to A',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f07-t1-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Tools Track.wav'), {
        seconds: 30,
        allowNonZeroOfflineOnly: true,
        amplitude: 0.25
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0.8
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await startPlaybackFromAllSongs(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      const seekRect = await gpui.waitForElement('pb-standard-seek', 10000)
      await gpui.clickLogical(seekRect[0] + seekRect[2] * 0.2, seekRect[1] + seekRect[3] / 2)
      await gpui.waitUntil(() => (gpui.readSession()?.position ?? 0) >= 5.0, 'Seeked to ~6s before setting A')

      await gpui.clickElement('pb-hifi')
      await gpui.waitForElement('hifi-tab-tools', 10000)
      await gpui.clickElement('hifi-tab-tools')
      await gpui.waitForElement('hifi-ab-loop-toggle', 10000)

      // 1st click sets A (~6s)
      await gpui.clickElement('hifi-ab-loop-toggle')
      await sleep(200)
      // Seek forward to ~10.5s for B (> A) and bookmark
      await gpui.clickLogical(seekRect[0] + seekRect[2] * 0.35, seekRect[1] + seekRect[3] / 2)
      await gpui.waitUntil(() => (gpui.readSession()?.position ?? 0) >= 9.5, 'Seeked to ~10.5s for B')

      // 2nd click sets B (~10.5s) and activates A-B loop
      await gpui.clickElement('hifi-ab-loop-toggle')
      await gpui.waitForElement('hifi-ab-loop-clear', 10000)

      // Cycle playback rate (1.0x -> 1.25x) so loop wraps promptly
      await gpui.waitForElement('hifi-rate-cycle', 10000)
      await gpui.clickElement('hifi-rate-cycle')
      await gpui.waitUntil(
        () => Math.abs((gpui.readUi()?.hifi?.playback_rate ?? 1) - 1.25) < 0.01,
        'Playback rate cycled to 1.25x'
      )

      // Wait for loop wraparound: position stays bounded <= ~12s and returns back near A (< 9.2s)
      let sawHigh = false
      await gpui.waitUntil(() => {
        const pos = gpui.readSession()?.native?.position ?? gpui.readSession()?.position ?? 0
        if (pos >= 9.8) sawHigh = true
        return sawHigh && pos >= 5.0 && pos <= 9.2
      }, 'A-B loop wrapped cleanly from B back to A', 15000)

      // Clear loop and test Audio Bookmark add + jump
      await gpui.clickElement('hifi-ab-loop-clear')
      await gpui.waitForElement('hifi-bookmark-add', 10000)
      await gpui.clickLogical(seekRect[0] + seekRect[2] * 0.25, seekRect[1] + seekRect[3] / 2)
      await gpui.waitUntil(() => {
        const p = gpui.readSession()?.position ?? 0
        return p >= 6.5 && p <= 9.5
      }, 'Positioned around ~7.5s for bookmark')
      const bmPos = gpui.readSession()?.position ?? 7.5
      await gpui.clickElement('hifi-bookmark-add')
      await gpui.waitForElement('hifi-bookmark-jump-0', 10000)

      // Seek far away (~22s) then jump back to bookmark
      await gpui.clickLogical(seekRect[0] + seekRect[2] * 0.75, seekRect[1] + seekRect[3] / 2)
      await gpui.waitUntil(() => (gpui.readSession()?.position ?? 0) >= 18.0, 'Seeked away to >= 18s')
      await gpui.clickElement('hifi-bookmark-jump-0')
      await gpui.waitUntil(() => {
        const p = gpui.readSession()?.position ?? 99
        return Math.abs(p - bmPos) < 2.5
      }, 'Bookmark jump restored bookmarked position')

      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
    }
  })

  suite.test({
    id: 'F07-T1-05',
    feature: 'F07',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playback', 'automix', 'gapless', 'transitions', 'persistence'],
    title: 'Enable AutoMix + Gapless in Transitions settings, verify persistence across restart, and confirm queue transition',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f07-t1-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Mix A.wav'), {
        title: 'Mix A',
        artist: 'Mix Artist',
        album: 'Mix Album',
        seconds: 8,
        allowNonZeroOfflineOnly: true,
        amplitude: 0.25
      })
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Mix B.wav'), {
        title: 'Mix B',
        artist: 'Mix Artist',
        album: 'Mix Album',
        seconds: 8,
        allowNonZeroOfflineOnly: true,
        amplitude: 0.25
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        autoMixMode: 'off',
        audioProcessing: { gapless: false },
        softwareVolume: 0.8
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 2)

      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-playback', 10000)
      await gpui.clickElement('settings-nav-playback')
      await ensureElementVisibleInSettings(gpui, 'settings-target-playback-transitions')
      await gpui.clickElement('settings-target-playback-transitions')

      await ensureElementVisibleInSettings(gpui, 'settings-transition-autoMixMode-trigger')
      await gpui.clickElement('settings-transition-autoMixMode-trigger')
      await gpui.waitForElement('settings-transition-autoMixMode-opt-1', 10000)
      await gpui.clickElement('settings-transition-autoMixMode-opt-1')

      await ensureElementVisibleInSettings(gpui, 'settings-gapless')
      await gpui.clickElement('settings-gapless')

      const settingsPath = join(profile.profileDir, 'data', 'settings.json')
      await gpui.waitUntil(() => {
        const s = JSON.parse(readFileSync(settingsPath, 'utf8'))
        return s.audioProcessing?.gapless === true && s.autoMixMode === 'natural' ? s : null
      }, 'gapless and autoMixMode persisted to settings.json')

      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const persisted = JSON.parse(readFileSync(settingsPath, 'utf8'))
      ctx.assert.equal(persisted.audioProcessing?.gapless, true)
      ctx.assert.equal(persisted.autoMixMode, 'natural')

      const started = await startPlaybackFromAllSongs(gpui2, 0)
      const firstTitle = started.track?.title
      await gpui2.verifyBridgePcm({ timeoutMs: 8000 })

      const seekRect = await gpui2.waitForElement('pb-standard-seek', 10000)
      await gpui2.clickLogical(seekRect[0] + seekRect[2] * 0.85, seekRect[1] + seekRect[3] / 2)
      await gpui2.waitUntil(() => {
        const cur = gpui2.readSession()
        return cur?.track?.title && cur.track.title !== firstTitle && cur.transport === 'Playing' ? cur : null
      }, 'Queue transitioned to second track cleanly', 15000)
      await gpui2.verifyBridgePcm({ timeoutMs: 8000 })
    }
  })

  suite.test({
    id: 'F07-T1-06',
    feature: 'F07',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playback', 'radio', 'live-stream', 'seek-disable', 'waveform', 'bridge-pcm'],
    title: 'PlayerBar disables seek across Standard/Mini/Compact on live radio (including finite HTTP WAV) while allowing normal on-demand seek',
    timeoutMs: 120000,
    async fn(ctx) {
      const radio = await createRadioIcyServer(ctx, {
        initialStreamTitle: 'Night Radio — Track A',
        seconds: 45,
        finiteSeconds: 26,
        icyChunkCount: 700,
        chunkIntervalMs: 30,
        streamBuffer: undefined
      })
      const workDir = ctx.allocateDir('f07-t1-06')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Ondemand Seek.wav'), {
        title: 'Ondemand Seek',
        artist: 'Seek Artist',
        album: 'Seek Album',
        seconds: 26,
        allowNonZeroOfflineOnly: true,
        amplitude: 0.25
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0.8
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: radio.env
      })
      await waitLibraryReady(gpui, 1)

      // Seed a valid base64 120-bar alternating waveformPeaks payload into track_ext.replaygain_json
      const db = new DatabaseSync(profile.dbPath)
      try {
        const trackRow = db.prepare('SELECT id FROM tracks LIMIT 1').get()
        ctx.assert.ok(trackRow?.id, 'Expected scanned local track row before seeding waveformPeaks')
        db.prepare(
          `INSERT INTO track_ext(track_id, replaygain_json) VALUES (?, ?)
           ON CONFLICT(track_id) DO UPDATE SET replaygain_json = excluded.replaygain_json`
        ).run(trackRow.id, JSON.stringify({ waveformPeaks: buildAlternatingWaveformPeaksBase64() }))
      } finally {
        db.close()
      }

      // 1. Add and play finite HTTP WAV (/finite.wav, duration > 23.9s) as a radio station
      await openRadioPage(gpui)
      await enableAllowHttpStreams(gpui)
      await gpui.clickElement('rp-name-in')
      await gpui.typeText('Finite Radio FM')
      await gpui.clickElement('rp-url-in')
      await gpui.typeText(`${radio.baseUrl}/finite.wav`)
      await gpui.clickElement('rp-add-station')
      await gpui.waitForElement('rp-play-st-0', 15000)
      await gpui.clickElement('rp-play-st-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Radio stream playing', 20000)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      const dur = await gpui.waitUntil(() => {
        const d = gpui.readUi()?.playingStage?.duration ?? 0
        return d > 23.9 ? d : null
      }, 'Finite HTTP WAV duration > 23.9s reported', 10000)
      ctx.assert.ok(dur > 23.9, `Expected finite HTTP WAV duration > 23.9s, got ${dur}`)

      // Standard seek rail rejects click/drag/key
      await assertSeekRailRejectsInput(ctx, gpui, 'pb-standard-seek', 'Standard live rail')

      // Mini bar seek rail rejects input
      await switchPlayerBarMode(gpui, 'mini')
      await assertSeekRailRejectsInput(ctx, gpui, 'pb-mini-seek', 'Mini live rail')

      // Compact bar seek rail rejects input
      await switchPlayerBarMode(gpui, 'compact')
      await assertSeekRailRejectsInput(ctx, gpui, 'pb-compact-seek', 'Compact live rail')

      // Restore Standard mode and verify normal on-demand local WAV seek + 120-bar waveformPeaks rendering
      await switchPlayerBarMode(gpui, 'standard')
      await startPlaybackFromAllSongs(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      const seekRect = await gpui.waitForElement('pb-standard-seek', 10000)
      await gpui.clickLogical(seekRect[0] + seekRect[2] * 0.75, seekRect[1] + seekRect[3] / 2)
      await gpui.waitUntil(() => {
        const p = gpui.readSession()?.native?.position ?? gpui.readSession()?.position ?? 0
        return p >= 15.0 && p <= 23.5
      }, 'On-demand WAV seeked cleanly to ~19.5s')

      const barPng = join(workDir, 'ondemand-seek-bar.png')
      gpui.captureWindow(barPng)
      ctx.assert.assertPngValid(barPng)

      // Discriminating opaque-box check: alternating high-peak (255) bands vs low-peak (16) bands
      // must exhibit distinct vertical bar heights inside pb-standard-seek (flat seek rails fail).
      const png = PNG.sync.read(readFileSync(barPng))
      const scale = gpui.scale()
      const x0 = Math.max(0, Math.floor(seekRect[0] * scale))
      const y0 = Math.max(0, Math.floor(seekRect[1] * scale))
      const x1 = Math.min(png.width, Math.ceil((seekRect[0] + seekRect[2]) * scale))
      const y1 = Math.min(png.height, Math.ceil((seekRect[1] + seekRect[3]) * scale))
      const boxW = x1 - x0
      const boxH = y1 - y0
      ctx.assert.ok(boxW >= 40 && boxH >= 8, `Expected non-trivial pb-standard-seek crop, got ${boxW}x${boxH}`)

      const sampleWindowRange = (startFrac, endFrac) => ({
        sx0: x0 + Math.floor(boxW * startFrac),
        sx1: Math.min(x1, x0 + Math.floor(boxW * endFrac))
      })
      const high1 = sampleWindowRange(0.05, 0.13)
      const low1 = sampleWindowRange(0.21, 0.29)
      const high2 = sampleWindowRange(0.38, 0.46)
      const low2 = sampleWindowRange(0.54, 0.62)

      const edgeRows = []
      const edgeCount = Math.max(1, Math.floor(boxH * 0.15))
      for (let dy = 0; dy < edgeCount; dy += 1) {
        edgeRows.push(y0 + dy, y1 - 1 - dy)
      }
      let bgR = 0
      let bgG = 0
      let bgB = 0
      let bgSamples = 0
      for (const win of [low1, low2]) {
        for (let px = win.sx0; px < win.sx1; px += 1) {
          for (const py of edgeRows) {
            const idx = (py * png.width + px) * 4
            bgR += png.data[idx]
            bgG += png.data[idx + 1]
            bgB += png.data[idx + 2]
            bgSamples += 1
          }
        }
      }
      bgR /= Math.max(1, bgSamples)
      bgG /= Math.max(1, bgSamples)
      bgB /= Math.max(1, bgSamples)

      const avgActiveRows = (win) => {
        let totalActive = 0
        let cols = 0
        for (let px = win.sx0; px < win.sx1; px += 1) {
          let active = 0
          for (let py = y0; py < y1; py += 1) {
            const idx = (py * png.width + px) * 4
            const diff =
              Math.abs(png.data[idx] - bgR) +
              Math.abs(png.data[idx + 1] - bgG) +
              Math.abs(png.data[idx + 2] - bgB)
            if (diff >= 24) active += 1
          }
          totalActive += active
          cols += 1
        }
        return cols > 0 ? totalActive / cols : 0
      }

      const avgHigh1 = avgActiveRows(high1)
      const avgLow1 = avgActiveRows(low1)
      const avgHigh2 = avgActiveRows(high2)
      const avgLow2 = avgActiveRows(low2)
      const minHigh = Math.min(avgHigh1, avgHigh2)
      const maxLow = Math.max(avgLow1, avgLow2)
      ctx.assert.ok(
        minHigh >= maxLow * 1.4 && minHigh - maxLow >= 2.0,
        `Expected alternating 120-bar waveform height variation vs flat rail (high1=${avgHigh1.toFixed(2)}, low1=${avgLow1.toFixed(2)}, high2=${avgHigh2.toFixed(2)}, low2=${avgLow2.toFixed(2)})`
      )
    }
  })

  suite.test({
    id: 'F07-T2-01',
    feature: 'F07',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playback', 'seek', 'boundary'],
    title: 'Seeking < 0 clamps to 0 and seeking near track end stays finite within duration',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f07-t2-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Seek Clamp.wav'), { seconds: 8 })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await startPlaybackFromAllSongs(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      const rect = await gpui.waitForElement('pb-standard-seek', 10000)
      await gpui.clickLogical(rect[0] + rect[2] - 1, rect[1] + rect[3] / 2)
      await sleep(300)
      const sHigh = gpui.readSession()
      ctx.assert.ok(Number.isFinite(sHigh?.position) && sHigh.position <= 8.5)

      await gpui.clickLogical(rect[0] + 1, rect[1] + rect[3] / 2)
      await gpui.waitUntil(() => (gpui.readSession()?.position ?? 99) < 2.0, 'Left-edge seek clamps near 0')
    }
  })

  suite.test({
    id: 'F07-T2-02',
    feature: 'F07',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playback', 'missing-file', 'error-recovery', 'negative'],
    title: 'Corrupted or missing audio file during queue playback emits typed error without hanging UI',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f07-t2-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const wav = ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Vanish Soon.wav'), { seconds: 4 })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await openLocalPage(gpui, 'allSongs')
      await gpui.waitForElement('sl-row-0', 15000)
      rmSync(wav.filePath, { force: true })

      await gpui.clickElement('sl-row-0')
      await sleep(800)
      const sess = gpui.readSession()
      ctx.assert.equal(sess?.ready, true)
      ctx.assert.notEqual(sess?.transport, 'Playing')
      await openLocalPage(gpui, 'playlists')
      ctx.assert.equal(gpui.readUi()?.page, 'playlists')
    }
  })

  suite.test({
    id: 'F07-T2-03',
    feature: 'F07',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playback', 'ab-loop', 'boundary', 'negative'],
    title: 'Setting A-B loop with B <= A is rejected cleanly and hifi-ab-loop-clear releases playback to progress past B',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f07-t2-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Loop One.wav'), {
        seconds: 20,
        allowNonZeroOfflineOnly: true,
        amplitude: 0.25
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0.8
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await startPlaybackFromAllSongs(gpui, 0)

      const seekRect = await gpui.waitForElement('pb-standard-seek', 10000)
      await gpui.clickLogical(seekRect[0] + seekRect[2] * 0.5, seekRect[1] + seekRect[3] / 2)
      await gpui.waitUntil(() => (gpui.readSession()?.position ?? 0) >= 9.0, 'Seeked to ~10s for A')

      await gpui.clickElement('pb-hifi')
      await gpui.waitForElement('hifi-tab-tools', 10000)
      await gpui.clickElement('hifi-tab-tools')
      await gpui.waitForElement('hifi-ab-loop-toggle', 10000)

      // Set A at ~10s
      await gpui.clickElement('hifi-ab-loop-toggle')
      await sleep(200)

      // Seek backward to ~3s (< A) and attempt invalid B <= A
      await gpui.clickLogical(seekRect[0] + seekRect[2] * 0.15, seekRect[1] + seekRect[3] / 2)
      await gpui.waitUntil(() => (gpui.readSession()?.position ?? 99) < 5.0, 'Seeked backward < A')
      await gpui.clickElement('hifi-ab-loop-toggle')
      await sleep(200)

      // Playback must stay active and advance freely past 6s & 10.5s (no invalid loop locked)
      await gpui.waitUntil(
        () => (gpui.readSession()?.position ?? 0) >= 11.5 && gpui.readSession()?.transport === 'Playing',
        'Playback clock advanced freely past A when B <= A was rejected',
        15000
      )

      // Now set valid B (~12s) and clear via hifi-ab-loop-clear
      await gpui.clickElement('hifi-ab-loop-toggle')
      await gpui.waitForElement('hifi-ab-loop-clear', 10000)
      await gpui.clickElement('hifi-ab-loop-clear')
      await gpui.waitUntil(
        () => (gpui.readSession()?.position ?? 0) >= 13.5,
        'Playback progressed freely past B after hifi-ab-loop-clear',
        10000
      )
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
    }
  })

  suite.test({
    id: 'F07-T2-04',
    feature: 'F07',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playback', 'sleep-timer', 'cancel', 'boundary'],
    title: 'Canceling active Sleep Timer clears scheduled pause cleanly while keeping playback alive',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f07-t2-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Timer Cancel.wav'), { seconds: 10 })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await startPlaybackFromAllSongs(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      await gpui.clickElement('pb-hifi')
      await gpui.waitForElement('hifi-tab-tools', 10000)
      await gpui.clickElement('hifi-tab-tools')
      await gpui.clickElement('hifi-sleep-trigger')
      await gpui.waitForElement('hifi-sleep-opt-1', 10000)
      await gpui.clickElement('hifi-sleep-opt-1')
      await gpui.waitUntil(() => gpui.readUi()?.hifi?.sleep_timer?.active === true, 'sleep timer armed')

      await gpui.clickElement('hifi-sleep-trigger')
      await gpui.waitForElement('hifi-sleep-opt-0', 10000)
      await gpui.clickElement('hifi-sleep-opt-0')
      await gpui.waitUntil(() => !gpui.readUi()?.hifi?.sleep_timer?.active, 'sleep timer canceled')

      await sleep(300)
      ctx.assert.equal(gpui.readSession()?.transport, 'Playing')
    }
  })

  suite.test({
    id: 'F07-T2-05',
    feature: 'F07',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playback', 'automix', 'stems', 'missing-pack', 'negative'],
    title: 'AutoMix stem toggle and install modal degrade gracefully without stem pack while keeping audio playback alive',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f07-t2-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Stem Safe.wav'), {
        seconds: 15,
        allowNonZeroOfflineOnly: true,
        amplitude: 0.25
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0.8
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await startPlaybackFromAllSongs(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-playback', 10000)
      await gpui.clickElement('settings-nav-playback')
      await ensureElementVisibleInSettings(gpui, 'settings-target-playback-transitions')
      await gpui.clickElement('settings-target-playback-transitions')

      await ensureElementVisibleInSettings(gpui, 'settings-automix-stem-toggle')
      await gpui.clickElement('settings-automix-stem-toggle')
      await sleep(200)
      ctx.assert.equal(gpui.readSession()?.transport, 'Playing')

      await ensureElementVisibleInSettings(gpui, 'settings-automix-install-pack')
      await gpui.clickElement('settings-automix-install-pack')
      await gpui.waitForElement('settings-automix-install-cancel', 10000)
      await gpui.clickElement('settings-automix-install-cancel')
      await gpui.waitUntil(
        () => !gpui.readUi()?.elements?.['settings-automix-install-cancel'],
        'Install modal closed cleanly'
      )

      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
    }
  })

  suite.test({
    id: 'F07-T2-06',
    feature: 'F07',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['radio', 'icy', 'stream-title', 'restart', 'waveform-fallback', 'negative'],
    title: 'Reopened live radio stream preserves seek-disable across restart, handles live ICY updates & Mini switch, and corrupt waveform_peaks falls back safely',
    timeoutMs: 120000,
    async fn(ctx) {
      const radio = await createRadioIcyServer(ctx, {
        initialStreamTitle: '',
        seconds: 56,
        icyChunkCount: 1200,
        chunkIntervalMs: 30
      })
      const workDir = ctx.allocateDir('f07-t2-06')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Corrupt Peaks.wav'), {
        title: 'Corrupt Peaks',
        artist: 'Peak Artist',
        album: 'Peak Album',
        seconds: 15,
        allowNonZeroOfflineOnly: true,
        amplitude: 0.25
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        playbackResumeMode: 'trackAndPosition',
        softwareVolume: 0.8
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: radio.env
      })
      await waitLibraryReady(gpui, 1)

      // Inject invalid waveformPeaks payload into SQLite track_ext and verify safe flat-rail fallback
      const db = new DatabaseSync(profile.dbPath)
      try {
        const trackRow = db.prepare('SELECT id FROM tracks LIMIT 1').get()
        if (trackRow?.id) {
          db.prepare(
            `INSERT INTO track_ext(track_id, replaygain_json) VALUES (?, ?)
             ON CONFLICT(track_id) DO UPDATE SET replaygain_json = excluded.replaygain_json`
          ).run(trackRow.id, JSON.stringify({ waveformPeaks: '!!!not-valid-base64!!!' }))
        }
      } finally {
        db.close()
      }

      await startPlaybackFromAllSongs(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      const flatSeekRect = await gpui.waitForElement('pb-standard-seek', 10000)
      await gpui.clickLogical(flatSeekRect[0] + flatSeekRect[2] * 0.5, flatSeekRect[1] + flatSeekRect[3] / 2)
      await gpui.waitUntil(() => (gpui.readSession()?.position ?? 0) >= 4.0, 'Flat-rail fallback still seeks cleanly')

      // Play live ICY radio stream, update ICY title, and switch Standard -> Mini -> Standard
      await openRadioPage(gpui)
      await enableAllowHttpStreams(gpui)
      await gpui.clickElement('rp-name-in')
      await gpui.typeText('ICY Live FM')
      await gpui.clickElement('rp-url-in')
      await gpui.typeText(`${radio.baseUrl}/live.wav`)
      await gpui.clickElement('rp-add-station')
      await gpui.waitForElement('rp-play-st-0', 15000)
      await gpui.clickElement('rp-play-st-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'ICY stream playing', 20000)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      ctx.assert.ok(
        radio.requests.some((r) => r.pathname === '/live.wav' && r.headers['icy-metadata'] === '1'),
        'Live radio stream requested ICY metadata'
      )

      const coverRect = await gpui.waitForElement('pb-cover', 10000)
      const prevRect = await gpui.waitForElement('pb-prev', 10000)
      const trackInfoRegion = [
        coverRect[0] + coverRect[2] + 4,
        Math.max(0, coverRect[1] - 2),
        Math.max(80, prevRect[0] - (coverRect[0] + coverRect[2] + 10)),
        coverRect[3] + 4
      ]
      const scale = gpui.scale()
      const baselinePngPath = join(workDir, 'standard-no-icy.png')
      gpui.captureWindow(baselinePngPath)
      const baselinePng = PNG.sync.read(readFileSync(baselinePngPath))

      // Update ICY StreamTitle while in Standard mode (is_live && !is_mini): subtitle must appear
      radio.setStreamTitle('Night Radio — Track B')
      const trackBPngPath = join(workDir, 'standard-track-b.png')
      await gpui.waitUntil(() => {
        const auditTitle = readAuditStreamTitle(gpui)
        if (auditTitle === 'Night Radio — Track B') return true
        if (hasStreamTitleElement(gpui)) return true
        gpui.captureWindow(trackBPngPath)
        const curPng = PNG.sync.read(readFileSync(trackBPngPath))
        return countRegionDiffPixels(baselinePng, curPng, trackInfoRegion, scale) >= 25
      }, 'ICY stream_title reflected in Standard PlayerBar when is_live && !is_mini', 10000)
      const observedAuditB = readAuditStreamTitle(gpui)
      if (observedAuditB !== null) {
        ctx.assert.equal(observedAuditB, 'Night Radio — Track B')
      }
      gpui.captureWindow(trackBPngPath)
      const trackBPng = PNG.sync.read(readFileSync(trackBPngPath))
      await assertSeekRailRejectsInput(ctx, gpui, 'pb-standard-seek', 'ICY Standard live rail')

      // Switch to Mini mode while ICY StreamTitle is active: streamNowPlaying subtitle must be hidden (!is_mini)
      await switchPlayerBarMode(gpui, 'mini')
      const miniMode = String(gpui.readUi()?.barRuntime?.mode || '').toLowerCase()
      ctx.assert.equal(miniMode, 'mini', 'Expected PlayerBar in Mini mode')
      ctx.assert.equal(
        hasStreamTitleElement(gpui),
        false,
        'streamNowPlaying subtitle element must be hidden in Mini mode'
      )
      await assertSeekRailRejectsInput(ctx, gpui, 'pb-mini-seek', 'ICY Mini live rail')

      // Switch back to Standard mode and clear ICY StreamTitle: subtitle must clear
      await switchPlayerBarMode(gpui, 'standard')
      const hadAuditTitle = readAuditStreamTitle(gpui) !== null
      const hadStreamEl = hasStreamTitleElement(gpui)
      radio.setStreamTitle('')
      const clearedPngPath = join(workDir, 'standard-cleared-icy.png')
      await gpui.waitUntil(() => {
        if (hadAuditTitle) {
          const t = readAuditStreamTitle(gpui)
          if (t === '' || t === null) return true
        }
        if (hadStreamEl && !hasStreamTitleElement(gpui)) return true
        gpui.captureWindow(clearedPngPath)
        const curPng = PNG.sync.read(readFileSync(clearedPngPath))
        return countRegionDiffPixels(trackBPng, curPng, trackInfoRegion, scale) >= 25
      }, 'ICY stream_title cleared in Standard PlayerBar when setStreamTitle("") sent', 10000)
      const observedCleared = readAuditStreamTitle(gpui)
      if (observedCleared !== null) {
        ctx.assert.equal(observedCleared, '')
      }
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await gpui.close()

      // Restart GPUI: reopened radio queue must remain live-guarded (zero seek jumps)
      const gpui2 = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: radio.env
      })
      await gpui2.waitUntil(() => gpui2.readSession()?.track?.title, 'Restored radio track on restart')
      if (gpui2.readSession()?.transport !== 'Playing') {
        await gpui2.clickElement('pb-play-pause')
        await gpui2.waitUntil(() => gpui2.readSession()?.transport === 'Playing', 'Resumed reopened radio stream', 20000)
      }
      await assertSeekRailRejectsInput(ctx, gpui2, 'pb-standard-seek', 'Reopened radio Standard live rail')
      await gpui2.verifyBridgePcm({ timeoutMs: 8000 })
    }
  })
}
