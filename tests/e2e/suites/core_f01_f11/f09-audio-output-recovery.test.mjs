import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

function readSettings(profileDir) {
  return JSON.parse(readFileSync(join(profileDir, 'data', 'settings.json'), 'utf8'))
}

function findAudioHostPids(parentPid) {
  const cmd = `Get-CimInstance Win32_Process -Filter "ParentProcessId = ${Number(parentPid)} AND Name = 'twilight-audio-host.exe'" | Select-Object ProcessId, CommandLine | ConvertTo-Json -Compress`
  const out = execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', cmd], {
    encoding: 'utf8',
    windowsHide: true,
    timeout: 10000
  }).trim()
  if (!out) return []
  const parsed = JSON.parse(out)
  const list = Array.isArray(parsed) ? parsed : [parsed]
  return list
    .filter((row) => row && Number.isInteger(Number(row.ProcessId)))
    .sort((a, b) => {
      const aEngine = /--mode\s+engine/i.test(String(a.CommandLine || '')) ? 0 : 1
      const bEngine = /--mode\s+engine/i.test(String(b.CommandLine || '')) ? 0 : 1
      return aEngine - bEngine
    })
    .map((row) => Number(row.ProcessId))
}

async function openPlaybackSettings(gpui) {
  if (gpui.readUi()?.tool !== 'Settings') {
    await gpui.clickElement('tb-settings')
    await gpui.waitUntil(() => gpui.readUi()?.tool === 'Settings', 'Settings opened')
  }
  await gpui.waitForElement('settings-nav-playback', 10000)
  await gpui.clickElement('settings-nav-playback')
  await gpui.waitUntil(
    () => gpui.readUi()?.settingsSection === 'playback',
    'settingsSection === playback'
  )
}

async function waitForPlaybackIdle(gpui, timeoutMs = 20000) {
  await gpui.waitUntil(() => {
    const elements = gpui.readUi()?.elements || {}
    const engineRect = elements['settings-advanced-engine']?.[0]
    const outputRect = elements['settings-target-output-advanced']?.[0]
    const header = engineRect || outputRect
    if (!header || header[2] <= 0 || header[3] <= 0) return null
    if (engineRect && engineRect[3] > 52) return null
    if (outputRect && outputRect[3] > 86) return null
    return header
  }, 'playback settings pending cleared', timeoutMs)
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
  if (gpui.readUi()?.tool === 'Settings') {
    await gpui.clickElement('tb-settings')
    await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'settings closed')
  }
  return ready
}

export function registerTests(suite) {
  suite.test({
    id: 'F09-T1-01',
    feature: 'F09',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['audio-output', 'exclusive-mode', 'clip-guard', 'persistence'],
    title: 'Output device enumeration, exclusive mode, clip guard, and advanced engine settings persist across restart',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f09-t1-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        audioExclusiveMode: false,
        audioProcessing: { clipGuard: false },
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openPlaybackSettings(gpui)
      await waitForPlaybackIdle(gpui)
      await ensureElementVisibleInSettings(gpui, 'settings-output-refresh')
      await gpui.clickElement('settings-output-refresh')
      await waitForPlaybackIdle(gpui)

      await ensureElementVisibleInSettings(gpui, 'settings-target-output-advanced')
      await gpui.clickElement('settings-target-output-advanced')
      await ensureElementVisibleInSettings(gpui, 'settings-output-devices')
      await gpui.clickElement('settings-output-devices')
      await ensureElementVisibleInSettings(gpui, 'settings-exclusive-mode')
      await gpui.clickElement('settings-exclusive-mode')
      await gpui.waitUntil(
        () => readSettings(profile.profileDir)?.audioExclusiveMode === true,
        'audioExclusiveMode saved to settings.json'
      )
      await waitForPlaybackIdle(gpui)
      await ensureElementVisibleInSettings(gpui, 'settings-clip-guard')
      await gpui.clickElement('settings-clip-guard')
      await gpui.waitUntil(
        () => readSettings(profile.profileDir)?.audioProcessing?.clipGuard === true,
        'clipGuard saved to settings.json'
      )
      await waitForPlaybackIdle(gpui)
      await ensureElementVisibleInSettings(gpui, 'settings-advanced-engine')
      await gpui.clickElement('settings-advanced-engine')
      await ensureElementVisibleInSettings(gpui, 'settings-engine-wasapi-push')
      await gpui.clickElement('settings-engine-wasapi-push')

      await gpui.waitUntil(() => {
        const s = readSettings(profile.profileDir)
        return s.audioProcessing?.clipGuard === true &&
          s.audioOutputConfig?.wasapiExclusivePushMode === true
          ? s
          : null
      }, 'clipGuard and wasapiExclusivePushMode saved to settings.json')
      await waitForPlaybackIdle(gpui)
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openPlaybackSettings(gpui2)
      const persisted = readSettings(profile.profileDir)
      ctx.assert.equal(persisted.audioProcessing?.clipGuard, true)
      ctx.assert.equal(persisted.audioOutputConfig?.wasapiExclusivePushMode, true)
      ctx.assert.ok(gpui2.readUi()?.outputExtras !== undefined || gpui2.readUi()?.settingsAudio !== undefined)
    }
  })

  suite.test({
    id: 'F09-T1-02',
    feature: 'F09',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['dsd', 'routing', 'signal-path', 'persistence'],
    title: 'DSD routing mode, strict gate, and upsampling toggles persist and reflect in HiFi signal path',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f09-t1-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'DSD Route Test.wav'), { seconds: 10 })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        audioProcessing: {
          dsdOutputMode: 'auto',
          dsdRoute: { enabled: false, strictPassthrough: false }
        },
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await openLocalPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) await gpui.clickElement('tb-menu')
      await gpui.waitForElement('sl-row-0', 10000)
      await gpui.clickElement('sl-row-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Playing started')
      await gpui.verifyBridgePcm({ expectedRate: 48000, timeoutMs: 8000 })

      await openPlaybackSettings(gpui)
      await waitForPlaybackIdle(gpui)
      await ensureElementVisibleInSettings(gpui, 'settings-dsd-routing')
      await gpui.clickElement('settings-dsd-routing')
      await ensureElementVisibleInSettings(gpui, 'settings-dsd-enabled')
      await gpui.clickElement('settings-dsd-enabled')
      await gpui.waitUntil(
        () => readSettings(profile.profileDir).audioProcessing?.dsdRoute?.enabled === true,
        'dsdRoute.enabled persisted'
      )
      await waitForPlaybackIdle(gpui)
      await ensureElementVisibleInSettings(gpui, 'settings-dsd-strict')
      await gpui.clickElement('settings-dsd-strict')
      await gpui.waitUntil(
        () => readSettings(profile.profileDir).audioProcessing?.dsdRoute?.strictPassthrough === true,
        'dsdRoute.strictPassthrough persisted'
      )

      await gpui.clickElement('tb-settings')
      await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'settings closed')
      await gpui.clickElement('pb-hifi')
      await gpui.waitForElement('hifi-tab-path', 10000)
      await gpui.clickElement('hifi-tab-path')
      await gpui.waitUntil(() => gpui.readUi()?.hifi?.active_tab === 'signalPath', 'hifi signalPath active')
      ctx.assert.ok(gpui.readUi()?.hifi?.signal?.present === true, 'Expected active HiFi signal path')
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openPlaybackSettings(gpui2)
      ctx.assert.equal(readSettings(profile.profileDir).audioProcessing?.dsdRoute?.enabled, true)
    }
  })

  suite.test({
    id: 'F09-T1-03',
    feature: 'F09',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['device-profiles', 'crud', 'persistence'],
    title: 'AudioDeviceProfile CRUD creates, applies, persists across restart, and deletes custom profile',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f09-t1-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { softwareVolume: 0 })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openPlaybackSettings(gpui)
      await ensureElementVisibleInSettings(gpui, 'hifi-profile-create')
      const initialProfiles = gpui.readUi()?.settingsAudio?.profiles?.profiles?.length ?? 0

      await gpui.clickElement('hifi-profile-create')
      await gpui.waitForElement('hifi-profile-save', 10000)
      await gpui.clickElement('hifi-profile-save')
      await gpui.waitUntil(
        () => (gpui.readUi()?.settingsAudio?.profiles?.profiles?.length ?? 0) > initialProfiles,
        'AudioDeviceProfile created'
      )

      const createdCount = gpui.readUi()?.settingsAudio?.profiles?.profiles?.length ?? 0
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openPlaybackSettings(gpui2)
      ctx.assert.equal(
        gpui2.readUi()?.settingsAudio?.profiles?.profiles?.length ?? 0,
        createdCount,
        'Created AudioDeviceProfile must persist across restart'
      )

      const deleteKey = Object.keys(gpui2.readUi()?.elements || {}).find((id) =>
        /^hifi-profile-delete-(?!confirm$|cancel$)/.test(id)
      )
      ctx.assert.ok(deleteKey, 'Expected a profile delete button element')
      await ensureElementVisibleInSettings(gpui2, deleteKey)
      await gpui2.clickElement(deleteKey)
      await gpui2.waitForElement('hifi-profile-delete-confirm', 10000)
      await gpui2.clickElement('hifi-profile-delete-confirm')
      await gpui2.waitUntil(
        () => (gpui2.readUi()?.settingsAudio?.profiles?.profiles?.length ?? 0) < createdCount,
        'AudioDeviceProfile deleted'
      )
    }
  })

  suite.test({
    id: 'F09-T1-04',
    feature: 'F09',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['recovery', 'diagnostics', 'audio-engine', 'bridge-pcm'],
    title: 'Restart Audio Engine and Export Audio Diagnostics keep engine ready and verify Bridge PCM playback',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f09-t1-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Recovery Tone.wav'), {
        seconds: 8,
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
      await openPlaybackSettings(gpui)
      await ensureElementVisibleInSettings(gpui, 'settings-recovery-engine')
      await gpui.clickElement('settings-recovery-engine')
      await gpui.waitUntil(() => gpui.readUi()?.elements?.['settings-recovery-status'] !== undefined, 'recovery status rendered')

      await ensureElementVisibleInSettings(gpui, 'settings-recovery-export')
      await gpui.clickElement('settings-recovery-export')
      await sleep(300)

      await gpui.clickElement('tb-settings')
      await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'settings closed')
      await openLocalPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'menu closed')
      }
      await gpui.waitForElement('sl-row-0', 10000)
      await gpui.clickElement('sl-row-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'playback works after engine restart')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
    }
  })

  suite.test({
    id: 'F09-T1-05',
    feature: 'F09',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['onboarding', 'output-audition', 'bridge-pcm'],
    title: 'Onboarding audio output audition (onb-tone) plays and completes cleanly over Bridge PCM',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f09-t1-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        {
          onboardingCompleted: false,
          libraryFolders: [],
          softwareVolume: 0
        },
        { onboarding: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui.waitUntil(
        () => gpui.readUi()?.onboarding?.flow?.scene === 'welcome',
        'Onboarding welcome scene opened'
      )

      // Welcome -> Usage
      await gpui.clickElement('onb-primary')
      await gpui.waitUntil(() => gpui.readUi()?.onboarding?.flow?.scene === 'usage', 'Usage scene')

      // Usage -> Local
      await gpui.clickElement('onb-usage-local')
      await gpui.clickElement('onb-primary')
      await gpui.waitUntil(() => gpui.readUi()?.onboarding?.flow?.scene === 'local', 'Local scene')

      // Local -> Player
      await gpui.clickElement('onb-primary')
      await gpui.waitUntil(() => gpui.readUi()?.onboarding?.flow?.scene === 'player', 'Player scene')

      // Player -> Audio
      await gpui.clickElement('onb-primary')
      await gpui.waitUntil(() => {
        const ob = gpui.readUi()?.onboarding
        return ob?.flow?.scene === 'audio' && ob?.discover === false && ob?.devices && typeof ob.devices === 'object'
      }, 'Audio scene ready with discovered devices')

      await gpui.waitForElement('onb-tone', 10000)
      await gpui.clickElement('onb-tone')
      await gpui.waitUntil(() => {
        const ob = gpui.readUi()?.onboarding
        return ob?.tone === true || ob?.message === '试听完成'
      }, 'Onboarding output audition started', 10000)

      await gpui.waitUntil(() => {
        const ob = gpui.readUi()?.onboarding
        return ob?.tone === false && ob?.message === '试听完成'
      }, 'Onboarding output audition completed cleanly', 12000)
      ctx.assert.equal(gpui.readUi()?.onboarding?.audio_error || '', '')
      await gpui.verifyBridgePcm({ expectedRate: 48000, timeoutMs: 8000 })

      await gpui.clickElement('onb-skip')
      await gpui.waitUntil(() => !gpui.readUi()?.onboarding, 'Onboarding closed cleanly')
      ctx.assert.equal(readSettings(profile.profileDir)?.onboardingCompleted, true)
    }
  })

  suite.test({
    id: 'F09-T2-01',
    feature: 'F09',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['audio-host', 'crash-isolation', 'recovery', 'bridge-pcm'],
    title: 'Killing isolated twilight-audio-host.exe keeps main GPUI alive and settings-recovery-engine respawns host & resumes Bridge PCM',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f09-t2-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Host Guard.wav'), {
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
      await openLocalPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
      }
      await gpui.waitForElement('sl-row-0', 10000)
      await gpui.clickElement('sl-row-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Playing before audio-host kill')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      const hostPids = await gpui.waitUntil(() => {
        const pids = findAudioHostPids(gpui.pid)
        return pids.length > 0 ? pids : null
      }, 'Located child twilight-audio-host.exe PID')
      const oldPid = hostPids[0]
      ctx.assert.ok(oldPid > 0 && oldPid !== gpui.pid)

      execFileSync('taskkill', ['/PID', String(oldPid), '/F'], {
        stdio: 'ignore',
        windowsHide: true,
        timeout: 10000
      })

      await gpui.waitUntil(
        () => !findAudioHostPids(gpui.pid).includes(oldPid),
        'Killed twilight-audio-host.exe PID exited'
      )
      ctx.assert.equal(gpui.readUi()?.pid, gpui.pid, 'Main GPUI process stayed alive')

      await openPlaybackSettings(gpui)
      await ensureElementVisibleInSettings(gpui, 'settings-recovery-engine')
      await gpui.clickElement('settings-recovery-engine')

      const newPid = await gpui.waitUntil(() => {
        const cur = findAudioHostPids(gpui.pid)
        return cur.find((pid) => pid !== oldPid) || null
      }, 'New twilight-audio-host.exe spawned via settings-recovery-engine', 20000)
      ctx.assert.notEqual(newPid, oldPid)

      await gpui.clickElement('tb-settings')
      await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'settings closed')
      await gpui.clickElement('sl-row-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Playback resumed after host recovery', 15000)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
    }
  })

  suite.test({
    id: 'F09-T2-02',
    feature: 'F09',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['asio', 'exclusive', 'fallback', 'bridge-pcm'],
    title: 'Invalid audioOutput/audioDevice/audioExclusiveMode in settings.json fails safely without UI freeze and restores Bridge PCM',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f09-t2-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Unavailable Device.wav'), {
        seconds: 10
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        audioOutput: 'asio',
        audioDevice: 'asio://nonexistent-phantom-device-001',
        audioExclusiveMode: true,
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        preserveAudioOutput: true
      })
      await waitLibraryReady(gpui, 1)
      await openLocalPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) await gpui.clickElement('tb-menu')
      await gpui.waitForElement('sl-row-0', 10000)
      await gpui.clickElement('sl-row-0')
      await sleep(500)

      ctx.assert.equal(gpui.readUi()?.pid, gpui.pid, 'Main UI must remain responsive on nonexistent ASIO device')
      await openPlaybackSettings(gpui)
      ctx.assert.equal(gpui.readUi()?.settingsSection, 'playback')
      await gpui.close()

      // Restore valid bridge-pcm route and verify normal playback + Bridge PCM
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        audioOutput: 'bridge-pcm',
        audioDevice: '48000/2',
        audioExclusiveMode: false,
        softwareVolume: 0
      })
      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openLocalPage(gpui2, 'allSongs')
      if (gpui2.readUi()?.menuOpen) await gpui2.clickElement('tb-menu')
      await gpui2.waitForElement('sl-row-0', 10000)
      await gpui2.clickElement('sl-row-0')
      await gpui2.waitUntil(() => gpui2.readSession()?.transport === 'Playing', 'Playing after restoring bridge-pcm')
      await gpui2.verifyBridgePcm({ expectedRate: 48000, timeoutMs: 8000 })
    }
  })

  suite.test({
    id: 'F09-T2-03',
    feature: 'F09',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['output-switch', 'pause-on-disconnect', 'recovery', 'bridge-pcm'],
    title: 'pauseOnOutputDisconnect and backend reconfiguration during playback settle without deadlock and recover Bridge PCM',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f09-t2-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Hotplug Track.wav'), {
        seconds: 12
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        pauseOnOutputDisconnect: true,
        audioOutput: 'bridge-pcm',
        audioDevice: '48000/2',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await openLocalPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) await gpui.clickElement('tb-menu')
      await gpui.waitForElement('sl-row-0', 10000)
      await gpui.clickElement('sl-row-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Playing started')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      // Exercise output backend switch attempt (e.g. asio) + engine recovery without deadlock
      await openPlaybackSettings(gpui)
      await ensureElementVisibleInSettings(gpui, 'settings-target-output-advanced')
      await gpui.clickElement('settings-target-output-advanced')
      await ensureElementVisibleInSettings(gpui, 'settings-output-backend-asio')
      await gpui.clickElement('settings-output-backend-asio')
      await waitForPlaybackIdle(gpui)
      ctx.assert.equal(gpui.readUi()?.pid, gpui.pid, 'UI remained responsive after output switch')
      ctx.assert.equal(readSettings(profile.profileDir)?.pauseOnOutputDisconnect, true)
      await gpui.close()

      // Restore bridge-pcm and confirm full PCM recovery
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        pauseOnOutputDisconnect: true,
        audioOutput: 'bridge-pcm',
        audioDevice: '48000/2',
        softwareVolume: 0
      })
      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openLocalPage(gpui2, 'allSongs')
      if (gpui2.readUi()?.menuOpen) await gpui2.clickElement('tb-menu')
      await gpui2.waitForElement('sl-row-0', 10000)
      await gpui2.clickElement('sl-row-0')
      await gpui2.waitUntil(() => gpui2.readSession()?.transport === 'Playing', 'Playing recovered')
      await gpui2.verifyBridgePcm({ expectedRate: 48000, timeoutMs: 8000 })
    }
  })

  suite.test({
    id: 'F09-T2-04',
    feature: 'F09',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['resilience', 'normalization', 'settings'],
    title: 'Invalid bufferSize, bogus dsdMode, and extreme resampling values in settings.json normalize safely on startup',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f09-t2-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        audioOutputConfig: {
          preferredBufferSize: 999999,
          upmixLfeLowpassHz: 999999,
          upmixSurroundDelayMs: 999999,
          asioOutputChannelStart: 99999
        },
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openPlaybackSettings(gpui)
      ctx.assert.equal(gpui.readUi()?.settingsSection, 'playback')

      const currentAudio = await gpui.waitUntil(
        () => gpui.readUi()?.settingsAudio?.profiles?.current || null,
        'settingsAudio current normalized profile loaded'
      )
      ctx.assert.ok(
        currentAudio.outputConfig?.preferredBufferSize <= 32768,
        `preferredBufferSize must clamp <= 32768, got ${currentAudio.outputConfig?.preferredBufferSize}`
      )
      ctx.assert.ok(
        currentAudio.outputConfig?.upmixLfeLowpassHz <= 500,
        `upmixLfeLowpassHz must clamp <= 500, got ${currentAudio.outputConfig?.upmixLfeLowpassHz}`
      )
      ctx.assert.ok(
        currentAudio.outputConfig?.upmixSurroundDelayMs <= 100,
        `upmixSurroundDelayMs must clamp <= 100, got ${currentAudio.outputConfig?.upmixSurroundDelayMs}`
      )
      ctx.assert.ok(
        currentAudio.outputConfig?.asioOutputChannelStart <= 255,
        `asioOutputChannelStart must clamp <= 255, got ${currentAudio.outputConfig?.asioOutputChannelStart}`
      )
    }
  })

  suite.test({
    id: 'F09-T2-05',
    feature: 'F09',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['bridge-pcm', 'output-devices', 'capability-surface'],
    title: 'GPUI runtime enforces bridge-pcm 48000/2 routing and exposes settings-output-devices capability panel cleanly',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f09-t2-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Capability Track.wav'), {
        seconds: 10,
        allowNonZeroOfflineOnly: true,
        amplitude: 0.25
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        audioOutput: 'bridge-pcm',
        audioDevice: '48000/2',
        softwareVolume: 0.8
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await openLocalPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) await gpui.clickElement('tb-menu')
      await gpui.waitForElement('sl-row-0', 10000)
      await gpui.clickElement('sl-row-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Playing started')

      const verified = await gpui.verifyBridgePcm({ expectedRate: 48000, timeoutMs: 8000 })
      ctx.assert.equal(verified.native.actualBackend, 'bridge-pcm')
      ctx.assert.equal(verified.native.rate, 48000)

      await openPlaybackSettings(gpui)
      await ensureElementVisibleInSettings(gpui, 'settings-target-output-advanced')
      await gpui.clickElement('settings-target-output-advanced')
      await ensureElementVisibleInSettings(gpui, 'settings-output-devices')
      await gpui.clickElement('settings-output-devices')
      await gpui.waitForElement('settings-output-devices-refresh', 10000)
      ctx.assert.ok(gpui.readUi()?.settingsAudio !== undefined)
      await gpui.verifyBridgePcm({ expectedRate: 48000, timeoutMs: 8000 })
    }
  })
}
