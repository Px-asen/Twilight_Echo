import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { runCaptureClient } from '../../lib/gpui-driver.mjs'
import { createTelemetryServer, loopbackEnv } from '../../lib/loopback.mjs'

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

function findMiniWindow(gpui) {
  return (
    gpui
      .listWindows()
      .find(
        (w) =>
          w.hwnd !== gpui.hwnd &&
          w.visible !== false &&
          w.title !== 'Twilight Echo Tray' &&
          (w.title === 'Twilight Echo Mini Player' || (w.width >= 200 && w.height >= 60))
      ) || null
  )
}

function postMiniMouseMove(gpui, miniWin, px = 12, py = 12) {
  const psScript = `
$ErrorActionPreference = 'Stop'
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class TwilightF15MiniHoverWin32 {
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
}
"@
$hwnd = [IntPtr]::new([Int64]$env:TWILIGHT_MINI_HWND)
$expectedPid = [UInt32]$env:TWILIGHT_MINI_PID
[uint32]$actualPid = 0
[void][TwilightF15MiniHoverWin32]::GetWindowThreadProcessId($hwnd, [ref]$actualPid)
if ($actualPid -ne $expectedPid) {
  throw "MiniPlayer HWND PID mismatch: expected $expectedPid, got $actualPid"
}
if (-not [TwilightF15MiniHoverWin32]::IsWindowVisible($hwnd)) {
  throw "MiniPlayer HWND $hwnd is not visible"
}
$lparam = [IntPtr]::new(([Int32]${Math.round(py)} -shl 16) -bor ([Int32]${Math.round(px)} -band 0xFFFF))
[void][TwilightF15MiniHoverWin32]::PostMessageW($hwnd, [uint32]0x0200, [IntPtr]::Zero, $lparam)
`
  const res = spawnSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', psScript], {
    encoding: 'utf8',
    windowsHide: true,
    timeout: 10000,
    env: {
      ...process.env,
      TWILIGHT_MINI_HWND: String(miniWin.hwnd),
      TWILIGHT_MINI_PID: String(gpui.pid)
    }
  })
  if (res.status !== 0) {
    throw new Error(`WM_MOUSEMOVE on MiniPlayer failed (${res.status}): ${res.stderr || res.stdout}`)
  }
}

async function restoreMiniToMain(gpui, miniWin) {
  let hit = null
  for (let attempt = 0; attempt < 3; attempt += 1) {
    const liveWin = findMiniWindow(gpui) || miniWin
    postMiniMouseMove(gpui, liveWin, 12 + attempt * 4, 12 + attempt * 4)
    if (attempt >= 1) {
      const keyRes = runCaptureClient(gpui.binaries.captureExe, [
        '--key',
        String(liveWin.hwnd),
        String(gpui.pid),
        'tab'
      ])
      if (keyRes.status !== 0) {
        throw new Error(`--key tab on MiniPlayer failed (${keyRes.status}): ${keyRes.stderr || keyRes.stdout}`)
      }
    }
    const deadline = Date.now() + 4000
    while (Date.now() < deadline) {
      const rect = gpui.readSession()?.miniElements?.['mp-return-main']?.find((r) => r[2] > 0 && r[3] > 0)
      if (rect) {
        const curWin = findMiniWindow(gpui) || liveWin
        const scale = curWin.dpi > 0 ? curWin.dpi / 96 : gpui.scale()
        const lw = curWin.width / scale
        const lh = curWin.height / scale
        const cx = rect[0] + rect[2] / 2
        const cy = rect[1] + rect[3] / 2
        if (cx >= 1 && cy >= 1 && cx < lw - 1 && cy < lh - 1) {
          hit = { rect, win: curWin, scale }
          break
        }
      }
      await sleep(100)
    }
    if (hit) break
  }
  if (!hit) {
    throw new Error(`Timed out revealing MiniPlayer mp-return-main. See ${gpui.logPath}`)
  }
  const px = Math.round((hit.rect[0] + hit.rect[2] / 2) * hit.scale)
  const py = Math.round((hit.rect[1] + hit.rect[3] / 2) * hit.scale)
  const clickRes = runCaptureClient(gpui.binaries.captureExe, [
    '--client-click',
    String(hit.win.hwnd),
    String(gpui.pid),
    String(px),
    String(py)
  ])
  if (clickRes.status !== 0) {
    throw new Error(`--client-click mp-return-main failed (${clickRes.status}): ${clickRes.stderr || clickRes.stdout}`)
  }
  await gpui.waitUntil(() => !findMiniWindow(gpui), 'MiniPlayer closed after mp-return-main', 10000)
}

async function driveNativeFileDialog(gpui, filePath) {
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
public static class Win32SettingsDlg {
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
[void][Win32SettingsDlg]::GetWindowThreadProcessId($dlg, [ref]$ownerPid)
if ($ownerPid -ne ${Number(gpui.pid)}) {
  throw "Dialog PID mismatch: expected ${Number(gpui.pid)}, got $ownerPid"
}
$targetPath = [System.Text.Encoding]::Unicode.GetString([System.Convert]::FromBase64String('${b64Path}'))
$comboEdits = New-Object System.Collections.Generic.List[IntPtr]
$allEdits = New-Object System.Collections.Generic.List[IntPtr]
$cb = [Win32SettingsDlg+EnumProc]{
  param([IntPtr]$child, [IntPtr]$lp)
  $sb = New-Object System.Text.StringBuilder 64
  [void][Win32SettingsDlg]::GetClassNameW($child, $sb, 64)
  if ($sb.ToString() -eq 'Edit') {
    $allEdits.Add($child)
    $par = [Win32SettingsDlg]::GetParent($child)
    $psb = New-Object System.Text.StringBuilder 64
    [void][Win32SettingsDlg]::GetClassNameW($par, $psb, 64)
    if ($psb.ToString() -eq 'ComboBox') { $comboEdits.Add($child) }
  }
  return $true
}
[void][Win32SettingsDlg]::EnumChildWindows($dlg, $cb, [IntPtr]::Zero)
$edit = if ($comboEdits.Count -gt 0) { $comboEdits[0] } elseif ($allEdits.Count -gt 0) { $allEdits[$allEdits.Count - 1] } else { [IntPtr]::Zero }
if ($edit -eq [IntPtr]::Zero) { throw "No filename Edit control found inside #32770 dialog" }
[void][Win32SettingsDlg]::SendMessageW($edit, 0x000C, [IntPtr]::Zero, $targetPath)
Start-Sleep -Milliseconds 120
$okBtn = [Win32SettingsDlg]::GetDlgItem($dlg, 1)
if ($okBtn -ne [IntPtr]::Zero) {
  [void][Win32SettingsDlg]::PostMessageW($okBtn, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)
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
  await gpui.waitUntil(
    () => !gpui.listWindows().some((w) => w.hwnd === dialogWin.hwnd && w.visible),
    'Win32 file dialog closed'
  )
}

async function confirmWin32TaskDialog(gpui, buttonId = 1) {
  const promptWin = await gpui.waitUntil(() => {
    const wins = gpui.listWindows()
    return (
      wins.find(
        (w) =>
          w.visible &&
          w.hwnd !== gpui.hwnd &&
          w.width > 120 &&
          w.height > 80 &&
          !/Twilight\s?Echo/i.test(String(w.title || ''))
      ) || null
    )
  }, 'Win32 TaskDialogIndirect (#32770) prompt window', 10000)

  const psScript = `
$ErrorActionPreference = 'Stop'
Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class Win32SettingsPrompt {
  public const uint TDM_CLICK_BUTTON = 0x0466;
  public const uint BM_CLICK = 0x00F5;
  public const uint WM_COMMAND = 0x0111;
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassNameW(IntPtr hwnd, StringBuilder sb, int max);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr hDlg, int id);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hwnd, uint msg, IntPtr wParam, IntPtr lParam);
}
"@
$dlg = [IntPtr]::new(${Number(promptWin.hwnd)})
[uint32]$ownerPid = 0
[void][Win32SettingsPrompt]::GetWindowThreadProcessId($dlg, [ref]$ownerPid)
if ($ownerPid -ne ${Number(gpui.pid)}) {
  throw "TaskDialog PID mismatch: expected ${Number(gpui.pid)}, got $ownerPid"
}
$cls = New-Object System.Text.StringBuilder 64
[void][Win32SettingsPrompt]::GetClassNameW($dlg, $cls, 64)
if ($cls.ToString() -ne '#32770') {
  throw "Unexpected native prompt class '$($cls.ToString())' (expected #32770)"
}
$btnId = ${Number(buttonId)}
[void][Win32SettingsPrompt]::PostMessageW($dlg, [Win32SettingsPrompt]::TDM_CLICK_BUTTON, [IntPtr]$btnId, [IntPtr]::Zero)
Start-Sleep -Milliseconds 120
if ([Win32SettingsPrompt]::IsWindowVisible($dlg)) {
  $btn = [Win32SettingsPrompt]::GetDlgItem($dlg, $btnId)
  if ($btn -ne [IntPtr]::Zero) {
    [void][Win32SettingsPrompt]::PostMessageW($btn, [Win32SettingsPrompt]::BM_CLICK, [IntPtr]::Zero, [IntPtr]::Zero)
  } else {
    [void][Win32SettingsPrompt]::PostMessageW($dlg, [Win32SettingsPrompt]::WM_COMMAND, [IntPtr]$btnId, [IntPtr]::Zero)
  }
}
`

  const res = spawnSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', psScript], {
    encoding: 'utf8',
    windowsHide: true,
    timeout: 15000
  })
  if (res.status !== 0) {
    throw new Error(`Failed confirming Win32 TaskDialog prompt: ${res.stderr || res.stdout}`)
  }
  await gpui.waitUntil(
    () => !gpui.listWindows().some((w) => w.hwnd === promptWin.hwnd && w.visible),
    'Win32 TaskDialogIndirect (#32770) prompt closed',
    10000
  )
}

const ALL_12_SECTIONS = [
  'overview',
  'general',
  'appearance',
  'interface',
  'lyrics',
  'playback',
  'library',
  'storage',
  'connections',
  'hotkeys',
  'system',
  'updates'
]

const CJK_RE = /[\u4e00-\u9fff]/

function assertNoLeakedCjkInLocalizedFields(ctx, ui, sess, stageLabel) {
  const lu = ui?.languageUi || {}
  for (const [k, v] of Object.entries(lu)) {
    if (k === 'chinese_label') continue
    if (typeof v === 'string' && CJK_RE.test(v)) {
      ctx.assert.fail(`[${stageLabel}] Leaked CJK in languageUi.${k}: ${v}`)
    }
  }
  const fieldsToInspect = [
    ['ui.error', ui?.error],
    ['ui.dialog', ui?.dialog],
    ['ui.resetMessage', ui?.resetMessage],
    ['ui.playingStage.timeChip', ui?.playingStage?.timeChip],
    ['ui.hifi.dsp.reason', ui?.hifi?.dsp?.reason],
    ['ui.hifi.signal.reason', ui?.hifi?.signal?.reason],
    ['sess.error', sess?.error]
  ]
  for (const [label, val] of fieldsToInspect) {
    if (typeof val === 'string' && CJK_RE.test(val)) {
      ctx.assert.fail(`[${stageLabel}] Leaked CJK in ${label}: ${val}`)
    }
  }
}

export function registerTests(suite) {
  suite.test({
    id: 'F15-T1-01',
    feature: 'F15',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['settings', 'overview', 'sections', 'color-mode', 'i18n', 'localization'],
    title: 'Navigate all 12 canonical settings sections, verify Overview ov-dir/ov-mode controls, and verify full zh-CN <-> en-US localization across main & companion views',
    timeoutMs: 120000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f15-t1-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'MiniSeed.wav'), {
        title: 'Mini Localization Track',
        artist: 'Locale Artist',
        seconds: 6
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        language: 'zh-CN',
        theme: 'dark',
        globalShortcuts: true,
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0,
        activeTheme: { kind: 'builtin', id: 'builtin:aurora-reference' }
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-overview', 10000)

      for (const section of ALL_12_SECTIONS) {
        await gpui.clickElement(`settings-nav-${section}`)
        const ui = await gpui.waitUntil(() => {
          const cur = gpui.readUi()
          return cur?.settingsSection === section ? cur : null
        }, `settingsSection === ${section}`)
        ctx.assert.equal(ui.settingsSection, section)
      }

      await gpui.clickElement('settings-nav-overview')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'overview', 'back to overview')
      const els = gpui.readUi()?.elements || {}

      // 1. Canonical Overview category cards (`settings-workspace-ov-dir-*`) & Color Mode pills (`settings-workspace-ov-mode-*`)
      const overviewCards = Object.keys(els).filter((k) => /^settings-workspace-ov-dir-/.test(k))
      ctx.assert.ok(
        overviewCards.length >= 11,
        `Expected all 11 Overview category cards (settings-workspace-ov-dir-*), got ${overviewCards.length}`
      )
      for (const mode of ['system', 'pureWhite', 'dark']) {
        ctx.assert.ok(
          els[`settings-workspace-ov-mode-${mode}`],
          `Expected Overview color mode pill settings-workspace-ov-mode-${mode}`
        )
      }
      await gpui.clickElement('settings-workspace-ov-dir-general')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'general', 'ov-dir-general navigated to general')

      // 2. Full zh-CN <-> en-US runtime localization check
      ctx.assert.equal(gpui.readUi()?.languageUi?.locale, 'zh-CN')
      await gpui.waitForElement('settings-language-trigger', 10000)
      await gpui.clickElement('settings-language-trigger')
      await gpui.waitForElement('settings-language-opt-2', 10000)
      await gpui.clickElement('settings-language-opt-2')

      const enUi = await gpui.waitUntil(() => {
        const u = gpui.readUi()
        return u?.language === 'en-US' && u?.languageUi?.locale === 'en-US' ? u : null
      }, 'language switched live to en-US')
      ctx.assert.equal(enUi.languageUi.title, 'Language')
      ctx.assert.equal(enUi.languageUi.system_label, 'Follow system')
      assertNoLeakedCjkInLocalizedFields(ctx, enUi, gpui.readSession(), 'settings-general-en-US')

      // Capture en-US Settings screenshot and verify restart persistence
      const enSettingsPng = join(ctx.runDir, 'f15-settings-en-us.png')
      gpui.captureWindow(enSettingsPng, { width: 1280, height: 840, logical: true })
      ctx.assert.assertPngValid(enSettingsPng)
      await gpui.close()

      const gpuiEn = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const reopenedUi = gpuiEn.readUi()
      ctx.assert.equal(reopenedUi?.language, 'en-US')
      ctx.assert.equal(reopenedUi?.languageUi?.locale, 'en-US')
      ctx.assert.equal(reopenedUi?.languageUi?.title, 'Language')
      assertNoLeakedCjkInLocalizedFields(ctx, reopenedUi, gpuiEn.readSession(), 'reopen-en-US')

      // Inspect main & companion views in en-US (Settings, Appearance, Workshop, MiniPlayer)
      await gpuiEn.clickElement('tb-appearance')
      await gpuiEn.waitUntil(() => gpuiEn.readUi()?.tool === 'Appearance', 'Appearance opened in en-US')
      const enAppPng = join(ctx.runDir, 'f15-appearance-en-us.png')
      gpuiEn.captureWindow(enAppPng, { width: 1280, height: 840, logical: true })
      ctx.assert.assertPngValid(enAppPng)
      assertNoLeakedCjkInLocalizedFields(ctx, gpuiEn.readUi(), gpuiEn.readSession(), 'appearance-en-US')

      // Start playback so PlayerBar is non-empty and pb-mini renders, then toggle MiniPlayer in en-US & restore
      await gpuiEn.clickElement('tb-appearance')
      await gpuiEn.waitUntil(() => gpuiEn.readUi()?.tool === null, 'Appearance closed')
      await gpuiEn.waitUntil(() => (gpuiEn.readUi()?.libraryCount ?? 0) >= 1, 'WAV scanned for MiniPlayer playback', 30000)
      await gpuiEn.clickElement('tb-menu')
      await gpuiEn.waitUntil(() => gpuiEn.readUi()?.menuOpen === true, 'menu open')
      if (!gpuiEn.readUi()?.elements?.['nav-child-allSongs']) {
        await gpuiEn.clickElement('nav-group-local-library')
        await gpuiEn.waitForElement('nav-child-allSongs', 10000)
      }
      await gpuiEn.clickElement('nav-child-allSongs')
      await gpuiEn.waitUntil(() => gpuiEn.readUi()?.page === 'allSongs', 'allSongs opened in en-US')
      if (gpuiEn.readUi()?.menuOpen) {
        await gpuiEn.clickElement('tb-menu')
        await gpuiEn.waitUntil(() => gpuiEn.readUi()?.menuOpen === false, 'menu closed')
      }
      await gpuiEn.waitForElement('sl-row-0', 10000)
      await gpuiEn.clickElement('sl-row-0')
      await gpuiEn.waitUntil(() => gpuiEn.readSession()?.transport === 'Playing', 'Playing before MiniPlayer toggle', 15000)

      await gpuiEn.waitForElement('pb-mini', 10000)
      await gpuiEn.clickElement('pb-mini')
      const miniWin = await gpuiEn.waitUntil(() => findMiniWindow(gpuiEn), 'MiniPlayer opened in en-US', 10000)
      const miniPng = join(ctx.runDir, 'f15-mini-en-us.png')
      gpuiEn.captureOwnedSurface(miniWin.hwnd, miniPng)
      ctx.assert.assertPngValid(miniPng)
      assertNoLeakedCjkInLocalizedFields(ctx, gpuiEn.readUi(), gpuiEn.readSession(), 'mini-en-US')

      // Restore main window via mp-return-main on MiniPlayer HWND, then switch back to zh-CN
      await restoreMiniToMain(gpuiEn, miniWin)
      await gpuiEn.clickElement('tb-settings')
      await gpuiEn.waitForElement('settings-nav-general', 10000)
      await gpuiEn.clickElement('settings-nav-general')
      await gpuiEn.waitForElement('settings-language-trigger', 10000)
      await gpuiEn.clickElement('settings-language-trigger')
      await gpuiEn.waitForElement('settings-language-opt-1', 10000)
      await gpuiEn.clickElement('settings-language-opt-1')
      await gpuiEn.waitUntil(
        () => gpuiEn.readUi()?.language === 'zh-CN' && gpuiEn.readUi()?.languageUi?.locale === 'zh-CN',
        'language switched back to zh-CN'
      )
    }
  })

  suite.test({
    id: 'F15-T1-02',
    feature: 'F15',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['settings', 'search', 'anchors', 'legacy-redirects'],
    title: 'Search SETTINGS_SEARCH_INDEX across all 12 sections + nested disclosures + legacy anchors and jump accurately',
    timeoutMs: 120000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f15-t1-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {})

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-workspace-search', 10000)

      const probes = [
        { query: '歌曲列表播放方式', expectedSection: 'general' },
        { query: '紧凑频谱', expectedSection: 'interface' },
        { query: 'DSD', expectedSection: 'playback' },
        { query: '扫描诊断', expectedSection: 'library' },
        { query: '缓存占用', expectedSection: 'storage' },
        { query: 'SMTC', expectedSection: 'connections' },
        { query: '快捷键', expectedSection: 'hotkeys' },
        { query: '桌面歌词', expectedSection: 'lyrics' },
        { query: '硬件加速', expectedSection: 'system' },
        { query: '开发者模式', expectedSection: 'system' },
        { query: '检查更新', expectedSection: 'updates' }
      ]

      for (const probe of probes) {
        await gpui.clickElement('settings-workspace-search')
        const prevLen = (gpui.readUi()?.settingsSearch || '').length
        if (prevLen > 0) {
          await gpui.pressKey('end')
          for (let i = 0; i < prevLen + 4; i += 1) {
            await gpui.pressKey('backspace')
          }
          await gpui.waitUntil(() => (gpui.readUi()?.settingsSearch || '') === '', 'settingsSearch cleared')
        }
        await gpui.typeText(probe.query)
        await gpui.waitUntil(
          () => (gpui.readUi()?.settingsSearch || '').includes(probe.query),
          `settingsSearch updated for "${probe.query}"`
        )
        await gpui.waitForElement('settings-search-result-0', 10000)
        await gpui.clickElement('settings-search-result-0')

        const jumped = await gpui.waitUntil(() => {
          const cur = gpui.readUi()
          return cur?.settingsSection === probe.expectedSection ? cur : null
        }, `jumped to section ${probe.expectedSection} for "${probe.query}"`)
        ctx.assert.equal(jumped.settingsSection, probe.expectedSection)
      }
      await gpui.close()

      const legacyMappings = [
        ['dsp', 'playback'],
        ['cache', 'storage'],
        ['performance', 'system'],
        ['desktopLyrics', 'lyrics'],
        ['shortcuts', 'hotkeys'],
        ['about', 'updates']
      ]
      for (const [legacySection, expectedCanonical] of legacyMappings) {
        const subDir = ctx.allocateDir(`legacy-${legacySection}`)
        ctx.fixtures.writeGpuiSettings(subDir, { lastSettingsSection: legacySection })
        const g = await ctx.gpui.launchDesktop({ profileDir: subDir })
        await g.clickElement('tb-settings')
        const ui = await g.waitUntil(
          () => (g.readUi()?.tool === 'Settings' ? g.readUi() : null),
          `Settings opened for legacy ${legacySection}`
        )
        ctx.assert.equal(ui.settingsSection, expectedCanonical)
        await g.close()
      }
    }
  })

  suite.test({
    id: 'F15-T1-03',
    feature: 'F15',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['settings', 'storage', 'interface', 'persistence'],
    title: 'Exercise Storage (dl-choose/cachePath/cachePolicy/cache-clear-btn) and Interface (bar-mode-compact/bar-spectrum) with restart persistence',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f15-t1-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      mkdirSync(join(profile.cacheDir, 'covers'), { recursive: true })
      const sampleCacheFile = join(profile.cacheDir, 'covers', 'sample.bin')
      writeFileSync(sampleCacheFile, Buffer.alloc(16384, 0xab))
      ctx.assert.ok(existsSync(sampleCacheFile), 'Seeded sample.bin cache fixture')
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        playerBar: {
          mode: 'standard',
          modeSource: 'user',
          compactVisualizerEnabled: false
        }
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui.clickElement('tb-settings')

      await gpui.waitForElement('settings-nav-interface', 10000)
      await gpui.clickElement('settings-nav-interface')
      await gpui.waitForElement('bar-mode-compact', 10000)
      await gpui.clickElement('bar-mode-compact')
      await gpui.waitForElement('bar-spectrum', 10000)
      await gpui.clickElement('bar-spectrum')
      await gpui.waitUntil(() => {
        const s = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
        const mode = s.playerBar?.mode ?? s.playerBarMode
        const vis = s.playerBar?.compactVisualizerEnabled ?? s.compactVisualizerEnabled
        return mode === 'compact' && vis === true
      }, 'Interface playerBar.mode=compact and compactVisualizerEnabled=true persisted', 10000)

      await gpui.clickElement('settings-nav-storage')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'storage', 'settingsSection === storage')
      await gpui.waitForElement('settings-workspace-dl-choose', 10000)
      await gpui.waitForElement('settings-workspace-cache-clear-btn', 10000)
      await gpui.waitForElement('settings-workspace-cache-details-trigger', 10000)
      await gpui.clickElement('settings-workspace-cache-details-trigger')
      await gpui.waitForElement('settings-workspace-cache-audio-policy-trigger', 10000)

      const elems = gpui.readUi()?.elements || {}
      ctx.assert.ok(elems['settings-workspace-dl-choose'], 'Expected settings-workspace-dl-choose')
      ctx.assert.ok(elems['settings-workspace-cache-choose'], 'Expected settings-workspace-cache-choose')
      ctx.assert.ok(elems['settings-workspace-cache-audio-policy-trigger'], 'Expected cache audio policy trigger')

      await gpui.clickElement('settings-workspace-cache-clear-btn')
      await confirmWin32TaskDialog(gpui, 1)
      await gpui.waitUntil(
        () => !existsSync(sampleCacheFile),
        'Storage cache clear removed seeded sample.bin',
        15000
      )
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const persisted = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
      const persistedMode = persisted.playerBar?.mode ?? persisted.playerBarMode
      const persistedCompactVis =
        persisted.playerBar?.compactVisualizerEnabled ?? persisted.compactVisualizerEnabled
      ctx.assert.equal(persistedMode, 'compact', 'playerBarMode=compact must persist across restart')
      ctx.assert.equal(persistedCompactVis, true, 'compactVisualizerEnabled=true must persist across restart')
      ctx.assert.equal(
        gpui2.readUi()?.barRuntime?.mode,
        'compact',
        'Live barRuntime.mode must remain compact after restart'
      )
      await gpui2.close()
    }
  })

  suite.test({
    id: 'F15-T1-04',
    feature: 'F15',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['settings', 'backup', 'reset', 'roundtrip'],
    title: 'BackupAndResetSettingsSection exports settings JSON, resets individual groups, exposes backup-export, and re-imports backup',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f15-t1-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        trackActivationMode: 'singleClick',
        theme: 'pureWhite'
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-system', 10000)
      await gpui.clickElement('settings-nav-system')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'system', 'settingsSection === system')

      await gpui.waitForElement('settings-file-export', 10000)
      await gpui.waitForElement('settings-file-import', 10000)
      await gpui.waitForElement('settings-file-reset-appearance', 10000)
      await gpui.waitForElement('backup-export', 10000)

      // 1. Export settings JSON backup
      const exportedJsonPath = join(workDir, 'settings-backup-export.json')
      await gpui.clickElement('settings-file-export')
      await driveNativeFileDialog(gpui, exportedJsonPath)
      await gpui.waitUntil(() => existsSync(exportedJsonPath), 'Settings backup JSON written to disk', 10000)
      const exportedDoc = JSON.parse(readFileSync(exportedJsonPath, 'utf8'))
      ctx.assert.equal(exportedDoc.trackActivationMode, 'singleClick')
      ctx.assert.equal(exportedDoc.theme, 'pureWhite')

      // 2. Reset appearance group and verify active settings mutated
      await gpui.clickElement('settings-file-reset-appearance')
      await gpui.waitForElement('settings-file-confirm', 10000)
      await gpui.clickElement('settings-file-confirm')
      await gpui.waitUntil(() => {
        const s = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
        return s.theme !== 'pureWhite'
      }, 'Settings group reset restored default theme in settings.json', 10000)

      // 3. Re-import exported JSON and verify original values restored
      await gpui.clickElement('settings-file-import')
      await driveNativeFileDialog(gpui, exportedJsonPath)
      await gpui.waitForElement('settings-file-confirm', 10000)
      await gpui.clickElement('settings-file-confirm')
      await gpui.waitUntil(() => {
        const s = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
        return s.trackActivationMode === 'singleClick' && s.theme === 'pureWhite'
      }, 'Imported settings JSON restored trackActivationMode & theme', 10000)
    }
  })

  suite.test({
    id: 'F15-T1-05',
    feature: 'F15',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['diagnostics', 'updater', 'crash-helper', 'about'],
    title: 'DiagnosticsSettingsSection exports diagnostic ZIP and AppUpdatePanel exposes update check/channel/auto controls',
    timeoutMs: 90000,
    async run(ctx) {
      const bins = ctx.gpui.resolveGpuiBinaries()
      ctx.assert.ok(existsSync(join(bins.binDir, 'twilight-crash-helper.exe')), 'Missing twilight-crash-helper.exe')
      ctx.assert.ok(existsSync(join(bins.binDir, 'twilight-crash-helper-x86.exe')), 'Missing twilight-crash-helper-x86.exe')

      const workDir = ctx.allocateDir('f15-t1-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {})

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: loopbackEnv()
      })
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-system', 10000)
      await gpui.clickElement('settings-nav-system')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'system', 'settingsSection === system')

      await gpui.waitForElement('settings-workspace-diag-export', 10000)
      const diagZipPath = join(workDir, 'diagnostics-export.zip')
      await gpui.clickElement('settings-workspace-diag-export')
      await driveNativeFileDialog(gpui, diagZipPath)
      await gpui.waitUntil(
        () => existsSync(diagZipPath) && statSync(diagZipPath).size > 64,
        'Diagnostics ZIP written to disk',
        20000
      )
      const zipMagic = readFileSync(diagZipPath).subarray(0, 2)
      ctx.assert.equal(zipMagic.toString('ascii'), 'PK', 'Exported diagnostics bundle must be a valid ZIP archive')

      await gpui.clickElement('settings-nav-updates')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'updates', 'settingsSection === updates')
      await gpui.waitForElement('settings-workspace-upd-check', 10000)
      await gpui.waitForElement('settings-workspace-upd-channel-trigger', 10000)
      await gpui.waitForElement('settings-workspace-upd-auto', 10000)
      await gpui.clickElement('settings-workspace-upd-channel-trigger')
      await gpui.waitForElement('settings-workspace-upd-channel-opt-1', 10000)
      await gpui.clickElement('settings-workspace-upd-channel-opt-1')
      await gpui.waitUntil(
        () => JSON.parse(readFileSync(profile.settingsPath, 'utf8')).updateChannel === 'preview',
        'updateChannel persisted to settings.json',
        10000
      )
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F15-T2-01',
    feature: 'F15',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['settings', 'backup', 'corrupt', 'negative'],
    title: 'Importing malformed/corrupt settings JSON fails closed without overwriting active settings.json',
    timeoutMs: 60000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f15-t2-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { trackActivationMode: 'singleClick' })
      const corruptPath = join(workDir, 'corrupt-settings.json')
      writeFileSync(corruptPath, '{corrupt json!!!', 'utf8')

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-system', 10000)
      await gpui.clickElement('settings-nav-system')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'system', 'settingsSection === system')

      await gpui.waitForElement('settings-file-import', 10000)
      await gpui.clickElement('settings-file-import')
      await driveNativeFileDialog(gpui, corruptPath)
      await gpui.waitForElement('settings-file-confirm', 10000)
      await gpui.clickElement('settings-file-confirm')
      await gpui.waitUntil(
        () => !gpui.readUi()?.elements?.['settings-file-confirm'],
        'Corrupt settings confirmation dismissed cleanly',
        10000
      )
      ctx.assert.equal(gpui.readSession()?.ready, true)
      const saved = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
      ctx.assert.equal(saved.trackActivationMode, 'singleClick', 'Corrupt import must leave active settings.json untouched')
    }
  })

  suite.test({
    id: 'F15-T2-02',
    feature: 'F15',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['settings', 'normalization', 'clamping', 'fallback'],
    title: 'Out-of-range numeric settings clamp cleanly and unknown settings section deep-link falls back to overview',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f15-t2-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        lastSettingsSection: 'totally-nonexistent-section-xyz',
        softwareVolume: 9.5,
        sleepTimer: { defaultMinutes: 99999, fadeSeconds: 9999 },
        nowPlayingFluid: { speed: 99.0 },
        windowTransparencyEffect: { surfaceOpacity: 2, surfaceBlur: 500, cardOpacity: 250, cardBlur: 999 }
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui.clickElement('tb-settings')
      const ui = await gpui.waitUntil(
        () => (gpui.readUi()?.tool === 'Settings' ? gpui.readUi() : null),
        'Settings opened'
      )
      ctx.assert.equal(ui.settingsSection, 'overview', 'Unknown section must fall back to overview')

      await gpui.waitForElement('settings-nav-general', 10000)
      await gpui.clickElement('settings-nav-general')
      await gpui.clickElement('settings-activation-single')

      const disk = await gpui.waitUntil(() => {
        const parsed = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
        return parsed.trackActivationMode === 'singleClick' ? parsed : null
      }, 'settings.json saved after normalize')

      ctx.assert.ok(disk.softwareVolume <= 1.0 && disk.softwareVolume >= 0.0)
      ctx.assert.equal(disk.sleepTimer.defaultMinutes, 720)
      ctx.assert.equal(disk.sleepTimer.fadeSeconds, 120)
      ctx.assert.equal(disk.nowPlayingFluid.speed, 2.5)
      ctx.assert.equal(disk.windowTransparencyEffect.surfaceOpacity, 20)
      ctx.assert.equal(disk.windowTransparencyEffect.surfaceBlur, 60)
      ctx.assert.equal(disk.windowTransparencyEffect.cardOpacity, 100)
      ctx.assert.equal(disk.windowTransparencyEffect.cardBlur, 60)
    }
  })

  suite.test({
    id: 'F15-T2-03',
    feature: 'F15',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['updater', 'telemetry', 'loopback', 'negative'],
    title: 'Telemetry=false emits zero requests to TWILIGHT_TELEMETRY_ENDPOINT_URL, toggle persists, and updater handles offline check safely',
    timeoutMs: 90000,
    async run(ctx) {
      const telemetrySrv = await createTelemetryServer(ctx)
      const workDir = ctx.allocateDir('f15-t2-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { telemetryEnabled: false })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: telemetrySrv.env
      })
      await sleep(500)
      ctx.assert.equal(telemetrySrv.requests.length, 0, 'telemetryEnabled=false must emit zero telemetry HTTP requests')

      // Toggle telemetryEnabled ON and back OFF in Settings -> System
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-system', 10000)
      await gpui.clickElement('settings-nav-system')
      await gpui.waitForElement('settings-workspace-b-telemetryEnabled', 10000)
      await gpui.clickElement('settings-workspace-b-telemetryEnabled')
      await gpui.waitUntil(
        () => JSON.parse(readFileSync(profile.settingsPath, 'utf8')).telemetryEnabled === true,
        'telemetryEnabled persisted true'
      )
      await gpui.clickElement('settings-workspace-b-telemetryEnabled')
      await gpui.waitUntil(
        () => JSON.parse(readFileSync(profile.settingsPath, 'utf8')).telemetryEnabled === false,
        'telemetryEnabled persisted false'
      )

      // Exercise AppUpdatePanel check cleanly with NO_PROXY loopback isolation
      await gpui.clickElement('settings-nav-updates')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'updates', 'settingsSection === updates')
      await gpui.waitForElement('settings-workspace-upd-check', 10000)
      await gpui.clickElement('settings-workspace-upd-check')
      await sleep(500)
      ctx.assert.equal(gpui.readSession()?.ready, true, 'AppUpdatePanel offline/check must not crash or hang')
      ctx.assert.equal(telemetrySrv.receivedEvents.length, 0, 'Telemetry disabled must emit zero events')
    }
  })

  suite.test({
    id: 'F15-T2-04',
    feature: 'F15',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['settings', 'responsive', 'search', 'rapid-switch'],
    title: 'Narrow layout (<1360px), zero-match SettingsSearch, and rapid 12-section switching preserve state cleanly',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f15-t2-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { trackActivationMode: 'doubleClick' })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        viewport: { width: 1200, height: 800, logical: true }
      })
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-workspace-search', 10000)
      await gpui.clickElement('settings-workspace-search')
      await gpui.typeText('ZZZ_NONEXISTENT_SETTING_999')

      const ui = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur?.settingsSearch === 'ZZZ_NONEXISTENT_SETTING_999' ? cur : null
      }, 'no-match settingsSearch captured')
      ctx.assert.equal(ui.elements?.['settings-search-result-0'], undefined)
      await gpui.pressKey('enter')

      await gpui.waitForElement('settings-nav-general', 10000)
      await gpui.clickElement('settings-nav-general')
      await gpui.clickElement('settings-activation-single')

      for (const sec of ALL_12_SECTIONS) {
        await gpui.clickElement(`settings-nav-${sec}`)
      }
      const finalUi = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur?.settingsSection === 'updates' ? cur : null
      }, 'settingsSection settled on updates')
      ctx.assert.equal(finalUi.trackActivation, 'singleClick')
      const disk = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
      ctx.assert.equal(disk.trackActivationMode, 'singleClick')
    }
  })

  suite.test({
    id: 'F15-T2-05',
    feature: 'F15',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['settings', 'proxy', 'validation', 'connections'],
    title: 'Custom proxy invalid port (99999) validation and proxyAllowDirectFallback behavior in Connections',
    timeoutMs: 60000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f15-t2-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        proxyMode: 'custom',
        proxyHost: '127.0.0.1',
        proxyPort: 7890,
        proxyAllowDirectFallback: true
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-connections', 10000)
      await gpui.clickElement('settings-nav-connections')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'connections', 'settingsSection === connections')

      // Must click settings-workspace-proxy-disc disclosure BEFORE proxy controls render
      await gpui.waitForElement('settings-workspace-proxy-disc', 10000)
      await gpui.clickElement('settings-workspace-proxy-disc')
      await gpui.waitForElement('settings-workspace-proxy-mode-trigger', 10000)

      const portInput = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return Object.keys(els).find((k) => /^settings-workspace-proxy-port-/.test(k)) || null
      }, 'proxy port input rendered inside proxy disclosure', 10000)

      await gpui.clickElement(portInput)
      for (let i = 0; i < 8; i += 1) await gpui.pressKey('backspace')
      await gpui.typeText('99999')
      await gpui.pressKey('enter')
      await gpui.waitUntil(
        () => Boolean(gpui.readUi()?.error),
        'Invalid proxy port 99999 surfaced validation error',
        10000
      )
      const afterBadPort = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
      ctx.assert.equal(afterBadPort.proxyPort, 7890, 'Invalid proxy port 99999 must not overwrite proxyPort in settings.json')

      await gpui.waitForElement('settings-workspace-proxy-fb-sw', 10000)
      await gpui.clickElement('settings-workspace-proxy-fb-sw')
      await gpui.waitUntil(
        () => JSON.parse(readFileSync(profile.settingsPath, 'utf8')).proxyAllowDirectFallback === false,
        'proxyAllowDirectFallback toggled and persisted as false',
        10000
      )
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })
}
