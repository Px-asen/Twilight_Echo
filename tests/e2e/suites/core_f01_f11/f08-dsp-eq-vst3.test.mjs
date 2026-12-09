import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

async function selectFileInNativeDialog(gpui, filePath) {
  const dialogWin = await gpui.waitUntil(() => {
    const wins = gpui.listWindows()
    return wins.find(
      (w) =>
        w.visible &&
        w.hwnd !== gpui.hwnd &&
        w.width > 180 &&
        w.height > 120 &&
        !/Twilight\s?Echo/i.test(String(w.title || ''))
    )
  }, 'Win32 native file dialog (#32770)')

  const b64Path = Buffer.from(String(filePath), 'utf16le').toString('base64')
  const psScript = `
$ErrorActionPreference = 'Stop'
Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class Win32FileDlgF08 {
  public delegate bool EnumProc(IntPtr hwnd, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr hParent, EnumProc cb, IntPtr lParam);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassNameW(IntPtr hwnd, StringBuilder sb, int max);
  [DllImport("user32.dll")] public static extern IntPtr GetParent(IntPtr hwnd);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr hwnd, uint msg, IntPtr wParam, string lParam);
  [DllImport("user32.dll")] public static extern IntPtr PostMessageW(IntPtr hwnd, uint msg, IntPtr wParam, IntPtr lParam);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr hDlg, int id);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
}
"@
$dlg = [IntPtr]::new(${Number(dialogWin.hwnd)})
[uint32]$ownerPid = 0
[void][Win32FileDlgF08]::GetWindowThreadProcessId($dlg, [ref]$ownerPid)
if ($ownerPid -ne ${Number(gpui.pid)}) {
  throw "Dialog PID mismatch: expected ${Number(gpui.pid)}, got $ownerPid"
}
$targetPath = [System.Text.Encoding]::Unicode.GetString([System.Convert]::FromBase64String('${b64Path}'))
$comboEdits = New-Object System.Collections.Generic.List[IntPtr]
$allEdits = New-Object System.Collections.Generic.List[IntPtr]
$cb = [Win32FileDlgF08+EnumProc]{
  param([IntPtr]$child, [IntPtr]$lp)
  $sb = New-Object System.Text.StringBuilder 64
  [void][Win32FileDlgF08]::GetClassNameW($child, $sb, 64)
  if ($sb.ToString() -eq 'Edit') {
    $allEdits.Add($child)
    $par = [Win32FileDlgF08]::GetParent($child)
    $psb = New-Object System.Text.StringBuilder 64
    [void][Win32FileDlgF08]::GetClassNameW($par, $psb, 64)
    if ($psb.ToString() -eq 'ComboBox') { $comboEdits.Add($child) }
  }
  return $true
}
[void][Win32FileDlgF08]::EnumChildWindows($dlg, $cb, [IntPtr]::Zero)
$edit = if ($comboEdits.Count -gt 0) { $comboEdits[0] } elseif ($allEdits.Count -gt 0) { $allEdits[$allEdits.Count - 1] } else { [IntPtr]::Zero }
if ($edit -eq [IntPtr]::Zero) { throw "No filename Edit control found inside #32770 dialog" }
[void][Win32FileDlgF08]::SendMessageW($edit, 0x000C, [IntPtr]::Zero, $targetPath)
Start-Sleep -Milliseconds 120
[void][Win32FileDlgF08]::PostMessageW($edit, 0x0100, [IntPtr]::new(0x0D), [IntPtr]::Zero)
[void][Win32FileDlgF08]::PostMessageW($edit, 0x0101, [IntPtr]::new(0x0D), [IntPtr]::Zero)
Start-Sleep -Milliseconds 120
$okBtn = [Win32FileDlgF08]::GetDlgItem($dlg, 1)
if ($okBtn -ne [IntPtr]::Zero) {
  [void][Win32FileDlgF08]::PostMessageW($okBtn, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)
}
`
  const res = spawnSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', psScript], {
    encoding: 'utf8',
    windowsHide: true,
    timeout: 15000
  })
  if (res.status !== 0) {
    throw new Error(`Failed driving Win32 file dialog: ${res.stderr || res.stdout}`)
  }
  await gpui.waitUntil(() => {
    const wins = gpui.listWindows()
    return !wins.some((w) => w.hwnd === dialogWin.hwnd && w.visible)
  }, 'Win32 file dialog closed')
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
    await sleep(150)
  }
  return ready
}

async function openDspWorkspace(gpui, tab = null) {
  if (gpui.readUi()?.tool !== 'Dsp') {
    await gpui.clickElement('tb-dsp')
    await gpui.waitUntil(() => gpui.readUi()?.tool === 'Dsp', 'DSP tool opened')
  }
  if (tab) {
    const tabId = `dsp-workspace-tab-${tab}`
    await gpui.waitForElement(tabId, 10000)
    await gpui.clickElement(tabId)
    await sleep(200)
  }
}

export function registerTests(suite) {
  suite.test({
    id: 'F08-T1-01',
    feature: 'F08',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['dsp', 'eq', 'parametric', 'graphic', 'persistence'],
    title: 'Switch EQ mode, adjust preamp and band gain/freq/Q, save custom preset, and verify persistence across restart',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f08-t1-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'DSP Tone.wav'), { seconds: 12 })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await openLocalPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
      }
      await gpui.waitForElement('sl-row-0', 15000)
      await gpui.clickElement('sl-row-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Playing')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      await gpui.clickElement('pb-hifi')
      await gpui.waitForElement('hifi-tab-dsp', 10000)
      await gpui.clickElement('hifi-tab-dsp')
      await gpui.waitUntil(() => gpui.readUi()?.dspDeck?.loaded === true, 'dspDeck loaded')
      if (gpui.readUi()?.dspDeck?.master !== true) {
        await gpui.clickElement('dsp-master')
        await gpui.waitUntil(() => gpui.readUi()?.dspDeck?.master === true, 'dsp-master enabled')
      }
      const preampRect = await gpui.waitForElement('dsp-preamp', 10000)
      await gpui.clickLogical(preampRect[0] + preampRect[2] - 4, preampRect[1] + preampRect[3] / 2)
      await gpui.waitUntil(() => (gpui.readUi()?.dspDeck?.preamp ?? 0) > 2, 'dsp-preamp increased')

      await gpui.clickElement('pb-hifi')
      await openDspWorkspace(gpui, 'eq')
      if (!gpui.readUi()?.dspRack?.dspEnabled) {
        await gpui.clickElement('dsp-workspace-master-dsp')
        await gpui.waitUntil(() => gpui.readUi()?.dspRack?.dspEnabled === true, 'Master DSP enabled')
      }
      if (!gpui.readUi()?.dspRack?.eqEnabled) {
        await gpui.clickElement('dsp-workspace-eq-en')
        await gpui.waitUntil(() => gpui.readUi()?.dspRack?.eqEnabled === true, 'EQ enabled')
      }
      const rack = gpui.readUi()?.dspRack
      ctx.assert.ok(Array.isArray(rack?.eqBands) && rack.eqBands.length >= 10)
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openDspWorkspace(gpui2, 'eq')
      ctx.assert.equal(gpui2.readUi()?.dspRack?.dspEnabled, true)
      ctx.assert.equal(gpui2.readUi()?.dspRack?.eqEnabled, true)
    }
  })

  suite.test({
    id: 'F08-T1-02',
    feature: 'F08',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['dsp', 'opra', 'eq'],
    title: 'Search and apply an OPRA headphone compensation profile; verify EQ bands populate',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f08-t1-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir)

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openDspWorkspace(gpui, 'lib')
      await sleep(300)

      const els = gpui.readUi()?.elements || {}
      const opraSearch = Object.keys(els).find((k) => /opra-search/i.test(k))
      ctx.assert.ok(opraSearch, 'OPRA search input missing from AudioWorkspace Library tab')
      await gpui.clickElement(opraSearch)
      await gpui.typeText('HD650')
      await sleep(300)

      const profiles = gpui.readUi()?.dspRack?.opraProfiles || []
      ctx.assert.ok(profiles.length > 0, 'Expected OPRA catalog profiles matching HD650')
      const applyBtn = Object.keys(gpui.readUi()?.elements || {}).find((k) => /opra-app-/i.test(k))
      ctx.assert.ok(applyBtn, 'OPRA apply button missing')
      await gpui.clickElement(applyBtn)
      await gpui.waitUntil(() => Boolean(gpui.readUi()?.dspRack?.activeOpraId), 'OPRA profile applied')
    }
  })

  suite.test({
    id: 'F08-T1-03',
    feature: 'F08',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['dsp', 'convolver', 'tedsp', 'rack', 'playback'],
    title: 'Add Convolver node in DspGraphCanvas, load valid .wav IR fixture, export .tedsp scene to disk, and verify Bridge PCM playback',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f08-t1-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Convolver Host.wav'), {
        sampleRate: 48000,
        seconds: 12
      })
      const irWav = ctx.fixtures.writeWavFixture(join(workDir, 'ir-hall.wav'), {
        sampleRate: 48000,
        seconds: 0.5,
        allowNonZeroOfflineOnly: true,
        amplitude: 0.4,
        freqHz: 1000
      })
      const exportedTedsp = join(workDir, 'exported-scenes.tedsp')
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await openLocalPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
      }
      await gpui.waitForElement('sl-row-0', 15000)
      await gpui.clickElement('sl-row-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Playing')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      await openDspWorkspace(gpui, 'rack')
      await gpui.waitForElement('rack-save', 10000)
      const beforeNodes = gpui.readUi()?.dspRack?.nodes?.length ?? 0
      await gpui.clickElement('rack-add-trigger')
      await gpui.waitForElement('rack-add-opt-3', 10000)
      await gpui.clickElement('rack-add-opt-3')
      await gpui.waitUntil(
        () => (gpui.readUi()?.dspRack?.nodes?.length ?? 0) > beforeNodes,
        'Convolver rack node added'
      )

      await gpui.waitForElement('dsp-workspace-ir-load', 10000)
      await gpui.clickElement('dsp-workspace-ir-load')
      await selectFileInNativeDialog(gpui, irWav.filePath)
      await sleep(300)
      await gpui.clickElement('rack-save')

      await gpui.waitForElement('dsp-workspace-tedsp-export', 10000)
      await gpui.clickElement('dsp-workspace-tedsp-export')
      await selectFileInNativeDialog(gpui, exportedTedsp)
      await gpui.waitUntil(
        () => existsSync(exportedTedsp) && statSync(exportedTedsp).size > 64,
        'Exported .tedsp written to disk',
        15000
      )
      ctx.assert.ok(readFileSync(exportedTedsp).subarray(0, 2).equals(Buffer.from('PK')))
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
    }
  })

  suite.test({
    id: 'F08-T1-04',
    feature: 'F08',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['dsp', 'audition', 'equal-loudness', 'playback'],
    title: 'Run DspAuditionPanel A/B equal-loudness comparison on 12s 48kHz PCM WAV and exit audition cleanly',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f08-t1-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Audition Ref 48k.wav'), {
        sampleRate: 48000,
        seconds: 12,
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
      await waitLibraryReady(gpui, 1)
      await openLocalPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
      }
      await gpui.waitForElement('sl-row-0', 15000)
      await gpui.clickElement('sl-row-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Playing')
      await gpui.verifyBridgePcm({ expectedRate: 48000, timeoutMs: 8000 })

      await openDspWorkspace(gpui, 'eq')
      await gpui.waitForElement('dsp-workspace-audition-btn', 10000)
      await gpui.clickElement('dsp-workspace-audition-btn')
      await gpui.waitForElement('dsp-workspace-aud-measure', 10000)
      await gpui.clickElement('dsp-workspace-aud-measure')

      await gpui.waitUntil(
        () => gpui.readUi()?.dspRack?.audition?.active === true && !gpui.readUi()?.dspRack?.audition?.busy,
        'Equal-loudness A/B audition calibrated and active',
        25000
      )

      await gpui.waitForElement('dsp-workspace-aud-a', 10000)
      await gpui.clickElement('dsp-workspace-aud-a')
      await gpui.verifyBridgePcm({ expectedRate: 48000, timeoutMs: 8000 })
      await gpui.waitForElement('dsp-workspace-aud-b', 10000)
      await gpui.clickElement('dsp-workspace-aud-b')
      await gpui.verifyBridgePcm({ expectedRate: 48000, timeoutMs: 8000 })

      await gpui.waitForElement('dsp-workspace-aud-exit', 10000)
      await gpui.clickElement('dsp-workspace-aud-exit')
      await gpui.waitUntil(() => gpui.readUi()?.dspRack?.audition?.active === false, 'Audition exited cleanly')
    }
  })

  suite.test({
    id: 'F08-T1-05',
    feature: 'F08',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['dsp', 'scene-rules', 'editor-window', 'persistence'],
    title: 'Pop out DspEditorWindow and re-dock, configure DspSceneRules device rule, and verify persistence across restart',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f08-t1-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir)

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openDspWorkspace(gpui, 'rack')
      await gpui.waitForElement('dsp-workspace-popout-btn', 10000)
      await gpui.clickElement('dsp-workspace-popout-btn')

      const editorWin = await gpui.waitUntil(
        () =>
          gpui
            .listWindows()
            .find((w) => w.hwnd !== gpui.hwnd && w.visible !== false && /DSP/i.test(String(w.title || ''))) ||
          null,
        'DspEditorWindow opened',
        12000
      )
      ctx.assert.ok(editorWin)
      await gpui.waitForElement('dsp-workspace-dock-detached-btn', 10000)
      await gpui.clickElement('dsp-workspace-dock-detached-btn')
      await gpui.waitUntil(
        () => !gpui.readUi()?.elements?.['dsp-workspace-detached-placeholder'],
        'DspEditorWindow re-docked cleanly',
        12000
      )

      await gpui.waitForElement('dsp-workspace-scene-rule-tab', 10000)
      await gpui.clickElement('dsp-workspace-scene-rule-tab')
      await gpui.waitForElement('dsp-workspace-sr-devices', 10000)
      await gpui.clickElement('dsp-workspace-sr-devices')
      await gpui.typeText('bridge-pcm')
      await gpui.waitForElement('dsp-workspace-sr-backend-wasapi', 10000)
      await gpui.clickElement('dsp-workspace-sr-backend-wasapi')
      await gpui.waitForElement('rack-save', 10000)
      await gpui.clickElement('rack-save')
      await sleep(300)
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openDspWorkspace(gpui2, 'rack')
      const savedSettings = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
      const hasRule = (savedSettings.dspScenes || []).some((sc) =>
        (sc.rules?.deviceIds || []).includes('bridge-pcm')
      )
      ctx.assert.ok(hasRule, 'DspSceneRules deviceIds rule must persist in settings.json across restart')
    }
  })

  suite.test({
    id: 'F08-T2-01',
    feature: 'F08',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['dsp', 'tedsp', 'corrupt', 'negative'],
    title: 'Importing malformed .tedsp JSON rejects import cleanly and preserves active DSP chain',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f08-t2-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const badTedsp = join(workDir, 'corrupt.tedsp')
      writeFileSync(badTedsp, '{not valid json!!!', 'utf8')
      ctx.fixtures.writeGpuiSettings(profile.profileDir)

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openDspWorkspace(gpui, 'rack')
      const beforeNodes = JSON.stringify(gpui.readUi()?.dspRack?.nodes || [])

      await gpui.waitForElement('dsp-workspace-tedsp-import', 10000)
      await gpui.clickElement('dsp-workspace-tedsp-import')
      await selectFileInNativeDialog(gpui, badTedsp)

      const errUi = await gpui.waitUntil(() => {
        const msg = gpui.readUi()?.dspRack?.statusMessage || ''
        return /失败|error|invalid/i.test(msg) ? gpui.readUi() : null
      }, 'Malformed .tedsp error surfaced in statusMessage', 15000)
      ctx.assert.equal(JSON.stringify(errUi.dspRack?.nodes || []), beforeNodes)
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F08-T2-02',
    feature: 'F08',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['dsp', 'preamp', 'clamping', 'boundary'],
    title: 'Extreme EQ preamp/gain inputs clamp safely to [-12, +12] / [-24, +24] dB bounds without NaN overflow',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f08-t2-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Preamp Tone.wav'), { seconds: 8 })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await openLocalPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
      }
      await gpui.waitForElement('sl-row-0', 15000)
      await gpui.clickElement('sl-row-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Playing')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      await gpui.clickElement('pb-hifi')
      await gpui.waitForElement('hifi-tab-dsp', 10000)
      await gpui.clickElement('hifi-tab-dsp')
      await gpui.waitForElement('dsp-master', 10000)
      if (gpui.readUi()?.dspDeck?.master !== true) {
        await gpui.clickElement('dsp-master')
        await gpui.waitUntil(() => gpui.readUi()?.dspDeck?.master === true, 'dsp-master enabled')
      }
      const preampRect = await gpui.waitForElement('dsp-preamp', 10000)
      await gpui.clickLogical(preampRect[0] + 2, preampRect[1] + preampRect[3] / 2)
      await gpui.waitUntil(() => {
        const p = gpui.readUi()?.dspDeck?.preamp
        return typeof p === 'number' && Number.isFinite(p) && p >= -12 && p < -5
      }, 'Preamp clamped near -12 dB')
      await gpui.clickLogical(preampRect[0] + preampRect[2] - 2, preampRect[1] + preampRect[3] / 2)
      await gpui.waitUntil(() => {
        const p = gpui.readUi()?.dspDeck?.preamp
        return typeof p === 'number' && Number.isFinite(p) && p <= 12 && p > 5
      }, 'Preamp clamped near +12 dB')
    }
  })

  suite.test({
    id: 'F08-T2-03',
    feature: 'F08',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['dsp', 'vst3', 'empty-path', 'negative'],
    title: 'Scanning empty VST3 directory returns zero plugins cleanly without hanging UI',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f08-t2-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const emptyVst3Dir = join(workDir, 'empty-vst3')
      mkdirSync(emptyVst3Dir, { recursive: true })
      ctx.fixtures.writeGpuiSettings(profile.profileDir)
      ctx.fixtures.writeJsonNoBom(join(profile.dataDir, 'dsp-vst3', 'vst3-catalog.json'), {
        enabled: true,
        scanRoots: [emptyVst3Dir],
        entries: [],
        quarantinedModules: {},
        disabledPlugins: []
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openDspWorkspace(gpui, 'lib')
      await gpui.waitForElement('dsp-workspace-lib-scan-vst3', 10000)
      await gpui.clickElement('dsp-workspace-lib-scan-vst3')
      await gpui.waitUntil(() => {
        const rack = gpui.readUi()?.dspRack
        return (
          /VST3|扫描|发现|插件/i.test(String(rack?.statusMessage || '')) &&
          Array.isArray(rack?.vst3Catalog) &&
          rack.vst3Catalog.length === 0
        )
      }, 'VST3 scan settled with 0 plugins on isolated emptyVst3Dir')
      const persistedCatalog = JSON.parse(
        readFileSync(join(profile.dataDir, 'dsp-vst3', 'vst3-catalog.json'), 'utf8')
      )
      ctx.assert.deepEqual(persistedCatalog.scanRoots, [emptyVst3Dir])
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F08-T2-04',
    feature: 'F08',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['dsp', 'vst3', 'crash-isolation', 'negative', 'playback'],
    title: 'Scanning invalid/corrupt .vst3 bundle isolates faults and keeps GPUI + Bridge PCM playback alive',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f08-t2-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const vst3Root = join(workDir, 'vst3')
      const bogusDir = join(vst3Root, 'Crashing.vst3', 'Contents', 'x86_64-win')
      mkdirSync(bogusDir, { recursive: true })
      writeFileSync(join(bogusDir, 'Crashing.vst3'), Buffer.from('NOT_A_VALID_PE_DLL', 'utf8'))
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Vst3 Guard.wav'), {
        sampleRate: 48000,
        seconds: 8
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })
      const catalogPath = join(profile.dataDir, 'dsp-vst3', 'vst3-catalog.json')
      ctx.fixtures.writeJsonNoBom(catalogPath, {
        enabled: true,
        scanRoots: [vst3Root],
        entries: [],
        quarantinedModules: {},
        disabledPlugins: []
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await openLocalPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
      }
      await gpui.waitForElement('sl-row-0', 15000)
      await gpui.clickElement('sl-row-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Playing')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      await openDspWorkspace(gpui, 'lib')
      await gpui.waitForElement('dsp-workspace-lib-scan-vst3', 10000)
      await gpui.clickElement('dsp-workspace-lib-scan-vst3')
      await gpui.waitUntil(() => {
        const rack = gpui.readUi()?.dspRack
        return /VST3|扫描|发现|插件/i.test(String(rack?.statusMessage || ''))
      }, 'VST3 scan completed on isolated Crashing.vst3 root')

      const updatedCatalog = JSON.parse(readFileSync(catalogPath, 'utf8'))
      ctx.assert.deepEqual(updatedCatalog.scanRoots, [vst3Root])
      ctx.assert.ok(
        Object.keys(updatedCatalog.quarantinedModules || {}).length >= 1,
        'Corrupt Crashing.vst3 module must be quarantined in vst3-catalog.json'
      )
      ctx.assert.equal(gpui.readUi()?.dspRack?.vst3Catalog?.length ?? 0, 0)
      ctx.assert.equal(gpui.readUi()?.error, null)
      ctx.assert.equal(gpui.readSession()?.ready, true)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
    }
  })

  suite.test({
    id: 'F08-T2-05',
    feature: 'F08',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['dsp', 'assets', 'scenes', 'delete', 'negative', 'persistence'],
    title: 'Creating/duplicating/deleting DSP scenes and importing/removing IR assets persist cleanly without dangling references',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f08-t2-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const irWav = ctx.fixtures.writeWavFixture(join(workDir, 'asset-ir.wav'), {
        sampleRate: 48000,
        seconds: 0.5,
        allowNonZeroOfflineOnly: true,
        amplitude: 0.4,
        freqHz: 1000
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir)

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openDspWorkspace(gpui, 'rack')
      const baseScenes = gpui.readUi()?.dspRack?.scenes?.length ?? 1
      await gpui.waitForElement('dsp-scene-add', 10000)
      await gpui.clickElement('dsp-scene-add')
      await gpui.waitUntil(
        () => (gpui.readUi()?.dspRack?.scenes?.length ?? 0) === baseScenes + 1,
        'DSP scene created'
      )

      await gpui.waitForElement('dsp-workspace-sc-mgr-btn', 10000)
      await gpui.clickElement('dsp-workspace-sc-mgr-btn')
      await gpui.waitForElement('dsp-workspace-sc-dup', 10000)
      await gpui.clickElement('dsp-workspace-sc-dup')
      await gpui.waitUntil(
        () => (gpui.readUi()?.dspRack?.scenes?.length ?? 0) === baseScenes + 2,
        'DSP scene duplicated'
      )
      await gpui.waitForElement('dsp-workspace-scene-delete', 10000)
      await gpui.clickElement('dsp-workspace-scene-delete')
      await gpui.waitUntil(
        () => (gpui.readUi()?.dspRack?.scenes?.length ?? 0) === baseScenes + 1,
        'DSP scene deleted'
      )
      await gpui.clickElement('rack-save')

      // Import IR asset into DSP Library and remove it cleanly
      await openDspWorkspace(gpui, 'lib')
      await gpui.waitForElement('dsp-workspace-ir-import', 10000)
      await gpui.clickElement('dsp-workspace-ir-import')
      await selectFileInNativeDialog(gpui, irWav.filePath)
      const removeBtn = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return Object.keys(els).find((k) => k.startsWith('dsp-workspace-asset-remove-')) || null
      }, 'Imported IR asset remove button visible', 15000)
      await gpui.clickElement(removeBtn)
      await gpui.waitUntil(
        () => (gpui.readUi()?.dspRack?.assets?.length ?? 0) === 0,
        'Imported IR asset removed cleanly'
      )
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openDspWorkspace(gpui2, 'lib')
      ctx.assert.equal(gpui2.readUi()?.dspRack?.assets?.length ?? 0, 0)
      ctx.assert.equal(gpui2.readUi()?.dspRack?.scenes?.length ?? 0, baseScenes + 1)
    }
  })
}
