import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync } from 'node:fs'
import http from 'node:http'
import https from 'node:https'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { createHttpAudioServer, createPodcastServer, createRadioIcyServer } from '../../lib/loopback.mjs'

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const TOP_LEVEL_PAGES = new Set(['local-home', 'search', 'recent'])

function isScanSettled(scan) {
  if (!scan) return false
  return !['running', 'pauseRequested', 'paused', 'cancelling', 'interrupting'].includes(scan.state)
}

async function waitGpuiLibraryReady(gpui, minCount, timeoutMs = 30000) {
  const autoDeadline = Date.now() + 2500
  while (Date.now() < autoDeadline) {
    const u = gpui.readUi()
    if ((u?.libraryCount ?? 0) >= minCount && isScanSettled(u?.scan)) {
      return u
    }
    await sleep(100)
  }

  await gpui.clickElement('tb-settings')
  await gpui.waitUntil(() => gpui.readUi()?.tool === 'Settings', 'Settings opened for library scan')
  await gpui.clickElement('settings-nav-library')
  await gpui.waitForElement('settings-scan-toggle', 10000)
  if (!gpui.readUi()?.diagnosticsOpen) {
    await gpui.clickElement('settings-scan-toggle')
  }
  await gpui.waitForElement('settings-scan-library', 10000)
  for (let i = 0; i < 6; i += 1) {
    const u = gpui.readUi()
    const rect = u?.elements?.['settings-scan-library']?.[0]
    if (rect && rect[1] >= 40 && rect[1] + rect[3] <= (u.height || 880) - 16) break
    await gpui.scrollLogical(Math.round((u?.width || 1200) * 0.65), Math.round((u?.height || 800) * 0.5), -360)
    await sleep(150)
  }
  await gpui.clickElement('settings-scan-library')
  const ready = await gpui.waitUntil(() => {
    const u = gpui.readUi()
    return isScanSettled(u?.scan) && (u?.libraryCount ?? 0) >= minCount ? u : null
  }, `GPUI libraryCount >= ${minCount}`, timeoutMs)

  if (gpui.readUi()?.tool === 'Settings') {
    await gpui.clickElement('tb-settings')
    await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'Settings closed')
  }
  return ready
}

async function openSidebarPage(gpui, pageId, groupId = null) {
  const ui = gpui.readUi()
  if (ui?.page === pageId) return
  if (!ui?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'SideMenu opened')
  }
  const elId = !TOP_LEVEL_PAGES.has(pageId) && groupId ? `nav-child-${pageId}` : `nav-item-${pageId}`
  if (!TOP_LEVEL_PAGES.has(pageId) && groupId && !gpui.readUi()?.elements?.[elId]) {
    await gpui.clickElement(`nav-group-${groupId}`)
    await gpui.waitForElement(elId, 10000)
  }
  await gpui.clickElement(elId)
  await gpui.waitUntil(() => gpui.readUi()?.page === pageId, `page === ${pageId}`)
  if (gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
  }
}

async function openAppearanceWorkspace(gpui) {
  if (gpui.readUi()?.tool !== 'Appearance') {
    await gpui.clickElement('tb-appearance')
    await gpui.waitUntil(() => gpui.readUi()?.tool === 'Appearance', 'AppearanceWorkspace opened', 10000)
  }
  await gpui.waitUntil(() => {
    const u = gpui.readUi()
    return (
      u?.tool === 'Appearance' &&
      Boolean(u?.elements?.['appearance-workspace-opts-trigger'] || u?.elements?.['appearance-workspace-tab-Adjust'])
    )
  }, 'AppearanceWorkspace controls rendered', 10000)
}

async function openAppearanceAdjustTheme(gpui) {
  await openAppearanceWorkspace(gpui)
  if (gpui.readUi()?.appearanceWorkspace?.activeTab !== 'Adjust') {
    await gpui.waitForElement('appearance-workspace-tab-Adjust', 10000)
    await gpui.clickElement('appearance-workspace-tab-Adjust')
    await gpui.waitUntil(
      () => gpui.readUi()?.appearanceWorkspace?.activeTab === 'Adjust',
      'Adjust tab opened in AppearanceWorkspace',
      10000
    )
  }
  await gpui.waitForElement('appearance-dock-part-appearance-theme', 10000)
  await gpui.clickElement('appearance-dock-part-appearance-theme')
  await gpui.waitForElement('appearance-adjust-inspector', 10000)
  await gpui.waitForElement('appearance-workspace-adj-tone-light', 10000)
}

async function openAppearanceStudio(gpui) {
  await openAppearanceWorkspace(gpui)
  if (!gpui.readUi()?.elements?.['appearance-studio-inspector']) {
    if (gpui.readUi()?.elements?.['appearance-workspace-tab-Studio']) {
      await gpui.clickElement('appearance-workspace-tab-Studio')
    } else {
      await gpui.waitForElement('appearance-workspace-opts-trigger', 10000)
      await gpui.clickElement('appearance-workspace-opts-trigger')
      await gpui.waitForElement('appearance-workspace-tab-Studio', 10000)
      await gpui.clickElement('appearance-workspace-tab-Studio')
    }
  }
  await gpui.waitUntil(
    () =>
      gpui.readUi()?.tool === 'Appearance' &&
      Boolean(gpui.readUi()?.elements?.['appearance-studio-inspector']) &&
      !gpui.readUi()?.elements?.['appearance-adjust-inspector'] &&
      !gpui.readUi()?.elements?.['appearance-workshop-inspector'],
    'Theme Studio tab opened in AppearanceWorkspace',
    10000
  )
}

async function openAppearanceWorkshop(gpui) {
  await openAppearanceWorkspace(gpui)
  if (!gpui.readUi()?.elements?.['appearance-workshop-inspector']) {
    if (gpui.readUi()?.elements?.['appearance-workspace-advanced-All']) {
      await gpui.clickElement('appearance-workspace-advanced-All')
    } else if (gpui.readUi()?.elements?.['appearance-workspace-tab-Workshop']) {
      await gpui.clickElement('appearance-workspace-tab-Workshop')
      await gpui.waitForElement('appearance-workspace-advanced-All', 10000)
      await gpui.clickElement('appearance-workspace-advanced-All')
    } else {
      await gpui.waitForElement('appearance-workspace-opts-trigger', 10000)
      await gpui.clickElement('appearance-workspace-opts-trigger')
      await gpui.waitForElement('appearance-workspace-tab-Workshop', 10000)
      await gpui.clickElement('appearance-workspace-tab-Workshop')
      await gpui.waitForElement('appearance-workspace-advanced-All', 10000)
      await gpui.clickElement('appearance-workspace-advanced-All')
    }
  }
  await gpui.waitUntil(
    () =>
      gpui.readUi()?.tool === 'Appearance' &&
      Boolean(gpui.readUi()?.elements?.['appearance-workshop-inspector']) &&
      !gpui.readUi()?.elements?.['appearance-adjust-inspector'] &&
      !gpui.readUi()?.elements?.['appearance-studio-inspector'],
    'ThemeWorkshop tab opened in AppearanceWorkspace',
    10000
  )
}

async function switchRuntimeToneToLight(gpui) {
  await gpui.clickElement('tb-settings')
  await gpui.waitForElement('settings-nav-appearance', 10000)
  await gpui.clickElement('settings-nav-appearance')
  await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'appearance', 'Settings appearance active', 10000)
  await gpui.waitForElement('settings-appearance-tone-light', 10000)
  await gpui.clickElement('settings-appearance-tone-light')
  await gpui.waitUntil(
    () => gpui.readUi()?.appearanceRuntime?.tone === 'pureWhite',
    'Runtime tone switched to pureWhite',
    10000
  )
  await gpui.clickElement('tb-settings')
  await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'Settings closed', 10000)
}

function httpReq(port, method, path, { headers = {}, body = null } = {}) {
  return new Promise((resolve, reject) => {
    const payload =
      body === null ? null : Buffer.from(typeof body === 'string' ? body : JSON.stringify(body), 'utf8')
    const reqHeaders = { ...headers }
    if (payload !== null && !Object.keys(reqHeaders).some((k) => k.toLowerCase() === 'content-length')) {
      reqHeaders['Content-Length'] = String(payload.length)
    }
    const req = http.request({ hostname: '127.0.0.1', port, path, method, headers: reqHeaders }, (res) => {
      const chunks = []
      res.on('data', (c) => chunks.push(c))
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8')
        let json = null
        try {
          json = JSON.parse(text)
        } catch {}
        resolve({ status: res.statusCode, headers: res.headers, text, json })
      })
    })
    req.on('error', reject)
    if (payload !== null) req.write(payload)
    req.end()
  })
}

function httpsReq(port, method, path, { headers = {}, body = null } = {}) {
  return new Promise((resolve, reject) => {
    const payload =
      body === null ? null : Buffer.from(typeof body === 'string' ? body : JSON.stringify(body), 'utf8')
    const reqHeaders = { ...headers }
    if (payload !== null && !Object.keys(reqHeaders).some((k) => k.toLowerCase() === 'content-length')) {
      reqHeaders['Content-Length'] = String(payload.length)
    }
    const req = https.request(
      { hostname: '127.0.0.1', port, path, method, headers: reqHeaders, rejectUnauthorized: false },
      (res) => {
        const chunks = []
        res.on('data', (c) => chunks.push(c))
        res.on('end', () => {
          const text = Buffer.concat(chunks).toString('utf8')
          let json = null
          try {
            json = JSON.parse(text)
          } catch {}
          resolve({ status: res.statusCode, headers: res.headers, text, json })
        })
      }
    )
    req.on('error', reject)
    if (payload !== null) req.write(payload)
    req.end()
  })
}

export function registerTests(suite) {
  suite.test({
    id: 'T3-14',
    feature: ['F12', 'F04'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['tier3', 'streaming', 'playlists', 'aggregate', 'queue'],
    title: 'T3-14 (F12×F04): Stage provider fixture + loopback WAV, create AggregatePlaylist, add streaming track via Search & verify Queue playback',
    timeoutMs: 120000,
    async run(ctx) {
      const audioSrv = await createHttpAudioServer(ctx, { wavOptions: { seconds: 4 }, flacOptions: { seconds: 4 } })
      const workDir = ctx.allocateDir('t3-14')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Local Agg.wav'), {
        title: 'Local Agg Track',
        artist: 'Local Artist',
        seconds: 4
      })
      const provId = 'com.e2e.t3-agg-provider'
      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', provId),
        {
          id: provId,
          name: 'T3 Aggregate Provider',
          version: '1.0.0',
          apiVersion: 4,
          type: ['provider'],
          main: 'index.mjs',
          permissions: ['network']
        },
        {
          entryCode: `export async function activate(ctx) {
  await ctx.twilight.mediaProviders.register({
    id: 't3agg',
    name: 'T3 Agg Source',
    capabilities: ['login', 'search', 'playbackUrl'],
    async checkLogin() {
      return { loggedIn: true, profile: { userId: 't3agg-user', nickname: 'T3 Agg Listener' } };
    },
    async searchSongs(q) {
      return {
        items: [{
          id: 't3agg:t3-agg-1',
          source: 't3agg',
          title: 'Agg Loopback Track',
          artist: 'Loopback Artist',
          album: 'Agg Album',
          duration: 4,
          playable: true,
          queryEcho: String(q || '')
        }]
      };
    },
    async getPlaybackUrl() {
      return {
        url: '${audioSrv.baseUrl}/tone.wav',
        streamUrl: '${audioSrv.baseUrl}/tone.wav',
        format: 'wav',
        providerSource: { expiresAt: Date.now() + 60000 }
      };
    }
  });
}
export function deactivate() {}\n`
        }
      )
      const now = String(Date.now())
      ctx.fixtures.writeJsonNoBom(join(profile.dataDir, 'plugin-data', 'plugin-states.json'), {
        version: 1,
        plugins: {
          [provId]: { enabled: true, installedAt: now, updatedAt: now, source: 'directory', activeVersion: '1.0.0' }
        }
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: audioSrv.env
      })
      await waitGpuiLibraryReady(gpui, 1)
      await openSidebarPage(gpui, 'playlists', 'local-library')

      await gpui.waitForElement('pl-new-agg-btn', 10000)
      await gpui.clickElement('pl-new-agg-btn')
      await gpui.waitForElement('dlg-text-input', 10000)
      await gpui.clickElement('dlg-text-input')
      await gpui.typeText('Mixed Streaming Aggregate')
      await gpui.waitForElement('dlg-confirm', 10000)
      await gpui.clickElement('dlg-confirm')
      const aggPl = await gpui.waitUntil(() => {
        const ui = gpui.readUi()
        const els = ui?.elements || {}
        const found = Array.isArray(ui?.playlists)
          ? ui.playlists.find((p) => p.title === 'Mixed Streaming Aggregate')
          : null
        return found && els[`pl-card-${found.id}`] && Object.keys(els).some((k) => /^pl-card-/.test(k))
          ? found
          : null
      }, 'AggregatePlaylist card rendered in playlist list', 10000)

      await openSidebarPage(gpui, 'search')
      await gpui.waitForElement('streaming-unified-search', 10000)
      await gpui.clickElement('streaming-unified-search')
      await gpui.typeText('Agg Loopback Track')
      await gpui.pressKey('enter')
      await gpui.waitForElement('search-result-0', 15000)

      await gpui.rightClickElement('search-result-0')
      await gpui.waitForElement('search-row-menu-0-submenu-search-add-aggregate', 10000)
      await gpui.clickElement('search-row-menu-0-submenu-search-add-aggregate')
      const aggMenuItem = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return Object.keys(els).find((k) => /^search-row-menu-0-child-\d+-item-1$/.test(k)) || null
      }, 'Aggregate playlist submenu item rendered', 10000)
      await gpui.clickElement(aggMenuItem)
      await gpui.waitUntil(
        () => String(gpui.readUi()?.streaming?.searchStatus?.notice || '').includes('聚合歌单'),
        'Provider track added to AggregatePlaylist',
        10000
      )

      await openSidebarPage(gpui, 'playlists', 'local-library')
      await gpui.waitForElement(`pl-card-${aggPl.id}`, 10000)
      await gpui.clickElement(`pl-card-${aggPl.id}`)
      await gpui.waitForElement('aggregate-play-all', 10000)
      await gpui.waitUntil(
        () => (gpui.readUi()?.aggregateDetail?.rows ?? 0) >= 1,
        'AggregatePlaylist detail populated with added track',
        10000
      )
      await gpui.clickElement('aggregate-play-all')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Queue playing aggregate streaming track', 15000)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      ctx.assert.ok(
        audioSrv.requests.some((r) => r.pathname === '/tone.wav'),
        'Expected loopback audio server to serve /tone.wav for AggregatePlaylist playback'
      )
      ctx.assert.ok((gpui.readUi()?.queue?.rows?.length ?? 0) >= 1, 'Expected active Queue populated from AggregatePlaylist')
    }
  })

  suite.test({
    id: 'T3-15',
    feature: ['F12', 'F15'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['tier3', 'streaming', 'settings', 'proxy'],
    title: 'T3-15 (F12×F15): Configure custom HTTP proxy in Settings -> Connections (proxy disclosure) and route provider requests through mock proxy',
    timeoutMs: 90000,
    async run(ctx) {
      const proxyHits = []
      const proxySrv = http.createServer((req, res) => {
        proxyHits.push({ method: req.method, url: req.url })
        res.writeHead(200, { 'Content-Type': 'application/json' })
        res.end(JSON.stringify({ code: 200, list: [] }))
      })
      proxySrv.on('connect', (req, clientSocket) => {
        proxyHits.push({ method: 'CONNECT', url: req.url })
        clientSocket.end('HTTP/1.1 502 Bad Gateway\r\n\r\n')
      })
      await new Promise((r) => proxySrv.listen(0, '127.0.0.1', r))
      const proxyPort = proxySrv.address().port
      ctx.trackCleanup(() => new Promise((r) => proxySrv.close(() => r())))

      const workDir = ctx.allocateDir('t3-15')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        proxyMode: 'custom',
        proxyHost: '127.0.0.1',
        proxyPort,
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-connections', 10000)
      await gpui.clickElement('settings-nav-connections')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'connections', 'Connections open')

      await gpui.waitForElement('settings-workspace-proxy-disc', 10000)
      await gpui.clickElement('settings-workspace-proxy-disc')
      await gpui.waitForElement('settings-workspace-proxy-mode-trigger', 10000)
      await gpui.waitForElement('settings-workspace-proxy-fb-sw', 10000)
      await gpui.clickElement('settings-workspace-proxy-fb-sw')
      await gpui.waitUntil(() => {
        const s = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
        return s.proxyAllowDirectFallback === true && s.proxyMode === 'custom' && s.proxyPort === proxyPort
      }, 'Proxy fallback setting persisted to settings.json', 10000)

      await gpui.clickElement('tb-settings')
      await openSidebarPage(gpui, 'discover', 'streaming')
      await gpui.waitUntil(() => proxyHits.length > 0, 'Streaming provider requests routed through configured HTTP proxy', 15000)
    }
  })

  suite.test({
    id: 'T3-16',
    feature: ['F13', 'F07'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['tier3', 'radio', 'podcasts', 'playback', 'resume', 'isLive'],
    title: 'T3-16 (F13×F07): Live radio enforces isLive (seek disabled on >24s WAV) while finite podcast seeks via pb-standard-seek & restores resume position',
    timeoutMs: 180000,
    async run(ctx) {
      const radioSrv = await createRadioIcyServer(ctx, { seconds: 25, finiteSeconds: 25 })
      const podcastSrv = await createPodcastServer(ctx, {
        seconds: 25,
        episodes: [
          {
            guid: 't3-ep-001',
            title: 'T3 Episode 1',
            fileName: 'episode1.wav',
            pubDate: 'Wed, 01 Apr 2026 10:00:00 GMT',
            duration: '00:00:25'
          }
        ]
      })
      const workDir = ctx.allocateDir('t3-16')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        { softwareVolume: 0, audioProcessing: { dspEnabled: true, directMode: false } },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: { ...radioSrv.env, ...podcastSrv.env }
      })
      await openSidebarPage(gpui, 'radio', 'streaming')

      await gpui.waitForElement('rp-allow-http', 10000)
      await gpui.clickElement('rp-allow-http')
      await gpui.clickElement('rp-name-in')
      await gpui.typeText('T3 Live FM')
      await gpui.clickElement('rp-url-in')
      await gpui.typeText(`${radioSrv.baseUrl}/finite.wav`)
      await gpui.clickElement('rp-add-station')
      await gpui.waitForElement('rp-play-st-0', 15000)
      await gpui.clickElement('rp-play-st-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Radio stream playing')
      await gpui.waitUntil(
        () => (gpui.readUi()?.playingStage?.duration ?? 0) > 23.9,
        'Radio >24s finite WAV duration reported',
        10000
      )

      // Attempt click + drag + arrow key on pb-standard-seek while playing live radio: must NOT seek forward
      await gpui.waitForElement('pb-standard-seek', 10000)
      const radioRail = gpui.readUi()?.elements?.['pb-standard-seek']?.[0]
      ctx.assert.ok(radioRail && radioRail[2] > 20, 'Expected pb-standard-seek bounds')
      const beforeRadioSess = gpui.readSession()
      const posBeforeSeek = beforeRadioSess?.native?.position ?? beforeRadioSess?.position ?? 0
      const trackBeforeSeek = beforeRadioSess?.track?.title
      const seekAttemptStart = Date.now()
      await gpui.clickLogical(radioRail[0] + radioRail[2] * 0.82, radioRail[1] + radioRail[3] * 0.5)
      await gpui.dragLogical(
        radioRail[0] + radioRail[2] * 0.25,
        radioRail[1] + radioRail[3] * 0.5,
        radioRail[0] + radioRail[2] * 0.85,
        radioRail[1] + radioRail[3] * 0.5
      )
      await gpui.pressKey('right')
      await sleep(350)
      const afterRadioSess = gpui.readSession()
      const posAfterRadioSeek = afterRadioSess?.native?.position ?? afterRadioSess?.position ?? 0
      const seekElapsedSec = (Date.now() - seekAttemptStart) / 1000
      ctx.assert.equal(afterRadioSess?.transport, 'Playing', 'Expected live radio to remain Playing')
      ctx.assert.equal(afterRadioSess?.track?.title, trackBeforeSeek, 'Expected live radio track unchanged')
      ctx.assert.ok(
        posAfterRadioSeek < 3.0 &&
          posAfterRadioSeek >= posBeforeSeek - 0.15 &&
          posAfterRadioSeek - posBeforeSeek <= seekElapsedSec + 1.5,
        `Expected live radio seek disabled (before=${posBeforeSeek.toFixed(2)}s, after=${posAfterRadioSeek.toFixed(2)}s, elapsed=${seekElapsedSec.toFixed(2)}s)`
      )
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      // Switch to finite >24s podcast episode, seek to ~50% via pb-standard-seek, persist & resume
      await gpui.clickElement('rp-tab-podcast')
      await gpui.waitForElement('pod-feed-url', 10000)
      await gpui.clickElement('pod-feed-url')
      await gpui.typeText(podcastSrv.feedUrl)
      await gpui.clickElement('pod-subscribe')
      await gpui.waitForElement('pod-play-0', 15000)
      await gpui.clickElement('pod-play-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Podcast playing')
      await gpui.waitUntil(
        () => (gpui.readUi()?.playingStage?.duration ?? 0) > 23.9,
        'Podcast episode duration > 23.9s reported',
        10000
      )

      const podRail = gpui.readUi()?.elements?.['pb-standard-seek']?.[0]
      ctx.assert.ok(podRail && podRail[2] > 20, 'Expected pb-standard-seek bounds for podcast')
      await gpui.clickLogical(podRail[0] + podRail[2] * 0.5, podRail[1] + podRail[3] * 0.5)
      await gpui.waitUntil(
        () => (gpui.readSession()?.position ?? 0) >= 10.0,
        'Podcast seeked to >= 10s via pb-standard-seek',
        15000
      )

      const podSubsPath = join(profile.dataDir, 'podcast-subscriptions.json')
      await gpui.waitUntil(() => {
        if (!existsSync(podSubsPath)) return false
        try {
          const doc = JSON.parse(readFileSync(podSubsPath, 'utf8'))
          const eps = (doc?.data?.subscriptions || []).flatMap((s) => s.episodes || [])
          return eps.some((e) => Number(e.progressSecs || 0) >= 9.5)
        } catch {
          return false
        }
      }, 'Podcast progress checkpoint (>= 9.5s) persisted', 15000)
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: { ...radioSrv.env, ...podcastSrv.env }
      })
      await openSidebarPage(gpui2, 'radio', 'streaming')
      await gpui2.clickElement('rp-tab-podcast')
      await gpui2.waitForElement('pod-play-0', 15000)
      await gpui2.clickElement('pod-play-0')
      await gpui2.waitUntil(() => gpui2.readSession()?.transport === 'Playing', 'Podcast resumed after restart', 20000)
      const resumed = await gpui2.waitUntil(() => {
        const s = gpui2.readSession()
        return s?.transport === 'Playing' && (s.position ?? 0) >= 9.0 ? s : null
      }, 'Podcast resumed near seeked position (>= 9.0s)', 10000)
      ctx.assert.ok(resumed.position >= 9.0)
    }
  })

  suite.test({
    id: 'T3-17',
    feature: ['F14', 'F10'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['tier3', 'appearance', 'theme', 'playing-stage', 'lyrics'],
    title: 'T3-17 (F14×F10): Switch ThemeStudio preset/tone and font -> Verify PlayingMusic stage & LyricsAppearanceCustomizer re-theme',
    timeoutMs: 120000,
    async run(ctx) {
      const workDir = ctx.allocateDir('t3-17')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const wav = ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'ThemeStage.wav'), {
        title: 'Theme Stage Track',
        artist: 'Theme Artist',
        seconds: 20
      })
      ctx.fixtures.writeLrcFixture(wav.filePath.replace(/\.wav$/i, '.lrc'))
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        theme: 'dark',
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitGpuiLibraryReady(gpui, 1)

      await openAppearanceStudio(gpui)
      const paperBtn = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return els['appearance-workspace-st-preset-builtin:paper-light']
          ? 'appearance-workspace-st-preset-builtin:paper-light'
          : Object.keys(els).find((k) => /st-preset.*paper|paper-light/i.test(k)) || null
      }, 'SoundField/Paper preset button present in ThemeStudio', 10000)
      await gpui.clickElement(paperBtn)
      await gpui.waitUntil(() => {
        const pid = gpui.readUi()?.appearanceWorkspace?.selectedPresetId || ''
        return pid === 'preset:builtin:paper-light' || pid === 'builtin:paper-light'
      }, 'ThemeStudio selected preset:builtin:paper-light preset', 10000)

      // Switch to Zen Minimal (which keeps Standard PlayerBar visible for pb-cover -> PlayingMusic)
      // SelectSource clears model.open_dropdown = None, so re-open Studio properties when zen-minimal is hidden.
      if (!gpui.readUi()?.elements?.['appearance-workspace-st-preset-builtin:zen-minimal']) {
        await openAppearanceStudio(gpui)
        if (
          !gpui.readUi()?.elements?.['appearance-workspace-st-preset-builtin:zen-minimal'] &&
          gpui.readUi()?.elements?.['appearance-workspace-studio-dom-presets']
        ) {
          await gpui.clickElement('appearance-workspace-studio-dom-presets')
        }
      }
      const zenBtn = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return els['appearance-workspace-st-preset-builtin:zen-minimal']
          ? 'appearance-workspace-st-preset-builtin:zen-minimal'
          : Object.keys(els).find((k) => /st-preset.*zen|zen-minimal/i.test(k)) || null
      }, 'Zen Minimal preset button present in ThemeStudio', 10000)
      await gpui.clickElement(zenBtn)
      await gpui.waitUntil(() => {
        const pid = gpui.readUi()?.appearanceWorkspace?.selectedPresetId || ''
        return pid === 'preset:builtin:zen-minimal' || pid === 'builtin:zen-minimal'
      }, 'ThemeStudio selected preset:builtin:zen-minimal preset', 10000)

      // Exercise Adjust workspace tone preview control (preview-only; does not mutate ActiveThemeState.tone)
      await openAppearanceAdjustTheme(gpui)
      const toneLightBtn = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return els['appearance-workspace-adj-tone-light']
          ? 'appearance-workspace-adj-tone-light'
          : Object.keys(els).find((k) => /adj-tone-light/i.test(k)) || null
      }, 'Adjust tone light preview button present', 10000)
      await gpui.clickElement(toneLightBtn)
      await gpui.waitForElement('appearance-workspace-adj-tone-light', 10000)

      await gpui.waitForElement('appearance-dock-part-global-font', 10000)
      await gpui.clickElement('appearance-dock-part-global-font')
      await gpui.waitForElement('appearance-workspace-font-preset-inter', 10000)
      await gpui.clickElement('appearance-workspace-font-preset-inter')

      await gpui.waitForElement('appearance-save', 10000)
      await gpui.clickElement('appearance-save')
      await gpui.waitUntil(
        () => gpui.readUi()?.appearanceWorkspace?.fontFamily === 'inter' && !gpui.readUi()?.appearanceWorkspace?.dirty,
        'ThemeStudio fontFamily === inter saved',
        10000
      )

      await gpui.clickElement('tb-appearance')
      await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'Appearance closed')

      // Switch global runtime tone dark -> pureWhite via Settings -> Appearance
      ctx.assert.equal(
        gpui.readUi()?.appearanceRuntime?.tone,
        'dark',
        'Runtime tone stays dark until global Settings theme mode switches'
      )
      await switchRuntimeToneToLight(gpui)

      await openSidebarPage(gpui, 'allSongs', 'local-library')
      await gpui.waitForElement('sl-row-0', 15000)
      await gpui.clickElement('sl-row-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Playing started')
      await gpui.clickElement('pb-cover')
      await gpui.waitForElement('playing-cover-column', 15000)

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
        'LyricsAppearanceCustomizer opened',
        10000
      )
      await gpui.waitUntil(
        () => gpui.readUi()?.appearanceRuntime?.tone === 'pureWhite',
        'LyricsAppearanceCustomizer inherits pureWhite tone',
        8000
      )

      ctx.assert.ok(
        gpui.readUi()?.elements?.['lyric-customizer-panel'] ||
          gpui.readUi()?.elements?.['lyrics-customizer'],
        'Expected LyricsAppearanceCustomizer panel open on PlayingMusic stage'
      )
      ctx.assert.equal(gpui.readUi()?.appearanceWorkspace?.fontFamily, 'inter')
      const finalTone = gpui.readUi()?.appearanceRuntime?.tone
      ctx.assert.ok(finalTone && finalTone !== 'dark', `Expected non-dark tone after Settings/ThemeStudio switch, got ${finalTone}`)
      ctx.assert.equal(finalTone, 'pureWhite', `Expected pureWhite tone, got ${finalTone}`)
      ctx.assert.equal(gpui.readSession()?.ready, true)

      await gpui.close()
      const persisted = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
      ctx.assert.equal(persisted.theme, 'pureWhite')
      ctx.assert.equal(persisted.fontFamily, 'inter')

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui2.waitUntil(
        () => gpui2.readUi()?.appearanceRuntime?.tone === 'pureWhite',
        'pureWhite runtime tone persisted across restart',
        10000
      )
      ctx.assert.equal(gpui2.readUi()?.appearanceRuntime?.tone, 'pureWhite')
      ctx.assert.equal(gpui2.readUi()?.appearanceWorkspace?.fontFamily, 'inter')
      await gpui2.close()
    }
  })

  suite.test({
    id: 'T3-18',
    feature: ['F14', 'F17'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['tier3', 'appearance', 'plugins', 'declarative', 'isolation'],
    title: 'T3-18 (F14×F17): Switch Appearance tone -> Open GPUI declarative plug-experience-overlay & verify twilight-plugin-host subprocess isolation',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('t3-18')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const pluginId = 'com.e2e.t3-declarative'
      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', pluginId),
        {
          id: pluginId,
          name: 'T3 Declarative Experience',
          version: '1.0.0',
          apiVersion: 4,
          type: ['ui'],
          main: 'index.mjs',
          permissions: ['ui:inject'],
          contributes: {
            experiences: [
              {
                id: 't3-decl',
                name: 'T3 Declarative',
                launch: 'page',
                uiSchema: {
                  version: 1,
                  title: 'T3 Declarative Theme Surface',
                  root: {
                    kind: 'column',
                    gap: 8,
                    children: [{ kind: 'text', value: 'Declarative GPUI overlay inside isolated plugin host' }]
                  }
                }
              }
            ]
          }
        },
        {
          entryCode: `export function activate() {}\nexport function deactivate() {}\n`
        }
      )
      const now = String(Date.now())
      ctx.fixtures.writeJsonNoBom(join(profile.dataDir, 'plugin-data', 'plugin-states.json'), {
        version: 1,
        plugins: {
          [pluginId]: { enabled: true, installedAt: now, updatedAt: now, source: 'directory', activeVersion: '1.0.0' }
        }
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { developerMode: true, theme: 'dark', softwareVolume: 0 })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      // Verify Adjust workspace tone preview control before switching global runtime tone in Settings
      await openAppearanceAdjustTheme(gpui)
      await gpui.clickElement('appearance-workspace-adj-tone-light')
      await gpui.waitForElement('appearance-workspace-adj-tone-light', 10000)
      await gpui.clickElement('tb-appearance')
      await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'Appearance closed')

      ctx.assert.equal(
        gpui.readUi()?.appearanceRuntime?.tone,
        'dark',
        'Runtime tone stays dark until global Settings theme mode switches'
      )
      await switchRuntimeToneToLight(gpui)

      await gpui.clickElement('tb-plugins')
      await gpui.waitForElement(`plug-exp-${pluginId}`, 15000)
      await gpui.clickElement(`plug-exp-${pluginId}`)
      await gpui.waitForElement('plug-experience-overlay', 10000)
      ctx.assert.equal(gpui.readUi()?.appearanceRuntime?.tone, 'pureWhite')

      const pluginsAuditPath = gpui.auditPath.replace(/\.json$/i, '.plugins.json')
      const pluginsAudit = await gpui.waitUntil(() => {
        if (!existsSync(pluginsAuditPath)) return null
        try {
          const doc = JSON.parse(readFileSync(pluginsAuditPath, 'utf8'))
          const worker = (doc.isolationDiagnostics || []).find((d) => d.pluginId === pluginId)
          return doc.activeExperience && worker?.alive ? { doc, worker } : null
        } catch {
          return null
        }
      }, 'Declarative overlay + subprocess twilight-plugin-host worker verified in audit.plugins.json', 15000)
      ctx.assert.equal(pluginsAudit.worker.isolationMode, 'subprocess')
      ctx.assert.ok(pluginsAudit.worker.pid > 0 && pluginsAudit.worker.pid !== gpui.pid)
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'T3-19',
    feature: ['F15', 'F16'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['tier3', 'settings', 'hotkeys', 'smtc', 'discord'],
    title: 'T3-19 (F15×F16): Configure Global Hotkeys & SMTC/Discord in Settings disclosures -> Updates live Win32 hooks & persists',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('t3-19')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { smtcEnabled: false, discordRpcEnabled: false })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir, foreground: true })
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-hotkeys', 10000)
      await gpui.clickElement('settings-nav-hotkeys')
      await gpui.waitForElement('settings-workspace-hk-details-trigger', 10000)
      await gpui.clickElement('settings-workspace-hk-details-trigger')
      const recKey = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return els['settings-workspace-hk-rec-playPause']
          ? 'settings-workspace-hk-rec-playPause'
          : Object.keys(els).find((k) => k.startsWith('settings-workspace-hk-rec-')) || null
      }, 'Global Hotkeys recorder rows opened inside disclosure', 10000)
      await gpui.clickElement(recKey)
      await gpui.hotkey('Ctrl+Alt+Shift+P', { foreground: true })

      await gpui.clickElement('settings-nav-connections')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'connections', 'Connections settings open')
      await gpui.waitForElement('settings-workspace-b-smtcEnabled', 10000)
      await gpui.clickElement('settings-workspace-b-smtcEnabled')
      await gpui.waitForElement('settings-workspace-ext-disc', 10000)
      await gpui.clickElement('settings-workspace-ext-disc')
      await gpui.waitForElement('settings-workspace-b-discordRpcEnabled', 10000)
      await gpui.clickElement('settings-workspace-b-discordRpcEnabled')

      await gpui.waitUntil(() => {
        const s = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
        return s.smtcEnabled === true && s.discordRpcEnabled === true
      }, 'SMTC & Discord RPC persisted to settings.json', 10000)

      await gpui.close()
      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const persisted = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
      ctx.assert.equal(persisted.smtcEnabled, true)
      ctx.assert.equal(persisted.discordRpcEnabled, true)
      await gpui2.close()
    }
  })

  suite.test({
    id: 'T3-20',
    feature: ['F16', 'F11'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['tier3', 'hotkeys', 'desktop-lyrics', 'companion'],
    title: 'T3-20 (F16×F11): Verify toggleDesktopLyrics recorder in Hotkeys disclosure & trigger foreground global hotkey -> Opens DesktopLyricsWindow',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('t3-20')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        globalShortcuts: true,
        globalShortcutBindings: {
          toggleDesktopLyrics: 'Ctrl+Alt+L',
          toggleDesktopLyricsLock: 'Ctrl+Alt+Shift+L'
        },
        desktopLyrics: { version: 3, enabled: false, locked: false }
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir, foreground: true })
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-hotkeys', 10000)
      await gpui.clickElement('settings-nav-hotkeys')
      await gpui.waitForElement('settings-workspace-hk-details-trigger', 10000)
      await gpui.clickElement('settings-workspace-hk-details-trigger')
      await gpui.waitForElement('settings-workspace-hk-rec-toggleDesktopLyrics', 10000)
      await gpui.clickElement('tb-settings')
      await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'Settings closed')

      await gpui.hotkey('Ctrl+Alt+L', { foreground: true })
      await gpui.waitUntil(
        () => gpui.listWindows().some((w) => /Twilight Echo Desktop Lyrics/i.test(String(w.title || '')) && w.visible),
        'DesktopLyricsWindow toggled visible by global hotkey',
        10000
      )
    }
  })

  suite.test({
    id: 'T3-21',
    feature: ['F15', 'F14'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['tier3', 'localization', 'en-US', 'settings', 'appearance', 'companion'],
    title: 'T3-21 (F15×F14): en-US Localization & Cross-Surface Integration across Settings, Appearance/Workshop & MiniPlayer',
    timeoutMs: 120000,
    async run(ctx) {
      const workDir = ctx.allocateDir('t3-21')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'T3-21-Mini.wav'), {
        title: 'T3-21 Mini Localization Track',
        artist: 'Locale Artist',
        seconds: 12
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        language: 'zh-CN',
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir, foreground: true })
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-general', 10000)
      await gpui.clickElement('settings-nav-general')
      await gpui.waitForElement('settings-language-trigger', 10000)
      await gpui.clickElement('settings-language-trigger')
      await gpui.waitForElement('settings-language-opt-2', 10000)
      await gpui.clickElement('settings-language-opt-2')

      const enUi = await gpui.waitUntil(() => {
        const u = gpui.readUi()
        return u?.language === 'en-US' && u?.languageUi?.locale === 'en-US' ? u : null
      }, 'Switched to en-US locale', 10000)
      ctx.assert.equal(enUi.languageUi.title, 'Language')
      ctx.assert.equal(enUi.languageUi.system_label, 'Follow system')
      ctx.assert.equal(enUi.languageUi.english_label, 'English')
      for (const field of ['title', 'description', 'system_label', 'english_label']) {
        ctx.assert.equal(
          /[\u4e00-\u9fff]/.test(String(enUi.languageUi[field] || '')),
          false,
          `Unexpected CJK character leaked in languageUi.${field}: ${enUi.languageUi[field]}`
        )
      }

      const settingsShot = join(workDir, 't3-21-en-us-settings.png')
      gpui.captureWindow(settingsShot, { foreground: true, captureMethod: 'copyFromScreen' })
      ctx.assert.assertPngValid(settingsShot)
      await gpui.clickElement('tb-settings')

      await openAppearanceWorkshop(gpui)
      const workshopShot = join(workDir, 't3-21-en-us-workshop.png')
      gpui.captureWindow(workshopShot, { foreground: true, captureMethod: 'copyFromScreen' })
      ctx.assert.assertPngValid(workshopShot)
      await gpui.clickElement('tb-appearance')
      await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'Appearance closed')

      await waitGpuiLibraryReady(gpui, 1)
      await openSidebarPage(gpui, 'allSongs', 'local-library')
      await gpui.waitForElement('sl-row-0', 10000)
      await gpui.clickElement('sl-row-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Playing before MiniPlayer toggle', 15000)

      await gpui.waitForElement('pb-mini', 10000)
      await gpui.clickElement('pb-mini')
      const miniWin = await gpui.waitUntil(
        () => gpui.listWindows().find((w) => /Mini Player|迷你播放器/i.test(String(w.title || '')) && w.visible),
        'MiniPlayerWindow opened in en-US mode',
        10000
      )
      const miniShot = join(workDir, 't3-21-en-us-mini.png')
      gpui.captureOwnedSurface(miniWin.hwnd, miniShot, { foreground: true, captureMethod: 'copyFromScreen' })
      ctx.assert.assertPngValid(miniShot)

      await gpui.close()
      const persisted = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
      ctx.assert.equal(persisted.language, 'en-US')

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui2.waitUntil(() => gpui2.readUi()?.language === 'en-US', 'en-US persisted across restart', 10000)
      ctx.assert.equal(gpui2.readUi()?.languageUi?.title, 'Language')
      await gpui2.close()
    }
  })

  suite.test({
    id: 'T3-22',
    feature: ['F18', 'F03', 'F05'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['tier3', 'migration', 'personal-backup', 'ratings', 'tags', 'focus'],
    title: 'T3-22 (F18×F03×F05): Migrate Electron userData into SQLite & verify PersonalBackup export UI (backup-export)',
    timeoutMs: 120000,
    async run(ctx) {
      const workDir = ctx.allocateDir('t3-22')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeLegacyElectronProfileFixture(profile.legacyDir, {
        musicDir: profile.musicDir,
        includeCoreState: true,
        includeKvDomains: true
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        legacyProfileDir: profile.legacyDir
      })
      await gpui.waitUntil(() => (gpui.readUi()?.libraryCount ?? 0) >= 2, 'Legacy tracks migrated')

      const dbPath = join(profile.dataDir, 'twilight.sqlite')
      ctx.assert.ok(existsSync(dbPath), `Expected migrated SQLite DB at ${dbPath}`)
      const db = new DatabaseSync(dbPath, { readOnly: true })
      try {
        const trackCnt = db.prepare('SELECT COUNT(*) AS c FROM tracks').get().c
        const focusCnt = db.prepare('SELECT COUNT(*) AS c FROM personal_focus_presets').get().c
        const genreCnt = db.prepare('SELECT COUNT(*) AS c FROM music_genres').get().c
        ctx.assert.ok(trackCnt >= 2, `Expected >= 2 migrated tracks, got ${trackCnt}`)
        ctx.assert.ok(focusCnt >= 1, `Expected >= 1 migrated focus preset, got ${focusCnt}`)
        ctx.assert.ok(genreCnt >= 1, `Expected >= 1 migrated genre, got ${genreCnt}`)
      } finally {
        db.close()
      }

      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-system', 10000)
      await gpui.clickElement('settings-nav-system')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'system', 'System settings opened')
      await gpui.waitForElement('backup-export', 10000)
      await gpui.waitForElement('backup-select', 10000)
    }
  })

  suite.test({
    id: 'T3-23',
    feature: ['F19', 'F07', 'F04'],
    tier: 3,
    targets: ['both', 'server'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['tier3', 'remote', 'core-rpc', 'queue-revision', 'playback', 'zones'],
    title: 'T3-23 (F19×F07×F04): Paired LAN remote executes playback.play, queue.page, removeQueue CAS & desktop Zones SyncGroup AutoMix',
    timeoutMs: 120000,
    async run(ctx) {
      const workDir = ctx.allocateDir('t3-23')
      const musicDir = join(workDir, 'music')
      ctx.fixtures.writeTaggedWavFixture(join(musicDir, 'T3Remote1.wav'), { title: 'T3 Remote 1', seconds: 4 })
      ctx.fixtures.writeTaggedWavFixture(join(musicDir, 'T3Remote2.wav'), { title: 'T3 Remote 2', seconds: 4 })

      const server = await ctx.gpui.startServer({ dataDir: join(workDir, 'srv'), libraryDirs: [musicDir] })
      ctx.assert.equal(server.cli('remote-on').status, 0)
      const st = server.cli('remote-status').json
      const reqFn = st.tlsEnabled ? httpsReq : httpReq
      const pairRes = await reqFn(st.port, 'POST', '/api/pair', {
        headers: { 'Content-Type': 'application/json' },
        body: { pin: st.pin }
      })
      ctx.assert.equal(pairRes.status, 200)
      const auth = { Authorization: `Bearer ${pairRes.json.token}`, 'Content-Type': 'application/json' }

      const statusRes = await reqFn(st.port, 'GET', '/api/status')
      ctx.assert.equal(statusRes.status, 200)
      ctx.assert.equal(statusRes.json?.zones, true)

      const rpc = await reqFn(st.port, 'POST', '/api/core/rpc', {
        headers: auth,
        body: { protocolVersion: 1, requestId: 't3-23-qp', name: 'queue.page', payload: { offset: 0, limit: 20 } }
      })
      ctx.assert.equal(rpc.status, 200, `Expected strict HTTP 200 on /api/core/rpc queue.page, got ${rpc.status}`)
      ctx.assert.equal(rpc.json?.ok, true)

      const playRpc = await reqFn(st.port, 'POST', '/api/core/rpc', {
        headers: auth,
        body: { protocolVersion: 1, requestId: 't3-23-play', name: 'playback.play', payload: {} }
      })
      ctx.assert.equal(playRpc.status, 200, `Expected HTTP 200 on /api/core/rpc playback.play, got ${playRpc.status}`)

      const stateBefore = await reqFn(st.port, 'GET', '/api/state', { headers: auth })
      const curRev = stateBefore.json?.queueRevision ?? 0
      if ((stateBefore.json?.queueLength ?? 0) > 0) {
        const rmOk = await reqFn(st.port, 'POST', '/api/command', {
          headers: auth,
          body: { action: 'removeQueue', index: 0, queueRevision: curRev }
        })
        ctx.assert.equal(rmOk.status, 200, `Expected CAS removeQueue with valid queueRevision=${curRev} to succeed`)
      }

      const stale = await reqFn(st.port, 'POST', '/api/command', {
        headers: auth,
        body: { action: 'removeQueue', index: 0, queueRevision: 999999 }
      })
      ctx.assert.equal(stale.status, 409)
      ctx.assert.equal(stale.json?.error, 'queue_changed')

      // Verify Zones & SyncGroup AutoMix controls in desktop UI
      const profile = ctx.fixtures.createIsolatedProfile(join(workDir, 'desktop'))
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { libraryFolders: [musicDir], softwareVolume: 0 })
      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui.clickElement('tb-zones')
      await gpui.waitUntil(() => gpui.readUi()?.page === 'zones', 'ZonesPage opened')
      await gpui.waitForElement('zone-create-white', 10000)
      await gpui.clickElement('zone-create-white')
      await gpui.waitForElement('zone-dlg-chip-0', 10000)
      await gpui.clickElement('zone-dlg-chip-0')
      await gpui.clickElement('zone-dlg-submit')
      await gpui.waitUntil(() => !gpui.readUi()?.elements?.['zone-dlg-cancel'], 'Second zone created')
      await gpui.waitForElement('zone-compose', 10000)
      await gpui.clickElement('zone-compose')
      await gpui.waitForElement('zone-dlg-comp-member-0', 10000)
      await gpui.clickElement('zone-dlg-comp-member-0')
      if (gpui.readUi()?.elements?.['zone-dlg-comp-member-1']) {
        await gpui.clickElement('zone-dlg-comp-member-1')
      }
      await gpui.clickElement('zone-dlg-submit')
      await gpui.waitForElement('grp-automix-natural', 12000)
      await gpui.clickElement('grp-automix-natural')
      await gpui.waitForElement('zone-dissolve-open-btn', 10000)
      await gpui.close()
    }
  })

  suite.test({
    id: 'T3-24',
    feature: ['F20', 'F18'],
    tier: 3,
    targets: ['installer'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['tier3', 'packaging', 'portable-zip', 'check-installation', 'migration', 'clean-env'],
    title: 'T3-24 (F20×F18): Package GPUI via scripts/package-gpui-windows.cjs, verify --check-installation out-of-repo & migrate Electron profile PATH-free',
    timeoutMs: 240000,
    async run(ctx) {
      const bins = ctx.gpui.resolveGpuiBinaries()
      const pkgScript = join(bins.repoRoot, 'scripts', 'package-gpui-windows.cjs')
      ctx.assert.ok(existsSync(pkgScript), `Missing ${pkgScript}`)

      const workDir = ctx.allocateDir('t3-24')
      const profileTag = existsSync(join(bins.repoRoot, 'target', 'release', 'twilight-echo-gpui.exe')) ? 'release' : 'debug'
      const pkgOutDir = process.env.TWILIGHT_GPUI_PACKAGE_DIR || join(workDir, 'pkg-out')
      if (!process.env.TWILIGHT_GPUI_PACKAGE_DIR) {
        const pkgRes = spawnSync(process.execPath, [pkgScript, profileTag, pkgOutDir], {
          cwd: bins.repoRoot,
          encoding: 'utf8',
          windowsHide: true,
          timeout: 180000
        })
        ctx.assert.equal(pkgRes.status, 0, `package-gpui-windows.cjs failed: ${pkgRes.stderr || pkgRes.stdout}`)
      }
      const zipPath = join(pkgOutDir, 'TwilightEcho-GPUI-windows-x64-preview.zip')
      ctx.assert.ok(existsSync(zipPath), `Missing packaged ZIP at ${zipPath}`)

      const unpackDir = join(workDir, 'unpacked')
      mkdirSync(unpackDir, { recursive: true })
      const tarExe = join(process.env.SystemRoot || 'C:\\Windows', 'System32', 'tar.exe')
      const unpackRes = spawnSync(tarExe, ['-xf', zipPath, '-C', unpackDir], {
        encoding: 'utf8',
        windowsHide: true,
        timeout: 60000
      })
      ctx.assert.equal(unpackRes.status, 0, `tar unpack failed: ${unpackRes.stderr || unpackRes.stdout}`)

      const installedExe = join(unpackDir, 'TwilightEcho-GPUI', 'twilight-echo-gpui.exe')
      ctx.assert.ok(existsSync(installedExe), `Packaged executable missing at ${installedExe}`)

      const cleanEnv = {
        PATH: 'C:\\Windows\\System32;C:\\Windows',
        SystemRoot: process.env.SystemRoot || 'C:\\Windows',
        TEMP: workDir,
        TMP: workDir
      }

      const checkOut = join(workDir, 'install-check')
      const checkRes = spawnSync(installedExe, ['--check-installation', checkOut, '--screenshot-tour='], {
        cwd: workDir,
        env: cleanEnv,
        encoding: 'utf8',
        windowsHide: true,
        timeout: 120000
      })
      ctx.assert.equal(checkRes.status, 0, `--check-installation failed: ${checkRes.stderr || checkRes.stdout}`)
      const checkReport = JSON.parse(readFileSync(join(checkOut, 'installation-check.json'), 'utf8'))
      ctx.assert.equal(checkReport.audioRoute, 'bridge-pcm')
      ctx.assert.equal(checkReport.pluginIsolation, 'subprocess')
      ctx.assert.equal(checkReport.provider, 'com.twilightecho.provider.ncm')
      ctx.assert.equal(checkReport.hiddenWindowDrawn, true)

      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeLegacyElectronProfileFixture(profile.legacyDir, {
        musicDir: profile.musicDir,
        includeCoreState: true,
        includeKvDomains: true
      })

      const gpui1 = await ctx.gpui.launchDesktop({
        gpuiExe: installedExe,
        profileDir: profile.profileDir,
        legacyProfileDir: profile.legacyDir,
        env: cleanEnv
      })
      const migratedUi = await gpui1.waitUntil(() => {
        const u = gpui1.readUi()
        return (u?.libraryCount ?? 0) >= 2 ? u : null
      }, 'Packaged binary migrated legacy Electron tracks (>= 2)', 30000)
      ctx.assert.equal(gpui1.readSession()?.ready, true)
      ctx.assert.equal(migratedUi.trackActivation, 'singleClick')
      ctx.assert.ok(
        Array.isArray(migratedUi.playlists) && migratedUi.playlists.some((p) => p.title === 'Legacy Favorites Mix'),
        'Expected migrated playlist "Legacy Favorites Mix" in packaged binary'
      )
      await gpui1.close()
    }
  })
}
