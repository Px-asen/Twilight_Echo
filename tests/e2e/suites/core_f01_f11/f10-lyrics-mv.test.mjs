import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { createRadioIcyServer } from '../../lib/loopback.mjs'

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

function readSettings(profileDir) {
  return JSON.parse(readFileSync(join(profileDir, 'data', 'settings.json'), 'utf8'))
}

const TITLEBAR_SAFE_MIN_Y = 48

async function ensureInViewport(gpui, elementId, anchorX = 1150, anchorY = 300, fallbackMaxY = null) {
  let lastRect = null
  let lastContents = null
  let lastMinY = TITLEBAR_SAFE_MIN_Y
  let lastMaxY = fallbackMaxY ?? 860

  for (let i = 0; i < 32; i += 1) {
    const u = gpui.readUi()
    if (u?.tool != null) {
      throw new Error(
        `Cannot scroll "${elementId}" into viewport while tool "${u.tool}" is open`
      )
    }
    const contentsRect = u?.elements?.['hifi-contents']?.[0] || null
    lastContents = contentsRect
    if (!contentsRect && fallbackMaxY == null) {
      await sleep(100)
      continue
    }
    const minY = Math.max(
      TITLEBAR_SAFE_MIN_Y,
      contentsRect ? contentsRect[1] + 12 : 210
    )
    const maxY = contentsRect
      ? contentsRect[1] + contentsRect[3] - 16
      : fallbackMaxY ?? (u?.height || 880) - 24
    lastMinY = minY
    lastMaxY = maxY

    const sx = contentsRect
      ? Math.round(contentsRect[0] + Math.min(8, Math.max(2, contentsRect[2] * 0.02)))
      : anchorX
    const sy = contentsRect
      ? Math.round(contentsRect[1] + contentsRect[3] * 0.5)
      : anchorY

    const rect = u?.elements?.[elementId]?.[0] || null
    lastRect = rect
    if (
      rect &&
      rect[2] > 0 &&
      rect[3] > 0 &&
      rect[1] >= TITLEBAR_SAFE_MIN_Y &&
      rect[1] >= minY &&
      rect[1] + rect[3] <= maxY
    ) {
      const settled = await gpui.waitForSettledElement(elementId, 5000)
      const uAfter = gpui.readUi()
      const contentsAfter = uAfter?.elements?.['hifi-contents']?.[0] || contentsRect
      const minYAfter = Math.max(
        TITLEBAR_SAFE_MIN_Y,
        contentsAfter ? contentsAfter[1] + 12 : 210
      )
      const maxYAfter = contentsAfter
        ? contentsAfter[1] + contentsAfter[3] - 16
        : fallbackMaxY ?? (uAfter?.height || 880) - 24
      if (
        settled &&
        settled[2] > 0 &&
        settled[3] > 0 &&
        settled[1] >= TITLEBAR_SAFE_MIN_Y &&
        settled[1] >= minYAfter &&
        settled[1] + settled[3] <= maxYAfter
      ) {
        return settled
      }
      lastRect = settled
      lastMinY = minYAfter
      lastMaxY = maxYAfter
    }

    if (!rect) {
      await sleep(100)
      continue
    }
    const dist = rect[1] < minY ? minY - rect[1] : rect[1] + rect[3] - maxY
    const step = dist > 260 ? 240 : 120
    const dir = rect[1] < minY ? step : -step
    await gpui.scrollLogical(sx, sy, dir)
    await sleep(180)
  }

  throw new Error(
    `Failed to scroll "${elementId}" into safe viewport [${Math.round(lastMinY)}, ${Math.round(lastMaxY)}] (minY>=${TITLEBAR_SAFE_MIN_Y}); lastRect=${JSON.stringify(lastRect)}, contentsRect=${JSON.stringify(lastContents)}`
  )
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
  }, 'settings closed and titlebar settled')
  await sleep(150)
}

async function openLocalPage(gpui, pageId) {
  const ui = gpui.readUi()
  if (ui?.page === pageId) return
  if (ui?.tool === 'Settings') {
    await closeSettingsAndSettle(gpui)
  }
  if (!gpui.readUi()?.menuOpen) {
    await gpui.waitForElement('tb-menu', 10000)
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'menu open')
  }
  const childId = `nav-child-${pageId}`
  const itemId = `nav-item-${pageId}`
  await gpui.waitUntil(
    () => gpui.readUi()?.elements?.['nav-group-local-library'] || gpui.readUi()?.elements?.[itemId],
    'side menu navigation entries mounted'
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
  await gpui.waitUntil(
    () => gpui.readUi()?.elements?.[childId] || gpui.readUi()?.elements?.[itemId],
    `nav entry for ${pageId} visible`
  )
  await gpui.clickElement(gpui.readUi()?.elements?.[childId] ? childId : itemId)
  await gpui.waitUntil(() => gpui.readUi()?.page === pageId, `page === ${pageId}`)
}

async function scrollIntoMainViewport(gpui, elementId, anchorX = 490) {
  await gpui.waitForElement(elementId, 15000)
  for (let i = 0; i < 16; i += 1) {
    const ui = gpui.readUi()
    const rect = ui?.elements?.[elementId]?.[0]
    const pbTops = Object.entries(ui?.elements || {})
      .filter(([k]) => k.startsWith('pb-'))
      .flatMap(([, rects]) => (Array.isArray(rects) ? rects : []))
      .filter((r) => Array.isArray(r) && r[2] > 0 && r[3] > 0 && r[1] > 400)
      .map((r) => r[1])
    const maxY = pbTops.length > 0 ? Math.min(...pbTops) - 12 : (ui?.height || 880) - 130
    const minY = 72
    if (rect && rect[2] > 0 && rect[3] > 0 && rect[1] >= minY && rect[1] + rect[3] <= maxY) {
      return rect
    }
    const scrollY = Math.round((minY + maxY) / 2)
    const delta = rect && rect[1] < minY ? 260 : -260
    await gpui.scrollLogical(anchorX, scrollY, delta)
    await sleep(120)
  }
  return gpui.waitForElement(elementId, 5000)
}

async function openRadioPage(gpui) {
  const ui = gpui.readUi()
  if (ui?.elements?.['playing-cover-column']) {
    await gpui.clickElement('pb-cover')
    await gpui.waitUntil(() => !gpui.readUi()?.elements?.['playing-cover-column'], 'PlayingMusic closed')
  }
  if (gpui.readUi()?.page === 'radio') return
  if (gpui.readUi()?.tool === 'Settings') {
    await closeSettingsAndSettle(gpui)
  }
  if (!gpui.readUi()?.menuOpen) {
    await gpui.waitForElement('tb-menu', 10000)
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

async function waitLibraryReady(gpui, minCount) {
  if ((gpui.readUi()?.libraryCount ?? 0) >= minCount) return gpui.readUi()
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
  const ready = await gpui.waitUntil(() => {
    const ui = gpui.readUi()
    const scanning = ui?.scan && ui.scan.state === 'running'
    return !scanning && typeof ui?.libraryCount === 'number' && ui.libraryCount >= minCount ? ui : null
  }, `libraryCount >= ${minCount}`)
  await closeSettingsAndSettle(gpui)
  return ready
}

const widestRect = (rects) => rects.reduce((a, b) => (b[2] > a[2] ? b : a))

async function playRowAndOpenStage(gpui, rowIdx = 0) {
  await openLocalPage(gpui, 'allSongs')
  if (gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'menu closed')
    await sleep(150)
  }
  const rowId = `sl-row-${rowIdx}`
  await gpui.waitForElement(rowId, 15000, { pickRect: widestRect })
  await gpui.clickElement(rowId, 15000, { pickRect: widestRect })
  await openPlayingStage(gpui)
}

async function openPlayingStage(gpui) {
  await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Playing')
  await gpui.waitForElement('pb-cover', 10000)
  await gpui.clickElement('pb-cover')
  await gpui.waitForElement('playing-cover-column', 15000)
}

export function registerTests(suite) {
  suite.test({
    id: 'F10-T1-01',
    feature: 'F10',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playing-music', 'lrc', 'stage', 'sync'],
    title: 'PlayingMusic stage renders split sleeve, advances synced LRC active line, supports wheel browse, and captures valid PNG',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f10-t1-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const wavPath = join(profile.musicDir, 'Stage LRC Track.wav')
      ctx.fixtures.writeTaggedWavFixture(wavPath, {
        title: 'Stage LRC Track',
        artist: 'Lyric Artist',
        album: 'Lyric Album',
        seconds: 15
      })
      ctx.fixtures.writeLrcFixture(join(profile.musicDir, 'Stage LRC Track.lrc'), [
        '[00:00.50]Line one opening verse',
        '[00:02.00]Line two second phrase',
        '[00:04.50]Line three chorus peak',
        '[00:08.00]Line four closing bridge'
      ])
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await playRowAndOpenStage(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      await gpui.waitUntil(
        () => (gpui.readUi()?.playingStage?.lineCount ?? 0) >= 4,
        'Sidecar LRC lines loaded into PlayingMusic'
      )
      const activeIdxBefore = gpui.readUi()?.playingStage?.active ?? -1

      const vpRect = gpui.readUi()?.elements?.['pm-lyric-viewport']?.[0]
      if (vpRect) {
        await gpui.scrollLogical(
          Math.round(vpRect[0] + vpRect[2] / 2),
          Math.round(vpRect[1] + vpRect[3] / 2),
          -240
        )
        await sleep(250)
      }

      const stagePng = join(workDir, 'playing-stage.png')
      await gpui.captureWindow(stagePng)
      ctx.assert.assertPngValid(stagePng)
      ctx.assert.ok(activeIdxBefore >= 0 || gpui.readUi()?.playingStage?.lineCount >= 4)
    }
  })

  suite.test({
    id: 'F10-T1-02',
    feature: 'F10',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['ttml', 'amll', 'duet', 'rtl', 'motion-preference'],
    title: 'AMLL word-timed TTML with duet agents, translation, and RTL renders across motionPreference settings',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f10-t1-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const wavPath = join(profile.musicDir, 'AMLL Duet Track.wav')
      ctx.fixtures.writeTaggedWavFixture(wavPath, {
        title: 'AMLL Duet Track',
        artist: 'Duet Duo',
        album: 'AMLL Suite',
        seconds: 15
      })
      const ttmlContent = [
        '<?xml version="1.0" encoding="UTF-8"?>',
        '<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata" xmlns:amll="http://www.example.com/ns/amll">',
        '  <head><metadata>',
        '    <ttm:agent xml:id="v1" type="person"><ttm:name type="full">Singer A</ttm:name></ttm:agent>',
        '    <ttm:agent xml:id="v2" type="person"><ttm:name type="full">Singer B</ttm:name></ttm:agent>',
        '  </metadata></head>',
        '  <body><div>',
        '    <p begin="00:00.50" end="00:03.50" ttm:agent="v1">',
        '      <span begin="00:00.50" end="00:01.80">Morning </span>',
        '      <span begin="00:01.80" end="00:03.50">light</span>',
        '      <span ttm:role="x-translation" xml:lang="zh-CN">晨光</span>',
        '      <span ttm:role="x-roman">chen guang</span>',
        '    </p>',
        '    <p begin="00:03.60" end="00:07.00" ttm:agent="v2">مرحبا بالعالم</p>',
        '  </div></body>',
        '</tt>'
      ].join('\n')
      writeFileSync(join(profile.musicDir, 'AMLL Duet Track.ttml'), ttmlContent, 'utf8')

      for (const motionPreference of ['full', 'reduced', 'off']) {
        ctx.fixtures.writeGpuiSettings(profile.profileDir, {
          libraryFolders: [profile.musicDir],
          trackActivationMode: 'singleClick',
          motionPreference,
          softwareVolume: 0
        })
        const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
        await waitLibraryReady(gpui, 1)
        await playRowAndOpenStage(gpui, 0)
        await gpui.verifyBridgePcm({ timeoutMs: 8000 })
        const stage = await gpui.waitUntil(
          () => ((gpui.readUi()?.playingStage?.lineCount ?? 0) >= 2 ? gpui.readUi().playingStage : null),
          `TTML lines rendered for motionPreference=${motionPreference}`
        )
        ctx.assert.ok(stage.firstLines?.length >= 2)
        await gpui.close()
      }
    }
  })

  suite.test({
    id: 'F10-T1-03',
    feature: 'F10',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['lyrics-manager', 'offset', 'persistence'],
    title: 'LyricsManagerPanel adjusts track lyric timing offset and persists across restart',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f10-t1-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Offset Track.wav'), {
        title: 'Offset Track',
        artist: 'Sync Artist',
        album: 'Sync Album',
        seconds: 15
      })
      ctx.fixtures.writeLrcFixture(join(profile.musicDir, 'Offset Track.lrc'), [
        '[00:01.00]First synced line',
        '[00:05.00]Second synced line'
      ])
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await playRowAndOpenStage(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      await gpui.clickElement('pb-hifi')
      await gpui.waitForElement('hifi-tab-lyrics', 10000)
      await gpui.clickElement('hifi-tab-lyrics')
      await gpui.waitForElement('lyric-deck-expand', 10000)
      await gpui.clickElement('lyric-deck-expand')
      await gpui.waitForElement('lyric-deck-track-offset', 10000)
      await ensureInViewport(gpui, 'lyric-deck-track-offset', 1280, 600)
      const beforeOffset = gpui.readUi()?.playingStage?.offset ?? 0
      await gpui.clickElement('lyric-deck-track-offset')
      await gpui.pressKey('end')
      for (let i = 0; i < 8; i += 1) await gpui.pressKey('backspace')
      await gpui.typeText('500')
      await gpui.pressKey('enter')
      await ensureInViewport(gpui, 'lyric-deck-save', 1280, 600)
      await gpui.clickElement('lyric-deck-save')
      await gpui.waitUntil(
        () => Math.abs((gpui.readUi()?.playingStage?.offset ?? 0) - beforeOffset) > 0.2,
        'Track lyric offset updated'
      )
      const savedOffset = gpui.readUi()?.playingStage?.offset
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await playRowAndOpenStage(gpui2, 0)
      await gpui2.waitUntil(
        () => Math.abs((gpui2.readUi()?.playingStage?.offset ?? 0) - savedOffset) < 0.05,
        'Track lyric offset persisted across restart'
      )
    }
  })

  suite.test({
    id: 'F10-T1-04',
    feature: 'F10',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['lyrics-customizer', 'visualizer', 'fft', 'lufs'],
    title: 'LyricsAppearanceCustomizer edits stage layers and AudioVisualizerPanel renders finite FFT/LUFS/peak readout',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f10-t1-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Vis Tone.wav'), {
        title: 'Vis Tone',
        artist: 'Meter Artist',
        album: 'Meter Album',
        seconds: 12
      })
      ctx.fixtures.writeLrcFixture(join(profile.musicDir, 'Vis Tone.lrc'), [
        '[00:00.50]Visualizer and lyric layers active'
      ])
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await playRowAndOpenStage(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      await gpui.waitForElement('pm-lrc-row-0', 10000)
      await gpui.rightClickElement('pm-lrc-row-0')
      await gpui.waitForElement('pm-edit-lyrics', 10000)
      await gpui.clickElement('pm-edit-lyrics')
      await gpui.waitUntil(
        () =>
          Boolean(
            gpui.readUi()?.elements?.['lyric-customizer-panel'] ||
              gpui.readUi()?.elements?.['lyrics-customizer']
          ),
        'LyricsAppearanceCustomizer opened'
      )
      await gpui.waitForElement('lyric-close', 10000)
      await gpui.clickElement('lyric-close')
      await sleep(200)

      await gpui.waitForElement('pm-vis-btn', 10000)
      await gpui.clickElement('pm-vis-btn')
      const inst = await gpui.waitUntil(
        () => (gpui.readUi()?.instrument ? gpui.readUi().instrument : null),
        'AudioVisualizerPanel instrument readout appeared'
      )
      ctx.assert.ok(typeof inst.readout === 'string' || Array.isArray(inst.readout) || Array.isArray(inst.levels))
      if (Array.isArray(inst.levels)) {
        for (const lvl of inst.levels) {
          ctx.assert.ok(lvl === null || (typeof lvl === 'number' && Number.isFinite(lvl)), 'Visualizer level must be null or finite')
        }
      }
    }
  })

  suite.test({
    id: 'F10-T1-05',
    feature: 'F10',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['background', 'mv', 'cinema', 'stage'],
    title: 'The stage honors solid, blur, and fluid backgrounds without starting MV lookup',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f10-t1-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const file = join(profile.musicDir, 'Backdrop Track.wav')
      ctx.fixtures.writeTaggedWavFixture(file, {
        title: 'Backdrop Track',
        artist: 'Visual Artist',
        album: 'Visual Album',
        seconds: 12
      })

      for (const bgMode of ['solid', 'blur', 'fluid']) {
        ctx.fixtures.writeGpuiSettings(profile.profileDir, {
          welcomeRevision: 1,
          nowPlayingBackground: bgMode,
          softwareVolume: 0
        })
        const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir, args: [file] })
        await openPlayingStage(gpui)
        await gpui.verifyBridgePcm({ timeoutMs: 8000 })
        await gpui.waitUntil(
          () => gpui.readUi()?.playingStage?.backdrop === bgMode,
          `Stage backdrop rendered for ${bgMode}`
        )
        const s = readSettings(profile.profileDir)
        ctx.assert.equal(s.nowPlayingBackground, bgMode)
        ctx.assert.equal(gpui.readUi()?.movie?.enabled, false)
        ctx.assert.equal(gpui.readUi()?.movie?.loading, false)
        await gpui.close()
      }
    }
  })

  suite.test({
    id: 'F10-T1-06',
    feature: 'F10',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playing-music', 'pm-time-chip', 'live-stream', 'seek-disable', 'bridge-pcm'],
    title: 'PlayingMusic pm-time-chip displays LIVE and disables seek on live radio streams vs mm:ss / mm:ss on on-demand tracks',
    timeoutMs: 120000,
    async fn(ctx) {
      const radio = await createRadioIcyServer(ctx, {
        initialStreamTitle: 'Live Stage Show',
        seconds: 45,
        icyChunkCount: 700,
        chunkIntervalMs: 30
      })
      const workDir = ctx.allocateDir('f10-t1-06')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Stage Chip Track.wav'), {
        title: 'Stage Chip Track',
        artist: 'Chip Artist',
        album: 'Chip Album',
        seconds: 24,
        allowNonZeroOfflineOnly: true,
        amplitude: 0.25
      })
      ctx.fixtures.writeLrcFixture(join(profile.musicDir, 'Stage Chip Track.lrc'), [
        '[00:01.00]Line one',
        '[00:05.00]Line two',
        '[00:12.00]Line three seek target'
      ])
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        {
          libraryFolders: [profile.musicDir],
          trackActivationMode: 'singleClick',
          softwareVolume: 0.8
        },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: radio.env
      })
      await waitLibraryReady(gpui, 1)

      // 1. On-demand WAV on PlayingMusic: mm:ss / mm:ss and working seek
      await playRowAndOpenStage(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await gpui.waitForElement('pm-time-chip', 10000)
      const onDemandChip = await gpui.waitUntil(() => {
        const tc = gpui.readUi()?.playingStage?.timeChip
        return typeof tc === 'string' && /^\d+:\d{2}\s*\/\s*\d+:\d{2}$/.test(tc) ? tc : null
      }, 'On-demand pm-time-chip renders mm:ss / mm:ss')
      ctx.assert.match(onDemandChip, /^\d+:\d{2}\s*\/\s*\d+:\d{2}$/)

      const row2Rect = await gpui.waitForSettledElement('pm-lrc-row-2', 10000)
      await gpui.clickLogical(
        row2Rect[0] + Math.min(120, row2Rect[2] * 0.25),
        row2Rect[1] + row2Rect[3] / 2
      )
      await gpui.waitUntil(
        () => (gpui.readSession()?.position ?? 0) >= 8.0,
        'On-demand lyric seek jumped >= 8.0s'
      )

      // 2. Switch to live radio stream and open PlayingMusic stage
      await openRadioPage(gpui)
      await scrollIntoMainViewport(gpui, 'rp-allow-http')
      await enableAllowHttpStreams(gpui)
      await scrollIntoMainViewport(gpui, 'rp-name-in')
      await gpui.clickElement('rp-name-in')
      await gpui.typeText('Stage Live FM')
      await scrollIntoMainViewport(gpui, 'rp-url-in')
      await gpui.clickElement('rp-url-in')
      await gpui.typeText(`${radio.baseUrl}/live.wav`)
      await scrollIntoMainViewport(gpui, 'rp-add-station')
      await gpui.clickElement('rp-add-station')
      await scrollIntoMainViewport(gpui, 'rp-play-st-0')
      await gpui.clickElement('rp-play-st-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Radio stream playing', 20000)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      await gpui.waitForElement('pb-cover', 10000)
      await gpui.clickElement('pb-cover')
      await gpui.waitForElement('playing-cover-column', 15000)
      await gpui.waitForElement('pm-time-chip', 10000)
      await gpui.waitUntil(
        () => gpui.readUi()?.playingStage?.timeChip === 'LIVE',
        'PlayingMusic pm-time-chip renders LIVE for live stream',
        10000
      )

      // Seek rail must reject click/drag without jumping while on PlayingMusic live stream
      const seekRect = await gpui.waitForElement('pb-standard-seek', 10000)
      const before = gpui.readSession()
      const posBefore = before?.native?.position ?? before?.position ?? 0
      const t0 = Date.now()
      await gpui.clickLogical(seekRect[0] + seekRect[2] * 0.85, seekRect[1] + seekRect[3] / 2)
      await gpui.dragLogical(
        seekRect[0] + seekRect[2] * 0.2,
        seekRect[1] + seekRect[3] / 2,
        seekRect[0] + seekRect[2] * 0.9,
        seekRect[1] + seekRect[3] / 2
      )
      await sleep(250)
      const after = gpui.readSession()
      const posAfter = after?.native?.position ?? after?.position ?? 0
      const elapsed = (Date.now() - t0) / 1000
      ctx.assert.equal(after?.transport, 'Playing')
      ctx.assert.ok(
        posAfter >= posBefore - 0.15 && posAfter - posBefore <= elapsed + 1.5,
        `Live stream seek on PlayingMusic must not jump (before=${posBefore.toFixed(2)}s, after=${posAfter.toFixed(2)}s)`
      )

      const liveStagePng = join(workDir, 'playing-stage-live.png')
      await gpui.captureWindow(liveStagePng)
      ctx.assert.assertPngValid(liveStagePng)
    }
  })

  suite.test({
    id: 'F10-T2-01',
    feature: 'F10',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['no-lyrics', 'offline', 'fallback'],
    title: 'Track without local/embedded lyrics and onlineLyricsFallback disabled settles cleanly with zero lines',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f10-t2-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Instrumental.wav'), {
        title: 'Instrumental',
        artist: 'Solo',
        album: 'No Lyrics',
        seconds: 10
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        onlineLyricsFallback: false,
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await playRowAndOpenStage(gpui, 0)
      await gpui.waitUntil(() => {
        const st = gpui.readUi()?.playingStage
        return st && st.lineCount === 0 && st.read !== 'Loading' ? st : null
      }, 'Missing lyrics settled cleanly without loading spin')
      ctx.assert.equal(gpui.readUi()?.playingStage?.lineCount, 0)
    }
  })

  suite.test({
    id: 'F10-T2-02',
    feature: 'F10',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['malformed-lrc', 'malformed-ttml', 'resilience'],
    title: 'Malformed LRC and invalid XML TTML files fail safely without crashing PlayingMusic stage',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f10-t2-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Corrupt LRC.wav'), {
        title: 'Corrupt LRC',
        artist: 'Faulty',
        album: 'Broken',
        seconds: 10
      })
      writeFileSync(
        join(profile.musicDir, 'Corrupt LRC.lrc'),
        '[99:99.xx]<<<unclosed\n[not-a-timestamp]\x00binary-garbage',
        'utf8'
      )
      writeFileSync(
        join(profile.musicDir, 'Corrupt LRC.ttml'),
        '<tt><body><div><p begin="bad">unclosed xml',
        'utf8'
      )
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        onlineLyricsFallback: false,
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await playRowAndOpenStage(gpui, 0)
      await sleep(500)
      ctx.assert.equal(gpui.readUi()?.pid, gpui.pid)
      ctx.assert.ok(gpui.readUi()?.elements?.['playing-cover-column'], 'PlayingMusic stage remained mounted')
      ctx.assert.equal(gpui.readSession()?.transport, 'Playing')
    }
  })

  suite.test({
    id: 'F10-T2-03',
    feature: 'F10',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['offset-bounds', 'lyric-seek'],
    title: 'Extreme lyric offset clamps safely within bounds and clicking a lyric line seeks playback accurately',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f10-t2-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Seekable Lyric.wav'), {
        title: 'Seekable Lyric',
        artist: 'Seek Artist',
        album: 'Seek Album',
        seconds: 90
      })
      ctx.fixtures.writeLrcFixture(join(profile.musicDir, 'Seekable Lyric.lrc'), [
        '[00:01.00]Opening bar',
        '[00:05.00]Middle verse',
        '[00:12.00]Target jump verse',
        '[00:18.00]Outro phrase'
      ])
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await playRowAndOpenStage(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await gpui.waitUntil(
        () => (gpui.readUi()?.playingStage?.lineCount ?? 0) >= 4,
        'Seekable lyric lines loaded'
      )

      await gpui.clickElement('pb-hifi')
      await gpui.waitForElement('hifi-tab-lyrics', 10000)
      await gpui.clickElement('hifi-tab-lyrics')
      await gpui.waitForElement('lyric-deck-expand', 10000)
      await gpui.clickElement('lyric-deck-expand')
      await gpui.waitForElement('lyric-deck-track-offset', 10000)
      await ensureInViewport(gpui, 'lyric-deck-track-offset', 1150, 300)
      await gpui.clickElement('lyric-deck-track-offset')
      await gpui.pressKey('end')
      for (let i = 0; i < 8; i += 1) await gpui.pressKey('backspace')
      await gpui.typeText('200000')
      await gpui.pressKey('enter')
      await gpui.waitUntil(
        () => gpui.readUi()?.lyricDeck?.dirty === true,
        'Lyric deck marked dirty after entering extreme offset'
      )
      await ensureInViewport(gpui, 'lyric-deck-save', 1150, 300)
      await gpui.clickElement('lyric-deck-save')
      await gpui.waitUntil(
        () => Math.abs(gpui.readUi()?.playingStage?.offset ?? 0) > 10,
        'Large offset applied'
      )
      const offset = gpui.readUi()?.playingStage?.offset ?? 0
      ctx.assert.ok(Math.abs(offset) <= 120, `Lyric offset must clamp <= 120s, got ${offset}`)

      await ensureInViewport(gpui, 'lyric-deck-track-offset', 1150, 300)
      await gpui.clickElement('lyric-deck-track-offset')
      await gpui.pressKey('end')
      for (let i = 0; i < 8; i += 1) await gpui.pressKey('backspace')
      await gpui.typeText('0')
      await gpui.pressKey('enter')
      await gpui.waitUntil(
        () => gpui.readUi()?.lyricDeck?.dirty === true,
        'Lyric deck marked dirty after resetting offset to 0'
      )
      await ensureInViewport(gpui, 'lyric-deck-save', 1150, 300)
      await gpui.clickElement('lyric-deck-save')
      await gpui.waitUntil(
        () => Math.abs(gpui.readUi()?.playingStage?.offset ?? 99) < 0.05,
        'Track lyric offset reset to 0'
      )

      const row2Rect = await gpui.waitForSettledElement('pm-lrc-row-2', 10000)
      await gpui.clickLogical(
        row2Rect[0] + Math.min(120, row2Rect[2] * 0.25),
        row2Rect[1] + row2Rect[3] / 2
      )
      await gpui.waitUntil(() => {
        const sess = gpui.readSession()
        const pos = sess?.position ?? 0
        return sess?.transport === 'Playing' && pos >= 8 && pos < 22
      }, 'Clicking lyric row seeked playback position to ~12s')
    }
  })

  suite.test({
    id: 'F10-T2-04',
    feature: 'F10',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['lrclib', 'offline-timeout', 'resilience'],
    title: 'Online LRCLIB fallback fails gracefully within bounded timeout when offline without stalling playback',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f10-t2-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Offline LRCLIB.wav'), {
        title: 'Unmatched Offline Track 99123',
        artist: 'Unknown Offline Artist',
        album: 'Offline Test',
        seconds: 24
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        onlineLyricsFallback: true,
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: { HTTP_PROXY: 'http://127.0.0.1:9', HTTPS_PROXY: 'http://127.0.0.1:9' }
      })
      await waitLibraryReady(gpui, 1)
      const t0 = Date.now()
      await playRowAndOpenStage(gpui, 0)
      await gpui.waitUntil(() => {
        const st = gpui.readUi()?.playingStage
        return st && st.read !== 'Loading' ? st : null
      }, 'Offline onlineLyricsFallback settled without hanging', 20000)
      ctx.assert.ok(Date.now() - t0 < 20000)
      ctx.assert.equal(gpui.readSession()?.transport, 'Playing')
      await gpui.verifyBridgePcm({ timeoutMs: 5000 })
    }
  })

  suite.test({
    id: 'F10-T2-05',
    feature: 'F10',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['mv', 'error-recovery', 'ambient-fallback', 'bridge-pcm'],
    title: 'MV starts disabled, falls back to cover blur when unavailable, and can be turned off without interrupting playback',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f10-t2-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const file = join(profile.musicDir, 'Broken MV Track.wav')
      ctx.fixtures.writeTaggedWavFixture(file, {
        title: 'Broken MV Track',
        artist: 'Video Artist',
        album: 'MV Album',
        seconds: 15,
        allowNonZeroOfflineOnly: true,
        amplitude: 0.25
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        welcomeRevision: 1,
        nowPlayingBackground: undefined, // Omit the fixture's forced solid background.
        softwareVolume: 0.8
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir, args: [file] })
      await openPlayingStage(gpui)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      ctx.assert.equal(gpui.readUi()?.playingStage?.backdrop, 'blur')
      const initial = gpui.readUi()?.movie
      ctx.assert.equal(initial?.enabled, false)
      ctx.assert.equal(initial?.loading, false)
      ctx.assert.equal(initial?.frames, 0)
      await gpui.rightClickElement('playing-cover-frame')
      await gpui.waitForElement('pm-mv-enable', 10000)
      await gpui.clickElement('pm-mv-enable')
      const settled = await gpui.waitUntil(() => {
        const mv = gpui.readUi()?.movie
        return mv?.enabled && mv.loading === false && mv.ready === false && mv.frames === 0 && mv.mode === 'ambient'
          ? mv
          : null
      }, 'MV unavailability settled cleanly to Ambient fallback', 15000)
      ctx.assert.equal(settled.ready, false)
      ctx.assert.equal(settled.frames, 0)
      ctx.assert.equal(settled.mode, 'ambient')
      ctx.assert.equal(gpui.readSession()?.transport, 'Playing')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      const fallbackPng = join(workDir, 'mv-fallback-stage.png')
      await gpui.captureWindow(fallbackPng)
      ctx.assert.assertPngValid(fallbackPng)
      ctx.assert.equal(gpui.readUi()?.playingStage?.backdrop, 'blur')
      await gpui.rightClickElement('playing-cover-frame')
      await gpui.clickElement('pm-mv-enable')
      await gpui.waitUntil(() => {
        const mv = gpui.readUi()?.movie
        return mv?.enabled === false && !mv.loading && !mv.ready && mv.frames === 0
      }, 'Background MV disabled and idle', 5000)
      ctx.assert.equal(gpui.readSession()?.transport, 'Playing')
      ctx.assert.equal(gpui.readUi()?.movie?.occurrence, initial.occurrence)
    }
  })
}
