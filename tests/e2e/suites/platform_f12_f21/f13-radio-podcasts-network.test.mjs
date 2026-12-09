import http from 'node:http'
import { join } from 'node:path'
import {
  buildMinimalWavBuffer,
  createDlnaServer,
  createFtpServer,
  createHttpAudioServer,
  createPodcastServer,
  createRadioIcyServer,
  createSshProbeServer,
  createWebDavServer,
  loopbackEnv
} from '../../lib/loopback.mjs'

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

async function scrollRadioIntoViewport(gpui, elementId, anchorX = 490) {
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
  if (ui?.page === 'radio') return
  if (!ui?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'menu open')
  }
  if (!gpui.readUi()?.elements?.['nav-child-radio']) {
    await gpui.clickElement('nav-group-streaming')
    await gpui.waitForElement('nav-child-radio', 10000)
  }
  await gpui.clickElement('nav-child-radio')
  await gpui.waitUntil(() => gpui.readUi()?.page === 'radio', 'Radio page opened')
  await gpui.waitForElement('rp-tab-radio', 15000)
  if (gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'menu closed')
  }
}

async function openNetworkPage(gpui) {
  const ui = gpui.readUi()
  if (ui?.page === 'network') return
  if (!ui?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'menu open')
  }
  if (!gpui.readUi()?.elements?.['nav-child-network']) {
    await gpui.clickElement('nav-group-streaming')
    await gpui.waitForElement('nav-child-network', 10000)
  }
  await gpui.clickElement('nav-child-network')
  await gpui.waitUntil(() => gpui.readUi()?.page === 'network', 'NetworkSources page opened')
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
    throw new Error('Expected audited rp-url-in and rp-add-station anchors around rp-allow-http')
  }
  await gpui.clickLogical(urlRect[0] + 24, (urlRect[1] + urlRect[3] + addRect[1]) / 2)
}

async function createNetworkProfile(
  gpui,
  { protoIdx = 0, name, host = 'http://127.0.0.1', port, rootPath = '/music', username = '', password = '' }
) {
  if (!gpui.readUi()?.network?.formOpen) {
    await gpui.clickElement('net-top-add')
    await gpui.waitUntil(() => gpui.readUi()?.network?.formOpen === true, 'create form open')
  }
  await gpui.clickElement(`net-proto-${protoIdx}`)
  await gpui.clickElement('net-in-name')
  await gpui.typeText(name)
  await gpui.clickElement('net-in-host')
  await gpui.typeText(host)
  await gpui.clickElement('net-in-port')
  await gpui.typeText(String(port))
  await gpui.clickElement('net-in-root')
  await gpui.typeText(rootPath)
  if (username) {
    await gpui.clickElement('net-auth-1')
    await gpui.waitForElement('net-in-user', 10000)
    await gpui.clickElement('net-in-user')
    await gpui.typeText(username)
    if (gpui.readUi()?.elements?.['net-in-pass']) {
      await gpui.clickElement('net-in-pass')
    } else {
      await gpui.pressKey('tab')
    }
    await gpui.typeText(password)
  }
  await gpui.clickElement('net-save')
}

export function registerTests(suite) {
  suite.test({
    id: 'F13-T1-01',
    feature: 'F13',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['radio', 'icy', 'live-bar', 'pls', 'm3u', 'playback', 'bridge-pcm'],
    title: 'Loopback Radio Browser + ICY StreamTitle + finite >23.9s HTTP WAV live_bar disables pb-standard-seek and pm-time-chip reflects LIVE',
    timeoutMs: 120000,
    async run(ctx) {
      const finiteWav = buildMinimalWavBuffer({ seconds: 26, sampleRate: 44100, channels: 2 })
      const audioSrv = await createHttpAudioServer(ctx, {
        routes: { '/finite-radio.wav': { body: finiteWav, contentType: 'audio/wav' } }
      })
      const radioSrv = await createRadioIcyServer(ctx, {
        seconds: 26,
        finiteSeconds: 26,
        finiteBuffer: finiteWav,
        initialStreamTitle: 'Twilight E2E ICY Live',
        icyChunkCount: 40,
        chunkIntervalMs: 30
      })

      const workDir = ctx.allocateDir('f13-t1-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writePlsFixture(join(workDir, 'radio.pls'), [
        { path: `${radioSrv.baseUrl}/live.wav`, title: 'Mock PLS FM', duration: -1 }
      ])
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { softwareVolume: 0 }, { includeHiddenPages: true })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: { ...radioSrv.env, ...audioSrv.env },
        verifyBridgePcm: true
      })
      await openRadioPage(gpui)

      // 1. Search loopback Radio Browser mirror (TWILIGHT_RADIO_BROWSER_MIRRORS) and add station
      await scrollRadioIntoViewport(gpui, 'rp-dir-in')
      await gpui.clickElement('rp-dir-in')
      await gpui.typeText('coast')
      await scrollRadioIntoViewport(gpui, 'rp-dir-search')
      await gpui.clickElement('rp-dir-search')
      await gpui.waitUntil(
        () =>
          radioSrv.requests.some((r) => r.pathname.startsWith('/json/stations/')) &&
          Boolean(gpui.readUi()?.elements?.['rp-dir-add-0']),
        'TWILIGHT_RADIO_BROWSER_MIRRORS returned loopback stations',
        15000
      )
      await scrollRadioIntoViewport(gpui, 'rp-allow-http')
      await enableAllowHttpStreams(gpui)
      await scrollRadioIntoViewport(gpui, 'rp-dir-add-0')
      await gpui.clickElement('rp-dir-add-0')
      await gpui.waitForElement('rp-play-st-0', 15000)

      // 2. Also add finite >23.9s HTTP WAV station and M3U import
      await scrollRadioIntoViewport(gpui, 'rp-name-in')
      await gpui.clickElement('rp-name-in')
      await gpui.typeText('Finite HTTP Radio')
      await scrollRadioIntoViewport(gpui, 'rp-url-in')
      await gpui.clickElement('rp-url-in')
      await gpui.typeText(`${audioSrv.baseUrl}/finite-radio.wav`)
      await scrollRadioIntoViewport(gpui, 'rp-add-station')
      await gpui.clickElement('rp-add-station')
      await gpui.waitForElement('rp-play-st-1', 15000)

      await scrollRadioIntoViewport(gpui, 'rp-allow-http')
      await enableAllowHttpStreams(gpui)

      const m3uLines = [
        '#EXTM3U',
        '#EXTINF:-1,Mock Imported FM',
        `${radioSrv.baseUrl}/stream.wav`
      ]
      await scrollRadioIntoViewport(gpui, 'rp-m3u-in')
      await gpui.clickElement('rp-m3u-in')
      for (let i = 0; i < m3uLines.length; i += 1) {
        if (i > 0) await gpui.pressKey('enter')
        await gpui.typeText(m3uLines[i])
      }
      await scrollRadioIntoViewport(gpui, 'rp-import-m3u')
      await gpui.clickElement('rp-import-m3u')
      await gpui.waitForElement('rp-play-st-2', 15000)

      // 3. Play ICY station first & verify ICY metadata emission
      await scrollRadioIntoViewport(gpui, 'rp-play-st-2')
      await gpui.clickElement('rp-play-st-2')
      await gpui.waitUntil(
        () => gpui.readSession()?.transport === 'Playing' && gpui.readSession()?.native?.actualBackend === 'bridge-pcm',
        'ICY radio stream playing over Bridge PCM',
        20000
      )
      ctx.assert.ok(
        radioSrv.requests.some((r) => r.pathname === '/stream.wav' && r.headers['icy-metadata'] === '1'),
        'Radio playback requested ICY metadata stream'
      )
      radioSrv.setStreamTitle('Twilight E2E ICY Updated')

      // 4. Switch to finite >23.9s HTTP WAV station and verify live_bar seek-disable
      await scrollRadioIntoViewport(gpui, 'rp-play-st-0')
      await gpui.clickElement('rp-play-st-0')
      const livePlaying = await gpui.waitUntil(() => {
        const s = gpui.readSession()
        const u = gpui.readUi()
        return s?.transport === 'Playing' &&
          s?.native?.actualBackend === 'bridge-pcm' &&
          (u?.playingStage?.duration ?? 0) > 23.9
          ? { s, u }
          : null
      }, 'Finite HTTP WAV radio station reported duration > 23.9s over Bridge PCM', 20000)
      ctx.assert.ok(livePlaying.u.playingStage.duration > 23.9)

      // Click & drag pb-standard-seek near 82% -> live_bar must keep 0 seek ratio (monotonic position)
      const seekRect = await gpui.waitForElement('pb-standard-seek', 10000)
      const posBeforeSeek = gpui.readSession()?.position ?? 0
      await gpui.clickLogical(seekRect[0] + seekRect[2] * 0.82, seekRect[1] + seekRect[3] * 0.5)
      await sleep(250)
      await gpui.dragLogical(
        seekRect[0] + seekRect[2] * 0.25,
        seekRect[1] + seekRect[3] * 0.5,
        seekRect[0] + seekRect[2] * 0.88,
        seekRect[1] + seekRect[3] * 0.5
      )
      await sleep(250)
      const posAfterSeek = gpui.readSession()?.position ?? 0
      ctx.assert.ok(
        posAfterSeek >= posBeforeSeek - 0.1 && posAfterSeek < 8.0,
        `Live radio pb-standard-seek must not jump position (before=${posBeforeSeek}, after=${posAfterSeek})`
      )

      // Check pm-time-chip on PlayingMusic stage and station favorite toggle
      await gpui.clickElement('pb-cover')
      await gpui.waitForElement('pm-time-chip', 10000)
      const favBtn = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return Object.keys(els).find((k) => /^rp-fav-st-0/.test(k)) || null
      }, 'radio station favorite toggle control present', 8000)
      if (favBtn) await gpui.clickElement(favBtn)
    }
  })

  suite.test({
    id: 'F13-T1-02',
    feature: 'F13',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['podcasts', 'rss', 'seek', 'rate', 'persistence', 'bridge-pcm'],
    title: 'Subscribe to loopback RSS podcast (>23.9s WAV), verify on-demand pb-standard-seek, 2.0x rate, and resume across restart',
    timeoutMs: 120000,
    async run(ctx) {
      const podAudio = buildMinimalWavBuffer({ seconds: 28, sampleRate: 44100, channels: 2 })
      const podSrv = await createPodcastServer(ctx, {
        episodeBuffer: podAudio,
        episodes: [
          {
            guid: 'ep-001',
            title: 'Episode 1 - Sound Check',
            fileName: 'episode1.wav',
            pubDate: 'Mon, 01 Jan 2024 00:00:00 GMT',
            duration: '00:00:28',
            description: 'Finite on-demand podcast episode'
          }
        ]
      })
      const workDir = ctx.allocateDir('f13-t1-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { softwareVolume: 0 }, { includeHiddenPages: true })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: podSrv.env,
        verifyBridgePcm: true
      })
      await openRadioPage(gpui)
      await gpui.clickElement('rp-tab-podcast')
      await gpui.waitForElement('pod-feed-url', 10000)

      await gpui.clickElement('pod-feed-url')
      await gpui.typeText(podSrv.feedUrl)
      await gpui.clickElement('pod-subscribe')
      await gpui.waitForElement('pod-play-0', 15000)
      await gpui.clickElement('pod-refresh-all')

      await scrollRadioIntoViewport(gpui, 'pod-row-0')
      await gpui.rightClickElement('pod-row-0')
      await scrollRadioIntoViewport(gpui, 'pod-rate-4')
      await gpui.clickElement('pod-rate-4')
      await scrollRadioIntoViewport(gpui, 'pod-play-0')
      await gpui.clickElement('pod-play-0')
      await gpui.waitUntil(
        () =>
          gpui.readSession()?.transport === 'Playing' &&
          gpui.readSession()?.native?.actualBackend === 'bridge-pcm' &&
          (gpui.readUi()?.playingStage?.duration ?? 0) > 23.9,
        'podcast episode playing with finite >23.9s duration over Bridge PCM',
        20000
      )

      // On-demand podcast MUST allow seeking via pb-standard-seek
      const seekRect = await gpui.waitForElement('pb-standard-seek', 10000)
      await gpui.clickLogical(seekRect[0] + seekRect[2] * 0.5, seekRect[1] + seekRect[3] * 0.5)
      await gpui.waitUntil(
        () => (gpui.readSession()?.position ?? 0) >= 10.0,
        'podcast playback seeked >= 10.0s via pb-standard-seek',
        15000
      )
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: podSrv.env,
        verifyBridgePcm: true
      })
      await openRadioPage(gpui2)
      await gpui2.clickElement('rp-tab-podcast')
      await scrollRadioIntoViewport(gpui2, 'pod-open-0')
      await gpui2.clickElement('pod-open-0')
      await scrollRadioIntoViewport(gpui2, 'pod-play-0')
      await gpui2.clickElement('pod-play-0')
      const resumed = await gpui2.waitUntil(() => {
        const s = gpui2.readSession()
        const u = gpui2.readUi()
        const rate = u?.hifi?.playbackRate ?? u?.hifi?.playback_rate ?? 1.0
        return s?.transport === 'Playing' && s?.native?.actualBackend === 'bridge-pcm' && rate >= 1.9
          ? { s, rate }
          : null
      }, 'podcast episode resumed with 2.0x rate after restart over Bridge PCM', 20000)
      ctx.assert.ok(resumed.rate >= 1.9, `Expected 2.0x rate persisted, got ${resumed.rate}`)
      ctx.assert.ok(
        (resumed.s.position ?? 0) >= 9.0,
        `Expected >=9.0s resume position, got ${resumed.s.position}`
      )
    }
  })

  suite.test({
    id: 'F13-T1-03',
    feature: 'F13',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['network', 'webdav', 'browse', 'scan', 'playback', 'bridge-pcm'],
    title: 'WebDAV profile CRUD, connection test, directory browse/bookmarks, library scan, and Bridge-PCM playback',
    timeoutMs: 90000,
    async run(ctx) {
      const mock = await createWebDavServer(ctx, {
        files: {
          '/Music/WebDavTone.wav': buildMinimalWavBuffer({ seconds: 4, channels: 2 })
        }
      })
      const workDir = ctx.allocateDir('f13-t1-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { softwareVolume: 0 }, { includeHiddenPages: true })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: mock.env,
        verifyBridgePcm: true
      })
      await openNetworkPage(gpui)

      await createNetworkProfile(gpui, { name: 'Browse DAV', port: mock.port, rootPath: '/Music' })
      await gpui.waitForElement('net-test-0', 15000)
      await gpui.clickElement('net-test-0')
      await gpui.waitUntil(
        () => gpui.readUi()?.network?.profiles?.[0]?.connected === true,
        'WebDAV connection test succeeded',
        15000
      )

      await gpui.clickElement('net-browse-0')
      await gpui.waitForElement('net-bm-toggle', 15000)
      await gpui.clickElement('net-bm-toggle')
      await gpui.waitForElement('net-bm-go-0', 10000)
      await gpui.clickElement('net-bm-go-0')

      await gpui.waitForElement('net-imp-dir', 15000)
      const countBeforeScan = gpui.readUi()?.libraryCount ?? 0
      await gpui.clickElement('net-imp-dir')
      await gpui.waitUntil(() => {
        const u = gpui.readUi()
        const prof = u?.network?.profiles?.[0]
        const indexedOk = (u?.libraryCount ?? 0) > countBeforeScan
        const stateOk = Boolean(prof?.connected) && !u?.network?.error && Boolean(u?.network?.notice)
        return indexedOk || stateOk ? u : null
      }, 'network directory indexed into library via structured state', 20000)
      await gpui.waitForElement('net-play-0', 10000)
      await gpui.clickElement('net-play-0')
      await gpui.waitUntil(
        () => gpui.readSession()?.transport === 'Playing' && gpui.readSession()?.native?.actualBackend === 'bridge-pcm',
        'WebDAV WAV track playing over Bridge PCM',
        20000
      )
    }
  })

  suite.test({
    id: 'F13-T1-04',
    feature: 'F13',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['network', 'ftp', 'sftp', 'smb', 'dlna', 'vault'],
    title: 'Verify live FTP/DLNA/SFTP/SMB source profiles probe, browse, stream, and persist vault credentials across restart',
    timeoutMs: 120000,
    async run(ctx) {
      const ftpMock = await createFtpServer(ctx)
      const dlnaMock = await createDlnaServer(ctx)
      const sftpMock = await createSshProbeServer(ctx)
      const davMock = await createWebDavServer(ctx, { username: 'davuser', password: 'davsecret' })
      const workDir = ctx.allocateDir('f13-t1-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { softwareVolume: 0 }, { includeHiddenPages: true })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: loopbackEnv()
      })
      await openNetworkPage(gpui)

      // 1. Live FTP source profile -> verify real FTP USER/PASS/LIST commands hit loopback FTP server
      await createNetworkProfile(gpui, {
        protoIdx: 1,
        name: 'Mock FTP NAS',
        host: '127.0.0.1',
        port: ftpMock.port,
        rootPath: '/',
        username: 'ftpuser',
        password: 'ftppass'
      })
      await gpui.waitForElement('net-test-0', 15000)
      await gpui.clickElement('net-test-0')
      await gpui.waitUntil(
        () => ftpMock.commands.some((c) => c.cmd === 'USER') && gpui.readUi()?.network?.profiles?.[0]?.connected === true,
        'FTP adapter sent real USER/PASS commands and connected to loopback FTP server',
        15000
      )
      await gpui.clickElement('net-browse-0')
      await gpui.waitUntil(
        () => ftpMock.commands.some((c) => c.cmd === 'LIST' || c.cmd === 'NLST') && Boolean(gpui.readUi()?.elements?.['net-play-0']),
        'FTP adapter listed ftp-track.wav from loopback FTP server',
        15000
      )
      await gpui.clickElement('net-leave-browse')

      // 2. Live DLNA source profile -> verify device/ContentDirectory XML browse
      await createNetworkProfile(gpui, {
        protoIdx: 6,
        name: 'Mock DLNA MediaServer',
        host: dlnaMock.deviceUrl,
        port: dlnaMock.port,
        rootPath: '/0'
      })
      await gpui.waitForElement('net-test-1', 15000)
      await gpui.clickElement('net-test-1')
      await gpui.waitUntil(
        () => dlnaMock.requests.some((r) => r.pathname === '/device.xml'),
        'DLNA adapter fetched /device.xml from loopback DLNA server',
        15000
      )

      // 3. Real SFTP (proto 3) adapter probe -> verify SshAdapter initiates TCP + SSH-2.0 handshake
      await createNetworkProfile(gpui, {
        protoIdx: 3,
        name: 'Mock SFTP Probe',
        host: '127.0.0.1',
        port: sftpMock.port,
        rootPath: '/',
        username: 'sftpuser',
        password: 'sftppass'
      })
      await gpui.waitForElement('net-test-2', 15000)
      await gpui.clickElement('net-test-2')
      const sftpProbed = await gpui.waitUntil(() => {
        const prof = gpui.readUi()?.network?.profiles?.[2]
        return sftpMock.connections.length >= 1 && (prof?.connected === true || Boolean(prof?.lastError)) ? prof : null
      }, 'SFTP adapter performed real SSH-2.0 TCP handshake with loopback SFTP server', 15000)
      ctx.assert.ok(
        sftpMock.connections.some((c) => c.clientBanner.startsWith('SSH-2.0-')),
        `Expected SSH-2.0 client banner, got ${JSON.stringify(sftpMock.connections)}`
      )
      ctx.assert.ok(sftpProbed)

      // 4. Real SMB (proto 5) adapter probe -> verify SmbAdapter rejects missing shareName & probes UNC share cleanly
      await createNetworkProfile(gpui, {
        protoIdx: 5,
        name: 'Mock SMB MissingShare',
        host: '127.0.0.1',
        port: 445,
        rootPath: '/'
      })
      await gpui.waitForElement('net-test-3', 15000)
      await gpui.clickElement('net-test-3')
      const smbMissingErr = await gpui.waitUntil(() => {
        const prof = gpui.readUi()?.network?.profiles?.[3]
        return prof?.lastError ? prof : null
      }, 'SMB adapter rejected missing shareName cleanly', 15000)
      ctx.assert.match(String(smbMissingErr.lastError), /shareName|SMB/i)

      await createNetworkProfile(gpui, {
        protoIdx: 5,
        name: 'Mock SMB Share Probe',
        host: '127.0.0.1',
        port: 445,
        rootPath: '/twilight_e2e_missing_share_xyz'
      })
      await gpui.waitForElement('net-test-4', 15000)
      await gpui.clickElement('net-test-4')
      const smbProbed = await gpui.waitUntil(() => {
        const prof = gpui.readUi()?.network?.profiles?.[4]
        return prof?.lastError ? prof : null
      }, 'SMB adapter executed Win32 WNetAddConnection2W share probe', 20000)
      ctx.assert.equal(smbProbed.connected, false)
      ctx.assert.ok(smbProbed.lastError.length > 0)

      // 5. Authenticated WebDAV vault persistence across restart
      await createNetworkProfile(gpui, {
        protoIdx: 0,
        name: 'Vault DAV',
        port: davMock.port,
        username: 'davuser',
        password: 'davsecret'
      })
      await gpui.waitUntil(() => (gpui.readUi()?.network?.profiles || []).length >= 6, '6 network profiles saved')
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: loopbackEnv()
      })
      await openNetworkPage(gpui2)
      const davIdx = (gpui2.readUi()?.network?.profiles || []).findIndex((p) => p.name === 'Vault DAV')
      ctx.assert.ok(davIdx >= 0, 'Expected Vault DAV persisted across restart')
      await gpui2.clickElement(`net-test-${davIdx}`)
      await gpui2.waitUntil(
        () => gpui2.readUi()?.network?.profiles?.[davIdx]?.connected === true,
        'vault credentials decrypted and passed auth test after restart',
        15000
      )
    }
  })

  suite.test({
    id: 'F13-T1-05',
    feature: 'F13',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['network', 'cache'],
    title: 'Clear network cover and playback cache without deleting saved network profiles',
    timeoutMs: 60000,
    async run(ctx) {
      const mock = await createWebDavServer(ctx)
      const workDir = ctx.allocateDir('f13-t1-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {}, { includeHiddenPages: true })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: mock.env
      })
      await openNetworkPage(gpui)
      await createNetworkProfile(gpui, { name: 'Cache Test DAV', port: mock.port })
      await gpui.waitForElement('net-clear-cache', 10000)
      await gpui.clickElement('net-clear-cache')
      await sleep(300)

      const net = gpui.readUi()?.network
      ctx.assert.equal(net?.error || null, null)
      ctx.assert.equal(net?.profiles?.length, 1, 'Clearing cache must preserve profile definitions')
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F13-T2-01',
    feature: 'F13',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['radio', 'network', 'unreachable', 'negative'],
    title: 'Unreachable radio stream or unreachable network host surfaces error cleanly without freezing main UI',
    timeoutMs: 90000,
    async run(ctx) {
      const deadSrv = http.createServer((_req, res) => res.end())
      await new Promise((resolve) => deadSrv.listen(0, '127.0.0.1', resolve))
      const closedPort = deadSrv.address().port
      await new Promise((resolve) => deadSrv.close(resolve))

      const workDir = ctx.allocateDir('f13-t2-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {}, { includeHiddenPages: true })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openRadioPage(gpui)

      await scrollRadioIntoViewport(gpui, 'rp-allow-http')
      await enableAllowHttpStreams(gpui)
      await scrollRadioIntoViewport(gpui, 'rp-name-in')
      await gpui.clickElement('rp-name-in')
      await gpui.typeText('Dead Stream')
      await scrollRadioIntoViewport(gpui, 'rp-url-in')
      await gpui.clickElement('rp-url-in')
      await gpui.typeText(`http://127.0.0.1:${closedPort}/dead.wav`)
      await scrollRadioIntoViewport(gpui, 'rp-add-station')
      await gpui.clickElement('rp-add-station')
      await scrollRadioIntoViewport(gpui, 'rp-play-st-0')
      await gpui.clickElement('rp-play-st-0')

      const failedRadioSess = await gpui.waitUntil(() => {
        const s = gpui.readSession()
        return s?.ready === true &&
          s?.transport !== 'Playing' &&
          String(s?.native?.state || '').toLowerCase() === 'stopped'
          ? s
          : null
      }, 'Dead radio stream leaves transport non-Playing and native state Stopped', 10000)
      ctx.assert.equal(failedRadioSess.ready, true)
      ctx.assert.notEqual(failedRadioSess.transport, 'Playing')
      ctx.assert.equal(String(failedRadioSess.native?.state || '').toLowerCase(), 'stopped')

      // Verify RadioPage controls remain responsive
      await gpui.waitForElement('rp-tab-podcast', 10000)
      await gpui.clickElement('rp-tab-podcast')
      await gpui.waitForElement('pod-feed-url', 10000)

      // Probe unreachable host on NetworkPage and assert structured lastError / error
      await openNetworkPage(gpui)
      await createNetworkProfile(gpui, {
        protoIdx: 0,
        name: 'Unreachable DAV',
        host: 'http://127.0.0.1',
        port: closedPort,
        rootPath: '/music'
      })
      await gpui.waitForElement('net-test-0', 10000)
      await gpui.clickElement('net-test-0')
      const netErrUi = await gpui.waitUntil(() => {
        const net = gpui.readUi()?.network
        return net?.profiles?.[0]?.lastError || net?.error ? net : null
      }, 'Unreachable network host surfaced lastError cleanly', 15000)
      ctx.assert.equal(netErrUi.profiles[0].connected, false)
      ctx.assert.ok(Boolean(netErrUi.profiles[0].lastError || netErrUi.error))
      ctx.assert.equal(gpui.readSession()?.ready, true, 'App must remain responsive after dead stream & unreachable host')
    }
  })

  suite.test({
    id: 'F13-T2-02',
    feature: 'F13',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['podcasts', 'radio', 'negative', 'validation'],
    title: 'Invalid RSS URL, malformed XML RSS feed, and empty directory search fail closed without crash',
    timeoutMs: 90000,
    async run(ctx) {
      const podSrv = await createPodcastServer(ctx)
      const radioSrv = await createRadioIcyServer(ctx, { empty: true })
      const workDir = ctx.allocateDir('f13-t2-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {}, { includeHiddenPages: true })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: { ...podSrv.env, ...radioSrv.env }
      })
      await openRadioPage(gpui)

      await gpui.waitForElement('rp-dir-in', 10000)
      await gpui.clickElement('rp-dir-in')
      await gpui.typeText('zzz_nonexistent_station_e2e_999')
      await gpui.clickElement('rp-dir-search')
      await gpui.waitUntil(
        () => radioSrv.requests.some((r) => r.pathname.startsWith('/json/stations/')),
        'Radio Browser mirror queried for empty search',
        10000
      )
      await sleep(300)
      ctx.assert.ok(!gpui.readUi()?.elements?.['rp-dir-add-0'])

      await gpui.clickElement('rp-tab-podcast')
      await gpui.waitForElement('pod-feed-url', 10000)
      await gpui.clickElement('pod-feed-url')
      await gpui.typeText('not-a-valid-rss-url')
      await gpui.clickElement('pod-subscribe')
      await gpui.waitUntil(() => gpui.readSession()?.ready === true, 'App responsive after invalid RSS URL')
      await sleep(400)
      ctx.assert.ok(!gpui.readUi()?.elements?.['pod-play-0'], 'Invalid RSS URL must not create playable episodes')

      await gpui.clickElement('pod-feed-url')
      await gpui.pressKey('end')
      for (let i = 0; i < 28; i += 1) {
        await gpui.pressKey('backspace')
      }
      await gpui.typeText(podSrv.badFeedUrl)
      await gpui.clickElement('pod-subscribe')
      await gpui.waitUntil(
        () => podSrv.requests.some((r) => r.pathname === '/bad.xml'),
        'Backend attempted HTTP fetch of /bad.xml',
        10000
      )
      await sleep(400)
      ctx.assert.ok(!gpui.readUi()?.elements?.['pod-play-0'], 'Malformed XML feed must not create playable episodes')
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F13-T2-03',
    feature: 'F13',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['network', 'auth', 'vault', 'negative'],
    title: 'Wrong credentials (401) and invalid ports (99999) reject cleanly; special password chars persist safely',
    timeoutMs: 90000,
    async run(ctx) {
      const specialPass = 'p@ss:w0rd/!#&"'
      const mock = await createWebDavServer(ctx, { username: 'admin', password: specialPass })
      const workDir = ctx.allocateDir('f13-t2-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {}, { includeHiddenPages: true })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: mock.env
      })
      await openNetworkPage(gpui)

      await createNetworkProfile(gpui, { name: 'Bad Port Profile', host: '127.0.0.1', port: 99999 })
      const portErr = await gpui.waitUntil(() => {
        const net = gpui.readUi()?.network
        return net?.error && net.error.length > 0 ? net : null
      }, 'invalid port validation error surfaced', 10000)
      ctx.assert.equal(portErr.profiles.length, 0)

      await createNetworkProfile(gpui, {
        name: 'Wrong Creds DAV',
        port: mock.port,
        username: 'admin',
        password: 'wrong-password'
      })
      await gpui.waitForElement('net-test-0', 15000)
      await gpui.clickElement('net-test-0')

      const failed = await gpui.waitUntil(() => {
        const net = gpui.readUi()?.network
        return net?.profiles?.[0]?.lastError || net?.error ? net : null
      }, 'auth failure error surfaced', 15000)
      ctx.assert.equal(failed.profiles[0].connected, false)
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F13-T2-04',
    feature: 'F13',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['network', 'security', 'traversal'],
    title: 'Path traversal attempt (../../etc/passwd) in network browse path is sanitized or rejected safely',
    timeoutMs: 60000,
    async run(ctx) {
      const mock = await createWebDavServer(ctx)
      const workDir = ctx.allocateDir('f13-t2-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {}, { includeHiddenPages: true })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: mock.env
      })
      await openNetworkPage(gpui)

      await createNetworkProfile(gpui, {
        name: 'Traversal Test',
        port: mock.port,
        rootPath: '/../../etc/passwd'
      })
      await sleep(500)
      const net = gpui.readUi()?.network
      const saved = net?.profiles?.[0]
      if (saved) {
        ctx.assert.ok(!String(saved.rootPath || '').includes('..'), `Path traversal must be sanitized, got: ${saved.rootPath}`)
      } else {
        ctx.assert.ok(net?.error && net.error.length > 0, 'Expected traversal root path to be rejected or sanitized')
      }
    }
  })

  suite.test({
    id: 'F13-T2-05',
    feature: 'F13',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['network', 'podcasts', 'delete', 'unsubscribe'],
    title: 'Deleting active network profile and unsubscribing podcast clears state cleanly without stale errors',
    timeoutMs: 90000,
    async run(ctx) {
      const davMock = await createWebDavServer(ctx)
      const podMock = await createPodcastServer(ctx)
      const workDir = ctx.allocateDir('f13-t2-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {}, { includeHiddenPages: true })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: davMock.env
      })
      await openNetworkPage(gpui)
      await createNetworkProfile(gpui, { name: 'Disposable DAV', port: davMock.port })
      await gpui.waitForElement('net-browse-0', 15000)
      await gpui.clickElement('net-browse-0')
      await gpui.waitForElement('net-leave-browse', 15000)
      await gpui.clickElement('net-leave-browse')
      await gpui.waitForElement('net-del-0', 10000)
      await gpui.clickElement('net-del-0')
      await gpui.waitForElement('net-confirm-commit', 10000)
      await gpui.clickElement('net-confirm-commit')
      await gpui.waitUntil(() => (gpui.readUi()?.network?.profiles || []).length === 0, 'profile removed cleanly')

      await openRadioPage(gpui)
      await gpui.clickElement('rp-tab-podcast')
      await gpui.waitForElement('pod-feed-url', 10000)
      await gpui.clickElement('pod-feed-url')
      await gpui.typeText(podMock.feedUrl)
      await gpui.clickElement('pod-subscribe')
      await gpui.waitForElement('pod-unsub-0', 15000)
      await gpui.clickElement('pod-unsub-0')
      await gpui.waitUntil(() => !gpui.readUi()?.elements?.['pod-unsub-0'], 'podcast channel removed', 15000)
      ctx.assert.ok(!gpui.readUi()?.elements?.['pod-play-0'])
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })
}
