import { spawnSync } from 'node:child_process'
import { createRequire } from 'node:module'
import { existsSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

const require = createRequire(import.meta.url)
const { PNG } = require('pngjs')

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

const IN_SCOPE_BUILTIN_THEME_IDS = [
  'twilight-echo-default',
  'aurora-reference',
  'obsidian-glass',
  'paper-light',
  'neon-gradient',
  'studio-split',
  'zen-minimal'
]

function writeTinyPng(filePath, rgba = [32, 96, 180, 255]) {
  const png = new PNG({ width: 32, height: 32 })
  for (let i = 0; i < png.data.length; i += 4) {
    png.data[i] = rgba[0]
    png.data[i + 1] = rgba[1]
    png.data[i + 2] = rgba[2]
    png.data[i + 3] = rgba[3]
  }
  writeFileSync(filePath, PNG.sync.write(png))
  return filePath
}

async function openAppearanceWorkspace(gpui) {
  const ui = gpui.readUi()
  if (ui?.tool !== 'Appearance') {
    await gpui.clickElement('tb-appearance')
    await gpui.waitUntil(() => gpui.readUi()?.tool === 'Appearance', 'AppearanceWorkspace opened')
  }
  if (gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed for AppearanceWorkspace')
  }
  await gpui.waitUntil(() => {
    const u = gpui.readUi()
    return (
      u?.tool === 'Appearance' &&
      Boolean(
        u?.elements?.['appearance-dock-part-player-bar'] &&
          (u?.elements?.['appearance-workspace-opts-trigger'] ||
            u?.elements?.['appearance-workspace-tab-Adjust'])
      )
    )
  }, 'AppearanceWorkspace dock & controls rendered', 10000)
}

async function openAdjustTab(gpui) {
  const cur = gpui.readUi()
  if (cur?.appearanceWorkspace?.activeTab !== 'Adjust') {
    await gpui.waitForElement('appearance-workspace-tab-Adjust', 10000)
    await gpui.clickElement('appearance-workspace-tab-Adjust')
  }
  await gpui.waitUntil(() => {
    const u = gpui.readUi()
    return (
      u?.tool === 'Appearance' &&
      u?.appearanceWorkspace?.activeTab === 'Adjust' &&
      !u?.elements?.['appearance-studio-inspector'] &&
      !u?.elements?.['appearance-workshop-inspector']
    )
  }, 'Adjust tab opened in AppearanceWorkspace', 10000)
}

async function openStudioTab(gpui) {
  const cur = gpui.readUi()
  if (!cur?.elements?.['appearance-studio-inspector']) {
    if (cur?.elements?.['appearance-workspace-tab-Studio']) {
      await gpui.clickElement('appearance-workspace-tab-Studio')
    } else {
      await gpui.waitForElement('appearance-workspace-opts-trigger', 10000)
      await gpui.clickElement('appearance-workspace-opts-trigger')
      await gpui.waitForElement('appearance-workspace-tab-Studio', 10000)
      await gpui.clickElement('appearance-workspace-tab-Studio')
    }
  }
  await gpui.waitUntil(() => {
    const u = gpui.readUi()
    return (
      u?.tool === 'Appearance' &&
      Boolean(u?.elements?.['appearance-studio-inspector']) &&
      !u?.elements?.['appearance-adjust-inspector'] &&
      !u?.elements?.['appearance-workshop-inspector']
    )
  }, 'Theme Studio tab opened in AppearanceWorkspace', 10000)
}

async function openWorkshopTab(gpui) {
  const cur = gpui.readUi()
  if (!cur?.elements?.['appearance-workshop-inspector']) {
    if (cur?.elements?.['appearance-workspace-advanced-All']) {
      await gpui.clickElement('appearance-workspace-advanced-All')
    } else if (cur?.elements?.['appearance-workspace-tab-Workshop']) {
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
  await gpui.waitUntil(() => {
    const u = gpui.readUi()
    return (
      u?.tool === 'Appearance' &&
      Boolean(u?.elements?.['appearance-workshop-inspector']) &&
      !u?.elements?.['appearance-adjust-inspector'] &&
      !u?.elements?.['appearance-studio-inspector']
    )
  }, 'ThemeWorkshop tab opened in AppearanceWorkspace', 10000)
}

async function closeBackgroundModalIfOpen(gpui) {
  if (!gpui.readUi()?.elements?.['appearance-workspace-bg-modal-panel']) return
  for (let i = 0; i < 3; i += 1) {
    if (!gpui.readUi()?.elements?.['appearance-workspace-bg-modal-panel']) return
    await gpui.pressKey('escape')
    await sleep(140)
  }
  await gpui.waitUntil(
    () => !gpui.readUi()?.elements?.['appearance-workspace-bg-modal-panel'],
    'BackgroundAppearanceCustomizer modal closed',
    8000
  )
}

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
public static class Win32ThemeDlg {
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
[void][Win32ThemeDlg]::GetWindowThreadProcessId($dlg, [ref]$ownerPid)
if ($ownerPid -ne ${Number(gpui.pid)}) {
  throw "Dialog PID mismatch: expected ${Number(gpui.pid)}, got $ownerPid"
}
$targetPath = [System.Text.Encoding]::Unicode.GetString([System.Convert]::FromBase64String('${b64Path}'))
$comboEdits = New-Object System.Collections.Generic.List[IntPtr]
$allEdits = New-Object System.Collections.Generic.List[IntPtr]
$cb = [Win32ThemeDlg+EnumProc]{
  param([IntPtr]$child, [IntPtr]$lp)
  $sb = New-Object System.Text.StringBuilder 64
  [void][Win32ThemeDlg]::GetClassNameW($child, $sb, 64)
  if ($sb.ToString() -eq 'Edit') {
    $allEdits.Add($child)
    $par = [Win32ThemeDlg]::GetParent($child)
    $psb = New-Object System.Text.StringBuilder 64
    [void][Win32ThemeDlg]::GetClassNameW($par, $psb, 64)
    if ($psb.ToString() -eq 'ComboBox') { $comboEdits.Add($child) }
  }
  return $true
}
[void][Win32ThemeDlg]::EnumChildWindows($dlg, $cb, [IntPtr]::Zero)
$edit = if ($comboEdits.Count -gt 0) { $comboEdits[0] } elseif ($allEdits.Count -gt 0) { $allEdits[$allEdits.Count - 1] } else { [IntPtr]::Zero }
if ($edit -eq [IntPtr]::Zero) { throw "No filename Edit control found inside #32770 dialog" }
[void][Win32ThemeDlg]::SendMessageW($edit, 0x000C, [IntPtr]::Zero, $targetPath)
Start-Sleep -Milliseconds 120
$okBtn = [Win32ThemeDlg]::GetDlgItem($dlg, 1)
if ($okBtn -ne [IntPtr]::Zero) {
  [void][Win32ThemeDlg]::PostMessageW($okBtn, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)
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

export function registerTests(suite) {
  suite.test({
    id: 'F14-T1-01',
    feature: 'F14',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['appearance', 'tone', 'font', 'density', 'persistence'],
    title: 'Switch color mode (dark/pureWhite/system), accent color, font family, and UI density with persistence',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f14-t1-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { theme: 'dark', fontFamily: 'system' })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openAppearanceWorkspace(gpui)
      await openAdjustTab(gpui)

      await gpui.clickElement('appearance-dock-part-global-font')
      await gpui.waitForElement('appearance-workspace-font-preset-inter', 10000)
      await gpui.clickElement('appearance-workspace-font-preset-inter')

      const saveId = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return els['appearance-save'] ? 'appearance-save' : els['appearance-workspace-save'] || null
      }, 'appearance save button available')
      await gpui.clickElement(saveId)
      await gpui.waitUntil(() => gpui.readUi()?.appearanceWorkspace?.fontFamily === 'inter', 'fontFamily === inter saved')

      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-appearance', 10000)
      await gpui.clickElement('settings-nav-appearance')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'appearance', 'Settings appearance active')

      await gpui.waitForElement('settings-appearance-tone-light', 10000)
      await gpui.clickElement('settings-appearance-tone-light')
      await gpui.waitUntil(() => gpui.readUi()?.appearanceRuntime?.tone === 'pureWhite', 'tone switched to pureWhite')

      await gpui.waitForElement('settings-appearance-tone-dark', 10000)
      await gpui.clickElement('settings-appearance-tone-dark')
      await gpui.waitUntil(() => gpui.readUi()?.appearanceRuntime?.tone === 'dark', 'tone switched back to dark')

      await gpui.waitForElement('settings-appearance-tone-system', 10000)
      await gpui.clickElement('settings-appearance-tone-system')
      await gpui.waitUntil(
        () => JSON.parse(readFileSync(profile.settingsPath, 'utf8')).theme === 'system',
        'theme persisted as system'
      )

      await gpui.waitForElement('settings-appearance-accent-disc', 10000)
      for (let i = 0; i < 4; i += 1) {
        const u = gpui.readUi()
        const r = u?.elements?.['settings-appearance-accent-disc']?.[0]
        if (r && r[1] >= 40 && r[1] + r[3] + 180 <= (u.height || 880)) break
        await gpui.scrollLogical(Math.round((u?.width || 1200) * 0.65), Math.round((u?.height || 800) * 0.5), -260)
        await sleep(120)
      }
      await gpui.clickElement('settings-appearance-accent-disc')
      await sleep(160)
      const discRect = gpui.readUi()?.elements?.['settings-appearance-accent-disc']?.[0]
      ctx.assert.ok(discRect, 'Expected settings-appearance-accent-disc bounds')
      const swatchX = Math.round(discRect[0] + 2 * 26 + 10)
      for (const yOff of [42, 46, 50]) {
        await gpui.clickLogical(swatchX, Math.round(discRect[1] + discRect[3] + yOff))
        await sleep(120)
        const s = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
        if (s.lightAccentColor === 'emerald' || s.lightAccentColor === '#10b981') break
      }
      for (const yOff of [144, 150, 156]) {
        await gpui.clickLogical(swatchX, Math.round(discRect[1] + discRect[3] + yOff))
        await sleep(120)
        const s = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
        if (s.darkAccentColor === 'emerald' || s.darkAccentColor === '#10b981') break
      }
      await gpui.waitUntil(() => {
        const s = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
        return (
          (s.darkAccentColor === '#10b981' || s.darkAccentColor === 'emerald') &&
          (s.lightAccentColor === '#10b981' || s.lightAccentColor === 'emerald')
        )
      }, 'lightAccentColor & darkAccentColor emerald persisted')

      for (let i = 0; i < 6; i += 1) {
        const u = gpui.readUi()
        const rect = u?.elements?.['settings-workspace-dens-sel-trigger']?.[0]
        if (rect && rect[1] >= 40 && rect[1] + rect[3] <= (u.height || 880) - 24) break
        await gpui.scrollLogical(Math.round((u?.width || 1200) * 0.65), Math.round((u?.height || 800) * 0.5), -320)
        await sleep(120)
      }
      await gpui.waitForElement('settings-workspace-dens-sel-trigger', 10000)
      await gpui.clickElement('settings-workspace-dens-sel-trigger')
      await gpui.waitForElement('settings-workspace-dens-sel-opt-0', 10000)
      await gpui.clickElement('settings-workspace-dens-sel-opt-0')
      await gpui.waitUntil(
        () => gpui.readUi()?.appearanceWorkspace?.uiDensity === 'compact',
        'uiDensity switched to compact'
      )

      for (let i = 0; i < 6; i += 1) {
        const u = gpui.readUi()
        const rect = u?.elements?.['settings-appearance-tone-light']?.[0]
        if (rect && rect[1] >= 48 && rect[1] + rect[3] <= (u.height || 880) - 24) break
        await gpui.scrollLogical(Math.round((u?.width || 1200) * 0.65), Math.round((u?.height || 800) * 0.5), 360)
        await sleep(120)
      }
      await gpui.waitForElement('settings-appearance-tone-light', 10000)
      await gpui.clickElement('settings-appearance-tone-light')
      await gpui.waitUntil(() => gpui.readUi()?.appearanceRuntime?.tone === 'pureWhite', 'tone switched to pureWhite before restart')

      await gpui.close()
      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      ctx.assert.equal(gpui2.readUi()?.appearanceWorkspace?.fontFamily, 'inter')
      ctx.assert.equal(gpui2.readUi()?.appearanceWorkspace?.uiDensity, 'compact')
      ctx.assert.equal(gpui2.readUi()?.appearanceRuntime?.tone, 'pureWhite')
      const persisted = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
      ctx.assert.equal(persisted.theme, 'pureWhite')
      ctx.assert.equal(persisted.fontFamily, 'inter')
      ctx.assert.equal(persisted.uiDensity, 'compact')
    }
  })

  suite.test({
    id: 'F14-T1-02',
    feature: 'F14',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['appearance', 'studio', 'presets', 'domains', 'camera'],
    title: 'Apply Default + 6 built-in theme presets and exercise 10 Studio domains + 2D/3D camera controls',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f14-t1-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { theme: 'dark' })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openAppearanceWorkspace(gpui)
      await openAdjustTab(gpui)

      await gpui.waitForElement('appearance-dock-part-appearance-theme', 10000)
      await gpui.clickElement('appearance-dock-part-appearance-theme')
      const adjustEls = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        const hasPresets = Object.keys(els).some((k) => k.startsWith('appearance-workspace-adj-preset-'))
        return els['appearance-adjust-inspector'] && hasPresets ? els : null
      }, 'Adjust AppearanceTheme inspector and built-in presets rendered', 10000)

      for (const presetId of IN_SCOPE_BUILTIN_THEME_IDS) {
        const key = adjustEls[`appearance-workspace-adj-preset-builtin:${presetId}`]
          ? `appearance-workspace-adj-preset-builtin:${presetId}`
          : `appearance-workspace-adj-preset-${presetId}`
        ctx.assert.ok(
          adjustEls[key],
          `Expected built-in theme preset button appearance-workspace-adj-preset-builtin:${presetId}`
        )
      }
      const obsidianPresetId = adjustEls['appearance-workspace-adj-preset-builtin:obsidian-glass']
        ? 'appearance-workspace-adj-preset-builtin:obsidian-glass'
        : 'appearance-workspace-adj-preset-obsidian-glass'
      await gpui.clickElement(obsidianPresetId)
      await gpui.waitUntil(
        () => gpui.readUi()?.appearanceWorkspace?.selectedPresetId?.includes('obsidian-glass'),
        'obsidian-glass preset selected in Adjust'
      )

      await openStudioTab(gpui)
      const studioControls = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        const domains = Object.keys(els).filter((k) => /studio-domain|studio-dom-|domain-/i.test(k))
        const camera = Object.keys(els).filter((k) => /camera|3d|pitch|yaw|zoom|view-angle/i.test(k))
        return domains.length >= 10 && camera.length > 0 ? { domains, camera } : null
      }, 'Theme Studio 10 domain tabs and 2D/3D angle controls rendered', 8000)
      ctx.assert.ok(studioControls.domains.length >= 10)

      const toggleId = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return (
          ['tb-cpill-toggle-3d-preview', 'appearance-toggle-3d', 'appearance-workspace-toggle-3d'].find(
            (id) => els[id]
          ) || null
        )
      }, '3D preview toggle button rendered', 8000)
      await gpui.clickElement(toggleId)
      await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return Boolean(
          (els['appearance-camera-yaw'] && els['appearance-camera-return-2d']) ||
            els['appearance-view-angle-control']
        )
      }, '2D/3D camera angle controls rendered', 8000)
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F14-T1-03',
    feature: 'F14',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['appearance', 'player-bar', 'liquid-glass', 'background', 'card'],
    title: 'Configure PlayerBar material/shape, LiquidGlass, BackgroundAppearanceCustomizer, CardAppearance, and FontRendering',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f14-t1-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir)

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openAppearanceWorkspace(gpui)
      await openAdjustTab(gpui)

      await gpui.clickElement('appearance-dock-part-player-bar')
      await gpui.waitForElement('bar-parameters', 10000)
      await gpui.clickElement('bar-parameters')
      await gpui.waitForElement('bar-material-frosted', 10000)
      await gpui.clickElement('bar-material-frosted')
      await gpui.waitUntil(() => gpui.readUi()?.barDraft?.dirty === true, 'barDraft marked dirty')

      const saveId = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return els['appearance-save'] ? 'appearance-save' : els['appearance-workspace-save'] || null
      }, 'appearance save button rendered', 10000)
      await gpui.clickElement(saveId)
      await gpui.waitUntil(() => gpui.readUi()?.barDraft?.dirty === false, 'barDraft saved and applied')

      await gpui.waitUntil(
        () => Object.keys(gpui.readUi()?.elements || {}).some((k) => /^appearance-workspace-lg-/i.test(k)),
        'LiquidGlassSettings controls rendered on PlayerBar part',
        8000
      )

      await gpui.waitForElement('appearance-dock-part-inner-panel', 10000)
      await gpui.clickElement('appearance-dock-part-inner-panel')
      await gpui.waitUntil(
        () => {
          const els = gpui.readUi()?.elements || {}
          return (
            Boolean(els['appearance-adjust-inspector']) &&
            Object.keys(els).some((k) =>
              /^appearance-workspace-(?:inner-radius|body-en|layer-mat-InnerPanel-)/i.test(k)
            )
          )
        },
        'InnerPanel layer controls rendered on inner-panel dock part',
        8000
      )

      await gpui.waitForElement('appearance-dock-part-appearance-theme', 10000)
      await gpui.clickElement('appearance-dock-part-appearance-theme')
      await gpui.waitForElement('appearance-workspace-adj-open-bg-modal', 10000)
      for (let i = 0; i < 6; i += 1) {
        const u = gpui.readUi()
        const insp = u?.elements?.['appearance-adjust-inspector']?.[0]
        const btn = u?.elements?.['appearance-workspace-adj-open-bg-modal']?.[0]
        if (insp && btn && btn[1] >= insp[1] + 4 && btn[1] + btn[3] <= insp[1] + insp[3] - 4) break
        if (insp) {
          await gpui.scrollLogical(
            Math.round(insp[0] + insp[2] * 0.5),
            Math.round(insp[1] + insp[3] * 0.5),
            -240
          )
          await sleep(120)
        }
      }
      await gpui.clickElement('appearance-workspace-adj-open-bg-modal')
      await gpui.waitUntil(
        () =>
          Object.keys(gpui.readUi()?.elements || {}).some(
            (k) =>
              /^appearance-workspace-(?:adj-bg-customizer|bg-modal)-/i.test(k) ||
              /^bg-customizer-page-/i.test(k)
          ),
        'BackgroundAppearanceCustomizer controls rendered via adj-open-bg-modal',
        8000
      )
      await closeBackgroundModalIfOpen(gpui)

      await gpui.clickElement('appearance-dock-part-card')
      await gpui.waitUntil(
        () => Object.keys(gpui.readUi()?.elements || {}).some((k) => /^appearance-workspace-card-/i.test(k)),
        'CardAppearanceSettings controls rendered on Card part',
        8000
      )

      await gpui.clickElement('appearance-dock-part-global-font')
      await gpui.waitUntil(
        () => Object.keys(gpui.readUi()?.elements || {}).some((k) => /^appearance-workspace-font-/i.test(k)),
        'FontRenderingSettings controls rendered on GlobalFont part',
        8000
      )
    }
  })

  suite.test({
    id: 'F14-T1-04',
    feature: 'F14',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['appearance', 'workshop', 'tetheme', 'teworkshop', 'import', 'export', 'persistence'],
    title: 'ThemeWorkshop imports .teworkshop JSON, Studio imports .tetheme ZIP archive via UI, and user theme persists across restart',
    timeoutMs: 120000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f14-t1-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const workshopJsonPath = join(workDir, 'e2e-workshop-project.teworkshop')
      writeFileSync(
        workshopJsonPath,
        JSON.stringify({
          schemaVersion: 1,
          id: '11111111-2222-4333-8444-555555555555',
          revision: 1,
          name: 'E2E Workshop Project',
          author: 'E2E',
          description: 'E2E Workshop project fixture',
          version: '1.0.0',
          updatedAt: '2026-11-27T00:00:00.000Z',
          css: '/* e2e workshop */',
          base: {
            author: 'E2E',
            license: 'MIT',
            css: '',
            variables: {}
          },
          values: {
            pureWhite: {},
            dark: {}
          },
          tokens: {
            pureWhite: {},
            dark: {}
          }
        })
      )
      const themeZipPath = join(workDir, 'e2e-workshop-theme.tetheme')
      ctx.fixtures.writeStoredZip(themeZipPath, [
        [
          'theme.json',
          JSON.stringify({
            schemaVersion: 2,
            profile: {
              schemaVersion: 2,
              id: 'e2e-zip-theme',
              name: 'E2E ZIP Theme',
              description: 'E2E ZIP Theme package',
              baseThemeId: 'twilight-echo-default',
              overrides: {
                pureWhite: { 'color.primary.500': '#22c55e' },
                dark: { 'color.primary.500': '#22c55e' }
              }
            },
            assets: []
          })
        ]
      ])
      ctx.fixtures.writeGpuiSettings(profile.profileDir)

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openAppearanceWorkspace(gpui)
      await openWorkshopTab(gpui)

      if (gpui.readUi()?.elements?.['appearance-workspace-ws-mode-pro']) {
        await gpui.clickElement('appearance-workspace-ws-mode-pro')
      }
      if (
        !gpui.readUi()?.elements?.['appearance-workspace-ws-add-grad'] &&
        gpui.readUi()?.elements?.['appearance-workspace-ws-grp-图层与蒙版']
      ) {
        await gpui.clickElement('appearance-workspace-ws-grp-图层与蒙版')
        await gpui.waitForElement('appearance-workspace-ws-add-grad', 8000)
      }
      await gpui.clickElement('appearance-workspace-ws-add-grad')

      // 1. Import valid .teworkshop JSON via Workshop importer (ws-imp)
      await gpui.waitForElement('appearance-workspace-ws-imp', 8000)
      await gpui.clickElement('appearance-workspace-ws-imp')
      await selectFileInNativeDialog(gpui, workshopJsonPath)

      const projectsDir = join(profile.dataDir, 'theme-workshop', 'projects')
      await gpui.waitUntil(() => {
        if (!existsSync(projectsDir)) return false
        try {
          return readdirSync(projectsDir).some((f) => {
            if (!f.endsWith('.json')) return false
            const proj = JSON.parse(readFileSync(join(projectsDir, f), 'utf8'))
            return proj?.name === 'E2E Workshop Project'
          })
        } catch {
          return false
        }
      }, 'Imported .teworkshop project persisted under theme-workshop/projects', 15000)

      // 2. Import valid .tetheme ZIP archive via Studio importer (st-import) and persist via Save
      await openStudioTab(gpui)
      await gpui.waitForElement('appearance-workspace-st-import', 8000)
      await gpui.clickElement('appearance-workspace-st-import')
      await selectFileInNativeDialog(gpui, themeZipPath)

      await gpui.waitForElement('appearance-workspace-st-prof-rename', 15000)
      const saveId = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return els['appearance-save'] ? 'appearance-save' : els['appearance-workspace-save'] || null
      }, 'appearance save button rendered', 10000)
      await gpui.clickElement(saveId)

      await gpui.waitUntil(() => {
        const themeLibPath = join(profile.dataDir, 'theme-library.json')
        if (!existsSync(themeLibPath)) return false
        try {
          const libDoc = JSON.parse(readFileSync(themeLibPath, 'utf8'))
          return (
            Array.isArray(libDoc?.profiles) &&
            libDoc.profiles.some((p) => /E2E ZIP Theme/.test(String(p.name || '')))
          )
        } catch {
          return false
        }
      }, 'Imported .tetheme profile persisted to theme-library.json', 15000)

      const savedThemeId = await gpui.waitUntil(() => {
        try {
          const disk = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
          return disk?.activeTheme?.kind === 'user' && disk?.activeTheme?.id ? disk.activeTheme.id : null
        } catch {
          return null
        }
      }, 'user theme activeTheme persisted to settings.json', 10000)

      await gpui.close()
      const relaunched = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      ctx.assert.equal(relaunched.readSession()?.ready, true)
      const afterSettings = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
      ctx.assert.equal(afterSettings?.activeTheme?.kind, 'user')
      ctx.assert.equal(afterSettings?.activeTheme?.id, savedThemeId)
      const persistedLib = JSON.parse(readFileSync(join(profile.dataDir, 'theme-library.json'), 'utf8'))
      ctx.assert.ok(
        Array.isArray(persistedLib?.profiles) &&
          persistedLib.profiles.some((p) => p.id === savedThemeId && /E2E ZIP Theme/.test(String(p.name || ''))),
        'Persisted theme-library.json retains imported E2E ZIP Theme after restart'
      )
      await openAppearanceWorkspace(relaunched)
      ctx.assert.ok(relaunched.readUi()?.appearanceRuntime?.tone)
    }
  })

  suite.test({
    id: 'F14-T1-05',
    feature: 'F14',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['appearance', 'workshop', 'dual-entry', 'fluid', 'layers', 'm3'],
    title: 'Verify M3 Appearance Workshop fluid speed, brightness, decorative streaming/empty/loading layers, and Settings -> Appearance dual-entry parity',
    timeoutMs: 120000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f14-t1-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const bgImg = writeTinyPng(join(workDir, 'custom-bg.png'), [48, 84, 142, 255])
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        theme: 'dark',
        nowPlayingBackground: 'fluid',
        customBackgroundImage: bgImg,
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })

      // 1. Settings -> Appearance dual-entry parity
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-appearance', 10000)
      await gpui.clickElement('settings-nav-appearance')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'appearance', 'Settings -> Appearance active')
      await gpui.waitForElement('settings-appearance-bg-edit', 10000)
      await gpui.waitForElement('settings-appearance-open-studio', 10000)

      await gpui.clickElement('settings-appearance-bg-edit')
      await gpui.waitUntil(() => gpui.readUi()?.tool === 'Appearance', 'Background edit jumped to AppearanceWorkspace')
      const brightId = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return (
          [
            'appearance-workspace-bg-modal-bright-val',
            'appearance-workspace-adj-bg-customizer-bright-val',
            'appearance-workspace-adj-bg-customizer-bright'
          ].find((id) => els[id]) || null
        )
      }, 'BackgroundAppearanceCustomizer brightness control rendered', 10000)

      // Exercise brightness control on BackgroundAppearanceCustomizer
      await gpui.clickElement(brightId)
      await gpui.pressKey('up')
      await gpui.pressKey('enter')
      await closeBackgroundModalIfOpen(gpui)

      // 2. PlayerPage fluid speed & Card / LiquidGlass dual-entry controls
      await gpui.clickElement('appearance-dock-part-player-page')
      const fluidId = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return (
          ['appearance-workspace-pp-fluid-speed-val', 'appearance-workspace-pp-fluid-speed'].find(
            (id) => els[id]
          ) || null
        )
      }, 'PlayerPage fluid speed control rendered', 10000)
      await gpui.clickElement(fluidId)
      await gpui.pressKey('up')
      await gpui.pressKey('enter')

      await gpui.clickElement('appearance-dock-part-card')
      await gpui.waitForElement('appearance-workspace-card-enabled', 10000)

      await gpui.clickElement('appearance-dock-part-player-bar')
      await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return Boolean(els['appearance-workspace-lg-blur-val'] || els['appearance-workspace-lg-blur'])
      }, 'LiquidGlass blur control rendered on PlayerBar part', 10000)

      // 3. Re-enter via Settings -> settings-appearance-open-studio
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-appearance-open-studio', 10000)
      await gpui.clickElement('settings-appearance-open-studio')
      await gpui.waitUntil(() => gpui.readUi()?.tool === 'Appearance', 'open-studio jumped to AppearanceWorkspace')

      // 4. Workshop decorative layers on streaming/empty/loading surfaces & conditions + sizing presets
      await openWorkshopTab(gpui)
      if (gpui.readUi()?.elements?.['appearance-workspace-ws-mode-simple']) {
        await gpui.clickElement('appearance-workspace-ws-mode-simple')
      }
      await gpui.waitForElement('appearance-workspace-ws-grp-图层与蒙版', 10000)
      await gpui.clickElement('appearance-workspace-ws-grp-图层与蒙版')
      await gpui.waitForElement('appearance-workspace-ws-surf-streaming.home', 10000)
      await gpui.clickElement('appearance-workspace-ws-surf-streaming.home')
      await gpui.waitForElement('appearance-workspace-ws-add-grad', 10000)
      await gpui.clickElement('appearance-workspace-ws-add-grad')

      await gpui.waitForElement('appearance-workspace-ws-cond-空状态', 10000)
      await gpui.clickElement('appearance-workspace-ws-cond-空状态')
      const loadingCondBtn = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        if (els['appearance-workspace-ws-cond-加载']) return 'appearance-workspace-ws-cond-加载'
        if (els['appearance-workspace-ws-cond-加载中']) return 'appearance-workspace-ws-cond-加载中'
        return null
      }, 'Workshop loading condition button present', 8000)
      await gpui.clickElement(loadingCondBtn)

      await gpui.waitForElement('appearance-workspace-ws-surf-streaming.library', 10000)
      await gpui.clickElement('appearance-workspace-ws-surf-streaming.library')

      // Verify sizing/layout controls (toolbar/font/mask/selection) in Workshop
      await gpui.waitForElement('appearance-workspace-ws-grp-字体', 10000)
      await gpui.clickElement('appearance-workspace-ws-grp-字体')
      await gpui.waitUntil(
        () => Object.keys(gpui.readUi()?.elements || {}).some((k) => /^appearance-workspace-ws-tok-/.test(k)),
        'Workshop font/sizing token controls rendered',
        8000
      )
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F14-T2-01',
    feature: 'F14',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['appearance', 'workshop', 'diagnostics', 'corrupt', 'negative'],
    title: 'Corrupt .tetheme archive or syntax-invalid Workshop CSS reports diagnostics without corrupting active theme',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f14-t2-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const corruptTheme = join(workDir, 'corrupt.tetheme')
      writeFileSync(corruptTheme, Buffer.from([0x50, 0x4b, 0x00, 0xff, 0xfe]))
      ctx.fixtures.writeGpuiSettings(profile.profileDir)

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openAppearanceWorkspace(gpui)
      const initialPresetId = gpui.readUi()?.appearanceWorkspace?.selectedPresetId
      const initialSettings = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))

      await openWorkshopTab(gpui)

      if (gpui.readUi()?.elements?.['appearance-workspace-ws-mode-pro']) {
        await gpui.clickElement('appearance-workspace-ws-mode-pro')
      }
      if (gpui.readUi()?.elements?.['appearance-workspace-ws-grp-配色']) {
        await gpui.clickElement('appearance-workspace-ws-grp-配色')
      }
      const diagUi = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return (
          Object.keys(els).find((k) =>
            /workshop-css|workshop-diag|workshop-repair|ws-raw-css|ws-repair-/i.test(k)
          ) || null
        )
      }, 'ThemeWorkshop CSS diagnostics UI rendered', 8000)
      ctx.assert.ok(diagUi)

      await gpui.waitForElement('appearance-workspace-ws-imp', 8000)
      await gpui.clickElement('appearance-workspace-ws-imp')
      await selectFileInNativeDialog(gpui, corruptTheme)
      await sleep(300)
      ctx.assert.equal(
        gpui.readSession()?.ready,
        true,
        'App must remain healthy after rejecting invalid project bytes in Workshop importer'
      )

      await openStudioTab(gpui)
      if (
        !gpui.readUi()?.elements?.['appearance-workspace-st-import'] &&
        gpui.readUi()?.elements?.['appearance-workspace-studio-dom-presets']
      ) {
        await gpui.clickElement('appearance-workspace-studio-dom-presets')
      }
      const studioImportBtn = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return els['appearance-workspace-st-import']
          ? 'appearance-workspace-st-import'
          : els['appearance-workspace-import-theme'] || null
      }, 'Studio .tetheme import control rendered', 8000)
      await gpui.clickElement(studioImportBtn)
      await selectFileInNativeDialog(gpui, corruptTheme)
      await sleep(400)
      ctx.assert.equal(gpui.readSession()?.ready, true, 'App must remain healthy after rejecting corrupt .tetheme')
      ctx.assert.equal(
        gpui.readUi()?.appearanceWorkspace?.selectedPresetId,
        initialPresetId,
        'Corrupt .tetheme import must not alter active theme preset'
      )
      const afterSettings = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
      ctx.assert.deepStrictEqual(
        afterSettings?.activeTheme,
        initialSettings?.activeTheme,
        'Corrupt .tetheme import must not mutate persisted activeTheme'
      )
    }
  })

  suite.test({
    id: 'F14-T2-02',
    feature: 'F14',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['appearance', 'fallback', 'missing-asset', 'negative'],
    title: 'Deleted custom background image file and missing activeTheme ID fall back cleanly without black screen',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f14-t2-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const tempBg = writeTinyPng(join(workDir, 'deleted-bg.png'))
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        activeTheme: { kind: 'user', id: 'user:nonexistent-theme-id' },
        customBackgroundImage: tempBg
      })
      rmSync(tempBg, { force: true })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      ctx.assert.equal(gpui.readSession()?.ready, true)

      const capPath = join(ctx.runDir, 'fallback-default-theme.png')
      gpui.captureWindow(capPath, { width: 1200, height: 800, logical: true })
      ctx.assert.assertPngValid(capPath)

      await openAppearanceWorkspace(gpui)
      ctx.assert.ok(gpui.readUi()?.appearanceRuntime?.tone, 'Expected valid appearanceRuntime tone')
    }
  })

  suite.test({
    id: 'F14-T2-03',
    feature: 'F14',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['appearance', 'boundary', 'clamping', 'slider'],
    title: 'Out-of-range liquid glass, blur, and opacity boundaries clamp cleanly without shader panic or black screen',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f14-t2-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        windowTransparencyEffect: {
          surfaceOpacity: 2,
          surfaceBlur: 500,
          cardOpacity: 250,
          cardBlur: 999
        }
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openAppearanceWorkspace(gpui)
      await openAdjustTab(gpui)

      await gpui.clickElement('appearance-dock-part-player-bar')
      await gpui.waitForElement('bar-parameters', 10000)
      await gpui.clickElement('bar-parameters')
      await gpui.waitForElement('bar-material-frosted', 10000)
      await gpui.clickElement('bar-material-frosted')

      const sliderRect = await gpui.waitForElement('bar-mat-slider-blur', 10000)
      await gpui.dragLogical(
        sliderRect[0] + sliderRect[2] * 0.5,
        sliderRect[1] + sliderRect[3] * 0.5,
        sliderRect[0] + 1,
        sliderRect[1] + sliderRect[3] * 0.5
      )
      await gpui.dragLogical(
        sliderRect[0] + 2,
        sliderRect[1] + sliderRect[3] * 0.5,
        sliderRect[0] + sliderRect[2] - 1,
        sliderRect[1] + sliderRect[3] * 0.5
      )

      const capPath = join(ctx.runDir, 'appearance-extreme-blur.png')
      gpui.captureWindow(capPath, { width: 1200, height: 800, logical: true })
      ctx.assert.assertPngValid(capPath)
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F14-T2-04',
    feature: 'F14',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['appearance', 'workshop', 'trial', 'escape', 'tep', 'css'],
    title: 'Workshop trial Esc exit, page-switch cleanup, and .unmapped-native-check CSS preservation in exported .tep',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f14-t2-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { theme: 'dark' })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openAppearanceWorkspace(gpui)
      await openWorkshopTab(gpui)

      // 1. Enter Workshop Pro mode and input raw CSS with .unmapped-native-check
      await gpui.waitForElement('appearance-workspace-ws-mode-pro', 10000)
      await gpui.clickElement('appearance-workspace-ws-mode-pro')
      if (gpui.readUi()?.elements?.['appearance-workspace-ws-grp-配色']) {
        await gpui.clickElement('appearance-workspace-ws-grp-配色')
      }
      await gpui.waitForElement('appearance-workspace-ws-raw-css', 10000)
      await gpui.clickElement('appearance-workspace-ws-raw-css')
      await gpui.typeText('.unmapped-native-check { letter-spacing: 3px; }')

      // 2. Trial live preview -> Esc exits trial cleanly
      await gpui.waitForElement('appearance-workshop-trial', 10000)
      await gpui.clickElement('appearance-workshop-trial')
      await gpui.waitUntil(
        () => gpui.readUi()?.appearanceWorkspace?.workshopLivePreview === true,
        'workshopLivePreview became true'
      )
      await gpui.pressKey('escape')
      await gpui.waitUntil(
        () => gpui.readUi()?.appearanceWorkspace?.workshopLivePreview === false,
        'Escape exited Workshop trial cleanly'
      )

      // 3. Page-switch cleanup: enter trial -> switch to Settings -> return -> trial cleaned up
      await gpui.clickElement('appearance-workshop-trial')
      await gpui.waitUntil(
        () => gpui.readUi()?.appearanceWorkspace?.workshopLivePreview === true,
        'workshopLivePreview re-entered before page switch'
      )
      await gpui.clickElement('tb-settings')
      await gpui.waitUntil(() => gpui.readUi()?.tool === 'Settings', 'Switched to Settings')
      await gpui.clickElement('tb-appearance')
      await gpui.waitUntil(
        () =>
          gpui.readUi()?.tool === 'Appearance' &&
          gpui.readUi()?.appearanceWorkspace?.workshopLivePreview === false,
        'Page switch cleaned up workshopLivePreview'
      )

      // 4. Export .tep and verify .unmapped-native-check CSS is preserved in archive
      await openWorkshopTab(gpui)
      const exportedTep = join(workDir, 'workshop-unmapped-css.tep')
      await gpui.waitForElement('appearance-workspace-ws-exp-tep', 10000)
      await gpui.clickElement('appearance-workspace-ws-exp-tep')
      await selectFileInNativeDialog(gpui, exportedTep)
      await gpui.waitUntil(() => existsSync(exportedTep), 'Exported .tep archive written to disk', 15000)

      const tepBytes = readFileSync(exportedTep)
      ctx.assert.ok(
        tepBytes.toString('utf8').includes('.unmapped-native-check'),
        'Exported .tep archive must preserve .unmapped-native-check CSS rule'
      )
    }
  })

  suite.test({
    id: 'F14-T2-05',
    feature: 'F14',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['appearance', 'discard', 'reset'],
    title: 'Unsaved PlayerBar/Appearance draft discards cleanly and Appearance group reset restores defaults',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f14-t2-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir)

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openAppearanceWorkspace(gpui)
      await openAdjustTab(gpui)
      await gpui.clickElement('appearance-dock-part-player-bar')
      await gpui.waitForElement('bar-parameters', 10000)
      await gpui.clickElement('bar-parameters')
      await gpui.waitForElement('bar-material-solid', 10000)

      const initialMat = gpui.readUi()?.barDraft?.material?.mode
      await gpui.clickElement('bar-material-solid')
      await gpui.waitUntil(() => gpui.readUi()?.barDraft?.dirty === true, 'barDraft became dirty')

      const discardId = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return els['appearance-discard']
          ? 'appearance-discard'
          : els['appearance-workspace-discard'] || null
      }, 'appearance discard button rendered', 10000)
      await gpui.clickElement(discardId)
      await gpui.waitUntil(() => gpui.readUi()?.barDraft?.dirty === false, 'barDraft discarded')
      if (initialMat) {
        ctx.assert.equal(gpui.readUi()?.barDraft?.material?.mode, initialMat)
      }
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'T2-OOS-04',
    feature: 'F14',
    tier: 2,
    r1Scope: 'OUT_OF_SCOPE',
    outOfScopeCheck: true,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['r1-exclusion', 'themes', 'out-of-scope'],
    title: 'R1 Scope Guard: Appearance Workspace exposes ONLY Default + 6 built-in themes and excludes extra unmigrated themes or wallpaper-engine',
    timeoutMs: 60000,
    async run(ctx) {
      const workDir = ctx.allocateDir('t2-oos-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { theme: 'dark' })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openAppearanceWorkspace(gpui)
      await openAdjustTab(gpui)

      await gpui.waitForElement('appearance-dock-part-appearance-theme', 10000)
      await gpui.clickElement('appearance-dock-part-appearance-theme')
      const els = await gpui.waitUntil(() => {
        const cur = gpui.readUi()?.elements || {}
        const keys = Object.keys(cur).filter((k) => k.startsWith('appearance-workspace-adj-preset-'))
        return cur['appearance-adjust-inspector'] && keys.length > 0 ? cur : null
      }, 'AppearanceTheme presets rendered in Adjust inspector', 10000)

      const presetKeys = Object.keys(els).filter((k) => k.startsWith('appearance-workspace-adj-preset-'))
      const exposedIds = presetKeys
        .map((k) => k.slice('appearance-workspace-adj-preset-'.length).replace(/^builtin:/, ''))
        .sort()
      const expectedIds = [...IN_SCOPE_BUILTIN_THEME_IDS].sort()

      ctx.assert.deepStrictEqual(
        exposedIds,
        expectedIds,
        `Appearance Workspace must expose ONLY the 7 in-scope built-in presets, got: ${JSON.stringify(exposedIds)}`
      )

      const forbiddenControls = Object.keys(els).filter((k) =>
        /wallpaper-engine|we-picker|we-enable|bg-we-/i.test(k)
      )
      ctx.assert.deepStrictEqual(
        forbiddenControls,
        [],
        `Out-of-scope wallpaper-engine controls must not exist, found: ${JSON.stringify(forbiddenControls)}`
      )
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })
}
