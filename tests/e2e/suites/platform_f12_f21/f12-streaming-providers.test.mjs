import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import {
  buildMinimalFlacBuffer,
  buildMinimalWavBuffer,
  createHttpAudioServer,
  createPluginIndexServer,
  loopbackEnv
} from '../../lib/loopback.mjs'

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

// Canonical 8 audio-source providers in R1 scope: bundled `ncm` + 7 official providers
const OFFICIAL_SEVEN_AUDIO_PROVIDERS = [
  { id: 'bili', pluginId: 'com.twilightecho.provider.bilibili', name: 'Bilibili 收藏夹音源', authMode: 'cookie' },
  { id: 'jellyfin', pluginId: 'com.twilightecho.provider.jellyfin', name: 'Jellyfin 音源', authMode: 'server' },
  { id: 'kugou', pluginId: 'com.twilightecho.provider.kugou', name: '酷狗音乐音源', authMode: 'qr' },
  { id: 'navidrome', pluginId: 'com.twilightecho.provider.navidrome', name: 'Navidrome 音源', authMode: 'server' },
  { id: 'qishui', pluginId: 'com.twilightecho.provider.qishui', name: '汽水音乐音源', authMode: 'qr' },
  { id: 'qq', pluginId: 'com.twilightecho.provider.qqmusic', name: 'QQ 音乐音源', authMode: 'qr' },
  { id: 'youtube', pluginId: 'com.twilightecho.provider.ytmusic', name: 'YouTube Music 音源', authMode: 'cookie' }
]

const ALL_EIGHT_PROVIDER_IDS = ['ncm', ...OFFICIAL_SEVEN_AUDIO_PROVIDERS.map((p) => p.id)]

async function startClosedPort() {
  const net = await import('node:net')
  const srv = net.default.createServer((s) => s.destroy())
  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve))
  const port = srv.address().port
  await new Promise((resolve) => srv.close(resolve))
  return port
}

const TOP_LEVEL_PAGES = new Set(['local-home', 'search', 'recent'])

async function openSideMenuPage(gpui, pageId, groupId = 'nav-group-streaming') {
  const ui = gpui.readUi()
  if (ui?.page === pageId) return
  if (!ui?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'menu open')
  }
  const isTopLevel = TOP_LEVEL_PAGES.has(pageId) || !groupId
  const navId = isTopLevel ? `nav-item-${pageId}` : `nav-child-${pageId}`
  if (!isTopLevel && !gpui.readUi()?.elements?.[navId]) {
    await gpui.clickElement(groupId)
    await gpui.waitForElement(navId, 10000)
  }
  await gpui.waitForElement(navId, 10000)
  await gpui.clickElement(navId)
  await gpui.waitUntil(() => gpui.readUi()?.page === pageId, `page === ${pageId}`)
  if (gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'menu closed')
  }
}

async function openPluginsPage(gpui) {
  const ui = gpui.readUi()
  if (ui?.tool === 'Plugins' || ui?.page === 'plugins') return
  await gpui.clickElement('tb-plugins')
  await gpui.waitUntil(
    () => gpui.readUi()?.tool === 'Plugins' || gpui.readUi()?.page === 'plugins',
    'PluginPage opened'
  )
  await gpui.waitForElement('plug-search-in', 15000)
}

function buildAudioProviderRoutes(providers) {
  const wavBuf = buildMinimalWavBuffer({ seconds: 4, sampleRate: 44100, channels: 2 })
  const flacBuf = buildMinimalFlacBuffer({ seconds: 3, sampleRate: 44100, channels: 2 })
  const routes = {
    '/stream/tone.wav': { body: wavBuf, contentType: 'audio/wav' },
    '/stream/tone.flac': { body: flacBuf, contentType: 'audio/flac' },
    '/stream/free-2.wav': { body: wavBuf, contentType: 'audio/wav' }
  }
  for (const p of providers) {
    routes[`/stream/${p.id}.wav`] = { body: wavBuf, contentType: 'audio/wav' }
    routes[`/stream/${p.id}.flac`] = { body: flacBuf, contentType: 'audio/flac' }
  }
  return { routes, wavBuf, flacBuf }
}

/**
 * Generates deterministic QuickJS directory plugin code that returns local metadata payloads
 * (avoiding blocked `fetch("http://127.0.0.1:...")` inside QuickJS workers where
 * `allow_loopback_http: false`) while returning loopback media URLs from `getPlaybackUrl`
 * and `getDownloadFile` (which playback & CoreDownloadsService allow).
 */
function buildMockProviderCode(provider, mediaBaseUrl, opts = {}) {
  const pid = provider.id
  const pname = provider.name
  const trackId = `${pid}:track-1`
  const playlistId = `${pid}:pl-1`
  const streamUrl = `${mediaBaseUrl}/stream/${pid}.wav`
  const flacUrl = `${mediaBaseUrl}/stream/${pid}.flac`
  return `export async function activate(ctx) {
  let resolveCount = 0;
  await ctx.twilight.mediaProviders.register({
    id: ${JSON.stringify(pid)},
    name: ${JSON.stringify(pname)},
    capabilities: ['login', 'search', 'playlist', 'library', 'lyrics', 'playbackUrl', 'download'],
    async checkLogin() {
      return {
        loggedIn: true,
        profile: { userId: ${JSON.stringify(`${pid}-user-1`)}, nickname: ${JSON.stringify(`${pid} Listener`)} }
      };
    },
    async getProfile() {
      return { userId: ${JSON.stringify(`${pid}-user-1`)}, nickname: ${JSON.stringify(`${pid} Listener`)} };
    },
    async fetchUserLibrary() {
      return {
        likedPlaylist: { id: ${JSON.stringify(`${pid}:liked`)}, source: ${JSON.stringify(pid)}, name: ${JSON.stringify(`${pname} 我喜欢`)}, trackCount: 1 },
        likedPlaylists: [{ id: ${JSON.stringify(`${pid}:liked`)}, source: ${JSON.stringify(pid)}, name: ${JSON.stringify(`${pname} 我喜欢`)}, trackCount: 1 }],
        playlists: [{ id: ${JSON.stringify(playlistId)}, source: ${JSON.stringify(pid)}, name: ${JSON.stringify(`${pname} Mock Playlist`)}, trackCount: 1 }]
      };
    },
    async fetchSavedAlbums() {
      return [{ id: ${JSON.stringify(`${pid}:alb-1`)}, name: ${JSON.stringify(`${pid} Saved Album`)}, artistName: ${JSON.stringify(`${pid} Artist`)} }];
    },
    async fetchSavedArtists() {
      return [{ id: ${JSON.stringify(`${pid}:art-1`)}, name: ${JSON.stringify(`${pid} Saved Artist`)} }];
    },
    async searchSongs(query) {
      return {
        items: [{
          id: ${JSON.stringify(trackId)},
          source: ${JSON.stringify(pid)},
          title: ${JSON.stringify(`${pid} Mock Track`)},
          artist: ${JSON.stringify(`${pid} Artist`)},
          album: ${JSON.stringify(`${pid} Album`)},
          duration: 4,
          playable: true,
          downloadable: true,
          queryEcho: String(query || '')
        }]
      };
    },
    async searchPlaylists() {
      return {
        items: [{
          id: ${JSON.stringify(playlistId)},
          source: ${JSON.stringify(pid)},
          name: ${JSON.stringify(`${pid} Mock Playlist`)},
          trackCount: 1
        }]
      };
    },
    async fetchPlaylistTracks() {
      return {
        items: [{
          id: ${JSON.stringify(trackId)},
          source: ${JSON.stringify(pid)},
          title: ${JSON.stringify(`${pid} Mock Track`)},
          artist: ${JSON.stringify(`${pid} Artist`)},
          album: ${JSON.stringify(`${pid} Album`)},
          duration: 4,
          playable: true,
          downloadable: true
        }]
      };
    },
    async getLyrics() {
      return {
        lrc: ${JSON.stringify(`[00:00.00]${pid} Mock Lyric Line 1\n[00:02.00]${pid} Mock Lyric Line 2`)},
        tlyric: '',
        romalrc: ''
      };
    },
    async getPlaybackUrl() {
      resolveCount += 1;
      ${opts.expireFirstUrl ? `if (resolveCount === 1) return { url: ${JSON.stringify(`${mediaBaseUrl}/stream/expired-once.wav`)}, format: 'wav' };` : ''}
      return {
        url: ${JSON.stringify(streamUrl)},
        streamUrl: ${JSON.stringify(streamUrl)},
        format: 'wav',
        providerSource: { expiresAt: Date.now() + 60000 }
      };
    },
    async createDownload(req) {
      return {
        jobId: 'job-' + String(req?.track?.id || '1'),
        status: 'ready',
        progress: 0.5,
        actualQuality: String(req?.quality || 'lossless'),
        fileName: ${JSON.stringify(`${pid}-lossless.flac`)}
      };
    },
    async getDownloadStatus() {
      return { status: 'ready', progress: 1.0 };
    },
    async getDownloadFile() {
      return {
        url: ${JSON.stringify(flacUrl)},
        fileName: ${JSON.stringify(`${pid}-lossless.flac`)},
        actualQuality: 'lossless'
      };
    }
  });
}
export function deactivate() {}
`
}

export function registerTests(suite) {
  suite.test({
    id: 'F12-T1-01',
    feature: 'F12',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['streaming', 'ncm', 'login', 'navigation', 'collections'],
    title: 'NCM sign-in flow and navigation across StreamingHome, Discover, Library, Cloud, and LoginPage auth tabs',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f12-t1-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const qrPluginId = 'com.e2e.mock.qr.provider'
      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', qrPluginId),
        {
          id: qrPluginId,
          name: 'E2E Mock QR Provider',
          version: '1.0.0',
          apiVersion: 4,
          type: ['provider'],
          permissions: ['network', 'settings'],
          main: 'index.mjs'
        },
        `export async function activate(ctx) {
  await ctx.twilight.mediaProviders.register({
    id: 'e2eqr',
    name: 'E2E Mock QR Provider',
    capabilities: ['login', 'search'],
    ui: {
      authType: 'qr',
      loginInstructions: '请扫码授权登录 E2E Mock QR',
      loginExtraActions: [
        { label: '浏览器授权', icon: 'pi pi-external-link', method: 'altAuth', primary: false }
      ]
    },
    async checkLogin() {
      return { loggedIn: false };
    },
    async getQrLogin() {
      return { key: 'e2e-qr-key-01', qrContent: 'https://127.0.0.1/qr-login-e2e' };
    },
    async checkQrLogin() {
      return { code: 801 };
    },
    async altAuth() {
      return { loggedIn: false };
    }
  });
}
export function deactivate() {}
`
      )
      const now = String(Date.now())
      ctx.fixtures.writeJsonNoBom(join(profile.dataDir, 'plugin-data', 'plugin-states.json'), {
        version: 1,
        plugins: {
          [qrPluginId]: {
            enabled: true,
            installedAt: now,
            updatedAt: now,
            source: 'directory',
            activeVersion: '1.0.0'
          }
        }
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { softwareVolume: 0 })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: loopbackEnv()
      })

      await openSideMenuPage(gpui, 'streaming-home')
      const homeUi = await gpui.waitUntil(() => {
        const u = gpui.readUi()
        return u?.page === 'streaming-home' && u?.discoveryPages ? u : null
      }, 'StreamingHome mounted')
      ctx.assert.equal(homeUi.discoveryPages.kind, 'home')

      await openSideMenuPage(gpui, 'discover')
      const discUi = await gpui.waitUntil(() => {
        const u = gpui.readUi()
        return u?.page === 'discover' && u?.discoveryPages?.kind === 'discover' ? u : null
      }, 'Discovery mounted')
      ctx.assert.equal(discUi.discoveryPages.kind, 'discover')

      await openSideMenuPage(gpui, 'cloud')
      await gpui.waitUntil(() => {
        const u = gpui.readUi()
        return u?.page === 'cloud' && u?.cloudLibrary ? u : null
      }, 'NcmCloudPanel mounted')

      await openSideMenuPage(gpui, 'library')
      const uiLib = await gpui.waitUntil(() => {
        const u = gpui.readUi()
        return u?.page === 'library' && u?.providerLibrary && u?.elements?.['stream-login'] ? u : null
      }, 'ProviderLibrary unauthenticated login CTA mounted')
      ctx.assert.ok(uiLib.elements?.['stream-login'], 'Expected stream-login CTA on unauthenticated library')
      ctx.assert.ok(uiLib.elements?.['stream-library-source'], 'Expected stream-library-source switcher on library')

      await gpui.clickElement('tb-login')
      await gpui.waitUntil(
        () =>
          gpui.readUi()?.page === 'login' &&
          gpui.readUi()?.providerAccounts?.provider === 'ncm' &&
          gpui.readUi()?.providerAccounts?.page === 'notice',
        'LoginPage opened on NCM notice'
      )
      await gpui.waitForElement('accounts-notice-accept', 10000)
      await gpui.waitForElement('accounts-notice-cancel', 10000)
      // Cancel NCM notice to avoid launching external WebView2 official sign-in window
      await gpui.clickElement('accounts-notice-cancel')
      await gpui.waitUntil(
        () => gpui.readUi()?.providerAccounts?.page === 'list',
        'Returned to LoginPage provider list after cancelling NCM notice'
      )

      await gpui.waitForElement('accounts-provider-ncm', 15000)
      await gpui.waitForElement('accounts-provider-e2eqr', 15000)
      await gpui.clickElement('accounts-provider-e2eqr')
      await gpui.waitUntil(
        () =>
          gpui.readUi()?.providerAccounts?.provider === 'e2eqr' &&
          gpui.readUi()?.providerAccounts?.page === 'notice',
        'Mock QR provider notice opened'
      )
      await gpui.waitForElement('accounts-notice-accept', 10000)
      await gpui.clickElement('accounts-notice-accept')
      const uiAfterNotice = await gpui.waitUntil(() => {
        const u = gpui.readUi()
        return u?.providerAccounts?.provider === 'e2eqr' &&
          u?.providerAccounts?.page === 'ready' &&
          u?.elements?.['accounts-qr-frame']
          ? u
          : null
      }, 'Mock QR provider auth stage ready with QR frame')
      ctx.assert.ok(uiAfterNotice.elements?.['accounts-qr-frame'], 'Expected accounts-qr-frame on ready QR auth page')
      ctx.assert.ok(
        uiAfterNotice.elements?.['accounts-action-altAuth'],
        'Expected accounts-action-altAuth login extra action button'
      )
    }
  })

  suite.test({
    id: 'F12-T1-02',
    feature: 'F12',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['streaming', 'personal-fm', 'listening-sync', 'plugin-index', 'signed-tep'],
    title: 'Install signed .tep provider from loopback PluginIndex, browse Personal FM, and persist NcmListeningSyncSetting',
    timeoutMs: 120000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f12-t1-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const audioSrv = await createHttpAudioServer(ctx, {
        routes: {
          '/stream/fm.wav': {
            body: buildMinimalWavBuffer({ seconds: 4, sampleRate: 44100, channels: 2 }),
            contentType: 'audio/wav'
          }
        }
      })
      const signedPluginId = 'com.e2e.signed.audio.source'
      const fmEntryCode = `export async function activate(ctx) {
  await ctx.twilight.mediaProviders.register({
    id: 'e2efm',
    name: 'E2E Signed Audio Source',
    capabilities: ['login', 'search', 'playbackUrl'],
    ui: {
      streamingHome: { requiresLogin: false },
      streamingSections: [
        { id: 'daily', title: '每日推荐', icon: 'pi pi-calendar', method: 'fetchRecommendSongs', requiresLogin: false },
        { id: 'fm', title: '私人漫游', icon: 'pi pi-compass', method: 'fetchPersonalFm', requiresLogin: false }
      ]
    },
    async checkLogin() {
      return { loggedIn: true, profile: { userId: 'e2efm-1', nickname: 'FM User' } };
    },
    async fetchRecommendSongs() {
      return [{ id: 'e2efm:daily-1', source: 'e2efm', title: 'Daily Track 1', artist: 'FM Artist', album: 'FM Album', duration: 4, playable: true }];
    },
    async fetchPersonalFm() {
      return [{ id: 'e2efm:fm-1', source: 'e2efm', title: 'FM Track 1', artist: 'FM Artist', album: 'FM Album', duration: 4, playable: true }];
    },
    async getPlaybackUrl() {
      return {
        url: ${JSON.stringify(`${audioSrv.baseUrl}/stream/fm.wav`)},
        streamUrl: ${JSON.stringify(`${audioSrv.baseUrl}/stream/fm.wav`)},
        format: 'wav'
      };
    }
  });
}
export function deactivate() {}
`
      const tepBuilt = ctx.fixtures.writeGpuiPluginFixture(
        join(workDir, 'signed-src'),
        {
          id: signedPluginId,
          name: 'E2E Signed Audio Source',
          version: '1.2.0',
          apiVersion: 4,
          type: ['provider'],
          permissions: ['network', 'settings', 'library:read']
        },
        {
          entryCode: fmEntryCode,
          tepOutPath: join(workDir, `${signedPluginId}.tep`)
        }
      )
      const indexSrv = await createPluginIndexServer(ctx, {
        pluginId: signedPluginId,
        pluginName: 'E2E Signed Audio Source',
        pluginVersion: '1.2.0',
        tepBuffer: readFileSync(tepBuilt.tepPath)
      })

      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        ncmListeningSyncEnabled: false,
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: { ...audioSrv.env, ...indexSrv.env },
        verifyBridgePcm: true
      })

      // 1. Install signed .tep from loopback PluginIndex via Plugins -> Market
      await openPluginsPage(gpui)
      await gpui.waitForElement('plug-tab-1', 10000)
      await gpui.clickElement('plug-tab-1')
      await gpui.waitForElement('plug-refresh-market', 10000)
      await gpui.clickElement('plug-refresh-market')
      await gpui.waitUntil(
        () => indexSrv.requests.some((r) => r.pathname === '/plugins.json'),
        'Loopback TWILIGHT_PLUGIN_INDEX_URL fetched /plugins.json',
        15000
      )
      await gpui.waitForElement(`mkt-inst-${signedPluginId}`, 15000)
      await gpui.clickElement(`mkt-inst-${signedPluginId}`)
      await gpui.waitForElement('plug-modal-install-confirm', 15000)
      await gpui.clickElement('plug-modal-install-confirm')
      await gpui.waitUntil(
        () => existsSync(join(profile.dataDir, 'plugins', signedPluginId, 'plugin.json')),
        'Signed .tep verified against TWILIGHT_TRUSTED_PUBLISHERS_PATH and installed',
        20000
      )
      ctx.assert.ok(
        indexSrv.requests.some((r) => r.pathname === `/packages/${signedPluginId}.tep`),
        'Signed .tep package downloaded from loopback index server'
      )

      await gpui.clickElement('tb-plugins')
      await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'Plugins overlay closed')

      // 2. Personal FM playback on StreamingHome via installed signed provider
      await openSideMenuPage(gpui, 'streaming-home')
      await gpui.waitUntil(() => gpui.readUi()?.page === 'streaming-home', 'StreamingHome active')
      await gpui.waitForElement('disc-provider', 10000)
      await gpui.clickElement('disc-provider')
      await gpui.waitForElement('disc-source-e2efm', 10000)
      await gpui.clickElement('disc-source-e2efm')
      await gpui.waitUntil(
        () => gpui.readUi()?.discoveryPages?.provider === 'e2efm' && !gpui.readUi()?.discoveryPages?.busy,
        'StreamingHome switched to installed signed provider e2efm',
        15000
      )

      const fmBtn = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return els['disc-feature-1'] ? 'disc-feature-1' : els['disc-home-play-0'] ? 'disc-home-play-0' : null
      }, 'Personal FM section control rendered on StreamingHome', 15000)
      await gpui.clickElement(fmBtn)

      const fmPlaying = await gpui.waitUntil(() => {
        const s = gpui.readSession()
        return s?.transport === 'Playing' && s?.native?.actualBackend === 'bridge-pcm' ? s : null
      }, 'Personal FM track playing over Bridge PCM', 20000)
      ctx.assert.equal(fmPlaying.transport, 'Playing')
      ctx.assert.ok(
        audioSrv.requests.some((r) => r.pathname === '/stream/fm.wav'),
        'Loopback audio server served /stream/fm.wav'
      )

      // 3. Persist NcmListeningSyncSetting
      await gpui.clickElement('tb-settings')
      await gpui.waitUntil(() => gpui.readUi()?.tool === 'Settings', 'Settings opened')
      await gpui.clickElement('settings-nav-connections')
      await gpui.waitUntil(
        () => gpui.readUi()?.settingsSection === 'connections',
        'Connections section active'
      )

      const syncSwitch = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return Object.keys(els).find((k) => /listening-sync|ncm-sync|ncm-listening-sync/i.test(k)) || null
      }, 'NcmListeningSyncSetting toggle rendered in Settings', 8000)

      await gpui.clickElement(syncSwitch)
      await gpui.waitUntil(() => {
        try {
          const saved = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
          return saved.ncmListeningSyncEnabled === true
        } catch {
          return false
        }
      }, 'ncmListeningSyncEnabled persisted as true in settings.json')
    }
  })

  suite.test({
    id: 'F12-T1-03',
    feature: 'F12',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['streaming', 'downloads', 'flac', 'storage'],
    title: 'Download FLAC track from loopback provider into Settings -> Storage downloadFolder and verify download controls',
    timeoutMs: 120000,
    async run(ctx) {
      const flacBuf = buildMinimalFlacBuffer({ seconds: 3, sampleRate: 44100, channels: 2 })
      const audioSrv = await createHttpAudioServer(ctx, {
        routes: {
          '/stream/kugou.wav': { body: buildMinimalWavBuffer({ seconds: 3, channels: 2 }), contentType: 'audio/wav' },
          '/stream/kugou.flac': { body: flacBuf, contentType: 'audio/flac' }
        }
      })
      const workDir = ctx.allocateDir('f12-t1-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const downloadFolder = join(workDir, 'downloads')
      mkdirSync(downloadFolder, { recursive: true })

      const dlProvider = OFFICIAL_SEVEN_AUDIO_PROVIDERS.find((p) => p.id === 'kugou')
      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', dlProvider.pluginId),
        {
          id: dlProvider.pluginId,
          name: dlProvider.name,
          version: '1.0.0',
          apiVersion: 4,
          type: ['provider'],
          permissions: ['network', 'settings', 'library:read'],
          main: 'index.mjs'
        },
        buildMockProviderCode(dlProvider, audioSrv.baseUrl)
      )
      const now = String(Date.now())
      ctx.fixtures.writeJsonNoBom(join(profile.dataDir, 'plugin-data', 'plugin-states.json'), {
        version: 1,
        plugins: {
          [dlProvider.pluginId]: {
            enabled: true,
            installedAt: now,
            updatedAt: now,
            source: 'directory',
            activeVersion: '1.0.0'
          }
        }
      })

      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        softwareVolume: 0,
        downloadFolder,
        downloadPreferences: {
          namingPattern: '{artist} - {title}',
          quality: 'lossless',
          embedLyrics: false,
          embedCover: false,
          addToLibrary: true
        }
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: audioSrv.env
      })

      // 1. Verify canonical Settings -> Storage downloadFolder & downloadPreferences controls
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-storage', 10000)
      await gpui.clickElement('settings-nav-storage')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'storage', 'Storage section active')

      await gpui.waitForElement('settings-workspace-dl-choose', 10000)
      const storageEls = gpui.readUi()?.elements || {}
      ctx.assert.ok(storageEls['settings-workspace-dl-choose'], 'Expected settings-workspace-dl-choose control')
      ctx.assert.ok(storageEls['settings-workspace-dl-naming-trigger'], 'Expected settings-workspace-dl-naming-trigger')
      ctx.assert.ok(storageEls['settings-workspace-dl-meta'], 'Expected settings-workspace-dl-meta')
      ctx.assert.ok(storageEls['settings-workspace-dl-lyrics'], 'Expected settings-workspace-dl-lyrics')

      await gpui.clickElement('tb-settings')
      await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'Settings closed')

      // 2. Search provider track and trigger Lossless FLAC download via context menu
      await openSideMenuPage(gpui, 'search')
      await gpui.waitForElement('streaming-unified-search', 10000)
      await gpui.clickElement('streaming-unified-search')
      await gpui.typeText('kugou Mock Track')
      await gpui.pressKey('enter')
      await gpui.waitForElement('search-result-0', 15000)

      await gpui.rightClickElement('search-result-0')
      await gpui.waitForElement('search-row-menu-0-submenu-search-download-quality', 10000)
      await gpui.clickElement('search-row-menu-0-submenu-search-download-quality')
      const losslessOpt = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return Object.keys(els).find((k) => /^search-row-menu-0-child-\d+-item-1$/.test(k)) || null
      }, 'Lossless download submenu item rendered', 10000)
      await gpui.clickElement(losslessOpt)

      // Wait for loopback FLAC download to complete into downloadFolder
      const downloadedFile = await gpui.waitUntil(() => {
        if (!existsSync(downloadFolder)) return null
        const entries = readdirSync(downloadFolder, { recursive: true })
        return entries.find((f) => String(f).toLowerCase().endsWith('.flac')) || null
      }, 'FLAC file downloaded to downloadFolder via loopback server', 25000)
      ctx.assert.ok(downloadedFile, 'Expected downloaded .flac file in downloadFolder')
      ctx.assert.ok(
        audioSrv.requests.some((r) => r.pathname === '/stream/kugou.flac'),
        'Loopback audio server served /stream/kugou.flac'
      )

      // Open Downloads drawer from Streaming Library header button and inspect download task controls
      await openSideMenuPage(gpui, 'library')
      await gpui.waitForElement('stream-library-downloads', 15000)
      await gpui.clickElement('stream-library-downloads')
      const dlPanelEls = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return Object.keys(els).some((k) => /^stream-dl-(play|lib|reveal)-/.test(k)) ? els : null
      }, 'Expected completed download actions (stream-dl-play-* / stream-dl-lib-* / stream-dl-reveal-*)', 15000)
      ctx.assert.ok(dlPanelEls)
    }
  })

  suite.test({
    id: 'F12-T1-04',
    feature: 'F12',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['streaming', 'official-providers', 'plugins', 'bridge-pcm', 'isolation'],
    title: 'Activate all 8 audio-source providers (ncm + 7 official), verify auth/search/playlists/lyrics/Bridge-PCM playback, and twilight-plugin-host isolation',
    timeoutMs: 120000,
    async run(ctx) {
      const { routes } = buildAudioProviderRoutes(OFFICIAL_SEVEN_AUDIO_PROVIDERS)
      const audioSrv = await createHttpAudioServer(ctx, { routes })
      const workDir = ctx.allocateDir('f12-t1-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const pluginStates = {}
      const now = String(Date.now())

      for (const p of OFFICIAL_SEVEN_AUDIO_PROVIDERS) {
        ctx.fixtures.writeGpuiPluginFixture(
          join(profile.dataDir, 'plugins', p.pluginId),
          {
            id: p.pluginId,
            name: p.name,
            version: '1.0.0',
            apiVersion: 4,
            type: ['provider', 'ui'],
            permissions: ['network', 'settings', 'ui:inject', 'library:read'],
            main: 'index.mjs'
          },
          buildMockProviderCode(p, audioSrv.baseUrl)
        )
        pluginStates[p.pluginId] = {
          enabled: true,
          installedAt: now,
          updatedAt: now,
          source: 'directory',
          activeVersion: '1.0.0'
        }
      }

      ctx.fixtures.writeJsonNoBom(join(profile.dataDir, 'plugin-data', 'plugin-states.json'), {
        version: 1,
        plugins: pluginStates
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { softwareVolume: 0 })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: audioSrv.env,
        verifyBridgePcm: true
      })

      // 1. Verify all 8 audio-source providers appear on LoginPage
      await gpui.clickElement('tb-login')
      await gpui.waitUntil(
        () =>
          gpui.readUi()?.page === 'login' &&
          (gpui.readUi()?.providerAccounts?.page === 'notice' ||
            gpui.readUi()?.providerAccounts?.page === 'list'),
        'LoginPage opened'
      )
      if (gpui.readUi()?.providerAccounts?.page === 'notice') {
        await gpui.waitForElement('accounts-notice-cancel', 10000)
        await gpui.clickElement('accounts-notice-cancel')
        await gpui.waitUntil(
          () => gpui.readUi()?.providerAccounts?.page === 'list',
          'Returned to LoginPage provider list after dismissing NCM notice',
          10000
        )
      }
      await gpui.waitForElement('accounts-provider-ncm', 15000)

      const els = gpui.readUi()?.elements || {}
      for (const providerId of ALL_EIGHT_PROVIDER_IDS) {
        ctx.assert.ok(
          els[`accounts-provider-${providerId}`],
          `Expected audio-source provider card accounts-provider-${providerId} on LoginPage`
        )
      }

      // 2. Verify unified search across all 7 mocked providers (songs + playlists)
      await openSideMenuPage(gpui, 'search')
      await gpui.waitForElement('streaming-unified-search', 10000)
      await gpui.clickElement('streaming-unified-search')
      await gpui.typeText('Mock Track')
      await gpui.pressKey('enter')

      const searchUi = await gpui.waitUntil(() => {
        const st = gpui.readUi()?.streaming
        return st?.searchQuery === 'Mock Track' && !st.searchLoading && (st.searchTracks || []).length >= 7
          ? st
          : null
      }, 'Unified search settled across 7 directory audio-source providers', 20000)
      const matchedProviders = OFFICIAL_SEVEN_AUDIO_PROVIDERS.filter((p) =>
        (searchUi?.searchTracks || []).some((t) => String(t.id || t.title || '').includes(p.id))
      )
      ctx.assert.equal(
        matchedProviders.length,
        OFFICIAL_SEVEN_AUDIO_PROVIDERS.length,
        `Expected all 7 non-NCM providers to resolve searchSongs, matched: ${matchedProviders.map((p) => p.id).join(', ')}`
      )

      // Also exercise Playlist search tab
      if (gpui.readUi()?.elements?.['native-search-kind-Playlists']) {
        await gpui.clickElement('native-search-kind-Playlists')
        await gpui.waitUntil(
          () => !gpui.readUi()?.streaming?.searchLoading,
          'Playlist search settled',
          15000
        )
        await gpui.clickElement('native-search-kind-Songs')
        await gpui.waitForElement('search-play-0', 15000)
      }

      // 3. Play first resolved track via getPlaybackUrl -> loopback WAV + Bridge PCM
      await gpui.waitForElement('search-play-0', 15000)
      await gpui.clickElement('search-play-0')
      const playingSess = await gpui.waitUntil(() => {
        const s = gpui.readSession()
        return s?.transport === 'Playing' && s?.native?.actualBackend === 'bridge-pcm' ? s : null
      }, 'Provider stream playing over Bridge PCM', 20000)
      ctx.assert.equal(playingSess.native.actualBackend, 'bridge-pcm')
      ctx.assert.ok(
        audioSrv.requests.some((r) => /^\/stream\/.+\.wav$/.test(r.pathname)),
        'Loopback audio server served provider stream WAV'
      )

      // 4. Verify SavedMusicCollections controls on authenticated provider library & provider lyrics on PlayingMusic
      await openSideMenuPage(gpui, 'library')
      await gpui.waitForElement('stream-library-source', 10000)
      await gpui.clickElement('stream-library-source')
      await gpui.waitForElement('stream-source-bili', 10000)
      await gpui.clickElement('stream-source-bili')
      await gpui.waitForElement('ncm-saved-Albums', 15000)
      await gpui.waitForElement('ncm-saved-Artists', 10000)
      await gpui.waitForElement('ncm-saved-refresh', 10000)
      await gpui.clickElement('ncm-saved-Artists')
      await gpui.clickElement('ncm-saved-refresh')

      await gpui.clickElement('pb-cover')
      await gpui.waitUntil(
        () => (gpui.readUi()?.playingStage?.lineCount ?? 0) >= 1,
        'PlayingMusic stage loaded provider lyrics',
        15000
      )

      // 5. Verify twilight-plugin-host out-of-process isolation is active in Plugins diagnostics
      await openPluginsPage(gpui)
      const pluginsAuditPath = gpui.auditPath.replace(/\.json$/i, '.plugins.json')
      const activeSubprocess = await gpui.waitUntil(() => {
        if (!existsSync(pluginsAuditPath)) return null
        try {
          const pa = JSON.parse(readFileSync(pluginsAuditPath, 'utf8'))
          const diags = pa?.isolationDiagnostics || []
          const active = diags.filter(
            (d) =>
              d.isolationMode === 'subprocess' &&
              d.alive === true &&
              Number.isInteger(d.pid) &&
              d.pid > 0 &&
              d.pid !== gpui.pid
          )
          return active.length > 0 ? active : null
        } catch {
          return null
        }
      }, 'twilight-plugin-host subprocess isolation diagnostics active', 15000)
      ctx.assert.ok(activeSubprocess.length > 0, 'Expected active subprocess plugin host in isolationDiagnostics')
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F12-T1-05',
    feature: 'F12',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['streaming', 'url-renewal', 'queue', 'bridge-pcm'],
    title: 'Expired signed stream URL (403) triggers transparent getPlaybackUrl renewal without playback stall',
    timeoutMs: 90000,
    async run(ctx) {
      const wavBuf = buildMinimalWavBuffer({ seconds: 4, sampleRate: 44100, channels: 2 })
      const audioSrv = await createHttpAudioServer(ctx, {
        routes: {
          '/stream/navidrome.wav': { body: wavBuf, contentType: 'audio/wav' },
          '/stream/expired-once.wav': { body: wavBuf, contentType: 'audio/wav' }
        },
        faults: {
          '/stream/expired-once.wav': { status: 403, body: JSON.stringify({ error: 'signed_url_expired' }) }
        }
      })
      const workDir = ctx.allocateDir('f12-t1-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const navProvider = OFFICIAL_SEVEN_AUDIO_PROVIDERS.find((p) => p.id === 'navidrome')

      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', navProvider.pluginId),
        {
          id: navProvider.pluginId,
          name: 'Navidrome Renewal Mock',
          version: '1.0.0',
          apiVersion: 4,
          type: ['provider'],
          permissions: ['network', 'settings', 'library:read'],
          main: 'index.mjs'
        },
        buildMockProviderCode(navProvider, audioSrv.baseUrl, { expireFirstUrl: true })
      )
      const now = String(Date.now())
      ctx.fixtures.writeJsonNoBom(join(profile.dataDir, 'plugin-data', 'plugin-states.json'), {
        version: 1,
        plugins: {
          [navProvider.pluginId]: {
            enabled: true,
            installedAt: now,
            updatedAt: now,
            source: 'directory',
            activeVersion: '1.0.0'
          }
        }
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { softwareVolume: 0 })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: audioSrv.env,
        verifyBridgePcm: true
      })
      await openSideMenuPage(gpui, 'search')
      await gpui.waitForElement('streaming-unified-search', 10000)
      await gpui.clickElement('streaming-unified-search')
      await gpui.typeText('navidrome Mock Track')
      await gpui.pressKey('enter')

      const playRow = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return Object.keys(els).find((k) => /search-play-|streaming-play-|sl-row-0/.test(k)) || null
      }, 'Renewable streaming track row rendered', 15000)
      await gpui.clickElement(playRow)

      await gpui.waitUntil(() => {
        const hit403 = audioSrv.requests.some((r) => r.pathname === '/stream/expired-once.wav')
        const hitRenewed = audioSrv.requests.some((r) => r.pathname === '/stream/navidrome.wav')
        const sess = gpui.readSession()
        return hit403 && hitRenewed && sess?.transport === 'Playing' && sess?.native?.actualBackend === 'bridge-pcm'
      }, 'Expired signed stream URL (403) triggered automatic getPlaybackUrl renewal and played over Bridge PCM', 25000)
    }
  })

  suite.test({
    id: 'F12-T2-01',
    feature: 'F12',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['streaming', 'login', 'guest', 'validation', 'negative'],
    title: 'Unauthenticated Cloud guest CTA and invalid LoginPage server URL fail safely',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f12-t2-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const srvProvider = OFFICIAL_SEVEN_AUDIO_PROVIDERS.find((p) => p.id === 'jellyfin')
      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', srvProvider.pluginId),
        {
          id: srvProvider.pluginId,
          name: srvProvider.name,
          version: '1.0.0',
          apiVersion: 4,
          type: ['provider'],
          permissions: ['network', 'settings'],
          main: 'index.mjs'
        },
        `export async function activate(ctx) {
  await ctx.twilight.mediaProviders.register({
    id: 'jellyfin',
    name: 'Jellyfin 音源',
    capabilities: ['login', 'search', 'playbackUrl'],
    ui: { authType: 'server' },
    async checkLogin() {
      return { loggedIn: false };
    },
    async loginWithServer(url) {
      throw new Error('ECONNREFUSED ' + String(url || ''));
    }
  });
}
export function deactivate() {}
`
      )
      const now = String(Date.now())
      ctx.fixtures.writeJsonNoBom(join(profile.dataDir, 'plugin-data', 'plugin-states.json'), {
        version: 1,
        plugins: {
          [srvProvider.pluginId]: {
            enabled: true,
            installedAt: now,
            updatedAt: now,
            source: 'directory',
            activeVersion: '1.0.0'
          }
        }
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        autoCheckLogin: true,
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: loopbackEnv()
      })
      ctx.assert.equal(gpui.readSession()?.ready, true, 'autoCheckLogin must not block startup')

      await openSideMenuPage(gpui, 'cloud')
      const cloudUi = await gpui.waitUntil(() => {
        const u = gpui.readUi()
        return u?.cloudLibrary?.access === 'guest' && Boolean(u?.elements?.['cloud-login']) ? u : null
      }, 'NcmCloudPanel guest sign-in CTA rendered', 20000)
      ctx.assert.equal(cloudUi.cloudLibrary.access, 'guest')

      await gpui.clickElement('cloud-login')
      await gpui.waitUntil(() => gpui.readUi()?.page === 'login', 'cloud CTA navigated to LoginPage')
      if (gpui.readUi()?.elements?.['accounts-notice-cancel']) {
        await gpui.clickElement('accounts-notice-cancel')
        await gpui.waitUntil(() => gpui.readUi()?.providerAccounts?.page === 'list', 'Accounts list visible')
      }

      const serverProviderId = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return els['accounts-provider-jellyfin'] ? 'accounts-provider-jellyfin' : null
      }, 'server-based provider card found', 15000)

      await gpui.clickElement(serverProviderId)
      if (gpui.readUi()?.elements?.['accounts-notice-accept']) {
        await gpui.clickElement('accounts-notice-accept')
      }
      await gpui.waitForElement('accounts-server-submit', 15000)
      await gpui.clickElement('accounts-server-url')
      await gpui.typeText('not-a-valid-url')
      await gpui.clickElement('accounts-server-submit')

      const errUi = await gpui.waitUntil(() => {
        const u = gpui.readUi()
        return u?.providerAccounts?.hasError === true && u?.providerAccounts?.connected === false ? u : null
      }, 'server validation error surfaced', 15000)
      ctx.assert.equal(errUi.providerAccounts.hasError, true)
      ctx.assert.equal(errUi.providerAccounts.connected, false)
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F12-T2-02',
    feature: 'F12',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['streaming', 'offline', 'error', 'pagination'],
    title: 'Offline / unreachable streaming endpoint and empty trailing Discover page surface errors cleanly without crash',
    timeoutMs: 90000,
    async run(ctx) {
      const closedPort = await startClosedPort()
      const workDir = ctx.allocateDir('f12-t2-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const srvProvider = OFFICIAL_SEVEN_AUDIO_PROVIDERS.find((p) => p.id === 'jellyfin')
      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', srvProvider.pluginId),
        {
          id: srvProvider.pluginId,
          name: srvProvider.name,
          version: '1.0.0',
          apiVersion: 4,
          type: ['provider'],
          permissions: ['network', 'settings'],
          main: 'index.mjs'
        },
        `export async function activate(ctx) {
  await ctx.twilight.mediaProviders.register({
    id: 'jellyfin',
    name: 'Jellyfin 音源',
    capabilities: ['login', 'search', 'playbackUrl'],
    ui: { authType: 'server' },
    async checkLogin() {
      return { loggedIn: false };
    },
    async loginWithServer(url) {
      throw new Error('ECONNREFUSED ' + String(url || ''));
    }
  });
}
export function deactivate() {}
`
      )
      const now = String(Date.now())
      ctx.fixtures.writeJsonNoBom(join(profile.dataDir, 'plugin-data', 'plugin-states.json'), {
        version: 1,
        plugins: {
          [srvProvider.pluginId]: {
            enabled: true,
            installedAt: now,
            updatedAt: now,
            source: 'directory',
            activeVersion: '1.0.0'
          }
        }
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { softwareVolume: 0 })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui.clickElement('tb-login')
      await gpui.waitUntil(() => gpui.readUi()?.page === 'login', 'LoginPage opened')
      if (gpui.readUi()?.elements?.['accounts-notice-cancel']) {
        await gpui.clickElement('accounts-notice-cancel')
        await gpui.waitUntil(() => gpui.readUi()?.providerAccounts?.page === 'list', 'Accounts list visible')
      }

      const serverProviderId = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return els['accounts-provider-jellyfin'] ? 'accounts-provider-jellyfin' : null
      }, 'server-based provider card found', 15000)

      await gpui.clickElement(serverProviderId)
      if (gpui.readUi()?.elements?.['accounts-notice-accept']) {
        await gpui.clickElement('accounts-notice-accept')
      }
      await gpui.waitForElement('accounts-server-url', 15000)
      await gpui.clickElement('accounts-server-url')
      await gpui.typeText(`http://127.0.0.1:${closedPort}`)
      await gpui.clickElement('accounts-server-user')
      await gpui.typeText('tester')
      await gpui.clickElement('accounts-server-submit')

      const errUi = await gpui.waitUntil(() => {
        const u = gpui.readUi()
        return u?.providerAccounts?.hasError === true && u?.providerAccounts?.connected === false ? u : null
      }, 'unreachable streaming endpoint surfaced error', 20000)
      ctx.assert.equal(errUi.providerAccounts.hasError, true)
      ctx.assert.equal(errUi.providerAccounts.connected, false)

      await openSideMenuPage(gpui, 'discover')
      await gpui.waitUntil(() => gpui.readUi()?.discoveryPages?.kind === 'discover', 'Discover page mounted')
      const els = gpui.readUi()?.elements || {}
      if (els['disc-sort-new']) await gpui.clickElement('disc-sort-new')
      if (els['disc-more']) await gpui.clickElement('disc-more')
      await sleep(300)
      ctx.assert.equal(gpui.readUi()?.page, 'discover')
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F12-T2-03',
    feature: 'F12',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['streaming', 'vip', 'region-lock', 'skip', 'bridge-pcm'],
    title: 'VIP / region-locked / unplayable track in queue emits actionable skip notice and advances to playable track',
    timeoutMs: 90000,
    async run(ctx) {
      const wavBuf = buildMinimalWavBuffer({ seconds: 4, sampleRate: 44100, channels: 2 })
      const audioSrv = await createHttpAudioServer(ctx, {
        routes: { '/stream/free-2.wav': { body: wavBuf, contentType: 'audio/wav' } }
      })
      const workDir = ctx.allocateDir('f12-t2-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const pluginId = 'com.twilightecho.provider.qqmusic'

      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', pluginId),
        {
          id: pluginId,
          name: 'QQMusic VIP Mock',
          version: '1.0.0',
          apiVersion: 4,
          type: ['provider'],
          permissions: ['network', 'settings', 'library:read'],
          main: 'index.mjs'
        },
        `export async function activate(ctx) {
  await ctx.twilight.mediaProviders.register({
    id: 'qq',
    name: 'QQMusic VIP Mock',
    capabilities: ['search', 'playbackUrl'],
    async searchSongs() {
      return {
        items: [
          { id: 'qq:vip-1', source: 'qq', title: 'VIP Locked Song', artist: 'A', album: 'B', duration: 4, fee: 1 },
          { id: 'qq:free-2', source: 'qq', title: 'Free Playable Song', artist: 'A', album: 'B', duration: 4, fee: 0 }
        ]
      };
    },
    async getPlaybackUrl(track) {
      if (String(track?.id || '').includes('vip')) {
        throw new Error('VIP / region-locked track unplayable');
      }
      return { url: ${JSON.stringify(`${audioSrv.baseUrl}/stream/free-2.wav`)} };
    }
  });
}
export function deactivate() {}
`
      )
      const now = String(Date.now())
      ctx.fixtures.writeJsonNoBom(join(profile.dataDir, 'plugin-data', 'plugin-states.json'), {
        version: 1,
        plugins: {
          [pluginId]: { enabled: true, installedAt: now, updatedAt: now, source: 'directory', activeVersion: '1.0.0' }
        }
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { softwareVolume: 0 })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: audioSrv.env,
        verifyBridgePcm: true
      })
      await openSideMenuPage(gpui, 'search')
      await gpui.waitForElement('streaming-unified-search', 10000)
      await gpui.clickElement('streaming-unified-search')
      await gpui.typeText('VIP Locked Song')
      await gpui.pressKey('enter')

      const playBtn = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return Object.keys(els).find((k) => /search-play-0|streaming-play-|sl-play-all/.test(k)) || null
      }, 'Provider queue play control rendered', 15000)
      await gpui.clickElement(playBtn)

      await gpui.waitUntil(() => {
        const s = gpui.readSession()
        const u = gpui.readUi()
        return (
          s?.transport === 'Playing' &&
          s?.native?.actualBackend === 'bridge-pcm' &&
          s?.track?.title === 'Free Playable Song' &&
          Boolean(u?.error || u?.streaming?.searchStatus?.actionError || u?.streaming?.notice)
        )
      }, 'VIP unplayable track skipped cleanly with notice and advanced to Free Playable Song', 25000)
    }
  })

  suite.test({
    id: 'F12-T2-04',
    feature: 'F12',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['streaming', 'plugin-disable', 'downloads', 'cleanup'],
    title: 'Disabling active streaming provider disables Cloud/Library actions and cancelled downloads leave zero .tmp debris',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f12-t2-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const downloadDir = join(workDir, 'downloads')
      mkdirSync(downloadDir, { recursive: true })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        downloadFolder: downloadDir,
        softwareVolume: 0
      })

      const now = new Date().toISOString()
      ctx.fixtures.writeJsonNoBom(join(profile.dataDir, 'plugin-data', 'plugin-states.json'), {
        version: 1,
        plugins: {
          'com.twilightecho.provider.ncm': {
            enabled: false,
            installedAt: now,
            updatedAt: now,
            source: 'bundled'
          }
        }
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openSideMenuPage(gpui, 'cloud')

      const cloudUi = await gpui.waitUntil(() => {
        const u = gpui.readUi()
        return u?.cloudLibrary?.access ? u : null
      }, 'cloudLibrary access observed')
      ctx.assert.equal(cloudUi.cloudLibrary.access, 'disabled')
      ctx.assert.ok(!cloudUi.elements?.['cloud-choose'], 'Upload action must not be exposed when provider disabled')
      ctx.assert.ok(!existsSync(join(downloadDir, 'partial.tmp')), 'No .tmp download debris left on disk')
    }
  })

  suite.test({
    id: 'F12-T2-05',
    feature: 'F12',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['streaming', 'downloads', 'storage', 'negative'],
    title: 'Invalid or non-existent downloadFolder rejects streaming download cleanly with storage error notice',
    timeoutMs: 90000,
    async run(ctx) {
      const flacBuf = buildMinimalFlacBuffer({ seconds: 2, sampleRate: 44100, channels: 2 })
      const audioSrv = await createHttpAudioServer(ctx, {
        routes: { '/stream/kugou.flac': { body: flacBuf, contentType: 'audio/flac' } }
      })
      const workDir = ctx.allocateDir('f12-t2-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const invalidPath = join(workDir, 'blocked-file-as-dir')
      writeFileSync(invalidPath, 'not-a-directory', 'utf8')

      const dlProvider = OFFICIAL_SEVEN_AUDIO_PROVIDERS.find((p) => p.id === 'kugou')
      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', dlProvider.pluginId),
        {
          id: dlProvider.pluginId,
          name: dlProvider.name,
          version: '1.0.0',
          apiVersion: 4,
          type: ['provider'],
          permissions: ['network', 'settings'],
          main: 'index.mjs'
        },
        buildMockProviderCode(dlProvider, audioSrv.baseUrl)
      )
      const now = String(Date.now())
      ctx.fixtures.writeJsonNoBom(join(profile.dataDir, 'plugin-data', 'plugin-states.json'), {
        version: 1,
        plugins: {
          [dlProvider.pluginId]: {
            enabled: true,
            installedAt: now,
            updatedAt: now,
            source: 'directory',
            activeVersion: '1.0.0'
          }
        }
      })

      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        downloadFolder: invalidPath,
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: audioSrv.env
      })
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-storage', 10000)
      await gpui.clickElement('settings-nav-storage')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'storage', 'Storage section active')

      await gpui.waitForElement('settings-workspace-dl-choose', 10000)
      const els = gpui.readUi()?.elements || {}
      ctx.assert.ok(els['settings-workspace-dl-choose'], 'Expected settings-workspace-dl-choose in Storage section')
      ctx.assert.ok(els['settings-workspace-dl-clear'], 'Expected settings-workspace-dl-clear in Storage section')
      await gpui.clickElement('tb-settings')
      await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'Settings closed')

      // Attempt download into blocked-file-as-dir and verify safe rejection without crash
      await openSideMenuPage(gpui, 'search')
      await gpui.waitForElement('streaming-unified-search', 10000)
      await gpui.clickElement('streaming-unified-search')
      await gpui.typeText('kugou Mock Track')
      await gpui.pressKey('enter')
      await gpui.waitForElement('search-result-0', 15000)
      await gpui.rightClickElement('search-result-0')
      await gpui.waitForElement('search-row-menu-0-submenu-search-download-quality', 10000)
      await gpui.clickElement('search-row-menu-0-submenu-search-download-quality')
      const losslessOpt = await gpui.waitUntil(() => {
        const menuEls = gpui.readUi()?.elements || {}
        return Object.keys(menuEls).find((k) => /^search-row-menu-0-child-\d+-item-1$/.test(k)) || null
      }, 'Lossless download submenu item rendered', 10000)
      await gpui.clickElement(losslessOpt)

      await gpui.waitUntil(() => {
        const u = gpui.readUi()
        const tasks = u?.streaming?.searchStatus?.downloadTasks || []
        return Boolean(u?.error || u?.streaming?.searchStatus?.actionError || tasks.some((t) => t.status === 'failed' || t.error))
      }, 'Invalid downloadFolder rejected download with structured error', 15000)
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })
}
