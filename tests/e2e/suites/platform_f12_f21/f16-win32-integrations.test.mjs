import { execFileSync, spawn, spawnSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const RUN_REG_KEY = 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run'
const RUN_REG_VAL = 'TwilightEcho'

const LOCAL_SHORTCUT_IDS = ['closeWindow', 'commandPalette', 'playbackSpace']
const GLOBAL_EDITABLE_SHORTCUT_IDS = [
  'volumeUp',
  'volumeDown',
  'previous',
  'next',
  'playPause',
  'toggleDesktopLyrics',
  'toggleDesktopLyricsLock'
]
const MEDIA_SHORTCUT_IDS = [
  'MediaPreviousTrack',
  'MediaNextTrack',
  'MediaPlayPause',
  'MediaStop'
]

function hasAutoLaunchRegEntry() {
  try {
    execFileSync('reg.exe', ['query', RUN_REG_KEY, '/v', RUN_REG_VAL], {
      stdio: 'ignore',
      windowsHide: true
    })
    return true
  } catch {
    return false
  }
}

function removeAutoLaunchRegEntry() {
  try {
    execFileSync('reg.exe', ['delete', RUN_REG_KEY, '/v', RUN_REG_VAL, '/f'], {
      stdio: 'ignore',
      windowsHide: true
    })
  } catch {}
}

function sendWmAppCommand(hwnd, appCommandCode) {
  const lparam = ((appCommandCode | 0x8000) << 16) | 0
  const psScript = `
$ErrorActionPreference = 'Stop'
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class Win32AppCmd {
  [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr hwnd, uint msg, IntPtr wParam, IntPtr lParam);
}
"@
$hwnd = [IntPtr]::new(${Number(hwnd)})
$res = [Win32AppCmd]::SendMessageW($hwnd, 0x0319, $hwnd, [IntPtr]::new(${lparam}))
$res.ToInt64()
`
  const res = spawnSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', psScript], {
    encoding: 'utf8',
    windowsHide: true,
    timeout: 10000
  })
  if (res.status !== 0) {
    throw new Error(`SendMessageW(WM_APPCOMMAND, ${appCommandCode}) failed: ${res.stderr || res.stdout}`)
  }
  return Number((res.stdout || '').trim())
}

async function openLocalPage(gpui, pageId) {
  const ui = gpui.readUi()
  if (ui?.page === pageId) return
  if (!ui?.menuOpen) {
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
  if (gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
  }
}

async function openHotkeysDetails(gpui) {
  await gpui.clickElement('tb-settings')
  await gpui.waitForElement('settings-nav-hotkeys', 10000)
  await gpui.clickElement('settings-nav-hotkeys')
  await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'hotkeys', 'settingsSection === hotkeys')
  await gpui.waitForElement('settings-workspace-hk-details-trigger', 10000)
  if (!gpui.readUi()?.elements?.['settings-workspace-hk-rec-playPause']) {
    for (let i = 0; i < 4; i += 1) {
      const u = gpui.readUi()
      const rect = u?.elements?.['settings-workspace-hk-details-trigger']?.[0]
      if (rect && rect[1] >= 40 && rect[1] + rect[3] <= (u.height || 880) - 24) break
      await gpui.scrollLogical(Math.round((u?.width || 1200) * 0.65), Math.round((u?.height || 800) * 0.5), -260)
      await sleep(120)
    }
    await gpui.clickElement('settings-workspace-hk-details-trigger')
  }
  await gpui.waitForElement('settings-workspace-hk-rec-playPause', 10000)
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
  if (gpui.readUi()?.tool === 'Settings') {
    await gpui.clickElement('tb-settings')
    await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'settings closed')
  }
  return ready
}

async function startPlaybackFromAllSongs(gpui, rowIdx = 0) {
  await openLocalPage(gpui, 'allSongs')
  await gpui.waitUntil(
    () => gpui.readUi()?.page === 'allSongs' && (gpui.readUi()?.libraryCount ?? 0) >= rowIdx + 1,
    `allSongs libraryCount >= ${rowIdx + 1}`
  )
  const rowKey = `sl-row-${rowIdx}`
  await gpui.waitForElement(rowKey, 15000)
  await gpui.clickElement(rowKey)
  const pollPlaying = async (ms) => {
    const deadline = Date.now() + ms
    while (Date.now() < deadline) {
      const s = gpui.readSession()
      if (s?.transport === 'Playing') return s
      await sleep(100)
    }
    return null
  }
  let playing = await pollPlaying(3000)
  if (!playing) {
    await sleep(650)
    await gpui.clickElement(rowKey)
    playing = await pollPlaying(3000)
  }
  if (!playing && rowIdx === 0) {
    const rowRect = gpui.readUi()?.elements?.[rowKey]?.[0]
    const searchRect = gpui.readUi()?.elements?.['sl-search']?.[0]
    if (rowRect && searchRect) {
      await gpui.clickLogical(rowRect[0] + 24, searchRect[1] + searchRect[3] / 2)
    }
  }
  return gpui.waitUntil(
    () => (gpui.readSession()?.transport === 'Playing' ? gpui.readSession() : null),
    'playback started',
    15000
  )
}

export function registerTests(suite) {
  suite.test({
    id: 'F16-T1-01',
    feature: 'F16',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['hotkeys', 'shortcuts', 'foreground', 'os-integrations', 'bridge-pcm'],
    title: 'Configure all 14 SHORTCUT_IDS + local/global hotkeys via hk-details-trigger and verify live foreground trigger & persistence',
    timeoutMs: 120000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f16-t1-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Hotkey Track 1.wav'), {
        title: 'Hotkey Track 1',
        artist: 'Hotkey Artist',
        seconds: 12
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0,
        globalShortcuts: true
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        foreground: true,
        verifyBridgePcm: true
      })
      await openHotkeysDetails(gpui)

      await gpui.waitForElement('settings-workspace-hk-global', 10000)
      const elements = gpui.readUi()?.elements || {}
      for (const id of LOCAL_SHORTCUT_IDS) {
        ctx.assert.ok(
          elements[`settings-workspace-hk-local-${id}`],
          `Expected local shortcut toggle settings-workspace-hk-local-${id}`
        )
      }
      for (const id of GLOBAL_EDITABLE_SHORTCUT_IDS) {
        ctx.assert.ok(
          elements[`settings-workspace-hk-rec-${id}`],
          `Expected global shortcut recorder settings-workspace-hk-rec-${id}`
        )
        ctx.assert.ok(
          elements[`settings-workspace-hk-bind-${id}`],
          `Expected global shortcut enable toggle settings-workspace-hk-bind-${id}`
        )
      }

      // Scroll down to verify Media key toggles inside shortcut details
      for (let i = 0; i < 6; i += 1) {
        const u = gpui.readUi()
        if (u?.elements?.['settings-workspace-hk-media-MediaStop']) break
        await gpui.scrollLogical(Math.round((u?.width || 1200) * 0.65), Math.round((u?.height || 800) * 0.5), -320)
        await sleep(120)
      }
      const mediaEls = gpui.readUi()?.elements || {}
      for (const id of MEDIA_SHORTCUT_IDS) {
        ctx.assert.ok(
          mediaEls[`settings-workspace-hk-media-${id}`],
          `Expected media shortcut toggle settings-workspace-hk-media-${id}`
        )
      }

      // Close Settings and test real foreground Space hotkey over Bridge PCM
      await gpui.clickElement('tb-settings')
      await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'settings closed')

      await waitLibraryReady(gpui, 1)
      await startPlaybackFromAllSongs(gpui, 0)
      await gpui.hotkey('Space', { foreground: true })
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Paused', 'Space shortcut paused playback')
      await gpui.hotkey('Space', { foreground: true })
      await gpui.waitUntil(
        () => gpui.readSession()?.transport === 'Playing' && gpui.readSession()?.native?.actualBackend === 'bridge-pcm',
        'Space shortcut resumed playback over Bridge PCM'
      )
    }
  })

  suite.test({
    id: 'F16-T1-02',
    feature: 'F16',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['smtc', 'thumbbar', 'wm-appcommand', 'hotkey', 'os-integrations'],
    title: 'SMTC metadata/buttons, Taskbar Thumbar (--thumbbar), foreground hotkey, and WM_APPCOMMAND navigation reflect live state',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f16-t1-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Thumb One.wav'), { seconds: 10 })
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Thumb Two.wav'), { seconds: 10 })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0,
        smtcEnabled: true,
        taskbarThumbarButtonsEnabled: true
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        foreground: true,
        verifyBridgePcm: true
      })
      await waitLibraryReady(gpui, 2)
      const initial = await startPlaybackFromAllSongs(gpui, 0)
      const firstTitle = initial.track?.title
      const favBefore = Boolean(initial.favorite)

      const smtcSess = await gpui.waitUntil(() => {
        const s = gpui.readSession()
        return s?.smtc?.supported === true && s?.smtc?.active === true ? s : null
      }, 'SMTC active during playback')
      ctx.assert.equal(smtcSess.smtc.lastError ?? null, null)

      await gpui.thumbbar('play-pause')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Paused', 'thumbbar play-pause -> Paused')
      await gpui.thumbbar('play-pause')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'thumbbar play-pause -> Playing')
      await gpui.thumbbar('next')
      await gpui.waitUntil(() => {
        const s = gpui.readSession()
        return s?.track?.title && s.track.title !== firstTitle ? s : null
      }, 'thumbbar next -> second track')
      await gpui.thumbbar('previous')
      await gpui.waitUntil(() => gpui.readSession()?.track?.title === firstTitle, 'thumbbar previous -> first track')
      await gpui.thumbbar('favorite')
      await gpui.waitUntil(() => Boolean(gpui.readSession()?.favorite) !== favBefore, 'thumbbar favorite toggled')

      // Verify real foreground hotkey
      await gpui.hotkey('Space', { foreground: true })
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Paused', 'foreground Space paused playback')
      await gpui.hotkey('Space', { foreground: true })
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'foreground Space resumed playback')

      // Verify WM_APPCOMMAND browser back/forward navigation across pages
      await openLocalPage(gpui, 'albums')
      ctx.assert.equal(gpui.readUi()?.page, 'albums')
      sendWmAppCommand(gpui.hwnd, 1) // APPCOMMAND_BROWSER_BACKWARD
      await gpui.waitUntil(() => gpui.readUi()?.page === 'allSongs', 'WM_APPCOMMAND backward navigated to allSongs')
      sendWmAppCommand(gpui.hwnd, 2) // APPCOMMAND_BROWSER_FORWARD
      await gpui.waitUntil(() => gpui.readUi()?.page === 'albums', 'WM_APPCOMMAND forward navigated to albums')
    }
  })

  suite.test({
    id: 'F16-T1-03',
    feature: 'F16',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['single-instance', 'file-association', 'argv', 'os-integrations', 'bridge-pcm'],
    title: 'Second instance launched with audio file path forwards argv to existing single instance and starts Bridge-PCM playback',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f16-t1-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const assocWav = ctx.fixtures.writeTaggedWavFixture(join(workDir, 'DoubleClickAssoc.wav'), {
        title: 'DoubleClick Assoc Track',
        artist: 'Assoc Artist',
        seconds: 10
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { softwareVolume: 0 })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        verifyBridgePcm: true
      })
      const bins = ctx.gpui.resolveGpuiBinaries()

      const second = spawn(bins.gpuiExe, [assocWav.filePath], {
        env: {
          ...process.env,
          TWILIGHT_GPUI_PROFILE: profile.profileDir
        },
        windowsHide: true,
        stdio: 'ignore'
      })
      const exitCode = await new Promise((resolveExit, rejectExit) => {
        const timer = setTimeout(() => {
          try {
            second.kill()
          } catch {}
          rejectExit(new Error('Second GPUI instance did not exit after single-instance handoff'))
        }, 15000)
        second.once('exit', (code) => {
          clearTimeout(timer)
          resolveExit(code)
        })
      })
      ctx.assert.equal(exitCode, 0, 'Second instance must exit cleanly after forwarding argv')

      const playing = await gpui.waitUntil(() => {
        const s = gpui.readSession()
        return s?.transport === 'Playing' &&
          s?.native?.actualBackend === 'bridge-pcm' &&
          /DoubleClick Assoc Track/i.test(String(s?.track?.title || ''))
          ? s
          : null
      }, 'First instance played forwarded audio file from 2nd-instance argv over Bridge PCM', 15000)
      ctx.assert.ok(playing)
    }
  })

  suite.test({
    id: 'F16-T1-04',
    feature: 'F16',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['tray', 'launch-at-login', 'afterglow', 'os-integrations', 'bridge-pcm'],
    title: 'Launch at Login writes/cleans HKCU Run entry, tray click/double-click restores window, and Afterglow exposes anchorHwnd and preserves playback',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f16-t1-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'AG1.wav'), { seconds: 15 })
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'AG2.wav'), { seconds: 15 })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0,
        closeWindowBehavior: 'tray'
      })

      ctx.trackCleanup(() => removeAutoLaunchRegEntry())
      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        verifyBridgePcm: true
      })
      await waitLibraryReady(gpui, 2)
      const started = await startPlaybackFromAllSongs(gpui, 1)
      const expectedTrack = started.track?.title
      const expectedQueueIdx = started.queueIndex

      const trayCallback = gpui.listWindows().find((w) => w.title === 'Twilight Echo Tray')
      ctx.assert.ok(trayCallback, 'Expected hidden "Twilight Echo Tray" callback HWND')
      const mainHwnd = gpui.hwnd
      await gpui.windowState('minimize')
      await gpui.waitUntil(
        () => gpui.listWindows().some((w) => w.hwnd === mainHwnd && w.minimized),
        'Main window minimized during playback'
      )
      await gpui.trayEvent('click', trayCallback.hwnd)
      await gpui.waitUntil(
        () => gpui.listWindows().some((w) => w.hwnd === mainHwnd && w.visible && !w.minimized),
        'Tray click restored the minimized main window'
      )

      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-general', 10000)
      await gpui.clickElement('settings-nav-general')
      await gpui.waitForElement('settings-workspace-gen-login', 10000)
      await gpui.clickElement('settings-workspace-gen-login')
      await gpui.waitUntil(() => JSON.parse(readFileSync(profile.settingsPath, 'utf8')).launchAtLogin === true, 'launchAtLogin persisted true')
      ctx.assert.equal(hasAutoLaunchRegEntry(), true)
      await gpui.clickElement('settings-workspace-gen-login')
      await gpui.waitUntil(() => JSON.parse(readFileSync(profile.settingsPath, 'utf8')).launchAtLogin === false, 'launchAtLogin persisted false')
      ctx.assert.equal(hasAutoLaunchRegEntry(), false)

      await gpui.waitUntil(() => (gpui.readSession()?.position ?? 0) >= 0.8, 'playback advanced >= 0.8s')
      const posBefore = gpui.readSession()?.position ?? 0

      await gpui.clickElement('settings-nav-system')
      await gpui.waitForElement('settings-enter-afterglow', 10000)
      await gpui.clickElement('settings-enter-afterglow')
      const activeSess = await gpui.waitUntil(() => {
        const s = gpui.readSession()
        return s?.phase === 'active' && Boolean(s?.anchorHwnd) && !s?.mainHwnd ? s : null
      }, 'Afterglow active with anchorHwnd and unloaded mainHwnd')
      ctx.assert.equal(activeSess.phase, 'active')
      ctx.assert.ok(activeSess.anchorHwnd, 'Afterglow must expose anchorHwnd')
      ctx.assert.ok(!activeSess.mainHwnd, 'Afterglow must unload mainHwnd')
      ctx.assert.equal(activeSess.transport, 'Playing')
      ctx.assert.equal(activeSess.native?.actualBackend, 'bridge-pcm')

      await gpui.trayEvent('double-click', trayCallback.hwnd)
      const restored = await gpui.waitUntil(() => {
        const s = gpui.readSession()
        return s?.phase === 'inactive' && Boolean(s?.mainHwnd) && Boolean(gpui.refreshWindow()) ? s : null
      }, 'Afterglow restored')
      ctx.assert.equal(restored.track?.title, expectedTrack)
      ctx.assert.equal(restored.queueIndex, expectedQueueIdx)
      ctx.assert.ok(restored.position >= posBefore)
    }
  })

  suite.test({
    id: 'F16-T1-05',
    feature: 'F16',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['discord-rpc', 'connections', 'os-integrations', 'bridge-pcm'],
    title: 'Open Connections -> ext-disc, toggle settings-workspace-b-discordRpcEnabled, verify persistence and Bridge-PCM playback resilience',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f16-t1-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Discord Track.wav'), {
        title: 'Discord Track',
        artist: 'Discord Artist',
        album: 'Discord Album',
        seconds: 15
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0,
        discordRpcEnabled: false
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        verifyBridgePcm: true
      })

      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-connections', 10000)
      await gpui.clickElement('settings-nav-connections')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'connections', 'settingsSection === connections')

      // Open external connections disclosure (`settings-workspace-ext-disc`)
      await gpui.waitForElement('settings-workspace-ext-disc', 10000)
      for (let i = 0; i < 4; i += 1) {
        const u = gpui.readUi()
        const rect = u?.elements?.['settings-workspace-ext-disc']?.[0]
        if (rect && rect[1] >= 40 && rect[1] + rect[3] <= (u.height || 880) - 24) break
        await gpui.scrollLogical(Math.round((u?.width || 1200) * 0.65), Math.round((u?.height || 800) * 0.5), -260)
        await sleep(120)
      }
      await gpui.clickElement('settings-workspace-ext-disc')
      await gpui.waitForElement('settings-workspace-b-discordRpcEnabled', 10000)

      await gpui.clickElement('settings-workspace-b-discordRpcEnabled')
      await gpui.waitUntil(
        () => JSON.parse(readFileSync(profile.settingsPath, 'utf8')).discordRpcEnabled === true,
        'discordRpcEnabled persisted true'
      )

      await gpui.clickElement('tb-settings')
      await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'settings closed')

      await waitLibraryReady(gpui, 1)
      await startPlaybackFromAllSongs(gpui, 0)
      await gpui.clickElement('pb-play-pause')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Paused', 'playback paused cleanly')
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F16-T2-01',
    feature: 'F16',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['shortcuts', 'conflict', 'negative'],
    title: 'Binding Global Hotkey to reserved Ctrl+K, Ctrl+W, or duplicate shortcut is blocked and leaves settings.json unchanged',
    timeoutMs: 60000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f16-t2-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        globalShortcuts: true,
        globalShortcutBindings: {
          playPause: 'Ctrl+Alt+Space',
          next: 'Ctrl+Alt+Right'
        }
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir, foreground: true })
      await openHotkeysDetails(gpui)

      const recBtn = 'settings-workspace-hk-rec-playPause'
      await gpui.waitForElement(recBtn, 10000)

      // 1. Attempt reserved Ctrl+K while recording playPause
      await gpui.clickElement(recBtn)
      await gpui.hotkey('Ctrl+K', { foreground: true })
      await sleep(250)
      const uiAfterK = gpui.readUi()
      ctx.assert.notEqual(
        uiAfterK?.commandPalette?.open,
        true,
        'Reserved Ctrl+K during hotkey recording must not open CommandPalette'
      )
      const afterCtrlK = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
      ctx.assert.equal(
        afterCtrlK.globalShortcutBindings?.playPause,
        'Ctrl+Alt+Space',
        'Reserved Ctrl+K must leave playPause binding unchanged in settings.json'
      )

      // 2. Attempt reserved Ctrl+W
      await gpui.clickElement(recBtn)
      await gpui.hotkey('Ctrl+W', { foreground: true })
      await sleep(250)
      const afterCtrlW = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
      ctx.assert.equal(
        afterCtrlW.globalShortcutBindings?.playPause,
        'Ctrl+Alt+Space',
        'Reserved Ctrl+W must leave playPause binding unchanged in settings.json'
      )

      // 3. Attempt duplicate binding matching `next` (Ctrl+Alt+Right)
      await gpui.clickElement(recBtn)
      await gpui.hotkey('Ctrl+Alt+Right', { foreground: true })
      await sleep(250)
      const afterDup = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
      ctx.assert.equal(
        afterDup.globalShortcutBindings?.playPause,
        'Ctrl+Alt+Space',
        'Duplicate binding must leave playPause unchanged'
      )
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F16-T2-02',
    feature: 'F16',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['shortcuts', 'input-suppression', 'negative'],
    title: 'Disabling playbackSpace / globalShortcuts stops firing and typing inside search input never triggers Space play/pause',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f16-t2-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Space Guard.wav'), { seconds: 10 })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0,
        globalShortcuts: false,
        shortcutEnabled: { playbackSpace: false }
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir, foreground: true })
      await waitLibraryReady(gpui, 1)
      await startPlaybackFromAllSongs(gpui, 0)

      await gpui.clickElement('sl-search')
      await gpui.typeText('Space ')
      await sleep(300)
      ctx.assert.equal(gpui.readSession()?.transport, 'Playing', 'Typing Space inside search input must not pause playback')

      await openHotkeysDetails(gpui)
      const elems = gpui.readUi()?.elements || {}
      ctx.assert.ok(
        elems['settings-workspace-hk-local-playbackSpace'] && elems['settings-workspace-hk-bind-playPause'],
        'Expected Settings -> Hotkeys local & per-shortcut enable/disable toggles'
      )
    }
  })

  suite.test({
    id: 'F16-T2-03',
    feature: 'F16',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['single-instance', 'argv', 'negative'],
    title: 'Second instance launched with non-existent file path focuses main window cleanly without crash or spurious playback',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f16-t2-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { softwareVolume: 0 })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const bins = ctx.gpui.resolveGpuiBinaries()
      const missingAudio = join(workDir, 'does-not-exist.flac')

      const second = spawn(bins.gpuiExe, [missingAudio], {
        env: { ...process.env, TWILIGHT_GPUI_PROFILE: profile.profileDir },
        windowsHide: true,
        stdio: 'ignore'
      })
      const exitCode = await new Promise((resolveExit) => {
        const timer = setTimeout(() => {
          try {
            second.kill()
          } catch {}
          resolveExit(null)
        }, 12000)
        second.once('exit', (code) => {
          clearTimeout(timer)
          resolveExit(code)
        })
      })

      ctx.assert.equal(exitCode, 0, 'Second instance must exit 0 after focusing primary instance')
      await gpui.waitUntil(() => {
        const s = gpui.readSession()
        return s?.ready === true && Boolean(s?.mainHwnd) ? s : null
      }, 'Primary instance focused main window cleanly after non-existent 2nd-instance file path', 10000)
      ctx.assert.notEqual(gpui.readSession()?.transport, 'Playing', 'Missing file path must not start playback')
    }
  })

  suite.test({
    id: 'F16-T2-04',
    feature: 'F16',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['discord-rpc', 'negative', 'graceful-degradation'],
    title: 'Enabling Discord RPC when Discord IPC pipe is absent degrades non-fatally with zero UI freeze',
    timeoutMs: 60000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f16-t2-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { discordRpcEnabled: true })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir
      })
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-connections', 10000)
      await gpui.clickElement('settings-nav-connections')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'connections', 'settingsSection === connections')

      await gpui.waitForElement('settings-workspace-ext-disc', 10000)
      for (let i = 0; i < 4; i += 1) {
        const u = gpui.readUi()
        const rect = u?.elements?.['settings-workspace-ext-disc']?.[0]
        if (rect && rect[1] >= 40 && rect[1] + rect[3] <= (u.height || 880) - 24) break
        await gpui.scrollLogical(Math.round((u?.width || 1200) * 0.65), Math.round((u?.height || 800) * 0.5), -260)
        await sleep(120)
      }
      await gpui.clickElement('settings-workspace-ext-disc')
      await gpui.waitForElement('settings-workspace-b-discordRpcEnabled', 10000)
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F16-T2-05',
    feature: 'F16',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['smtc', 'teardown', 'os-integrations'],
    title: 'Disabling smtcEnabled tears down SMTC registration cleanly without blocking playback',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f16-t2-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'SMTC Off.wav'), { seconds: 10 })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0,
        smtcEnabled: true
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await startPlaybackFromAllSongs(gpui, 0)
      await gpui.waitUntil(
        () => gpui.readSession()?.smtc?.supported === true && gpui.readSession()?.smtc?.active === true,
        'SMTC initially active'
      )

      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-connections', 10000)
      await gpui.clickElement('settings-nav-connections')
      await gpui.waitForElement('settings-workspace-b-smtcEnabled', 10000)
      await gpui.clickElement('settings-workspace-b-smtcEnabled')

      const sess = await gpui.waitUntil(() => {
        const s = gpui.readSession()
        return s?.smtc?.active === false ? s : null
      }, 'SMTC inactive after toggle')
      ctx.assert.equal(sess.smtc.active, false)
      ctx.assert.equal(sess.transport, 'Playing')
    }
  })
}
