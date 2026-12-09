import { spawnSync } from 'node:child_process'
import { cpSync, existsSync, readFileSync, writeFileSync } from 'node:fs'
import http from 'node:http'
import { createRequire } from 'node:module'
import { join } from 'node:path'
import { runCaptureClient } from '../../lib/gpui-driver.mjs'
import { createRadioIcyServer } from '../../lib/loopback.mjs'

const require = createRequire(import.meta.url)
const { compareFiles } = require('../../../../scripts/gpui-pixel-diff.cjs')

const FIXED_DATE = '2026-04-01T12:00:00+08:00'
const ELECTRON_REF_SDK = 'D:\\Project\\Twilight_Echo\\sdk\\examples'
const TOP_LEVEL_PAGES = new Set(['local-home', 'search', 'recent'])
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

const WIN32_MENU_PS_PREAMBLE = `
$code = @"
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class TwilightE2EMenuWin32 {
  public delegate bool EnumWindowsProc(IntPtr hwnd, IntPtr lParam);

  [DllImport("user32.dll", SetLastError = true)]
  public static extern bool PostMessageW(IntPtr hwnd, uint msg, IntPtr wParam, IntPtr lParam);

  [DllImport("user32.dll")]
  public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);

  [DllImport("user32.dll")]
  public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint lpdwProcessId);

  [DllImport("user32.dll", CharSet = CharSet.Unicode)]
  public static extern int GetClassNameW(IntPtr hwnd, StringBuilder lpClassName, int nMaxCount);

  [DllImport("user32.dll")]
  public static extern bool IsWindowVisible(IntPtr hwnd);

  public static string FindVisibleClassWindow(uint targetPid, string targetClass) {
    string found = "";
    EnumWindows((hwnd, lParam) => {
      uint pid = 0;
      GetWindowThreadProcessId(hwnd, out pid);
      if (pid != targetPid || !IsWindowVisible(hwnd)) return true;
      StringBuilder sb = new StringBuilder(64);
      int n = GetClassNameW(hwnd, sb, sb.Capacity);
      if (n > 0 && sb.ToString(0, n) == targetClass) {
        found = hwnd.ToInt64().ToString();
        return false;
      }
      return true;
    }, IntPtr.Zero);
    return found;
  }
}
"@
Add-Type -TypeDefinition $code -Language CSharp
`

function runWin32MenuPs(body, envVars = {}) {
  const encoded = Buffer.from(`${WIN32_MENU_PS_PREAMBLE}\n${body}`, 'utf16le').toString('base64')
  const res = spawnSync(
    'powershell.exe',
    ['-NoProfile', '-NonInteractive', '-EncodedCommand', encoded],
    {
      encoding: 'utf8',
      windowsHide: true,
      timeout: 15000,
      env: { ...process.env, ...envVars }
    }
  )
  if (res.status !== 0) {
    throw new Error(`Win32 menu PowerShell helper failed (exit ${res.status}): ${res.stderr || res.stdout || ''}`)
  }
  return (res.stdout || '').trim()
}

function triggerGpuiTrayRightClick(gpui) {
  const trayCallback = gpui.listWindows().find((w) => w.title === 'Twilight Echo Tray')
  if (!trayCallback?.hwnd) {
    throw new Error(`Twilight Echo Tray window not found for PID ${gpui.pid}`)
  }
  runWin32MenuPs(
    `
$hwnd = [IntPtr]::new([Int64]$env:TWILIGHT_TRAY_HWND)
$expectedPid = [UInt32]$env:TWILIGHT_TRAY_PID
$actualPid = [UInt32]0
[void][TwilightE2EMenuWin32]::GetWindowThreadProcessId($hwnd, [ref]$actualPid)
if ($actualPid -ne $expectedPid) { throw "Tray HWND PID mismatch: expected $expectedPid, got $actualPid" }
# WM_TRAY_CALLBACK = WM_APP + 10 (0x800A), WM_RBUTTONUP = 0x0205
if (-not [TwilightE2EMenuWin32]::PostMessageW($hwnd, [uint32]0x800A, [IntPtr]::Zero, [IntPtr]::new(0x0205))) {
  throw "PostMessageW(WM_TRAY_CALLBACK, WM_RBUTTONUP) failed"
}
`,
    { TWILIGHT_TRAY_HWND: String(trayCallback.hwnd), TWILIGHT_TRAY_PID: String(gpui.pid) }
  )
}

function dismissGpuiTrayPopupMenu(gpui) {
  const trayCallback = gpui.listWindows().find((w) => w.title === 'Twilight Echo Tray')
  if (!trayCallback?.hwnd) return
  runWin32MenuPs(
    `
$hwnd = [IntPtr]::new([Int64]$env:TWILIGHT_TRAY_HWND)
$expectedPid = [UInt32]$env:TWILIGHT_TRAY_PID
$actualPid = [UInt32]0
[void][TwilightE2EMenuWin32]::GetWindowThreadProcessId($hwnd, [ref]$actualPid)
if ($actualPid -eq $expectedPid) {
  # WM_CANCELMODE = 0x001F
  [void][TwilightE2EMenuWin32]::PostMessageW($hwnd, [uint32]0x001F, [IntPtr]::Zero, [IntPtr]::Zero)
}
`,
    { TWILIGHT_TRAY_HWND: String(trayCallback.hwnd), TWILIGHT_TRAY_PID: String(gpui.pid) }
  )
}

function findVisiblePopupMenuHwnd(pid) {
  const out = runWin32MenuPs(
    `[TwilightE2EMenuWin32]::FindVisibleClassWindow([UInt32]$env:TWILIGHT_TARGET_PID, '#32768')`,
    { TWILIGHT_TARGET_PID: String(pid) }
  )
  return out || null
}

const ALL_12_SETTINGS_SECTIONS = [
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

const STUDIO_PRESET_SLUGS = [
  'twilight-echo-default',
  'aurora-reference',
  'obsidian-glass',
  'paper-light',
  'neon-gradient',
  'studio-split',
  'zen-minimal'
]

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
  await gpui.waitUntil(() => gpui.readUi()?.tool === 'Settings', 'GPUI Settings opened')
  await gpui.clickElement('settings-nav-library')
  await gpui.waitForElement('settings-scan-toggle', 10000)
  if (!gpui.readUi()?.diagnosticsOpen) {
    await gpui.clickElement('settings-scan-toggle')
  }
  await gpui.waitForElement('settings-scan-library', 10000)
  for (let i = 0; i < 8; i += 1) {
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
    await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'GPUI Settings closed')
    await sleep(150)
  }
  return ready
}

async function navigateGpuiPage(gpui, groupId, pageId) {
  if (gpui.readUi()?.page === pageId) return
  if (!gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'GPUI SideMenu opened')
  }
  const navId = !TOP_LEVEL_PAGES.has(pageId) && groupId ? `nav-child-${pageId}` : `nav-item-${pageId}`
  if (!TOP_LEVEL_PAGES.has(pageId) && groupId && !gpui.readUi()?.elements?.[navId]) {
    await gpui.waitForElement(groupId, 10000)
    await gpui.clickElement(groupId)
    await gpui.waitForElement(navId, 10000)
  }
  await gpui.waitForElement(navId, 10000)
  await gpui.clickElement(navId)
  await gpui.waitUntil(() => gpui.readUi()?.page === pageId, `GPUI page === ${pageId}`)
  if (gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'GPUI SideMenu closed')
  }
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
      u?.appearanceWorkspace?.activeTab === 'Studio' &&
      Boolean(u?.elements?.['appearance-studio-inspector']) &&
      !u?.elements?.['appearance-adjust-inspector'] &&
      !u?.elements?.['appearance-workshop-inspector']
    )
  }, 'Theme Studio tab opened in AppearanceWorkspace', 10000)
}

async function openWorkshopTab(gpui) {
  const cur = gpui.readUi()
  if (
    cur?.appearanceWorkspace?.activeTab !== 'Workshop' ||
    !cur?.elements?.['appearance-workspace-ws-live-prev']
  ) {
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
      u?.appearanceWorkspace?.activeTab === 'Workshop' &&
      Boolean(u?.elements?.['appearance-workshop-inspector']) &&
      Boolean(u?.elements?.['appearance-workspace-ws-live-prev']) &&
      !u?.elements?.['appearance-adjust-inspector'] &&
      !u?.elements?.['appearance-studio-inspector']
    )
  }, 'ThemeWorkshop tab opened in AppearanceWorkspace', 10000)
}

async function rightClickElectronSelector(electron, selector) {
  const rect = await electron.waitForSelector(selector, 15000)
  const x = rect.x + rect.width / 2
  const y = rect.y + rect.height / 2
  await electron.cdp.send('Input.dispatchMouseEvent', {
    type: 'mouseMoved',
    x,
    y,
    button: 'none',
    clickCount: 0
  })
  await electron.cdp.send('Input.dispatchMouseEvent', {
    type: 'mousePressed',
    x,
    y,
    button: 'right',
    clickCount: 1
  })
  await electron.cdp.send('Input.dispatchMouseEvent', {
    type: 'mouseReleased',
    x,
    y,
    button: 'right',
    clickCount: 1
  })
  await sleep(140)
  return rect
}

async function clickElectronButtonByText(electron, containerSelector, textSubstring) {
  const clicked = await electron.eval(`(() => {
    const root = document.querySelector(${JSON.stringify(containerSelector)});
    if (!root) return false;
    const btns = Array.from(root.querySelectorAll('button, [role="menuitem"], .menu-item'));
    const target = btns.find((el) => (el.textContent || '').includes(${JSON.stringify(textSubstring)}));
    if (!target) return false;
    target.click();
    return true;
  })()`)
  if (!clicked) {
    throw new Error(`Electron button containing "${textSubstring}" not found inside ${containerSelector}`)
  }
  await sleep(140)
}

function getOwnedElementRect(gpui, elementId) {
  return (
    gpui.readSession()?.miniElements?.[elementId]?.find((r) => r[2] > 0 && r[3] > 0) ||
    gpui.readUi()?.elements?.[elementId]?.find((r) => r[2] > 0 && r[3] > 0) ||
    null
  )
}

async function clickOwnedElement(gpui, win, elementId) {
  const rect = await gpui.waitUntil(() => getOwnedElementRect(gpui, elementId), `owned element "${elementId}"`, 10000)
  const scale = await gpui.scale()
  const px = Math.round((rect[0] + rect[2] / 2) * scale)
  const py = Math.round((rect[1] + rect[3] / 2) * scale)
  const res = runCaptureClient(gpui.binaries.captureExe, ['--client-click', String(win.hwnd), String(gpui.pid), String(px), String(py)])
  if (res.status !== 0) {
    throw new Error(`--client-click failed on ${elementId}: ${res.stderr || res.stdout}`)
  }
  await sleep(180)
}

async function revealMiniToolbar(gpui, miniWin) {
  const sendTab = () => {
    const res = runCaptureClient(gpui.binaries.captureExe, ['--key', String(miniWin.hwnd), String(gpui.pid), 'tab'])
    if (res.status !== 0) {
      throw new Error(`--key tab on MiniPlayer failed (${res.status}): ${res.stderr || res.stdout}`)
    }
  }
  sendTab()
  await sleep(220)
  if (!getOwnedElementRect(gpui, 'mp-form-next')) {
    await clickOwnedElement(gpui, miniWin, 'mp-play')
    await clickOwnedElement(gpui, miniWin, 'mp-play')
    sendTab()
    await sleep(220)
  }
}

async function captureForeground144Dpi(ctx, { sceneId, feature, title, electron, gpui }) {
  const pair = await ctx.visual.captureDualEndPair({
    sceneId,
    feature,
    title,
    electronSession: electron,
    gpuiSession: gpui,
    preset: ctx.visual.DESKTOP_1800X1200_144DPI_PRESET,
    strictPreset: true,
    foreground: true,
    captureMethod: 'copyFromScreen'
  })
  ctx.assert.assertPngValid(pair.electronPng)
  ctx.assert.assertPngValid(pair.gpuiPng)
  ctx.assert.assertDimensionsMatch(pair.electronPng, pair.gpuiPng)
  ctx.assert.equal(pair.dimensionsMatch, true, `Dimensions must match for ${sceneId}`)
  const manifestJson = join(ctx.visualDir, 'manifest.json')
  ctx.assert.ok(existsSync(manifestJson), `Missing ${manifestJson}`)
  const manifest = JSON.parse(readFileSync(manifestJson, 'utf8'))
  ctx.assert.ok(Array.isArray(manifest.pairs) && manifest.pairs.some((p) => p.sceneId === sceneId))
  return pair
}

async function compareCompanionPair(ctx, { workDir, sceneId, title, electronSession, gpuiSession, gHwnd, matcher, companionTarget = null, waitForSelector = null }) {
  const gWin = gpuiSession.listWindows().find((w) => String(w.hwnd) === String(gHwnd))
  ctx.assert.ok(gWin && gWin.visible, `Expected visible GPUI companion window for ${sceneId}`)
  const gPng = join(workDir, `${sceneId}.gpui.png`)
  gpuiSession.captureOwnedSurface(gWin.hwnd, gPng, { foreground: true, captureMethod: 'copyFromScreen' })
  ctx.assert.assertPngValid(gPng)
  const gInfo = ctx.visual.inspectPng(gPng)

  const ePng = join(workDir, `${sceneId}.electron.png`)
  await electronSession.captureCompanionWindow(matcher, ePng, {
    companionTarget,
    waitForDomReady: true,
    waitForSelector,
    setBounds: true,
    width: gInfo.width,
    height: gInfo.height,
    logical: false,
    dpi: gWin.dpi,
    foreground: true,
    captureMethod: 'copyFromScreen'
  })

  const pair = ctx.visual.compareDualEndPair({
    sceneId,
    feature: 'F21',
    title,
    electronPng: ePng,
    gpuiPng: gPng,
    diffOutDir: join(ctx.visualDir, sceneId, 'diff'),
    manifestDir: ctx.visualDir,
    captureMethod: 'copyFromScreen',
    foreground: true
  })
  ctx.assert.assertPngValid(pair.electronPng)
  ctx.assert.assertPngValid(pair.gpuiPng)
  ctx.assert.assertDimensionsMatch(pair.electronPng, pair.gpuiPng)
  ctx.assert.equal(pair.dimensionsMatch, true)
  return pair
}

// Self-contained 8s 160x96@4fps H.264 MP4 stream (3,779 bytes, 32 NV12-decodable frames)
const MOCK_STAGE_MV_MP4_BASE64 =
  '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'

async function startMockMvServer(ctx) {
  const mp4Bytes = Buffer.from(MOCK_STAGE_MV_MP4_BASE64, 'base64')
  const server = http.createServer((req, res) => {
    const url = req.url || '/'
    if (url.includes('stage-mv.mp4')) {
      const rangeHeader = typeof req.headers.range === 'string' ? req.headers.range : ''
      const m = /^bytes=(\d+)-(\d*)$/i.exec(rangeHeader.trim())
      if (m) {
        const start = Number(m[1])
        const rawEnd = m[2] ? Number(m[2]) : mp4Bytes.length - 1
        const end = Math.min(rawEnd, mp4Bytes.length - 1)
        if (!Number.isFinite(start) || start < 0 || start >= mp4Bytes.length || end < start) {
          res.writeHead(416, { 'Content-Range': `bytes */${mp4Bytes.length}` })
          res.end()
          return
        }
        const slice = mp4Bytes.subarray(start, end + 1)
        res.writeHead(206, {
          'Content-Type': 'video/mp4',
          'Content-Range': `bytes ${start}-${end}/${mp4Bytes.length}`,
          'Content-Length': String(slice.length),
          'Accept-Ranges': 'bytes',
          ETag: '"e2e-stage-mv-v1"'
        })
        if (req.method === 'HEAD') res.end()
        else res.end(slice)
        return
      }
      res.writeHead(200, {
        'Content-Type': 'video/mp4',
        'Content-Length': String(mp4Bytes.length),
        'Accept-Ranges': 'bytes',
        ETag: '"e2e-stage-mv-v1"'
      })
      if (req.method === 'HEAD') res.end()
      else res.end(mp4Bytes)
      return
    }
    res.writeHead(200, { 'Content-Type': 'application/json' })
    res.end(JSON.stringify({ ok: true }))
  })
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve))
  const port = server.address().port
  ctx.trackCleanup(() => new Promise((resolve) => server.close(() => resolve())))
  return { port, proxyUrl: `http://127.0.0.1:${port}` }
}

function stageMvProviderPlugin(ctx, dataRoot, mvId = '9001') {
  const pluginId = 'com.e2e.mv-provider'
  ctx.fixtures.writeGpuiPluginFixture(
    join(dataRoot, 'plugins', pluginId),
    {
      id: pluginId,
      name: 'E2E MV Provider',
      version: '1.0.0',
      apiVersion: 4,
      type: ['provider'],
      main: 'index.mjs',
      permissions: ['network']
    },
    {
      entryCode: `export async function activate(ctx) {
  const registry = ctx.twilight.mediaProviders ?? ctx.twilight.providers;
  await registry.register({
    id: 'e2emv',
    name: 'E2E MV Source',
    capabilities: ['search', 'mv'],
    async searchSongs(query) {
      return {
        items: [{
          id: 'e2e-mv-song-1',
          source: 'e2emv',
          title: 'Stage Parity',
          artist: 'Parity Ensemble',
          duration: 40,
          mvId: '${mvId}',
          playable: true,
          queryEcho: String(query || '')
        }]
      };
    },
    async getTrackMv() {
      return { url: 'http://movie.example/stage-mv.mp4', mvId: '${mvId}', title: 'Stage Parity MV', quality: '1080p', durationSeconds: 40 };
    }
  });
}
export function deactivate() {}\n`
    }
  )
  return pluginId
}

const IN_SCOPE_TOUR_SCENES = [
  '00_empty_home.png',
  '01_home_dark.png',
  '02_home_light.png',
  '03_home_sidebar_open.png',
  '04_song_list_table.png',
  '05_albums_grid.png',
  '06_artists.png',
  '07_playing_music_lyrics.png',
  '08_hifi_drawer.png',
  '09_queue_drawer.png',
  '10_dsp_rack.png',
  '11_equalizer.png',
  '12_appearance_adjust.png',
  '13_theme_studio.png',
  '14_theme_workshop.png',
  '15_settings.png',
  '16_plugins.png',
  '17_streaming_home.png',
  '18_network_sources.png',
  '19_radio_podcast.png',
  '20_zones.png',
  '21_analytics.png',
  '22_preset_aurora.png',
  '23_preset_obsidian.png',
  '24_preset_paper.png',
  '25_preset_neon.png',
  '26_preset_studio.png',
  '27_preset_zen.png',
  '28_command_palette.png',
  '29_import_dialog.png',
  '30_mini_player.png',
  '31_desktop_lyrics.png',
  '33_playlists.png',
  '34_folders.png',
  '35_genres.png',
  '36_recent.png',
  '37_search.png',
  '38_discover.png',
  '39_my_library.png',
  '40_cloud.png',
  '41_volume_drawer.png',
  '42_task_center.png',
  '43_login_dialog.png',
  '44_dsp_overview.png',
  '45_eq_parametric.png',
  '46_dsp_output.png',
  '47_dsp_library.png',
  '48_settings_general.png',
  '49_settings_appearance.png',
  '50_settings_playback.png',
  '51_settings_lyrics.png'
]

function stageOfflinePlugins(ctx, dataRoot) {
  const now = String(Date.now())
  const widgetSrc = join(ELECTRON_REF_SDK, 'sidebar-widget')
  ctx.assert.ok(existsSync(join(widgetSrc, 'plugin.json')), `Missing SDK example: ${widgetSrc}`)
  cpSync(widgetSrc, join(dataRoot, 'plugins', 'com.example.sidebar-battery'), { recursive: true })

  const declarativeId = 'com.e2e.declarative-experience'
  ctx.fixtures.writeGpuiPluginFixture(
    join(dataRoot, 'plugins', declarativeId),
    {
      id: declarativeId,
      name: 'E2E Declarative Experience',
      version: '1.0.0',
      author: 'Twilight Echo',
      license: 'MIT',
      type: ['ui'],
      apiVersion: 4,
      engines: { twilightEcho: '>=0.20.0' },
      permissions: ['ui:inject', 'library:read', 'player:observe'],
      contributes: {
        experiences: [
          {
            id: 'e2e-declarative',
            name: 'E2E Declarative',
            launch: 'page',
            uiSchema: {
              version: 1,
              title: 'E2E Declarative Experience',
              root: {
                kind: 'column',
                gap: 8,
                children: [{ kind: 'text', value: 'In-scope GPUI declarative plugin experience surface' }]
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

  const panelId = 'com.e2e.panel-flyout'
  ctx.fixtures.writeGpuiPluginFixture(
    join(dataRoot, 'plugins', panelId),
    {
      id: panelId,
      name: 'E2E TitleBar Panel',
      version: '1.0.0',
      type: ['ui', 'tool'],
      apiVersion: 4,
      main: 'index.mjs',
      permissions: ['ui:inject', 'player:observe']
    },
    {
      launch: 'panel',
      bridgeVersion: 2,
      experienceHtml: '<!doctype html><html><body style="background:#141821;color:#fff;"><main id="e2e-flyout-body">E2E TitleBar Flyout</main><script>window.parent.postMessage({type:"twilight-experience-ready",bridgeVersion:2},"*");</script></body></html>',
      entryCode: `export async function activate(ctx) {
  const uiApi = ctx.twilight?.ui ?? ctx.ui;
  if (typeof uiApi?.onCommand === 'function') {
    uiApi.onCommand('open-flyout', () => ({ ok: true, source: 'e2e-flyout' }));
  }
  await uiApi.register({ id: 'tb-btn', kind: 'titleBarButton', title: 'E2E 插件面板', command: 'open-flyout' });
}
export function deactivate() {}\n`
    }
  )

  const states = {
    'com.example.sidebar-battery': { enabled: true, installedAt: now, updatedAt: now, source: 'directory', activeVersion: '1.0.0' },
    [declarativeId]: { enabled: true, installedAt: now, updatedAt: now, source: 'directory', activeVersion: '1.0.0' },
    [panelId]: { enabled: true, installedAt: now, updatedAt: now, source: 'directory', activeVersion: '1.0.0' }
  }

  ctx.fixtures.writeJsonNoBom(join(dataRoot, 'plugin-data', 'plugin-states.json'), {
    version: 1,
    plugins: states
  })
}

export function registerTests(suite) {
  suite.test({
    id: 'T4-11',
    feature: ['F21', 'F01', 'F02', 'F03'],
    tier: 4,
    targets: ['both'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['tier4', 'visual-parity', 'foreground', '1800x1200', '144dpi', 'home', 'library'],
    title: 'Foreground Visual Parity (1800x1200 @ 144 DPI) — Shell, 5 Home Variants & Local Library Pages',
    timeoutMs: 360000,
    async run(ctx) {
      // Phase A: EmptyHome
      const emptyDir = ctx.allocateDir('t4-11-empty')
      const eEmpty = join(emptyDir, 'electron')
      const gEmpty = join(emptyDir, 'gpui')
      const emptySettings = {
        theme: 'dark',
        homePageMode: 'local',
        startupHomePage: 'local',
        language: 'zh-CN',
        libraryFolders: [],
        softwareVolume: 0,
        musicIdentification: { setup: 'declined', newImports: false, history: false }
      }
      ctx.fixtures.writeElectronSettings(eEmpty, emptySettings, { includeHiddenPages: true })
      ctx.fixtures.writeGpuiSettings(gEmpty, emptySettings, { includeHiddenPages: true })

      const electronA = await ctx.electron.launch({ userDataDir: eEmpty, fixedDate: FIXED_DATE, foreground: true })
      await electronA.navigatePage('local-home')
      await electronA.closeMenu()
      await electronA.waitForSelector('.empty-stage', 10000)
      const gpuiA = await ctx.gpui.launchDesktop({
        profileDir: gEmpty,
        visualDate: FIXED_DATE,
        visualFrameSeconds: 0,
        foreground: true
      })
      if (gpuiA.readUi()?.menuOpen) await gpuiA.clickElement('tb-menu')
      await gpuiA.waitUntil(() => gpuiA.readUi()?.homeEmpty === true, 'GPUI EmptyHome visible')

      await captureForeground144Dpi(ctx, {
        sceneId: 't4-11-empty-home',
        feature: 'F21',
        title: 'EmptyHome (1800x1200 @ 144 DPI)',
        electron: electronA,
        gpui: gpuiA
      })
      await electronA.close()
      await gpuiA.close()

      // Phase B: Populated LocalHome, Home variants & Local Library pages + details
      const popDir = ctx.allocateDir('t4-11-pop')
      const musicDir = join(popDir, 'music')
      ctx.fixtures.writeTaggedWavFixture(join(musicDir, 'Moonlight One.wav'), {
        title: 'Moonlight One',
        artist: 'Luna Ensemble',
        album: 'Silver Horizon',
        genre: 'Ambient',
        trackNumber: '1',
        seconds: 3
      })
      ctx.fixtures.writeTaggedWavFixture(join(musicDir, 'Solar Flare.wav'), {
        title: 'Solar Flare',
        artist: 'Sol Collective',
        album: 'Crimson Sky',
        genre: 'Electronic',
        trackNumber: '1',
        seconds: 3
      })

      const ePop = join(popDir, 'electron')
      const gPop = join(popDir, 'gpui')
      const popSettings = {
        theme: 'dark',
        homePageMode: 'local',
        startupHomePage: 'local',
        language: 'zh-CN',
        libraryFolders: [musicDir],
        softwareVolume: 0,
        musicIdentification: { setup: 'declined', newImports: false, history: false }
      }
      ctx.fixtures.writeElectronSettings(ePop, popSettings, { includeHiddenPages: true })
      ctx.fixtures.writeGpuiSettings(gPop, popSettings, { includeHiddenPages: true })

      const electron = await ctx.electron.launch({ userDataDir: ePop, fixedDate: FIXED_DATE, foreground: true })
      const gpui = await ctx.gpui.launchDesktop({
        profileDir: gPop,
        visualDate: FIXED_DATE,
        visualFrameSeconds: 0,
        foreground: true
      })
      await waitGpuiLibraryReady(gpui, 2)

      // LocalHome with SideMenu closed & open
      await electron.navigatePage('local-home')
      await electron.closeMenu()
      if (gpui.readUi()?.menuOpen) await gpui.clickElement('tb-menu')
      await captureForeground144Dpi(ctx, {
        sceneId: 't4-11-local-home-closed-sidebar',
        feature: 'F21',
        title: 'LocalHome Dark Closed Sidebar (1800x1200 @ 144 DPI)',
        electron,
        gpui
      })

      await electron.openMenu()
      if (!gpui.readUi()?.menuOpen) await gpui.clickElement('tb-menu')
      await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'GPUI SideMenu open')
      await captureForeground144Dpi(ctx, {
        sceneId: 't4-11-local-home-open-sidebar',
        feature: 'F21',
        title: 'LocalHome Dark Open Sidebar (1800x1200 @ 144 DPI)',
        electron,
        gpui
      })

      let parityPlaylistCardId = null
      for (const pageId of ['allSongs', 'albums', 'artists', 'playlists', 'folders', 'genres', 'recent', 'analytics']) {
        const groupId = TOP_LEVEL_PAGES.has(pageId) ? null : 'nav-group-local-library'
        await electron.navigatePage(pageId)
        await electron.closeMenu()
        await navigateGpuiPage(gpui, groupId, pageId)

        if (pageId === 'playlists') {
          // Ensure a real playlist exists on both sides before capturing playlists & drilling into detail
          await clickElectronButtonByText(electron, '.playlist-library .library-actions', '新建歌单')
          await electron.waitForSelector('.create-dialog input', 10000)
          await electron.type('.create-dialog input', 'Parity Playlist')
          await clickElectronButtonByText(electron, '.create-dialog footer', '创建')
          await electron.waitForSelector('.playlist-card .card-open', 10000)

          await gpui.waitForElement('pl-new-btn', 10000)
          await gpui.clickElement('pl-new-btn')
          await gpui.waitForElement('dlg-text-input', 10000)
          await gpui.clickElement('dlg-text-input')
          await gpui.typeText('Parity Playlist')
          await gpui.clickElement('dlg-confirm')
          parityPlaylistCardId = await gpui.waitUntil(() => {
            const u = gpui.readUi()
            const found = (u?.playlists || []).find((p) => p.title === 'Parity Playlist')
            return found && u?.elements?.[`pl-card-${found.id}`] ? `pl-card-${found.id}` : null
          }, 'Parity Playlist card rendered', 10000)
        }

        await captureForeground144Dpi(ctx, {
          sceneId: `t4-11-page-${pageId}`,
          feature: 'F21',
          title: `Local Library ${pageId} (1800x1200 @ 144 DPI)`,
          electron,
          gpui
        })

        // Drill into detail sub-surfaces for albums, artists, playlists (strictly required, zero skips)
        if (pageId === 'albums') {
          await electron.waitForSelector('.album-card, .media-card', 10000)
          await electron.click('.album-card, .media-card')
          await electron.waitForSelector('.album-details-trigger, .song-list-header', 10000)
          await gpui.waitForElement('collection-card-0', 10000)
          await gpui.clickElement('collection-card-0')
          await gpui.waitForElement('album-rating-details', 10000)
          await captureForeground144Dpi(ctx, {
            sceneId: 't4-11-album-detail',
            feature: 'F21',
            title: 'AlbumDetail (1800x1200 @ 144 DPI)',
            electron,
            gpui
          })
        } else if (pageId === 'artists') {
          await electron.waitForSelector('.artist-card, .media-card', 10000)
          await electron.click('.artist-card, .media-card')
          await gpui.waitForElement('collection-card-0', 10000)
          await gpui.clickElement('collection-card-0')
          await gpui.waitUntil(() => gpui.readUi()?.detailSection === 'artistDetail' || Boolean(gpui.readUi()?.elements?.['sl-row-0']), 'ArtistDetail open')
          await captureForeground144Dpi(ctx, {
            sceneId: 't4-11-artist-detail',
            feature: 'F21',
            title: 'ArtistDetail (1800x1200 @ 144 DPI)',
            electron,
            gpui
          })
        } else if (pageId === 'playlists') {
          await electron.waitForSelector('.playlist-card .card-open', 10000)
          await electron.click('.playlist-card .card-open')
          await gpui.waitForElement(parityPlaylistCardId, 10000)
          await gpui.clickElement(parityPlaylistCardId)
          await gpui.waitUntil(() => Boolean(gpui.readUi()?.playlistView || gpui.readUi()?.selectedPlaylist), 'PlaylistDetail open')
          await captureForeground144Dpi(ctx, {
            sceneId: 't4-11-playlist-detail',
            feature: 'F21',
            title: 'PlaylistDetail (1800x1200 @ 144 DPI)',
            electron,
            gpui
          })
        }
      }

      await electron.close()
      await gpui.close()

      // Phase C: Remaining Home Variants (PureWhite LocalHome, ArchiveHome, NightHarborHome, SoundFieldHome, OnlineHome)
      const homeVariants = [
        ['purewhite-home', { ...popSettings, theme: 'pureWhite' }],
        ['archive-home', { ...popSettings, activeTheme: { kind: 'builtin', id: 'builtin:aurora-reference' } }],
        ['night-harbor-home', { ...popSettings, activeTheme: { kind: 'builtin', id: 'builtin:obsidian-glass' } }],
        ['sound-field-home', { ...popSettings, theme: 'pureWhite', activeTheme: { kind: 'builtin', id: 'builtin:paper-light' } }],
        ['online-home', { ...popSettings, homePageMode: 'online', startupHomePage: 'online' }]
      ]
      for (const [variantId, vSettings] of homeVariants) {
        const vDir = ctx.allocateDir(`t4-11-${variantId}`)
        const vE = join(vDir, 'electron')
        const vG = join(vDir, 'gpui')
        ctx.fixtures.writeElectronSettings(vE, vSettings, { includeHiddenPages: true })
        ctx.fixtures.writeGpuiSettings(vG, vSettings, { includeHiddenPages: true })
        const ve = await ctx.electron.launch({ userDataDir: vE, fixedDate: FIXED_DATE, foreground: true })
        const vg = await ctx.gpui.launchDesktop({
          profileDir: vG,
          visualDate: FIXED_DATE,
          visualFrameSeconds: 0,
          foreground: true
        })
        await waitGpuiLibraryReady(vg, 2)
        if (vg.readUi()?.menuOpen) await vg.clickElement('tb-menu')
        await ve.closeMenu()
        if (variantId === 'online-home') {
          await ve.waitForSelector('main.online-home', 15000)
        }
        await captureForeground144Dpi(ctx, {
          sceneId: `t4-11-${variantId}`,
          feature: 'F21',
          title: `${variantId} (1800x1200 @ 144 DPI)`,
          electron: ve,
          gpui: vg
        })
        await ve.close()
        await vg.close()
      }
    }
  })

  suite.test({
    id: 'T4-12',
    feature: ['F21', 'F07', 'F10', 'F11'],
    tier: 4,
    targets: ['both'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['tier4', 'visual-parity', 'foreground', '1800x1200', 'playing-stage', 'drawers', 'companions'],
    title: 'Foreground Visual Parity (1800x1200 @ 144 DPI) — Playing Stage, MV, Drawers, #32768 Menu & Dual-End 3 Companion Windows',
    timeoutMs: 360000,
    async run(ctx) {
      const mvMock = await startMockMvServer(ctx)
      const workDir = ctx.allocateDir('t4-12')
      const musicDir = join(workDir, 'music')
      const wav = ctx.fixtures.writeTaggedWavFixture(join(musicDir, 'Stage Parity.wav'), {
        title: 'Stage Parity',
        artist: 'Parity Ensemble',
        album: 'Visual Stage',
        genre: 'Electronic',
        seconds: 40
      })
      const ttmlDuet = [
        '<?xml version="1.0" encoding="UTF-8"?>',
        '<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata">',
        '  <head><metadata><ttm:agent xml:id="v1" type="person"/><ttm:agent xml:id="v2" type="other"/></metadata></head>',
        '  <body><div begin="00:00.000" end="00:35.000">',
        '    <p begin="00:00.000" end="00:08.000" ttm:agent="v1">First Duet Line</p>',
        '    <p begin="00:08.000" end="00:16.000" ttm:agent="v2">Second Duet Line</p>',
        '  </div></body></tt>'
      ].join('\n')
      writeFileSync(wav.filePath.replace(/\.wav$/i, '.ttml'), ttmlDuet, 'utf8')
      const eDir = join(workDir, 'electron')
      const gDir = join(workDir, 'gpui')
      const settings = {
        theme: 'dark',
        homePageMode: 'local',
        language: 'zh-CN',
        libraryFolders: [musicDir],
        trackActivationMode: 'singleClick',
        nowPlayingBackground: 'solid',
        softwareVolume: 0,
        desktopLyrics: { version: 3, enabled: true, writingMode: 'horizontal', displayMode: 'double' }
      }
      ctx.fixtures.writeElectronSettings(eDir, settings, { includeHiddenPages: true })
      ctx.fixtures.writeGpuiSettings(gDir, settings, { includeHiddenPages: true })

      // Stage MV provider
      const now = String(Date.now())
      for (const root of [eDir, gDir]) {
        const mvPid = stageMvProviderPlugin(ctx, root, '9001')
        const states = {
          [mvPid]: { enabled: true, installedAt: now, updatedAt: now, source: 'directory', activeVersion: '1.0.0' }
        }
        ctx.fixtures.writeJsonNoBom(join(root, 'plugin-data', 'plugin-states.json'), { version: 1, plugins: states })
      }

      const proxyEnv = { HTTP_PROXY: mvMock.proxyUrl, HTTPS_PROXY: mvMock.proxyUrl, NO_PROXY: '127.0.0.1,localhost' }
      const electron = await ctx.electron.launch({ userDataDir: eDir, fixedDate: FIXED_DATE, foreground: true, env: proxyEnv })
      const gpui = await ctx.gpui.launchDesktop({
        profileDir: gDir,
        visualDate: FIXED_DATE,
        visualFrameSeconds: 0,
        foreground: true,
        env: proxyEnv
      })
      await waitGpuiLibraryReady(gpui, 1)

      await electron.navigatePage('local-home')
      await electron.closeMenu()
      await electron.click('.hero-actions .transport-play')
      await electron.click('.app-shell-player [title="打开播放页面"]')
      await electron.waitForSelector('.playing-music', 15000)

      await gpui.clickElement('home-hero-play')
      await gpui.clickElement('pb-cover')
      await gpui.waitForElement('playing-cover-column', 15000)

      await captureForeground144Dpi(ctx, {
        sceneId: 't4-12-playing-stage-duet-solid',
        feature: 'F21',
        title: 'PlayingMusic Duet Lyrics Solid Backdrop (1800x1200 @ 144 DPI)',
        electron,
        gpui
      })

      // Switch PlayingMusic backdrops (Fluid / Blur) via Appearance -> PlayerPage
      for (const mode of ['fluid', 'blur']) {
        await electron.openTool('appearance')
        await electron.click('.appearance-part-tools button[data-part="player-page"]')
        await electron.waitForSelector('select[aria-label="播放页背景模式"]', 10000)
        await electron.eval(`(() => {
          const sel = document.querySelector('select[aria-label="播放页背景模式"]');
          sel.value = ${JSON.stringify(mode)};
          sel.dispatchEvent(new Event('change', { bubbles: true }));
          return sel.value;
        })()`)
        await electron.closeTool('appearance')
        await electron.waitForSelector(`.playing-music.bg-${mode}`, 10000)

        await gpui.clickElement('tb-appearance')
        await gpui.waitForElement('appearance-dock-part-player-page', 10000)
        await gpui.clickElement('appearance-dock-part-player-page')
        await gpui.waitForElement(`appearance-workspace-pp-bg-${mode}`, 10000)
        await gpui.clickElement(`appearance-workspace-pp-bg-${mode}`)
        await sleep(150)
        if (gpui.readUi()?.appearanceWorkspace?.dirty) {
          await gpui.waitForElement('appearance-adjust-apply', 10000)
          await gpui.clickElement('appearance-adjust-apply')
          await gpui.waitUntil(() => gpui.readUi()?.appearanceWorkspace?.dirty === false, 'GPUI Appearance applied')
        }
        await gpui.clickElement('tb-appearance')
        await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'GPUI Appearance closed')

        await captureForeground144Dpi(ctx, {
          sceneId: `t4-12-playing-backdrop-${mode}`,
          feature: 'F21',
          title: `PlayingMusic ${mode} Backdrop (1800x1200 @ 144 DPI)`,
          electron,
          gpui
        })
      }

      // LyricsAppearanceCustomizer via stage right-click
      await rightClickElectronSelector(electron, '.playing-music')
      await electron.waitForSelector('.player-appearance-menu button', 10000)
      await clickElectronButtonByText(electron, '.player-appearance-menu', '个性化歌词')
      await electron.waitForSelector('[aria-label="歌词个性化"]', 10000)

      await gpui.waitForElement('pm-lrc-row-0', 10000)
      await gpui.rightClickElement('pm-lrc-row-0')
      await gpui.waitForElement('pm-edit-lyrics', 10000)
      await gpui.clickElement('pm-edit-lyrics')
      await gpui.waitForElement('lyric-customizer-panel', 10000)
      await captureForeground144Dpi(ctx, {
        sceneId: 't4-12-lyrics-appearance-customizer',
        feature: 'F21',
        title: 'LyricsAppearanceCustomizer (1800x1200 @ 144 DPI)',
        electron,
        gpui
      })
      await electron.click('button[aria-label="关闭歌词个性化"]')
      await electron.waitFor(`!document.querySelector('[aria-label="歌词个性化"]')`, 10000)
      await gpui.clickElement('lyric-close')
      await gpui.waitUntil(() => !gpui.readUi()?.elements?.['lyric-customizer-panel'], 'GPUI Lyric customizer closed')

      // Ambient MV & Cinema MV
      await gpui.waitUntil(() => gpui.readUi()?.movie?.available === true, 'GPUI MV available', 15000)
      await rightClickElectronSelector(electron, '.playing-music')
      await electron.waitForSelector('.player-appearance-menu button', 10000)
      await clickElectronButtonByText(electron, '.player-appearance-menu', '开启背景 MV')
      await electron.waitForSelector('.playing-music--mv-ambient', 10000)

      await gpui.rightClickElement('playing-cover-column')
      await gpui.waitForElement('pm-mv-enable', 10000)
      await gpui.clickElement('pm-mv-enable')
      await gpui.waitUntil(() => gpui.readUi()?.movie?.enabled === true, 'GPUI Ambient MV enabled')
      await captureForeground144Dpi(ctx, {
        sceneId: 't4-12-playing-ambient-mv',
        feature: 'F21',
        title: 'PlayingMusic Ambient MV (1800x1200 @ 144 DPI)',
        electron,
        gpui
      })

      await rightClickElectronSelector(electron, '.playing-music')
      await electron.waitForSelector('.player-appearance-menu button', 10000)
      await clickElectronButtonByText(electron, '.player-appearance-menu', '播放纯享 MV')
      await electron.waitForSelector('.playing-music--mv-cinema', 10000)

      await gpui.rightClickElement('playing-cover-column')
      await gpui.waitForElement('pm-mv-cinema', 10000)
      await gpui.clickElement('pm-mv-cinema')
      await gpui.waitUntil(() => gpui.readUi()?.movie?.mode === 'cinema', 'GPUI Cinema MV enabled')
      await captureForeground144Dpi(ctx, {
        sceneId: 't4-12-playing-cinema-mv',
        feature: 'F21',
        title: 'PlayingMusic Cinema MV (1800x1200 @ 144 DPI)',
        electron,
        gpui
      })

      await electron.hotkey('Escape', { foreground: true })
      await electron.waitFor(`!document.querySelector('.playing-music--mv-cinema')`, 10000)
      await gpui.pressKey('escape')
      await gpui.waitUntil(() => gpui.readUi()?.movie?.mode !== 'cinema', 'GPUI Cinema MV exited')

      // Visualizer
      await electron.click('.visualizer-toggle-button')
      await electron.waitForSelector('.playback-visualizer-view .visualizer-surface', 10000)
      await gpui.clickElement('pm-vis-btn')
      await gpui.waitUntil(() => gpui.readUi()?.instrument?.active === true, 'Visualizer active')
      await captureForeground144Dpi(ctx, {
        sceneId: 't4-12-audio-visualizer',
        feature: 'F21',
        title: 'AudioVisualizerPanel (1800x1200 @ 144 DPI)',
        electron,
        gpui
      })
      await electron.click('.visualizer-toggle-button')

      // Exit PlayingMusic cleanly before opening PlayerBar drawers
      await electron.click('.playing-page-exit-button')
      await electron.waitFor(`!document.querySelector('.playing-music')`, 10000)
      await gpui.pressKey('escape')
      await gpui.waitUntil(() => !gpui.readUi()?.elements?.['playing-cover-column'], 'Exited GPUI PlayingMusic')

      // HiFiSidebar across all 5 tabs (.deck-rail .deck-rail-btn:nth-of-type(1..5) vs hifi-tab-*)
      await electron.click('.hifi-toggle-button')
      await electron.waitForSelector('.deck-rail .deck-rail-btn', 10000)
      await gpui.clickElement('pb-hifi')
      await gpui.waitForElement('hifi-tab-path', 10000)
      const hifiTabs = [
        ['path', 1],
        ['output', 2],
        ['dsp', 3],
        ['tools', 4],
        ['lyrics', 5]
      ]
      for (const [tab, idx] of hifiTabs) {
        const btnSel = `.deck-rail .deck-rail-btn:nth-of-type(${idx})`
        await electron.click(btnSel)
        await electron.waitFor(
          `(() => { const b = document.querySelector(${JSON.stringify(btnSel)}); return Boolean(b && b.classList.contains('active') && b.getAttribute('aria-pressed') === 'true'); })()`,
          10000
        )
        await gpui.waitForElement(`hifi-tab-${tab}`, 10000)
        await gpui.clickElement(`hifi-tab-${tab}`)
        await captureForeground144Dpi(ctx, {
          sceneId: `t4-12-hifi-sidebar-${tab}`,
          feature: 'F21',
          title: `HiFiSidebar ${tab} tab (1800x1200 @ 144 DPI)`,
          electron,
          gpui
        })
      }
      await electron.click('.hifi-toggle-button')
      await gpui.clickElement('pb-hifi')

      // LibraryQueueDrawer, VolumeDrawer, TaskCenter
      await electron.click('.track-menu-button')
      await electron.waitForSelector('.library-queue-drawer', 10000)
      await gpui.clickElement('pb-queue')
      await gpui.waitForElement('q-save-btn', 10000)
      await captureForeground144Dpi(ctx, {
        sceneId: 't4-12-library-queue-drawer',
        feature: 'F21',
        title: 'LibraryQueueDrawer (1800x1200 @ 144 DPI)',
        electron,
        gpui
      })
      await electron.click('.track-menu-button')
      await gpui.pressKey('escape')
      await sleep(150)

      const preVolumePng = join(workDir, 't4-12-pre-volume-drawer.gpui.png')
      gpui.captureWindow(preVolumePng, {
        width: 1800,
        height: 1200,
        logical: false,
        prepare: true,
        foreground: true,
        captureMethod: 'copyFromScreen'
      })
      ctx.assert.assertPngValid(preVolumePng, { width: 1800, height: 1200 })

      await electron.click('.volume-control-button')
      await electron.waitForSelector('.volume-drawer', 10000)
      await gpui.clickElement('pb-volume')
      await sleep(250)
      const volPair = await captureForeground144Dpi(ctx, {
        sceneId: 't4-12-volume-drawer',
        feature: 'F21',
        title: 'VolumeDrawer (1800x1200 @ 144 DPI)',
        electron,
        gpui
      })
      const volDelta = compareFiles(preVolumePng, volPair.gpuiPng, join(workDir, 't4-12-volume-delta'))
      ctx.assert.ok(volDelta.changedPixels > 0, 'Expected pb-volume click to visibly open volume-drawer popover')
      await electron.click('.volume-control-button')
      await gpui.pressKey('escape')

      await electron.click('.notification-btn')
      await electron.waitForSelector('#app-notice-history', 10000)
      await gpui.clickElement('tb-notifications')
      await gpui.waitForElement('tc-viewport', 10000)
      await gpui.waitUntil(() => Boolean(gpui.readUi()?.taskArchive), 'GPUI TaskCenter open in audit')
      await captureForeground144Dpi(ctx, {
        sceneId: 't4-12-task-center',
        feature: 'F21',
        title: 'TaskCenter Popover (1800x1200 @ 144 DPI)',
        electron,
        gpui
      })
      await electron.click('.notification-btn')
      await gpui.pressKey('escape')
      await gpui.waitUntil(
        () => !gpui.readUi()?.taskArchive && !gpui.readUi()?.elements?.['tc-viewport'],
        'GPUI TaskCenter closed',
        10000
      )

      // Track row ContextMenu parity (Electron NativeContextMenu vs GPUI ContextMenuOverlay)
      await electron.navigatePage('allSongs')
      await electron.closeMenu()
      await electron.focusForeground()
      await rightClickElectronSelector(electron, '.track-row')
      await electron.waitForSelector('.context-menu', 10000, { visible: false })

      await navigateGpuiPage(gpui, 'nav-group-local-library', 'allSongs')
      await gpui.waitForElement('sl-row-0', 10000)
      await gpui.rightClickElement('sl-row-0')
      await gpui.waitForElement('library-context-item-track-info', 10000)
      await captureForeground144Dpi(ctx, {
        sceneId: 't4-12-track-context-menu',
        feature: 'F21',
        title: 'Track ContextMenu (1800x1200 @ 144 DPI)',
        electron,
        gpui
      })
      await electron.hotkey('Escape', { foreground: true })
      await electron.waitFor(`!document.querySelector('.context-menu')`, 10000)
      await gpui.pressKey('escape')
      await gpui.waitUntil(
        () => !gpui.readUi()?.elements?.['library-context-item-track-info'],
        'GPUI library context menu closed'
      )

      // NativeContextMenu (#32768) via tray right-click + copyFromScreen
      triggerGpuiTrayRightClick(gpui)
      const menuHwnd = await gpui.waitUntil(
        () => findVisiblePopupMenuHwnd(gpui.pid),
        'Win32 #32768 NativeContextMenu opened',
        8000
      )
      const menuPng = join(workDir, 't4-12-native-menu-32768.png')
      gpui.captureOwnedSurface(menuHwnd, menuPng, { foreground: true, captureMethod: 'copyFromScreen', focus: false })
      ctx.assert.assertPngValid(menuPng)
      dismissGpuiTrayPopupMenu(gpui)
      await gpui.waitUntil(
        () => !findVisiblePopupMenuHwnd(gpui.pid),
        'Win32 #32768 NativeContextMenu closed',
        5000
      )

      // Dual-End Companion Windows (MiniPlayer all 4 forms, DesktopLyrics H/V, TrayPlayer)
      await electron.click('.mini-player-btn')
      const eMiniTarget = await electron.connectCompanionTarget('window=mini-player', 15000)
      await eMiniTarget.waitForSelector('main.mini-player-root', 10000)

      await gpui.clickElement('pb-mini')
      const gMini = await gpui.waitUntil(
        () => gpui.listWindows().find((w) => /Mini Player|迷你播放器/i.test(String(w.title || '')) && w.visible),
        'GPUI MiniPlayerWindow opened',
        10000
      )

      const miniForms = [
        { name: 'card', eLayout: 'standard', logW: 440, logH: 184 },
        { name: 'stage', eLayout: 'wide', logW: 640, logH: 260 },
        { name: 'strip', eLayout: 'compact', logW: 360, logH: 88 },
        { name: 'poster', eLayout: 'poster', logW: 300, logH: 480 }
      ]
      for (const form of miniForms) {
        // Switch Electron MiniPlayer form until data-layout === form.eLayout
        let eMatched = false
        for (let step = 0; step < 5; step += 1) {
          const cur = await eMiniTarget.eval(`document.querySelector('main.mini-player-root')?.getAttribute('data-layout')`)
          if (cur === form.eLayout) {
            eMatched = true
            break
          }
          await eMiniTarget.click('.mini-tool-button[title^="切换形态"]')
          await sleep(220)
        }
        ctx.assert.ok(eMatched, `Electron MiniPlayer failed to switch to ${form.eLayout}`)

        // Switch GPUI MiniPlayer form via Customizer layout selector or mp-form-next until logical dimensions match
        await revealMiniToolbar(gpui, gMini)
        await clickOwnedElement(gpui, gMini, 'mp-cust-open')
        await gpui.waitUntil(() => Boolean(getOwnedElementRect(gpui, 'mp-cust-done')), 'GPUI MiniPlayerCustomizer open')
        await clickOwnedElement(gpui, gMini, 'mp-editor-tab-layout')
        await clickOwnedElement(gpui, gMini, `mp-layout-${form.eLayout}`)
        await clickOwnedElement(gpui, gMini, 'mp-cust-done')
        await gpui.waitUntil(() => {
          const w = gpui.listWindows().find((x) => x.hwnd === gMini.hwnd)
          if (!w) return false
          const scale = (w.dpi || 96) / 96
          return Math.abs(Math.round(w.width / scale) - form.logW) <= 6 && Math.abs(Math.round(w.height / scale) - form.logH) <= 6
        }, `GPUI MiniPlayer resized to ${form.name} (${form.logW}x${form.logH})`, 10000)

        await compareCompanionPair(ctx, {
          workDir,
          sceneId: `t4-12-mini-${form.name}`,
          title: `Dual-End MiniPlayer ${form.name} (${form.logW}x${form.logH})`,
          electronSession: electron,
          gpuiSession: gpui,
          gHwnd: gMini.hwnd,
          matcher: 'window=mini-player',
          companionTarget: eMiniTarget,
          waitForSelector: `main.mini-player-root[data-layout="${form.eLayout}"]`
        })
      }
      eMiniTarget.close()

      // Horizontal DesktopLyrics (960x196)
      await electron.click('.desktop-lyrics-btn')
      const gDl = await gpui.waitUntil(
        () => gpui.listWindows().find((w) => /Desktop Lyrics/i.test(String(w.title || '')) && w.visible),
        'GPUI DesktopLyricsWindow horizontal visible',
        10000
      )
      await compareCompanionPair(ctx, {
        workDir,
        sceneId: 't4-12-desktop-lyrics-horizontal',
        title: 'Dual-End DesktopLyrics Horizontal (960x196)',
        electronSession: electron,
        gpuiSession: gpui,
        gHwnd: gDl.hwnd,
        matcher: 'window=desktop-lyrics'
      })

      // TrayPlayer (360x176) — open & capture GPUI FIRST (Electron TrayPlayer auto-hides on blur)
      await gpui.trayEvent('click')
      const gTray = await gpui.waitUntil(
        () => gpui.listWindows().find((w) => /Tray Player/i.test(String(w.title || '')) && w.visible),
        'GPUI TrayPlayerWindow opened',
        10000
      )
      const traySceneId = 't4-12-tray-player'
      const gTrayPng = join(workDir, `${traySceneId}.gpui.png`)
      gpui.captureOwnedSurface(gTray.hwnd, gTrayPng, { foreground: true, captureMethod: 'copyFromScreen', focus: true })
      ctx.assert.assertPngValid(gTrayPng)
      const gTrayInfo = ctx.visual.inspectPng(gTrayPng)
      await gpui.focusForeground()
      await gpui.waitUntil(
        () => !gpui.listWindows().some((w) => String(w.hwnd) === String(gTray.hwnd) && w.visible),
        'GPUI TrayPlayerWindow hidden after focus loss',
        5000
      )

      await electron.eval(`window.api.window.showTrayPlayer()`)
      const eTrayPng = join(workDir, `${traySceneId}.electron.png`)
      await electron.captureCompanionWindow('window=tray-player', eTrayPng, {
        waitForDomReady: true,
        waitForSelector: 'main.tray-player',
        setBounds: true,
        width: gTrayInfo.width,
        height: gTrayInfo.height,
        logical: false,
        dpi: gTray.dpi,
        foreground: true,
        captureMethod: 'copyFromScreen'
      })
      ctx.assert.assertPngValid(eTrayPng)
      ctx.assert.assertDimensionsMatch(eTrayPng, gTrayPng)
      const trayPair = ctx.visual.compareDualEndPair({
        sceneId: traySceneId,
        feature: 'F21',
        title: 'Dual-End TrayPlayerWindow (360x176)',
        electronPng: eTrayPng,
        gpuiPng: gTrayPng,
        diffOutDir: join(ctx.visualDir, traySceneId, 'diff'),
        manifestDir: ctx.visualDir,
        captureMethod: 'copyFromScreen',
        foreground: true
      })
      ctx.assert.equal(trayPair.dimensionsMatch, true)

      await electron.close()
      await gpui.close()

      // Vertical DesktopLyrics (176x610) — Dual-End Electron + GPUI
      const vWork = join(workDir, 'vertical-lyrics')
      const vE = join(vWork, 'electron')
      const vG = join(vWork, 'gpui')
      const vSettings = {
        ...settings,
        desktopLyricsOrientation: 'vertical',
        desktopLyrics: { version: 3, enabled: true, writingMode: 'vertical', displayMode: 'double', windowWidth: 176, windowHeight: 610 }
      }
      ctx.fixtures.writeElectronSettings(vE, vSettings, { includeHiddenPages: true })
      ctx.fixtures.writeGpuiSettings(vG, vSettings, { includeHiddenPages: true })
      const ve = await ctx.electron.launch({ userDataDir: vE, fixedDate: FIXED_DATE, foreground: true })
      const vg = await ctx.gpui.launchDesktop({
        profileDir: vG,
        visualDate: FIXED_DATE,
        visualFrameSeconds: 0,
        foreground: true
      })
      await ve.click('.desktop-lyrics-btn')
      const vgDl = await vg.waitUntil(
        () => vg.listWindows().find((w) => /Desktop Lyrics/i.test(String(w.title || '')) && w.visible),
        'Vertical GPUI DesktopLyricsWindow visible',
        10000
      )
      await compareCompanionPair(ctx, {
        workDir: vWork,
        sceneId: 't4-12-desktop-lyrics-vertical',
        title: 'Dual-End DesktopLyrics Vertical (176x610)',
        electronSession: ve,
        gpuiSession: vg,
        gHwnd: vgDl.hwnd,
        matcher: 'window=desktop-lyrics'
      })
      await ve.close()
      await vg.close()
    }
  })

  suite.test({
    id: 'T4-13',
    feature: ['F21', 'F08', 'F14', 'F15'],
    tier: 4,
    targets: ['both'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['tier4', 'visual-parity', 'foreground', '1800x1200', 'workspaces', 'settings', 'modals'],
    title: 'Foreground Visual Parity (1800x1200 @ 144 DPI) — Audio/Appearance Workspaces, All 12 Settings Sections & 28+ Modals Inventory',
    timeoutMs: 420000,
    async run(ctx) {
      // Phase A: MusicMetadataSetup (pending setup on first launch with track)
      const metaDir = ctx.allocateDir('t4-13-metadata-setup')
      const metaMusic = join(metaDir, 'music')
      ctx.fixtures.writeTaggedWavFixture(join(metaMusic, 'Consent Track.wav'), {
        title: 'Consent Track',
        artist: 'Consent Artist',
        album: 'Consent Album',
        seconds: 4
      })
      const metaE = join(metaDir, 'electron')
      const metaG = join(metaDir, 'gpui')
      const metaSettings = {
        theme: 'dark',
        homePageMode: 'local',
        language: 'zh-CN',
        libraryFolders: [metaMusic],
        softwareVolume: 0,
        musicIdentification: { setup: 'pending', newImports: false, history: false }
      }
      ctx.fixtures.writeElectronSettings(metaE, metaSettings, { includeHiddenPages: true })
      ctx.fixtures.writeGpuiSettings(metaG, metaSettings, { includeHiddenPages: true })
      const electronMeta = await ctx.electron.launch({ userDataDir: metaE, fixedDate: FIXED_DATE, foreground: true })
      const gpuiMeta = await ctx.gpui.launchDesktop({ profileDir: metaG, visualDate: FIXED_DATE, visualFrameSeconds: 0, foreground: true })
      await electronMeta.waitForSelector('.metadata-setup[open]', 15000)
      await gpuiMeta.waitUntil(() => gpuiMeta.readUi()?.dialog === '元数据来源设置', 'GPUI MusicMetadataSetup open', 15000)
      await captureForeground144Dpi(ctx, {
        sceneId: 't4-13-modal-music-metadata-setup',
        feature: 'F21',
        title: 'Modal MusicMetadataSetup (1800x1200 @ 144 DPI)',
        electron: electronMeta,
        gpui: gpuiMeta
      })
      await electronMeta.click('.metadata-setup footer button:first-child')
      await gpuiMeta.clickElement('dlg-cancel')
      await electronMeta.close()
      await gpuiMeta.close()

      // Phase B: Workspaces, All 12 Settings + Search, and Full 28+ Modals Inventory
      const workDir = ctx.allocateDir('t4-13')
      const musicDir = join(workDir, 'music')
      ctx.fixtures.writeTaggedWavFixture(join(musicDir, 'Modal Subject.wav'), {
        title: 'Modal Subject',
        artist: 'Dialog Quartet',
        album: 'Dialog Album',
        genre: 'Classical',
        seconds: 12
      })
      const eDir = join(workDir, 'electron')
      const gDir = join(workDir, 'gpui')
      const settings = {
        theme: 'dark',
        homePageMode: 'local',
        language: 'zh-CN',
        libraryFolders: [musicDir],
        softwareVolume: 0,
        musicIdentification: { setup: 'declined', newImports: false, history: false }
      }
      ctx.fixtures.writeElectronSettings(eDir, settings, { includeHiddenPages: true })
      ctx.fixtures.writeGpuiSettings(gDir, settings, { includeHiddenPages: true })

      const electron = await ctx.electron.launch({ userDataDir: eDir, fixedDate: FIXED_DATE, foreground: true })
      const gpui = await ctx.gpui.launchDesktop({
        profileDir: gDir,
        visualDate: FIXED_DATE,
        visualFrameSeconds: 0,
        foreground: true
      })
      await waitGpuiLibraryReady(gpui, 1)

      // 1) CommandPalette modal
      await electron.hotkey('Ctrl+K', { foreground: true })
      await electron.waitForSelector('.command-palette[open]', 10000)
      await gpui.hotkey('Ctrl+K', { foreground: true })
      await gpui.waitUntil(() => gpui.readUi()?.dialog === '命令面板', 'CommandPalette open')
      await captureForeground144Dpi(ctx, {
        sceneId: 't4-13-command-palette',
        feature: 'F21',
        title: 'CommandPalette Modal (1800x1200 @ 144 DPI)',
        electron,
        gpui
      })
      await electron.hotkey('Escape', { foreground: true })
      await electron.waitFor(`!document.querySelector('.command-palette[open]')`, 10000)
      await gpui.clickElement('dlg-cancel')
      await gpui.waitUntil(() => !gpui.readUi()?.dialog, 'CommandPalette closed')

      // 2) AudioWorkspace — all 5 tabs (Overview, Equalizer, DspRack, DspOutput, DspLibrary)
      await electron.openTool('dsp')
      await electron.waitForSelector('[data-testid="audio-workspace"]', 15000)
      await gpui.clickElement('tb-dsp')
      await gpui.waitUntil(() => gpui.readUi()?.tool === 'Dsp', 'GPUI DSP open')
      const dspTabs = [
        ['ov', 1, 'dsp-overview'],
        ['eq', 2, 'equalizer'],
        ['rack', 3, 'dsp-rack'],
        ['out', 4, 'dsp-output'],
        ['lib', 5, 'dsp-library']
      ]
      for (const [gTab, eIdx, label] of dspTabs) {
        await gpui.waitForElement(`dsp-workspace-tab-${gTab}`, 10000)
        await gpui.clickElement(`dsp-workspace-tab-${gTab}`)
        const tabSel = `.workspace-tabs button:nth-child(${eIdx})`
        await electron.click(tabSel)
        await electron.waitFor(`document.querySelector(${JSON.stringify(tabSel)})?.getAttribute('aria-selected') === 'true' || document.querySelector(${JSON.stringify(tabSel)})?.classList.contains('active')`, 10000)
        await captureForeground144Dpi(ctx, {
          sceneId: `t4-13-audio-${label}`,
          feature: 'F21',
          title: `AudioWorkspace ${label} (1800x1200 @ 144 DPI)`,
          electron,
          gpui
        })
      }
      await electron.closeTool('dsp')
      await gpui.clickElement('tb-dsp')

      // 3) AppearanceWorkspace — Adjust, Studio (all 7 builtin presets on BOTH Electron & GPUI), Workshop
      await electron.openTool('appearance')
      await electron.waitForSelector('[data-appearance-workspace="customize"]', 15000)
      await gpui.clickElement('tb-appearance')
      await gpui.waitUntil(() => gpui.readUi()?.tool === 'Appearance', 'GPUI Appearance open')
      await openAdjustTab(gpui)
      await captureForeground144Dpi(ctx, {
        sceneId: 't4-13-appearance-adjust',
        feature: 'F21',
        title: 'AppearanceWorkspace Adjust (1800x1200 @ 144 DPI)',
        electron,
        gpui
      })

      // Switch BOTH Electron & GPUI to Studio and cycle all 7 builtin presets
      await electron.click('details.appearance-theme-tools > summary')
      await electron.waitForSelector('button[data-setting-id="theme-studio"]', 10000)
      await electron.click('button[data-setting-id="theme-studio"]')
      await electron.waitForSelector('select[aria-label="编辑主题来源"]', 10000)

      await openStudioTab(gpui)

      for (const presetSlug of STUDIO_PRESET_SLUGS) {
        const sourceValue = `preset:builtin:${presetSlug}`
        await electron.eval(`(() => {
          const d = document.querySelector('details.appearance-theme-tools');
          if (d && !d.open) d.open = true;
          const sel = document.querySelector('select[aria-label="编辑主题来源"]');
          if (!sel) throw new Error('Missing 编辑主题来源 select');
          sel.value = ${JSON.stringify(sourceValue)};
          sel.dispatchEvent(new Event('change', { bubbles: true }));
          return sel.value;
        })()`)
        await electron.waitFor(
          `document.querySelector('select[aria-label="编辑主题来源"]')?.value === ${JSON.stringify(sourceValue)}`,
          10000
        )

        const btnId = `appearance-workspace-st-preset-builtin:${presetSlug}`
        if (!gpui.readUi()?.elements?.[btnId]) {
          await openStudioTab(gpui)
          if (
            !gpui.readUi()?.elements?.[btnId] &&
            gpui.readUi()?.elements?.['appearance-workspace-studio-dom-presets']
          ) {
            await gpui.clickElement('appearance-workspace-studio-dom-presets')
          }
        }
        await gpui.waitForElement(btnId, 10000)
        await gpui.clickElement(btnId)
        await gpui.waitUntil(
          () => String(gpui.readUi()?.appearanceWorkspace?.selectedPresetId || '').includes(presetSlug),
          `GPUI preset selected: ${presetSlug}`,
          10000
        )
        await captureForeground144Dpi(ctx, {
          sceneId: `t4-13-studio-${presetSlug}`,
          feature: 'F21',
          title: `ThemeStudio preset ${presetSlug} (1800x1200 @ 144 DPI)`,
          electron,
          gpui
        })
      }

      // Switch BOTH Electron & GPUI to Workshop
      await electron.click('button.appearance-return')
      await electron.click('details.appearance-theme-tools > summary')
      await electron.click('details.appearance-advanced-tools > summary')
      await clickElectronButtonByText(electron, 'details.appearance-advanced-tools', '项目与发布')
      await electron.waitForSelector('button.appearance-return', 10000)

      await openWorkshopTab(gpui)
      await captureForeground144Dpi(ctx, {
        sceneId: 't4-13-appearance-workshop',
        feature: 'F21',
        title: 'AppearanceWorkspace ThemeWorkshop (1800x1200 @ 144 DPI)',
        electron,
        gpui
      })
      await electron.closeTool('appearance')
      await gpui.clickElement('tb-appearance')
      await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'GPUI Appearance closed')

      // 4) All 12 Settings sections + SettingsSearch + PersonalBackup
      await gpui.clickElement('tb-settings')
      await gpui.waitUntil(() => gpui.readUi()?.tool === 'Settings', 'GPUI Settings open')
      for (const sec of ALL_12_SETTINGS_SECTIONS) {
        await electron.openSettingsSection(sec)
        await gpui.waitForElement(`settings-nav-${sec}`, 10000)
        await gpui.clickElement(`settings-nav-${sec}`)
        await gpui.waitUntil(() => gpui.readUi()?.settingsSection === sec, `GPUI settingsSection === ${sec}`)
        await captureForeground144Dpi(ctx, {
          sceneId: `t4-13-settings-${sec}`,
          feature: 'F21',
          title: `Settings (${sec}) (1800x1200 @ 144 DPI)`,
          electron,
          gpui
        })
      }

      await electron.type('#settings-search-input', 'ASIO')
      await electron.waitForSelector('#settings-search-result-0', 10000)
      await gpui.waitForElement('settings-workspace-search', 10000)
      await gpui.clickElement('settings-workspace-search')
      await gpui.typeText('ASIO')
      await gpui.waitForElement('settings-search-result-0', 10000)
      await captureForeground144Dpi(ctx, {
        sceneId: 't4-13-settings-search',
        feature: 'F21',
        title: 'SettingsSearch (1800x1200 @ 144 DPI)',
        electron,
        gpui
      })

      // OnboardingWizard from Settings -> General
      await electron.openSettingsSection('general')
      await electron.waitForSelector('#setting-onboarding button', 10000)
      await electron.click('#setting-onboarding button')
      await electron.waitForSelector('.onboarding-wizard', 10000)
      await gpui.clickElement('settings-nav-general')
      await gpui.waitForElement('reopen-onboarding', 10000)
      await gpui.clickElement('reopen-onboarding')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === '欢迎使用暮光回响', 'OnboardingWizard open')
      await captureForeground144Dpi(ctx, {
        sceneId: 't4-13-modal-onboarding-wizard',
        feature: 'F21',
        title: 'Modal OnboardingWizard (1800x1200 @ 144 DPI)',
        electron,
        gpui
      })
      await electron.click('.onboarding-wizard .onb-btn-ghost')
      await electron.waitFor(`!document.querySelector('.onboarding-wizard')`, 10000)
      await gpui.clickElement('dlg-cancel')
      await gpui.waitUntil(() => !gpui.readUi()?.dialog, 'OnboardingWizard closed')

      await electron.closeTool('settings')
      await gpui.clickElement('tb-settings')

      // Start playback so QueueSavePlaylist, QueueAddToPlaylist, ZoneHandoff have an active queue & track
      await electron.navigatePage('local-home')
      await electron.closeMenu()
      await electron.click('.hero-actions .transport-play')
      await gpui.clickElement('home-hero-play')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Playback active for Queue/Zone modals')

      // 5) Complete Dual-End Modal Inventory (Playlists, Queue, Library, Tracks, Albums, Zones, Auth, Tools)
      // Note: NcmPlaylist, LoginDisclaimer, WorkshopDelete are defined in dialogs.rs but not wired in twilight-app yet;
      // PlaylistMigration is GPUI-only; ShortcutCheatSheet is GPUI-only (`?` key, captured single-end below).
      const modalProbes = [
        {
          id: 'login-page',
          openBoth: async () => {
            await electron.click('.title-bar .login-btn')
            await electron.waitForSelector('.login-page, .account-login-page', 10000)
            await gpui.clickElement('tb-login')
            await gpui.waitUntil(() => gpui.readUi()?.page === 'login', 'GPUI LoginPage open')
          },
          closeBoth: async () => {
            await electron.hotkey('Escape', { foreground: true })
            await gpui.clickElement('tb-login')
          }
        },
        {
          id: 'task-center',
          openBoth: async () => {
            await electron.click('.notification-btn')
            await electron.waitForSelector('#app-notice-history', 10000)
            await gpui.clickElement('tb-notifications')
            await gpui.waitForElement('tc-viewport', 10000)
            await gpui.waitUntil(() => Boolean(gpui.readUi()?.taskArchive), 'GPUI TaskCenter open in audit')
          },
          closeBoth: async () => {
            await electron.click('.notification-btn')
            await gpui.pressKey('escape')
            await gpui.waitUntil(
              () => !gpui.readUi()?.taskArchive && !gpui.readUi()?.elements?.['tc-viewport'],
              'GPUI TaskCenter closed',
              10000
            )
          }
        },
        {
          id: 'import',
          openBoth: async () => {
            await electron.openMenu()
            await electron.click('.side-menu button[title="导入歌曲"]')
            await electron.waitForSelector('[role="dialog"], dialog[open]', 10000)
            await gpui.clickElement('tb-menu')
            await gpui.waitForElement('nav-tool-import', 10000)
            await gpui.clickElement('nav-tool-import')
            await gpui.waitUntil(() => gpui.readUi()?.dialog === '导入本地音乐', 'Import dialog open')
          },
          closeBoth: async () => {
            await electron.hotkey('Escape', { foreground: true })
            await electron.closeMenu()
            await gpui.clickElement('dlg-cancel')
            await gpui.waitUntil(() => !gpui.readUi()?.dialog, 'Import closed')
            if (gpui.readUi()?.menuOpen) await gpui.clickElement('tb-menu')
          }
        },
        {
          id: 'navigation-pages',
          openBoth: async () => {
            await electron.openMenu()
            await electron.click('.side-menu button[title="编辑页面"]')
            await electron.waitForSelector('#navigation-pages-title', 10000)
            await gpui.clickElement('tb-menu')
            await gpui.waitForElement('nav-tool-edit-pages', 10000)
            await gpui.clickElement('nav-tool-edit-pages')
            await gpui.waitUntil(() => gpui.readUi()?.dialog === '编辑页面', 'NavigationPages dialog open')
          },
          closeBoth: async () => {
            await electron.hotkey('Escape', { foreground: true })
            await electron.closeMenu()
            await gpui.clickElement('dlg-cancel')
            await gpui.waitUntil(() => !gpui.readUi()?.dialog, 'NavigationPages closed')
            if (gpui.readUi()?.menuOpen) await gpui.clickElement('tb-menu')
          }
        },
        {
          id: 'playlist-create',
          openBoth: async () => {
            await electron.navigatePage('playlists')
            await electron.closeMenu()
            await clickElectronButtonByText(electron, '.playlist-library .library-actions', '新建歌单')
            await electron.waitForSelector('#create-playlist-title', 10000)

            await navigateGpuiPage(gpui, 'nav-group-local-library', 'playlists')
            await gpui.waitForElement('pl-new-btn', 10000)
            await gpui.clickElement('pl-new-btn')
            await gpui.waitUntil(() => gpui.readUi()?.dialog === '创建歌单', 'GPUI PlaylistAction open')
          },
          closeBoth: async () => {
            // Create a real playlist so QueueAddToPlaylist has a target playlist
            await electron.type('.create-dialog input', 'Modal Playlist')
            await clickElectronButtonByText(electron, '.create-dialog footer', '创建')
            await electron.waitFor(`!document.querySelector('#create-playlist-title')`, 10000)
            await gpui.waitForElement('dlg-text-input', 10000)
            await gpui.clickElement('dlg-text-input')
            await gpui.typeText('Modal Playlist')
            await gpui.clickElement('dlg-confirm')
            await gpui.waitUntil(() => !gpui.readUi()?.dialog, 'GPUI PlaylistAction closed')
          }
        },
        {
          id: 'aggregate-playlist-create',
          openBoth: async () => {
            await clickElectronButtonByText(electron, '.playlist-library .library-actions', '新建聚合歌单')
            await electron.waitForSelector('[aria-label="新建聚合歌单"]', 10000)
            await gpui.waitForElement('pl-new-agg-btn', 10000)
            await gpui.clickElement('pl-new-agg-btn')
            await gpui.waitUntil(() => gpui.readUi()?.dialog === '新建聚合歌单', 'GPUI CreateAggregatePlaylist open')
          },
          closeBoth: async () => {
            await electron.hotkey('Escape', { foreground: true })
            await gpui.clickElement('dlg-cancel')
            await gpui.waitUntil(() => !gpui.readUi()?.dialog, 'CreateAggregatePlaylist closed')
          }
        },
        {
          id: 'external-playlist-import',
          openBoth: async () => {
            await clickElectronButtonByText(electron, '.playlist-library .library-actions', '导入外部歌单')
            await electron.waitForSelector('#external-import-title', 10000)
            await gpui.waitForElement('pl-import-ext-btn', 10000)
            await gpui.clickElement('pl-import-ext-btn')
            await gpui.waitUntil(() => gpui.readUi()?.dialog === '导入外部歌单', 'GPUI ExternalPlaylistImport open')
          },
          closeBoth: async () => {
            await electron.hotkey('Escape', { foreground: true })
            await gpui.clickElement('dlg-cancel')
            await gpui.waitUntil(() => !gpui.readUi()?.dialog, 'ExternalPlaylistImport closed')
          }
        },
        {
          id: 'library-inbox',
          openBoth: async () => {
            await electron.navigatePage('allSongs')
            await electron.closeMenu()
            await electron.click('.excluded-tracks-trigger.library-tools-trigger')
            await electron.waitForSelector('.library-tools-menu', 10000)
            await clickElectronButtonByText(electron, '.library-tools-menu', '音乐库整理')
            await electron.waitForSelector('#inbox-title', 10000)

            await gpui.waitForElement('library-inbox-open', 10000)
            await gpui.clickElement('library-inbox-open')
            await gpui.waitUntil(() => gpui.readUi()?.dialog === '曲库暂存箱', 'GPUI LibraryInbox open')
          },
          closeBoth: async () => {
            await electron.hotkey('Escape', { foreground: true })
            await gpui.clickElement('dlg-cancel')
            await gpui.waitUntil(() => !gpui.readUi()?.dialog, 'LibraryInbox closed')
          }
        },
        {
          id: 'library-loudness',
          openBoth: async () => {
            await electron.click('.excluded-tracks-trigger.library-tools-trigger')
            await electron.waitForSelector('.library-tools-menu', 10000)
            await clickElectronButtonByText(electron, '.library-tools-menu', '响度分析与结果')
            await electron.waitForSelector('#loudness-title', 10000)

            await navigateGpuiPage(gpui, 'nav-group-local-library', 'allSongs')
            await gpui.waitForElement('library-loudness-open', 10000)
            await gpui.clickElement('library-loudness-open')
            await gpui.waitUntil(() => gpui.readUi()?.dialog === 'ReplayGain 响度分析', 'GPUI LibraryLoudness open')
          },
          closeBoth: async () => {
            await electron.click('button[aria-label="关闭响度分析"]')
            await gpui.clickElement('dlg-cancel')
            await gpui.waitUntil(() => !gpui.readUi()?.dialog, 'LibraryLoudness closed')
          }
        },
        {
          id: 'music-versions',
          openBoth: async () => {
            await electron.click('.excluded-tracks-trigger.library-tools-trigger')
            await electron.waitForSelector('.library-tools-menu', 10000)
            await clickElectronButtonByText(electron, '.library-tools-menu', '歌曲与专辑版本')
            await electron.waitForSelector('.versions-panel', 10000)

            await gpui.waitForElement('sl-open-versions', 10000)
            await gpui.clickElement('sl-open-versions')
            await gpui.waitUntil(() => gpui.readUi()?.dialog === '歌曲与专辑版本', 'GPUI MusicVersions open')
          },
          closeBoth: async () => {
            await electron.hotkey('Escape', { foreground: true })
            await gpui.clickElement('dlg-cancel')
            await gpui.waitUntil(() => !gpui.readUi()?.dialog, 'MusicVersions closed')
          }
        },
        {
          id: 'track-info',
          openBoth: async () => {
            await electron.waitForSelector('.track-row .track-title.metadata-link', 10000)
            await electron.click('.track-row .track-title.metadata-link')
            await electron.waitForSelector('.track-info-dialog', 10000)

            await gpui.waitForElement('sl-row-0', 10000)
            await gpui.rightClickElement('sl-row-0')
            const infoItem = await gpui.waitUntil(() => {
              const els = gpui.readUi()?.elements || {}
              return Object.keys(els).find((k) => /library-context-item-.*track-info/i.test(k)) ||
                (els['library-context-item-8'] ? 'library-context-item-8' : null)
            }, 'TrackInfo context item')
            await gpui.clickElement(infoItem)
            await gpui.waitForElement('ti-title', 10000)
          },
          closeBoth: async () => {
            await electron.click('button[aria-label="关闭歌曲信息"]')
            await gpui.clickElement('dlg-cancel')
            await gpui.waitUntil(() => !gpui.readUi()?.dialog, 'TrackInfo closed')
          }
        },
        {
          id: 'album-metadata',
          openBoth: async () => {
            await electron.navigatePage('albums')
            await electron.closeMenu()
            await electron.click('.album-card, .media-card')
            await electron.waitForSelector('.album-details-trigger', 10000)
            await electron.click('.album-details-trigger')
            await electron.waitForSelector('[role="dialog"], dialog[open]', 10000)

            await navigateGpuiPage(gpui, 'nav-group-local-library', 'albums')
            await gpui.waitForElement('collection-card-0', 10000)
            await gpui.clickElement('collection-card-0')
            await gpui.waitForElement('album-rating-details', 10000)
            await gpui.clickElement('album-rating-details')
            await gpui.waitUntil(() => Boolean(gpui.readUi()?.dialog), 'GPUI AlbumMetadata dialog open')
          },
          closeBoth: async () => {
            await electron.hotkey('Escape', { foreground: true })
            await gpui.clickElement('dlg-cancel')
            await gpui.waitUntil(() => !gpui.readUi()?.dialog, 'AlbumMetadata closed')
          }
        },
        {
          id: 'listening-stats-clear',
          openBoth: async () => {
            await electron.navigatePage('analytics')
            await electron.closeMenu()
            await clickElectronButtonByText(electron, 'main', '清除数据')
            await electron.waitForSelector('[role="dialog"], dialog[open]', 10000)

            await navigateGpuiPage(gpui, 'nav-group-local-library', 'analytics')
            await gpui.waitForElement('analytics-clear', 10000)
            await gpui.clickElement('analytics-clear')
            await gpui.waitUntil(() => gpui.readUi()?.dialog === '清除听歌统计', 'GPUI ListeningStatsClear open')
          },
          closeBoth: async () => {
            await electron.hotkey('Escape', { foreground: true })
            await gpui.clickElement('dlg-cancel')
            await gpui.waitUntil(() => !gpui.readUi()?.dialog, 'ListeningStatsClear closed')
          }
        },
        {
          id: 'queue-workspace',
          openBoth: async () => {
            await electron.click('.track-menu-button')
            await electron.waitForSelector('.library-queue-drawer', 10000)
            await clickElectronButtonByText(electron, '.library-queue-drawer .playlist-tools', '会话')
            await electron.waitForSelector('dialog[open]', 10000)

            await gpui.clickElement('pb-queue')
            await gpui.waitForElement('q-sessions-btn', 10000)
            await gpui.clickElement('q-sessions-btn')
            await gpui.waitUntil(() => gpui.readUi()?.dialog === '队列与会话', 'GPUI QueueWorkspace open')
          },
          closeBoth: async () => {
            await electron.hotkey('Escape', { foreground: true })
            await gpui.clickElement('dlg-cancel')
            await gpui.waitUntil(() => !gpui.readUi()?.dialog, 'QueueWorkspace closed')
          }
        },
        {
          id: 'queue-save-playlist',
          openBoth: async () => {
            await clickElectronButtonByText(electron, '.library-queue-drawer .playlist-tools', '存为歌单')
            await electron.waitForSelector('#queue-save-title', 10000)

            await gpui.waitForElement('q-save-btn', 10000)
            await gpui.clickElement('q-save-btn')
            await gpui.waitUntil(() => gpui.readUi()?.dialog === '存为歌单', 'GPUI QueueSavePlaylist open')
          },
          closeBoth: async () => {
            await electron.hotkey('Escape', { foreground: true })
            await gpui.clickElement('dlg-cancel')
            await gpui.waitUntil(() => !gpui.readUi()?.dialog, 'QueueSavePlaylist closed')
          }
        },
        {
          id: 'queue-add-to-playlist',
          openBoth: async () => {
            await electron.click('.library-queue-drawer button[title="添加到歌单"]')
            await electron.waitForSelector('[aria-label="添加到歌单"]', 10000)

            await gpui.pressKey('escape')
            await navigateGpuiPage(gpui, 'nav-group-local-library', 'allSongs')
            await gpui.waitForElement('sl-row-0', 10000)
            await gpui.clickElement('sl-row-0')
            await gpui.waitForElement('sl-bulk-add-playlist', 10000)
            await gpui.clickElement('sl-bulk-add-playlist')
            await gpui.waitUntil(() => gpui.readUi()?.dialog === '添加到歌单', 'GPUI QueueAddToPlaylist open')
          },
          closeBoth: async () => {
            await electron.hotkey('Escape', { foreground: true })
            await electron.click('.track-menu-button')
            await gpui.clickElement('dlg-cancel')
            await gpui.waitUntil(() => !gpui.readUi()?.dialog, 'QueueAddToPlaylist closed')
          }
        },
        {
          id: 'sleep-timer',
          openBoth: async () => {
            await electron.click('.hifi-toggle-button')
            await electron.waitForSelector('.deck-rail .deck-rail-btn:nth-of-type(4)', 10000)
            await electron.click('.deck-rail .deck-rail-btn:nth-of-type(4)')
            await electron.waitForSelector('select[title="睡眠定时器"]', 10000)

            await gpui.clickElement('pb-hifi')
            await gpui.waitForElement('hifi-tab-tools', 10000)
            await gpui.clickElement('hifi-tab-tools')
            await gpui.waitForElement('hifi-sleep', 10000)
          },
          closeBoth: async () => {
            await electron.click('.hifi-toggle-button')
            await gpui.clickElement('pb-hifi')
          }
        },
        {
          id: 'zone-create',
          openBoth: async () => {
            await electron.openTool('zones')
            await electron.waitForSelector('.zones-page .zones-pill.is-ink', 10000)
            await electron.click('.zones-page .zones-pill.is-ink')
            await electron.waitForSelector('.zones-dialog[open]', 10000)

            await gpui.clickElement('tb-zones')
            await gpui.waitUntil(() => gpui.readUi()?.page === 'zones', 'GPUI Zones open')
            await gpui.waitForElement('zone-create-white', 10000)
            await gpui.clickElement('zone-create-white')
            await gpui.waitForElement('zone-dlg-cancel', 10000)
          },
          closeBoth: async () => {
            // Submit ZoneCreate to create a second zone ('书房') for Connect/Handoff/SyncGroup/Remove probes
            await electron.click('.zones-dialog .zones-dialog-suggestion')
            await electron.click('.zones-dialog .zones-dialog-button--primary')
            await electron.waitFor(`!document.querySelector('.zones-dialog[open]')`, 10000)

            await gpui.waitForElement('zone-dlg-chip-0', 10000)
            await gpui.clickElement('zone-dlg-chip-0')
            await gpui.clickElement('zone-dlg-submit')
            await gpui.waitUntil(() => !gpui.readUi()?.elements?.['zone-dlg-cancel'], 'GPUI ZoneCreate submitted')
          }
        },
        {
          id: 'zone-connect',
          openBoth: async () => {
            await electron.waitForSelector('.zones-wall .zones-card-connect, .zones-detail-actions button', 10000)
            await clickElectronButtonByText(electron, '.zones-page', '连接输出桥')
            await electron.waitForSelector('.zones-dialog[open]', 10000)

            await gpui.waitForElement('zone-card-connect-1', 10000)
            await gpui.clickElement('zone-card-connect-1')
            await gpui.waitForElement('zone-dlg-cancel', 10000)
          },
          closeBoth: async () => {
            await electron.click('.zones-dialog .zones-dialog-close')
            await gpui.clickElement('zone-dlg-cancel')
            await gpui.waitUntil(() => !gpui.readUi()?.elements?.['zone-dlg-cancel'], 'ZoneConnect closed')
          }
        },
        {
          id: 'zone-handoff',
          openBoth: async () => {
            await clickElectronButtonByText(electron, '.zones-page', '接力到')
            await electron.waitForSelector('.zones-dialog[open]', 10000)

            await gpui.waitForElement('zone-handoff-btn', 10000)
            await gpui.clickElement('zone-handoff-btn')
            await gpui.waitForElement('zone-dlg-cancel', 10000)
          },
          closeBoth: async () => {
            await electron.click('.zones-dialog .zones-dialog-close')
            await gpui.clickElement('zone-dlg-cancel')
            await gpui.waitUntil(() => !gpui.readUi()?.elements?.['zone-dlg-cancel'], 'ZoneHandoff closed')
          }
        },
        {
          id: 'sync-group-composer',
          openBoth: async () => {
            await clickElectronButtonByText(electron, '.zones-header-actions', '建立同步组')
            await electron.waitForSelector('.zones-dialog[open]', 10000)

            await gpui.waitForElement('zone-compose', 10000)
            await gpui.clickElement('zone-compose')
            await gpui.waitForElement('zone-dlg-cancel', 10000)
          },
          closeBoth: async () => {
            await electron.eval(`(() => {
              const boxes = Array.from(document.querySelectorAll('.zones-dialog-member input[type="checkbox"]'));
              for (const box of boxes) {
                if (!box.checked && !box.disabled) box.click();
              }
            })()`)
            await electron.waitFor(
              `(() => { const btn = document.querySelector('.zones-dialog .zones-dialog-button--primary'); return Boolean(btn && !btn.disabled); })()`,
              10000
            )
            await electron.click('.zones-dialog .zones-dialog-button--primary')
            await electron.waitFor(`!document.querySelector('.zones-dialog[open]')`, 10000)

            const compEls = gpui.readUi()?.elements || {}
            for (const [memberId, delayId] of [
              ['zone-dlg-comp-member-0', 'zone-dlg-comp-delay-0'],
              ['zone-dlg-comp-member-1', 'zone-dlg-comp-delay-1']
            ]) {
              await gpui.waitForElement(memberId, 10000)
              const picked = Boolean(compEls[delayId])
              if (!picked) {
                await gpui.clickElement(memberId)
                await gpui.waitForElement(delayId, 10000)
              }
            }
            await gpui.clickElement('zone-dlg-submit')
            await gpui.waitUntil(() => !gpui.readUi()?.elements?.['zone-dlg-cancel'], 'SyncGroup created')
          }
        },
        {
          id: 'sync-group-dissolve',
          openBoth: async () => {
            await clickElectronButtonByText(electron, '.zones-detail-actions', '解除编组')
            await electron.waitForSelector('.zones-dialog[open]', 10000)

            await gpui.waitForElement('zone-dissolve-open-btn', 10000)
            await gpui.clickElement('zone-dissolve-open-btn')
            await gpui.waitForElement('zone-dlg-cancel', 10000)
          },
          closeBoth: async () => {
            await electron.click('.zones-dialog .zones-dialog-button--primary, .zones-dialog .zones-dialog-button--danger')
            await electron.waitFor(`!document.querySelector('.zones-dialog[open]')`, 10000)
            await gpui.clickElement('zone-dlg-submit')
            await gpui.waitUntil(() => !gpui.readUi()?.elements?.['zone-dlg-cancel'], 'SyncGroup dissolved')
          }
        },
        {
          id: 'zone-remove',
          openBoth: async () => {
            await electron.waitForSelector('.zone-window:not([data-zone-id="local"]) .zone-window-name', 10000)
            await electron.click('.zone-window:not([data-zone-id="local"]) .zone-window-name')
            await electron.waitFor(
              `Array.from(document.querySelectorAll('.zones-detail-actions button')).some((b) => (b.textContent || '').includes('移除声区'))`,
              10000
            )
            await clickElectronButtonByText(electron, '.zones-detail-actions', '移除声区')
            await electron.waitForSelector('.zones-dialog[open]', 10000)

            await gpui.waitForElement('zone-card-1', 10000)
            await gpui.clickElement('zone-card-1')
            await gpui.waitForElement('zone-remove-open-btn', 10000)
            await gpui.clickElement('zone-remove-open-btn')
            await gpui.waitForElement('zone-dlg-cancel', 10000)
          },
          closeBoth: async () => {
            await electron.click('.zones-dialog .zones-dialog-close')
            await gpui.clickElement('zone-dlg-cancel')
            await gpui.waitUntil(() => !gpui.readUi()?.elements?.['zone-dlg-cancel'], 'ZoneRemove closed')
            await electron.closeTool('zones')
            await gpui.clickElement('tb-zones')
          }
        }
      ]

      for (const probe of modalProbes) {
        await probe.openBoth()
        await captureForeground144Dpi(ctx, {
          sceneId: `t4-13-modal-${probe.id}`,
          feature: 'F21',
          title: `Modal ${probe.id} (1800x1200 @ 144 DPI)`,
          electron,
          gpui
        })
        await probe.closeBoth()
      }

      // GPUI-only ShortcutCheatSheet (`?` key; Electron displays shortcuts inline in Settings -> Hotkeys)
      await gpui.hotkey('Shift+Slash', { foreground: true, usePowerShell: true })
      await gpui.waitUntil(() => gpui.readUi()?.dialog === '快捷键一览', 'GPUI ShortcutCheatSheet open', 10000)
      const shortcutPng = join(workDir, 't4-13-gpui-shortcut-cheatsheet.png')
      gpui.captureWindow(shortcutPng, { foreground: true, captureMethod: 'copyFromScreen' })
      ctx.assert.assertPngValid(shortcutPng)
      await gpui.clickElement('dlg-cancel')
    }
  })

  suite.test({
    id: 'T4-14',
    feature: ['F21', 'F12', 'F13', 'F17', 'F19'],
    tier: 4,
    targets: ['both'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['tier4', 'visual-parity', 'foreground', 'streaming', 'network', 'zones', 'plugins', 'tour', 'narrow'],
    title: 'Foreground Visual Parity (1800x1200 @ 144 DPI & 760x692 Narrow) — Streaming, Network, Zones, Plugins, 51 In-Scope Tour Routes & M1-M3 States (Dark/PureWhite)',
    timeoutMs: 420000,
    async run(ctx) {
      const radioSrv = await createRadioIcyServer(ctx, { seconds: 25, finiteSeconds: 25 })
      for (const theme of ['dark', 'pureWhite']) {
        const workDir = ctx.allocateDir(`t4-14-${theme}`)
        const eDir = join(workDir, 'electron')
        const gDir = join(workDir, 'gpui')
        const settings = { theme, developerMode: true, homePageMode: 'local', language: 'zh-CN', softwareVolume: 0 }
        ctx.fixtures.writeElectronSettings(eDir, settings, { includeHiddenPages: true })
        ctx.fixtures.writeGpuiSettings(gDir, settings, { includeHiddenPages: true })

        stageOfflinePlugins(ctx, eDir)
        stageOfflinePlugins(ctx, gDir)

        const electron = await ctx.electron.launch({ userDataDir: eDir, fixedDate: FIXED_DATE, foreground: true, env: radioSrv.env })
        const gpui = await ctx.gpui.launchDesktop({
          profileDir: gDir,
          visualDate: FIXED_DATE,
          visualFrameSeconds: 0,
          foreground: true,
          env: radioSrv.env
        })

        for (const pageId of ['streaming-home', 'discover', 'library', 'cloud', 'search', 'radio', 'network']) {
          const groupId = TOP_LEVEL_PAGES.has(pageId) ? null : 'nav-group-streaming'
          await electron.navigatePage(pageId)
          await electron.closeMenu()
          await navigateGpuiPage(gpui, groupId, pageId)
          await captureForeground144Dpi(ctx, {
            sceneId: `t4-14-${theme}-${pageId}`,
            feature: 'F21',
            title: `${theme} ${pageId} (1800x1200 @ 144 DPI)`,
            electron,
            gpui
          })
        }

        // SidebarWidgets in open SideMenu
        await electron.openMenu()
        await electron.waitForSelector('.side-menu .menu-widgets', 10000)
        if (!gpui.readUi()?.menuOpen) await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'GPUI SideMenu opened')
        await captureForeground144Dpi(ctx, {
          sceneId: `t4-14-${theme}-sidebar-widgets`,
          feature: 'F21',
          title: `${theme} SidebarWidgets (1800x1200 @ 144 DPI)`,
          electron,
          gpui
        })
        await electron.closeMenu()
        if (gpui.readUi()?.menuOpen) await gpui.clickElement('tb-menu')

        // TitleBar Plugin Flyout (.title-bar .plugin-titlebar-btn vs tb-plug-<pid>-<bid>)
        await electron.waitForSelector('.title-bar .plugin-titlebar-btn', 15000)
        await electron.click('.title-bar .plugin-titlebar-btn')
        await electron.waitForSelector('.experience-flyout-panel, .experience-flyout', 10000)

        const gPlugBtn = await gpui.waitUntil(() => {
          const els = gpui.readUi()?.elements || {}
          return Object.keys(els).find((k) => k.startsWith('tb-plug-com.e2e.panel-flyout-')) || null
        }, 'GPUI TitleBar plugin button rendered', 15000)
        const preFlyoutPng = join(workDir, `t4-14-${theme}-pre-flyout.gpui.png`)
        gpui.captureWindow(preFlyoutPng, {
          width: 1800,
          height: 1200,
          logical: false,
          prepare: true,
          foreground: true,
          captureMethod: 'copyFromScreen'
        })
        ctx.assert.assertPngValid(preFlyoutPng, { width: 1800, height: 1200 })
        await gpui.clickElement(gPlugBtn)
        await gpui.waitForElement('exp-flyout-refresh', 10000)
        const flyoutPair = await captureForeground144Dpi(ctx, {
          sceneId: `t4-14-${theme}-titlebar-plugin-flyout`,
          feature: 'F21',
          title: `${theme} TitleBar Plugin Flyout (1800x1200 @ 144 DPI)`,
          electron,
          gpui
        })
        const openFlyoutDelta = compareFiles(
          preFlyoutPng,
          flyoutPair.gpuiPng,
          join(workDir, `t4-14-${theme}-flyout-open-delta`)
        )
        ctx.assert.ok(
          openFlyoutDelta.changedPixels > 0,
          'Expected TitleBar plugin button click to visibly open ExperienceFlyout'
        )
        await electron.click('.title-bar .plugin-titlebar-btn')
        await gpui.focusForeground()
        await gpui.pressKey('escape')
        await gpui.waitUntil(
          () => !gpui.readUi()?.elements?.['exp-flyout-refresh'],
          'GPUI ExperienceFlyout closed',
          10000
        )
        const postFlyoutPng = join(workDir, `t4-14-${theme}-post-flyout.gpui.png`)
        gpui.captureWindow(postFlyoutPng, {
          width: 1800,
          height: 1200,
          logical: false,
          prepare: true,
          foreground: true,
          captureMethod: 'copyFromScreen'
        })
        ctx.assert.assertPngValid(postFlyoutPng, { width: 1800, height: 1200 })
        const closeFlyoutDelta = compareFiles(
          flyoutPair.gpuiPng,
          postFlyoutPng,
          join(workDir, `t4-14-${theme}-flyout-close-delta`)
        )
        ctx.assert.ok(
          closeFlyoutDelta.changedPixels > 0,
          'Expected Escape key to visibly close ExperienceFlyout'
        )

        // ZonesPage & PluginPage & Declarative Experience Overlay
        await electron.openTool('zones')
        await electron.waitForSelector('.zones-page', 10000)
        await gpui.clickElement('tb-zones')
        await gpui.waitUntil(() => gpui.readUi()?.tool === 'Zones' || gpui.readUi()?.page === 'zones', 'Zones open')
        await captureForeground144Dpi(ctx, {
          sceneId: `t4-14-${theme}-zones`,
          feature: 'F21',
          title: `${theme} ZonesPage (1800x1200 @ 144 DPI)`,
          electron,
          gpui
        })
        await electron.closeTool('zones')
        await gpui.clickElement('tb-zones')

        await electron.openTool('plugins')
        await electron.waitForSelector('.plugin-page .plugin-card', 15000)
        await gpui.clickElement('tb-plugins')
        await gpui.waitUntil(() => gpui.readUi()?.tool === 'Plugins' || gpui.readUi()?.page === 'plugins', 'Plugins open')
        await captureForeground144Dpi(ctx, {
          sceneId: `t4-14-${theme}-plugins`,
          feature: 'F21',
          title: `${theme} PluginPage (1800x1200 @ 144 DPI)`,
          electron,
          gpui
        })
        await gpui.waitForElement('plug-exp-com.e2e.declarative-experience', 10000)
        await gpui.clickElement('plug-exp-com.e2e.declarative-experience')
        await gpui.waitForElement('plug-experience-overlay', 10000)
        const declOverlayPng = join(workDir, `t4-14-${theme}-declarative-overlay.gpui.png`)
        gpui.captureWindow(declOverlayPng, { foreground: true, captureMethod: 'copyFromScreen' })
        ctx.assert.assertPngValid(declOverlayPng)
        await gpui.clickElement('plug-exp-close')
        await electron.closeTool('plugins')
        await gpui.clickElement('tb-plugins')

        // M1-M3 States: Workshop live/empty/loading, Live Radio LIVE bar, en-US localization parity
        await gpui.clickElement('tb-appearance')
        await gpui.waitUntil(() => gpui.readUi()?.tool === 'Appearance', 'GPUI Appearance open')
        await openWorkshopTab(gpui)
        await gpui.waitForElement('appearance-workspace-ws-live-prev', 10000)
        await gpui.clickElement('appearance-workspace-ws-live-prev')
        for (const condId of ['appearance-workspace-ws-cond-空状态', 'appearance-workspace-ws-cond-加载']) {
          if (gpui.readUi()?.elements?.[condId]) {
            await gpui.clickElement(condId)
          }
        }
        const workshopStatePng = join(workDir, `t4-14-${theme}-workshop-states.gpui.png`)
        gpui.captureWindow(workshopStatePng, { foreground: true, captureMethod: 'copyFromScreen' })
        ctx.assert.assertPngValid(workshopStatePng)
        await gpui.clickElement('appearance-workspace-ws-live-prev')
        await gpui.clickElement('tb-appearance')
        await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'GPUI Appearance closed')

        if (theme === 'dark') {
          await navigateGpuiPage(gpui, 'nav-group-streaming', 'radio')
          await gpui.waitForElement('rp-allow-http', 10000)
          await gpui.clickElement('rp-allow-http')
          await gpui.clickElement('rp-name-in')
          await gpui.typeText('T4 Live Parity FM')
          await gpui.clickElement('rp-url-in')
          await gpui.typeText(`${radioSrv.baseUrl}/finite.wav`)
          await gpui.clickElement('rp-add-station')
          await gpui.waitForElement('rp-play-st-0', 15000)
          await gpui.clickElement('rp-play-st-0')
          await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Radio LIVE playback active')
          const radioLivePng = join(workDir, 't4-14-dark-radio-live-bar.gpui.png')
          gpui.captureWindow(radioLivePng, { foreground: true, captureMethod: 'copyFromScreen' })
          ctx.assert.assertPngValid(radioLivePng)

          // en-US localization parity
          await electron.openSettingsSection('general')
          await electron.eval(`window.api?.settings?.update?.({ language: 'en-US' })`)
          await gpui.clickElement('tb-settings')
          await gpui.waitForElement('settings-nav-general', 10000)
          await gpui.clickElement('settings-nav-general')
          await gpui.waitForElement('settings-language-trigger', 10000)
          await gpui.clickElement('settings-language-trigger')
          await gpui.waitForElement('settings-language-opt-2', 10000)
          await gpui.clickElement('settings-language-opt-2')
          await gpui.waitUntil(
            () => gpui.readUi()?.language === 'en-US' && gpui.readUi()?.languageUi?.title === 'Language',
            'GPUI switched to en-US'
          )
          await captureForeground144Dpi(ctx, {
            sceneId: 't4-14-dark-en-us-settings',
            feature: 'F21',
            title: 'dark en-US Settings (1800x1200 @ 144 DPI)',
            electron,
            gpui
          })
          await electron.closeTool('settings')
          await gpui.clickElement('tb-settings')
        }

        // Narrow 760x692 responsive check (Shell + Settings) on dark theme
        if (theme === 'dark') {
          await electron.navigatePage('local-home')
          await electron.closeMenu()
          await navigateGpuiPage(gpui, null, 'local-home')
          const narrowShell = await ctx.visual.captureDualEndPair({
            sceneId: 't4-14-narrow-760x692-shell',
            feature: 'F21',
            title: 'Narrow 760x692 Shell Responsive Parity',
            electronSession: electron,
            gpuiSession: gpui,
            preset: ctx.visual.NARROW_760X692_PRESET,
            foreground: true,
            captureMethod: 'copyFromScreen'
          })
          ctx.assert.assertPngValid(narrowShell.electronPng)
          ctx.assert.assertPngValid(narrowShell.gpuiPng)
          ctx.assert.assertDimensionsMatch(narrowShell.electronPng, narrowShell.gpuiPng)

          await electron.openSettingsSection('general')
          await gpui.clickElement('tb-settings')
          await gpui.waitForElement('settings-nav-general', 10000)
          await gpui.clickElement('settings-nav-general')
          const narrowSettings = await ctx.visual.captureDualEndPair({
            sceneId: 't4-14-narrow-760x692-settings',
            feature: 'F21',
            title: 'Narrow 760x692 Settings Responsive Parity',
            electronSession: electron,
            gpuiSession: gpui,
            preset: ctx.visual.NARROW_760X692_PRESET,
            foreground: true,
            captureMethod: 'copyFromScreen'
          })
          ctx.assert.assertPngValid(narrowSettings.electronPng)
          ctx.assert.assertPngValid(narrowSettings.gpuiPng)
          ctx.assert.assertDimensionsMatch(narrowSettings.electronPng, narrowSettings.gpuiPng)
        }

        await electron.close()
        await gpui.close()
      }

      // Verify all 51 in-scope screenshot-tour scenes (00_empty_home .. 51_settings_lyrics excluding 32)
      ctx.assert.equal(IN_SCOPE_TOUR_SCENES.length, 51, 'Expected exactly 51 in-scope tour scenes')
      const tourWork = ctx.allocateDir('t4-14-tour-51')
      const tourDir = join(tourWork, 'tour')
      const tourProfile = join(tourWork, 'profile')
      ctx.fixtures.writeGpuiSettings(tourProfile, { theme: 'dark', language: 'zh-CN', softwareVolume: 0 }, { includeHiddenPages: true })
      const bins = ctx.gpui.resolveGpuiBinaries()
      for (const flag of ['--screenshot-tour', '--screenshot-tour-extra']) {
        const res = spawnSync(bins.gpuiExe, [flag, tourDir], {
          cwd: bins.repoRoot,
          env: {
            ...process.env,
            PATH: `${bins.binDir};${process.env.PATH || ''}`,
            TWILIGHT_GPUI_PROFILE: tourProfile,
            TWILIGHT_GPUI_VISUAL_DATE: FIXED_DATE,
            TWILIGHT_GPUI_VISUAL_FRAME_SECONDS: '0'
          },
          encoding: 'utf8',
          windowsHide: false,
          timeout: 180000
        })
        ctx.assert.equal(
          res.status,
          0,
          `GPUI screenshot tour (${flag}) failed: ${res.stderr || res.stdout}`
        )
      }
      for (const sceneFile of IN_SCOPE_TOUR_SCENES) {
        const pngPath = join(tourDir, sceneFile)
        ctx.assert.ok(existsSync(pngPath), `Missing in-scope tour scene PNG: ${pngPath}`)
        ctx.assert.assertPngValid(pngPath)
      }
    }
  })
}
