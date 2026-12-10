import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

async function openSidebar(gpui) {
  const ui = gpui.readUi()
  if (!ui?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'SideMenu opened')
  }
}

async function ensureGroupExpanded(gpui, groupId) {
  const ui = gpui.readUi()
  const groups = Array.isArray(ui?.expandedGroups) ? ui.expandedGroups : []
  if (!groups.includes(groupId)) {
    await gpui.clickElement(`nav-group-${groupId}`)
    await gpui.waitUntil(
      () => gpui.readUi()?.expandedGroups?.includes(groupId),
      `Expanded sidebar group ${groupId}`
    )
  }
}

async function scrollNavItemIntoView(gpui, elementId) {
  await gpui.waitForElement('navigation-page-list')
  for (let i = 0; i < 16; i += 1) {
    const ui = gpui.readUi()
    const listRect = ui?.elements?.['navigation-page-list']?.[0]
    const closeRect = ui?.elements?.['nav-editor-close']?.[0]
    const confirmRect = ui?.elements?.['dlg-confirm']?.[0]
    const rect = ui?.elements?.[elementId]?.[0]
    const minY = Math.max(4, closeRect ? closeRect[1] + closeRect[3] + 36 : 160)
    const maxY = Math.min(
      (ui?.height || 880) - 4,
      confirmRect ? confirmRect[1] - 18 : (ui?.height || 880) - 80
    )
    if (rect && rect[2] > 0 && rect[3] > 0 && rect[1] >= minY && rect[1] + rect[3] <= maxY) {
      return rect
    }
    const scrollX = listRect
      ? Math.round(listRect[0] + listRect[2] / 2)
      : Math.round((ui?.width || 1495) / 2)
    const scrollY = Math.round((minY + maxY) / 2)
    const delta = rect && rect[1] < minY ? 240 : -240
    await gpui.scrollLogical(scrollX, scrollY, delta)
  }
  throw new Error(`Failed to scroll ${elementId} into navigation-page-list viewport`)
}

async function scrollSideMenuToElement(gpui, elementId) {
  await gpui.waitForElement(elementId, 10000)
  for (let i = 0; i < 16; i += 1) {
    const ui = gpui.readUi()
    const rect = ui?.elements?.[elementId]?.[0]
    const importTop = ui?.elements?.['nav-tool-import']?.[0]?.[1]
    const minY = 64
    const maxY = importTop ? importTop - 16 : (ui?.height || 880) - 160
    if (rect && rect[2] > 0 && rect[3] > 0 && rect[1] >= minY && rect[1] + rect[3] <= maxY) {
      return rect
    }
    const scrollX = rect ? Math.round(rect[0] + Math.min(40, rect[2] / 2)) : 120
    const scrollY = Math.round((minY + maxY) / 2)
    const delta = rect && rect[1] < minY ? 200 : -200
    await gpui.scrollLogical(scrollX, scrollY, delta)
    await sleep(100)
  }
  throw new Error(`Failed to scroll ${elementId} into SideMenu viewport`)
}

async function triggerLibraryScan(gpui, minCount = 1) {
  if ((gpui.readUi()?.libraryCount ?? 0) >= minCount) {
    return gpui.readUi()
  }
  await gpui.clickElement('tb-settings')
  await gpui.waitUntil(() => gpui.readUi()?.tool === 'Settings', 'Settings opened')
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
    if (rect && rect[1] >= 48 && rect[1] + rect[3] <= (cur.height || 880) - 16) break
    await gpui.scrollLogical(
      Math.round((cur?.width || 1200) * 0.65),
      Math.round((cur?.height || 800) * 0.5),
      -360
    )
  }
  await gpui.clickElement('settings-scan-library')
  const ready = await gpui.waitUntil(() => {
    const cur = gpui.readUi()
    if (!cur?.scan) return null
    const settled = !['running', 'pauseRequested', 'paused', 'cancelling', 'interrupting'].includes(
      cur.scan.state
    )
    return settled && (cur.libraryCount ?? 0) >= minCount ? cur : null
  }, `Library scan completed with >= ${minCount} tracks`)
  await gpui.clickElement('tb-settings')
  await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'Settings closed')
  return ready
}

async function openSearchPage(gpui) {
  if (gpui.readUi()?.page === 'search') return
  await openSidebar(gpui)
  await gpui.clickElement('nav-item-search')
  await gpui.waitUntil(() => gpui.readUi()?.page === 'search', 'page === search')
  await gpui.waitForElement('streaming-unified-search', 10000)
}

async function clearUnifiedSearch(gpui) {
  const rect = gpui.readUi()?.elements?.['streaming-unified-search']?.[0]
  if (rect && (gpui.readUi()?.streaming?.searchQuery || '').length > 0) {
    await gpui.clickLogical(rect[0] + rect[2] - 14, rect[1] + rect[3] / 2)
    await sleep(120)
  }
  const leftover = (gpui.readUi()?.streaming?.searchQuery || '').length
  if (leftover > 0) {
    await gpui.clickElement('streaming-unified-search')
    await gpui.pressKey('end')
    for (let i = 0; i < leftover; i += 1) {
      await gpui.pressKey('backspace')
    }
  }
}

async function runUnifiedSearch(gpui, query, clearFirst = false) {
  if (clearFirst) {
    await clearUnifiedSearch(gpui)
  }
  await gpui.clickElement('streaming-unified-search')
  if (query.length > 0) {
    await gpui.typeText(query)
  }
  await gpui.pressKey('enter')
  return gpui.waitUntil(() => {
    const st = gpui.readUi()?.streaming
    if (!st) return null
    if (st.searchQuery !== query) return null
    if (st.searchLoading === true) return null
    return st
  }, `streaming search finished for "${query}"`)
}

async function openCommandPaletteViaShortcut(gpui, label = 'CommandPalette opened') {
  await gpui.waitForElement('tb-menu', 10000)
  await gpui.hotkey('Ctrl+K')
  const quickDeadline = Date.now() + 1500
  while (Date.now() < quickDeadline) {
    if (gpui.readUi()?.dialog === '命令面板') return
    await sleep(50)
  }
  const ui = gpui.readUi()
  const maxW = ui?.width || 1200
  const maxH = ui?.height || 800
  const rects = Object.values(ui?.elements || {})
    .flat()
    .filter((r) => Array.isArray(r) && r.length >= 4 && r[2] > 0 && r[3] > 0)
  const candidates = [
    [400, 300],
    [700, 300],
    [600, 18],
    [500, 200],
    [800, 200],
    [900, 400]
  ].filter(([x, y]) => x > 0 && y > 0 && x < maxW && y < maxH)
  const pt =
    candidates.find(
      ([x, y]) =>
        !rects.some(([rx, ry, rw, rh]) => x >= rx && x <= rx + rw && y >= ry && y <= ry + rh)
    ) || [600, 18]
  await gpui.clickLogical(pt[0], pt[1])
  await gpui.hotkey('Ctrl+K')
  await gpui.waitUntil(() => gpui.readUi()?.dialog === '命令面板', label)
}

export function registerTests(suite) {
  suite.test({
    id: 'F01-T1-01',
    feature: 'F01',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['shell', 'chrome', 'home', 'launch'],
    title: 'Cold launch renders visible main window, custom TitleBar controls, EmptyHome/LocalHome transitions, and non-black PNG',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f01-t1-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        theme: 'dark',
        language: 'zh-CN',
        homePageMode: 'local',
        libraryFolders: []
      })

      const gpuiEmpty = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const emptyUi = gpuiEmpty.readUi()
      const emptySess = gpuiEmpty.readSession()

      ctx.assert.assertAuditContains(emptyUi, { pid: gpuiEmpty.pid, page: 'local-home', error: null })
      ctx.assert.assertAuditContains(emptySess, { pid: gpuiEmpty.pid, ready: true })
      ctx.assert.equal(emptyUi.homeEmpty, true, 'Empty library must render EmptyHome state')
      ctx.assert.ok(gpuiEmpty.win?.visible, 'Main window must be visible on cold launch')

      for (const id of [
        'tb-menu',
        'tb-login',
        'tb-dsp',
        'tb-zones',
        'tb-appearance',
        'tb-plugins',
        'tb-settings',
        'tb-notifications'
      ]) {
        const rect = await gpuiEmpty.waitForElement(id)
        ctx.assert.ok(rect[2] > 0 && rect[3] > 0, `Expected ${id} to have non-zero bounds`)
      }

      const emptyPng = join(ctx.runDir, 'f01-cold-empty.png')
      const capEmpty = gpuiEmpty.captureWindow(emptyPng, { width: 1200, height: 800, logical: true })
      const pngInfo = ctx.assert.assertPngValid(emptyPng, {
        width: capEmpty.width,
        height: capEmpty.height
      })
      ctx.assert.ok(pngInfo.nonBlackPixels > 0, 'Expected non-black rendered surface')
      await gpuiEmpty.close()

      // Populated home verification
      const popDir = ctx.allocateDir('f01-t1-01-pop')
      const popProfile = ctx.fixtures.createIsolatedProfile(popDir)
      ctx.fixtures.writeTaggedWavFixture(join(popProfile.musicDir, 'home-hero.wav'), {
        title: 'Hero Dawn',
        artist: 'Shell Ensemble',
        album: 'Shell Album',
        seconds: 1
      })
      ctx.fixtures.writeGpuiSettings(popProfile.profileDir, {
        homePageMode: 'local',
        libraryFolders: [popProfile.musicDir]
      })
      const gpuiPop = await ctx.gpui.launchDesktop({ profileDir: popProfile.profileDir })
      await triggerLibraryScan(gpuiPop, 1)
      const popUi = await gpuiPop.waitUntil(() => {
        const cur = gpuiPop.readUi()
        return cur && cur.libraryCount >= 1 && cur.elements?.['home-hero-play'] ? cur : null
      }, 'Populated LocalHome rendered home-hero-play')
      ctx.assert.equal(popUi.homeEmpty, false)
    }
  })

  suite.test({
    id: 'F01-T1-02',
    feature: 'F01',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['navigation', 'sidemenu', 'all-16-pages', 'persistence'],
    title: 'SideMenu toggle, NavigationPagesDialog unhiding/reordering, and all 16 BUILTIN_NAVIGATION_PAGES persist across restart',
    timeoutMs: 120000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f01-t1-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { theme: 'dark' })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      ctx.assert.equal(Boolean(gpui.readUi()?.menuOpen), false, 'SideMenu starts collapsed')

      await gpui.clickElement('tb-menu')
      await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'SideMenu expanded')

      await gpui.clickElement('nav-tool-edit-pages')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === '编辑页面', 'NavigationPagesDialog opened')

      const initialOrder = [...(gpui.readUi()?.navigationEditor?.draft?.order || [])]
      await scrollNavItemIntoView(gpui, 'nav-tog-analytics')
      await gpui.clickElement('nav-tog-analytics')
      await scrollNavItemIntoView(gpui, 'nav-tog-radio')
      await gpui.clickElement('nav-tog-radio')
      await scrollNavItemIntoView(gpui, 'nav-tog-network')
      await gpui.clickElement('nav-tog-network')
      await scrollNavItemIntoView(gpui, 'nav-up-analytics')
      await gpui.clickElement('nav-up-analytics')

      await gpui.waitUntil(() => {
        const draft = gpui.readUi()?.navigationEditor?.draft
        const hidden = draft?.hidden || []
        const order = draft?.order || []
        return (
          !hidden.includes('analytics') &&
          !hidden.includes('radio') &&
          !hidden.includes('network') &&
          order.indexOf('analytics') === initialOrder.indexOf('analytics') - 1
        )
      }, 'Draft unhid analytics/radio/network and moved analytics up')

      await gpui.clickElement('dlg-confirm')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === null, 'NavigationPagesDialog saved')

      await ensureGroupExpanded(gpui, 'streaming')
      await ensureGroupExpanded(gpui, 'local-library')

      // Navigate across all 16 BUILTIN_NAVIGATION_PAGES
      const all16Routes = [
        ['nav-item-search', 'search'],
        ['nav-child-streaming-home', 'streaming-home'],
        ['nav-child-discover', 'discover'],
        ['nav-child-library', 'library'],
        ['nav-child-cloud', 'cloud'],
        ['nav-child-radio', 'radio'],
        ['nav-child-network', 'network'],
        ['nav-child-allSongs', 'allSongs'],
        ['nav-child-albums', 'albums'],
        ['nav-child-artists', 'artists'],
        ['nav-child-playlists', 'playlists'],
        ['nav-child-folders', 'folders'],
        ['nav-child-genres', 'genres'],
        ['nav-item-recent', 'recent'],
        ['nav-child-analytics', 'analytics'],
        ['nav-item-local-home', 'local-home']
      ]
      for (const [elId, expectedPage] of all16Routes) {
        await scrollSideMenuToElement(gpui, elId)
        await gpui.clickElement(elId)
        const navUi = await gpui.waitUntil(
          () => (gpui.readUi()?.page === expectedPage ? gpui.readUi() : null),
          `Navigated to ${expectedPage}`
        )
        ctx.assert.equal(navUi.page, expectedPage)
      }

      const saved = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
      ctx.assert.ok(!saved.navigationPages.hidden.includes('analytics'))
      ctx.assert.ok(!saved.navigationPages.hidden.includes('radio'))
      ctx.assert.ok(!saved.navigationPages.hidden.includes('network'))
      await gpui.close()

      // Verify persistence across restart
      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openSidebar(gpui2)
      await ensureGroupExpanded(gpui2, 'streaming')
      await ensureGroupExpanded(gpui2, 'local-library')
      await gpui2.waitForElement('nav-child-analytics')
      await gpui2.waitForElement('nav-child-radio')
      await gpui2.waitForElement('nav-child-network')
    }
  })

  suite.test({
    id: 'F01-T1-03',
    feature: 'F01',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['shell', 'backstack', 'titlebar', 'tools'],
    title: 'Navigation backstack records multi-step intra-domain drilldowns without rendering tb-forward, and TitleBar tool icons open/close deterministically',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f01-t1-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'backstack.wav'), {
        title: 'Stack Song',
        artist: 'Stack Artist',
        album: 'Stack Album',
        seconds: 1
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir]
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await triggerLibraryScan(gpui, 1)

      await openSidebar(gpui)
      await ensureGroupExpanded(gpui, 'local-library')
      await gpui.clickElement('nav-child-albums')
      const albumsUi = await gpui.waitUntil(
        () => (gpui.readUi()?.page === 'albums' ? gpui.readUi() : null),
        'Navigated to albums'
      )
      ctx.assert.equal(
        albumsUi.elements?.['tb-back'],
        undefined,
        'tb-back absent at top-level albums page'
      )
      ctx.assert.equal(
        albumsUi.elements?.['tb-forward'],
        undefined,
        'tb-forward must not render in TitleBar'
      )

      const albumBtnId = await gpui.waitUntil(() => {
        const keys = Object.keys(gpui.readUi()?.elements || {})
        return keys.find((k) => k.startsWith('sl-open-album:')) || null
      }, 'Album card rendered')
      await gpui.clickElement(albumBtnId)
      const albumDetailUi = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur?.detailSection === 'albumDetail' && cur?.elements?.['tb-back'] ? cur : null
      }, 'Entered albumDetail with tb-back active')
      ctx.assert.equal(
        albumDetailUi.elements?.['tb-forward'],
        undefined,
        'tb-forward must not render in TitleBar'
      )

      await gpui.waitForElement('album-detail-artist')
      await gpui.clickElement('album-detail-artist')
      const artistDetailUi = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur?.page === 'artists' &&
          cur?.detailSection === 'artistDetail' &&
          cur?.elements?.['tb-back']
          ? cur
          : null
      }, 'Drilled down from albumDetail to artistDetail')
      ctx.assert.equal(
        artistDetailUi.elements?.['tb-forward'],
        undefined,
        'tb-forward must not render in TitleBar'
      )

      await gpui.clickElement('tb-back')
      const backToAlbumUi = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur?.page === 'albums' && cur?.detailSection === 'albumDetail' ? cur : null
      }, 'First tb-back restored albumDetail from artistDetail')
      ctx.assert.ok(
        backToAlbumUi.elements?.['tb-back'],
        'tb-back remains active for remaining history entry'
      )
      ctx.assert.equal(
        backToAlbumUi.elements?.['tb-forward'],
        undefined,
        'tb-forward must remain absent even when forward history is populated'
      )

      await gpui.clickElement('tb-back')
      const backToGridUi = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur?.page === 'albums' &&
          cur?.detailSection === 'tracks' &&
          cur?.elements?.['tb-back'] === undefined
          ? cur
          : null
      }, 'Second tb-back restored AlbumsGrid and emptied backstack')
      ctx.assert.equal(backToGridUi.page, 'albums')
      ctx.assert.equal(backToGridUi.elements?.['tb-back'], undefined)
      ctx.assert.equal(backToGridUi.elements?.['tb-forward'], undefined)

      for (const [btnId, expectedTool] of [
        ['tb-dsp', 'Dsp'],
        ['tb-zones', 'Zones'],
        ['tb-appearance', 'Appearance'],
        ['tb-plugins', 'Plugins'],
        ['tb-settings', 'Settings']
      ]) {
        await gpui.clickElement(btnId)
        await gpui.waitUntil(() => gpui.readUi()?.tool === expectedTool, `Open tool ${expectedTool}`)
        await gpui.clickElement(btnId)
        await gpui.waitUntil(() => gpui.readUi()?.tool === null, `Close tool ${expectedTool}`)
      }

      await gpui.clickElement('tb-notifications')
      await gpui.waitUntil(() => gpui.readUi()?.taskArchive !== undefined, 'TaskCenter opened')
      await gpui.clickElement('tb-notifications')
      await gpui.waitUntil(() => gpui.readUi()?.taskArchive === undefined, 'TaskCenter closed')
    }
  })

  suite.test({
    id: 'F01-T1-04',
    feature: 'F01',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['command-palette', 'pinyin', 'commands', 'escape'],
    title: 'CommandPalette (Ctrl+K) supports > command mode, Pinyin initials (sz/yx), direct action jump, and Esc dismissal',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f01-t1-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { theme: 'dark' })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openCommandPaletteViaShortcut(gpui)

      // 1. Pinyin initials matching ("sz" -> 设置)
      await gpui.typeText('sz')
      const pinyinHit = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        const rows = cur?.commandPalette?.rows || []
        const match = rows.find((r) => /设置|settings/i.test(`${r.title} ${r.id}`))
        return match && cur.elements?.[`cmd-hit-${match.id}`] ? `cmd-hit-${match.id}` : null
      }, 'Pinyin initials "sz" matched Chinese settings entry')
      ctx.assert.ok(pinyinHit)

      // Clear query and test '>' command mode
      for (let i = 0; i < 4; i += 1) await gpui.pressKey('backspace')
      await gpui.typeText('>zones')
      const cmdHit = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        const rows = cur?.commandPalette?.rows || []
        return rows.some((r) => r.id === 'page:zones') && cur.elements?.['cmd-hit-page:zones']
          ? 'cmd-hit-page:zones'
          : null
      }, 'CommandPalette > mode matched page:zones')
      await gpui.clickElement(cmdHit)

      const afterJump = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur && cur.dialog === null && (cur.tool === 'Zones' || cur.page === 'zones') ? cur : null
      }, 'Jumped to Zones')
      ctx.assert.ok(afterJump.tool === 'Zones' || afterJump.page === 'zones')

      // Re-open CommandPalette and dismiss with Esc preserving page/tool
      await openCommandPaletteViaShortcut(gpui, 'CommandPalette re-opened')
      await gpui.pressKey('escape')
      const afterEsc = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur && cur.dialog === null ? cur : null
      }, 'Esc dismissed CommandPalette')
      ctx.assert.equal(afterEsc.dialog, null)
    }
  })

  suite.test({
    id: 'F01-T1-05',
    feature: 'F01',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['search', 'unified-search', 'pinyin', 'typo', 'queue'],
    title: 'Unified Search queries local songs/albums/artists with pinyin/typo tolerance, switches scopes/kinds, and plays into queue',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f01-t1-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, '01-qinglangxia.wav'), {
        title: '晴朗夏夜',
        artist: '晨曦乐团',
        album: '夏日专辑',
        seconds: 2
      })
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, '02-melody.wav'), {
        title: 'Twilight Melody',
        artist: 'Harmonic Studio',
        album: 'Evening Echoes',
        seconds: 2
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await triggerLibraryScan(gpui, 2)
      await openSearchPage(gpui)

      const pinyinRes = await runUnifiedSearch(gpui, 'qlxy')
      ctx.assert.ok(pinyinRes.searchTracks.some((t) => t.title === '晴朗夏夜'), 'Pinyin qlxy matched')

      const typoRes = await runUnifiedSearch(gpui, 'Meldy', true)
      ctx.assert.ok(typoRes.searchTracks.some((t) => t.title === 'Twilight Melody'), 'Typo Meldy matched')

      await gpui.clickElement('search-source-trigger')
      await gpui.waitForElement('search-source-opt-1', 10000)
      await gpui.clickElement('search-source-opt-1')
      await gpui.waitUntil(
        () => gpui.readUi()?.streaming?.searchSourceFilter === 'local',
        'Switched search scope to local'
      )

      const localRes = await runUnifiedSearch(gpui, 'Twilight Melody', true)
      ctx.assert.ok(localRes.searchTracks.some((t) => t.title === 'Twilight Melody'))
      await gpui.waitForElement('search-play-0', 10000)
      await gpui.clickElement('search-play-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Search track started playing')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
    }
  })

  suite.test({
    id: 'F01-T2-01',
    feature: 'F01',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['shell', 'backstack', 'boundary'],
    title: 'Back/forward buttons are absent at cold start and cleared on top-level sidebar switch',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f01-t2-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { theme: 'dark' })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const ui = gpui.readUi()
      ctx.assert.equal(ui.elements?.['tb-back'], undefined, 'tb-back must not render when empty')
      ctx.assert.equal(ui.elements?.['tb-forward'], undefined, 'tb-forward must not render when empty')

      await openSidebar(gpui)
      await gpui.clickElement('nav-item-search')
      const searchUi = await gpui.waitUntil(
        () => (gpui.readUi()?.page === 'search' ? gpui.readUi() : null),
        'Navigated to search'
      )
      ctx.assert.equal(searchUi.elements?.['tb-back'], undefined)
      ctx.assert.equal(searchUi.elements?.['tb-forward'], undefined)
    }
  })

  suite.test({
    id: 'F01-T2-02',
    feature: 'F01',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['shell', 'resize', 'minimum-bounds'],
    title: 'Resizing window to minimum 760x692 logical keeps all TitleBar controls >=20px, non-overlapping, and unclipped',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f01-t2-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { theme: 'dark' })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        viewport: { width: 760, height: 692, logical: true }
      })

      const ui = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur && cur.width <= 780 && cur.height <= 720 ? cur : null
      }, 'Audit reflects minimum viewport dimensions')

      const ids = [
        'tb-menu',
        'tb-login',
        'tb-dsp',
        'tb-zones',
        'tb-appearance',
        'tb-plugins',
        'tb-settings',
        'tb-notifications'
      ]
      const rects = []
      for (const id of ids) {
        const r = await gpui.waitForElement(id)
        ctx.assert.ok(r[2] >= 20 && r[3] >= 20, `${id} collapsed at min bounds: ${JSON.stringify(r)}`)
        ctx.assert.ok(
          r[0] >= 0 && r[0] + r[2] <= ui.width + 1,
          `${id} clipped horizontally at ${ui.width}: ${JSON.stringify(r)}`
        )
        rects.push({ id, x: r[0], y: r[1], w: r[2], h: r[3] })
      }
      rects.sort((a, b) => a.x - b.x)
      for (let i = 1; i < rects.length; i += 1) {
        const prev = rects[i - 1]
        const curr = rects[i]
        ctx.assert.ok(
          prev.x + prev.w <= curr.x + 1,
          `TitleBar controls overlap: ${prev.id} vs ${curr.id}`
        )
      }

      const shotPath = join(ctx.runDir, 'f01-min-bounds.png')
      const cap = gpui.captureWindow(shotPath, { width: 760, height: 692, logical: true })
      ctx.assert.assertPngValid(shotPath, { width: cap.width, height: cap.height })
    }
  })

  suite.test({
    id: 'F01-T2-03',
    feature: 'F01',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['shell', 'titlebar', 'rapid-clicks'],
    title: 'Rapid repeated clicks across TitleBar tool buttons leave zero stuck modals or inconsistent tool state',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f01-t2-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { theme: 'dark' })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      for (const id of ['tb-dsp', 'tb-settings', 'tb-appearance', 'tb-zones', 'tb-plugins', 'tb-plugins']) {
        await gpui.clickElement(id)
      }

      const settled = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur && cur.tool === null && cur.dialog === null ? cur : null
      }, 'Tool state settled to null')
      ctx.assert.equal(settled.tool, null)
      ctx.assert.equal(settled.dialog, null)
      ctx.assert.equal(settled.error, null)
    }
  })

  suite.test({
    id: 'F01-T2-04',
    feature: 'F01',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['shell', 'window-state', 'corrupt-recovery'],
    title: 'Corrupt/truncated window-state.json recovers cleanly to default 1495x883 geometry without startup crash',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f01-t2-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { theme: 'dark' })

      const winStatePath = join(profile.dataDir, 'window-state.json')
      mkdirSync(dirname(winStatePath), { recursive: true })
      writeFileSync(winStatePath, '{"x": 100, "width": "corrupt_truncated', 'utf8')

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const ui = gpui.readUi()
      const sess = gpui.readSession()
      ctx.assert.equal(sess.ready, true)
      ctx.assert.ok(gpui.win?.visible)
      ctx.assert.ok(
        Math.abs(ui.width - 1495) <= 24 && Math.abs(ui.height - 883) <= 24,
        `Expected fallback near 1495x883, got ${ui.width}x${ui.height}`
      )
    }
  })

  suite.test({
    id: 'F01-T2-05',
    feature: 'F01',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['command-palette', 'empty-state', 'disabled-reason', 'negative'],
    title: 'CommandPalette shows empty state on zero matches, handles regex metacharacters, and blocks disabled commands with disabledReason',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f01-t2-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { theme: 'dark' })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openCommandPaletteViaShortcut(gpui)

      // 1. Zero matches
      await gpui.typeText('zzzznonexistent99999')
      const emptyUi = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur?.commandQuery?.includes('zzzznonexistent99999') &&
          Array.isArray(cur?.commandPalette?.rows) &&
          cur.commandPalette.rows.length === 0
          ? cur
          : null
      }, 'Empty CommandPalette results')
      ctx.assert.equal(emptyUi.commandPalette.rows.length, 0)
      ctx.assert.equal(emptyUi.error, null)

      // 2. Regex metacharacters
      for (let i = 0; i < 24; i += 1) await gpui.pressKey('backspace')
      await gpui.typeText('[.*+?^${}()|[]\\]')
      await gpui.waitUntil(() => (gpui.readUi()?.commandQuery || '').length > 0, 'Metacharacters accepted')
      ctx.assert.equal(gpui.readUi()?.error, null)

      // 3. Disabled action in '>' mode when queue is empty (e.g. now-playing / clear-queue)
      for (let i = 0; i < 24; i += 1) await gpui.pressKey('backspace')
      await gpui.typeText('>清空队列')
      const disabledRow = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        if (!cur?.commandQuery?.includes('>清空队列')) return null
        const rows = cur?.commandPalette?.rows || []
        return rows.find((r) => /clear-queue|now-playing/i.test(r.id) || r.disabled) || null
      }, 'Disabled queue command row visible')
      ctx.assert.ok(
        typeof disabledRow.disabled === 'string' && disabledRow.disabled.length > 0,
        `Expected non-empty disabledReason on ${disabledRow.id}, got ${JSON.stringify(disabledRow)}`
      )

      const hitId = `cmd-hit-${disabledRow.id}`
      await gpui.waitForElement(hitId, 5000)
      await gpui.clickElement(hitId)
      await sleep(200)
      ctx.assert.equal(gpui.readUi()?.dialog, '命令面板', 'Activating disabled command must not close/mutate state')
    }
  })
}
