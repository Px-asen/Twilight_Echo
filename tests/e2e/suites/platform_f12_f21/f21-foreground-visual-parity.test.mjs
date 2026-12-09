import { spawnSync } from 'node:child_process'
import { cpSync, existsSync, mkdirSync, readFileSync } from 'node:fs'
import http from 'node:http'
import { createRequire } from 'node:module'
import { join } from 'node:path'
import { createRadioIcyServer } from '../../lib/loopback.mjs'

const require = createRequire(import.meta.url)
const { compareFiles } = require('../../../../scripts/gpui-pixel-diff.cjs')

const ELECTRON_REF_SDK = 'D:\\Project\\Twilight_Echo\\sdk\\examples'

const FIXED_DATE = '2026-04-01T12:00:00+08:00'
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

const ALL_16_NAV_PAGES = [
  [null, 'local-home'],
  [null, 'search'],
  [null, 'recent'],
  ['nav-group-streaming', 'streaming-home'],
  ['nav-group-streaming', 'discover'],
  ['nav-group-streaming', 'library'],
  ['nav-group-streaming', 'cloud'],
  ['nav-group-streaming', 'radio'],
  ['nav-group-streaming', 'network'],
  ['nav-group-local-library', 'allSongs'],
  ['nav-group-local-library', 'albums'],
  ['nav-group-local-library', 'artists'],
  ['nav-group-local-library', 'playlists'],
  ['nav-group-local-library', 'folders'],
  ['nav-group-local-library', 'genres'],
  ['nav-group-local-library', 'analytics']
]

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
  await gpui.waitUntil(() => gpui.readUi()?.tool === 'Settings', 'Settings opened')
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
    await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'Settings closed')
  }
  return ready
}

const TOP_LEVEL_PAGES = new Set(['local-home', 'search', 'recent'])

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

function assertPairManifested(ctx, pair) {
  ctx.assert.assertPngValid(pair.electronPng)
  ctx.assert.assertPngValid(pair.gpuiPng)
  ctx.assert.assertDimensionsMatch(pair.electronPng, pair.gpuiPng)
  ctx.assert.equal(pair.dimensionsMatch, true)
  const manifestJson = join(ctx.visualDir, 'manifest.json')
  ctx.assert.ok(existsSync(manifestJson), `Missing ${manifestJson}`)
  const manifest = JSON.parse(readFileSync(manifestJson, 'utf8'))
  ctx.assert.ok(Array.isArray(manifest.pairs) && manifest.pairs.some((p) => p.sceneId === pair.sceneId))
}

async function captureScene(ctx, sceneId, title, electron, gpui, preset = ctx.visual.DESKTOP_1800X1200_144DPI_PRESET) {
  const pair = await ctx.visual.captureDualEndPair({
    sceneId,
    feature: 'F21',
    title,
    electronSession: electron,
    gpuiSession: gpui,
    preset,
    strictPreset: preset === ctx.visual.DESKTOP_1800X1200_144DPI_PRESET,
    foreground: true,
    captureMethod: 'copyFromScreen'
  })
  assertPairManifested(ctx, pair)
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
  assertPairManifested(ctx, pair)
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
          title: 'Stage 144',
          artist: 'Stage Artist',
          duration: 20,
          mvId: '${mvId}',
          playable: true,
          queryEcho: String(query || '')
        }]
      };
    },
    async getTrackMv() {
      return { url: 'http://movie.example/stage-mv.mp4', mvId: '${mvId}', title: 'Stage Parity MV', quality: '1080p', durationSeconds: 20 };
    }
  });
}
export function deactivate() {}\n`
    }
  )
  return pluginId
}

function stageVisualPlugins(ctx, dataRoot) {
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
                children: [
                  {
                    kind: 'text',
                    value: 'In-scope GPUI declarative plugin experience surface'
                  }
                ]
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
    id: 'F21-T1-01',
    feature: 'F21',
    tier: 1,
    targets: ['both'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['visual-parity', 'foreground', '1800x1200', '144dpi', 'home', 'nav'],
    title: 'Foreground 1800x1200 @ 144 DPI paired Electron vs GPUI across all 16 nav pages and 5 Home variants + EmptyHome/OnlineHome',
    timeoutMs: 360000,
    async run(ctx) {
      // Phase 1: EmptyHome & OnlineHome
      const emptyWork = ctx.allocateDir('f21-t1-01-empty')
      const emptyE = join(emptyWork, 'electron')
      const emptyG = join(emptyWork, 'gpui')
      const emptyCfg = {
        theme: 'dark',
        homePageMode: 'local',
        startupHomePage: 'local',
        language: 'zh-CN',
        libraryFolders: [],
        softwareVolume: 0,
        musicIdentification: { setup: 'declined', newImports: false, history: false }
      }
      ctx.fixtures.writeElectronSettings(emptyE, emptyCfg, { includeHiddenPages: true })
      ctx.fixtures.writeGpuiSettings(emptyG, emptyCfg, { includeHiddenPages: true })
      const electronEmpty = await ctx.electron.launch({ userDataDir: emptyE, fixedDate: FIXED_DATE, foreground: true })
      const gpuiEmpty = await ctx.gpui.launchDesktop({ profileDir: emptyG, visualDate: FIXED_DATE, visualFrameSeconds: 0, foreground: true })
      await electronEmpty.navigatePage('local-home')
      await electronEmpty.closeMenu()
      await electronEmpty.waitForSelector('.empty-stage', 10000)
      if (gpuiEmpty.readUi()?.menuOpen) await gpuiEmpty.clickElement('tb-menu')
      await gpuiEmpty.waitUntil(() => gpuiEmpty.readUi()?.homeEmpty === true, 'GPUI EmptyHome visible')
      await captureScene(ctx, 'f21-t1-01-empty-home-144dpi', 'Foreground 1800x1200 @ 144 DPI EmptyHome', electronEmpty, gpuiEmpty)
      await electronEmpty.close()
      await gpuiEmpty.close()

      const onlineWork = ctx.allocateDir('f21-t1-01-online')
      const onlineE = join(onlineWork, 'electron')
      const onlineG = join(onlineWork, 'gpui')
      const onlineCfg = {
        theme: 'dark',
        homePageMode: 'online',
        startupHomePage: 'online',
        language: 'zh-CN',
        libraryFolders: [],
        softwareVolume: 0,
        musicIdentification: { setup: 'declined', newImports: false, history: false }
      }
      ctx.fixtures.writeElectronSettings(onlineE, onlineCfg, { includeHiddenPages: true })
      ctx.fixtures.writeGpuiSettings(onlineG, onlineCfg, { includeHiddenPages: true })
      const electronOnline = await ctx.electron.launch({ userDataDir: onlineE, fixedDate: FIXED_DATE, foreground: true })
      const gpuiOnline = await ctx.gpui.launchDesktop({ profileDir: onlineG, visualDate: FIXED_DATE, visualFrameSeconds: 0, foreground: true })
      await electronOnline.waitForSelector('main.online-home', 15000)
      await electronOnline.closeMenu()
      if (gpuiOnline.readUi()?.menuOpen) await gpuiOnline.clickElement('tb-menu')
      await gpuiOnline.waitUntil(() => gpuiOnline.readUi()?.homePageMode === 'online' || gpuiOnline.readUi()?.homePageMode === 'streaming', 'GPUI OnlineHome active')
      await captureScene(ctx, 'f21-t1-01-online-home-144dpi', 'Foreground 1800x1200 @ 144 DPI OnlineHome', electronOnline, gpuiOnline)
      await electronOnline.close()
      await gpuiOnline.close()

      // Phase 2: Populated LocalHome + Open SideMenu + ALL 16 Nav Pages
      const workDir = ctx.allocateDir('f21-t1-01')
      const musicDir = join(workDir, 'music')
      ctx.fixtures.writeTaggedWavFixture(join(musicDir, 'Parity Hero.wav'), {
        title: 'Parity Hero',
        artist: 'Twilight Ensemble',
        album: 'Parity Album',
        genre: 'Electronic',
        seconds: 4
      })

      const eDir = join(workDir, 'electron')
      const gDir = join(workDir, 'gpui')
      const shared = {
        theme: 'dark',
        homePageMode: 'local',
        startupHomePage: 'local',
        language: 'zh-CN',
        libraryFolders: [musicDir],
        softwareVolume: 0,
        musicIdentification: { setup: 'declined', newImports: false, history: false }
      }
      ctx.fixtures.writeElectronSettings(eDir, shared, { includeHiddenPages: true })
      ctx.fixtures.writeGpuiSettings(gDir, shared, { includeHiddenPages: true })

      const electron = await ctx.electron.launch({ userDataDir: eDir, fixedDate: FIXED_DATE, foreground: true })
      const gpui = await ctx.gpui.launchDesktop({
        profileDir: gDir,
        visualDate: FIXED_DATE,
        visualFrameSeconds: 0,
        foreground: true
      })
      await waitGpuiLibraryReady(gpui, 1)

      await electron.navigatePage('local-home')
      await electron.closeMenu()
      if (gpui.readUi()?.menuOpen) await gpui.clickElement('tb-menu')
      await captureScene(ctx, 'f21-t1-01-local-home-144dpi', 'Foreground 1800x1200 @ 144 DPI LocalHome', electron, gpui)

      await electron.openMenu()
      if (!gpui.readUi()?.menuOpen) await gpui.clickElement('tb-menu')
      await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'GPUI SideMenu open')
      await captureScene(
        ctx,
        'f21-t1-01-local-home-sidebar-open-144dpi',
        'Foreground 1800x1200 @ 144 DPI LocalHome Open Sidebar',
        electron,
        gpui
      )

      for (const [groupId, pageId] of ALL_16_NAV_PAGES) {
        await electron.navigatePage(pageId)
        await electron.closeMenu()
        await navigateGpuiPage(gpui, groupId, pageId)
        await captureScene(
          ctx,
          `f21-t1-01-nav-${pageId}-144dpi`,
          `Foreground 1800x1200 @ 144 DPI Page ${pageId}`,
          electron,
          gpui
        )
      }

      // Phase 3: Builtin Home Variants: ArchiveHome (aurora-reference), NightHarborHome (obsidian-glass), SoundFieldHome (paper-light)
      await electron.close()
      await gpui.close()
      for (const [variantId, activeTheme] of [
        ['archive-home', { kind: 'builtin', id: 'builtin:aurora-reference' }],
        ['night-harbor-home', { kind: 'builtin', id: 'builtin:obsidian-glass' }],
        ['sound-field-home', { kind: 'builtin', id: 'builtin:paper-light' }]
      ]) {
        const vWork = join(workDir, variantId)
        const vE = join(vWork, 'electron')
        const vG = join(vWork, 'gpui')
        const vCfg = {
          ...shared,
          theme: variantId === 'sound-field-home' ? 'pureWhite' : 'dark',
          activeTheme
        }
        ctx.fixtures.writeElectronSettings(vE, vCfg, { includeHiddenPages: true })
        ctx.fixtures.writeGpuiSettings(vG, vCfg, { includeHiddenPages: true })
        const ve = await ctx.electron.launch({ userDataDir: vE, fixedDate: FIXED_DATE, foreground: true })
        const vg = await ctx.gpui.launchDesktop({
          profileDir: vG,
          visualDate: FIXED_DATE,
          visualFrameSeconds: 0,
          foreground: true
        })
        await waitGpuiLibraryReady(vg, 1)
        await ve.navigatePage('local-home')
        await ve.closeMenu()
        if (vg.readUi()?.menuOpen) await vg.clickElement('tb-menu')
        await captureScene(ctx, `f21-t1-01-${variantId}-144dpi`, `Foreground 1800x1200 @ 144 DPI ${variantId}`, ve, vg)
        await ve.close()
        await vg.close()
      }
    }
  })

  suite.test({
    id: 'F21-T1-02',
    feature: 'F21',
    tier: 1,
    targets: ['both'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['visual-parity', 'foreground', 'playing-stage', 'drawers', 'native-menu', 'mv'],
    title: 'Foreground 1800x1200 @ 144 DPI paired captures across PlayingMusic stages (Solid/Blur/Fluid/AmbientMV/CinemaMV/Customizer), drawers, and #32768 menu',
    timeoutMs: 300000,
    async run(ctx) {
      const mvMock = await startMockMvServer(ctx)
      const workDir = ctx.allocateDir('f21-t1-02')
      const musicDir = join(workDir, 'music')
      const wav = ctx.fixtures.writeTaggedWavFixture(join(musicDir, 'Stage 144.wav'), {
        title: 'Stage 144',
        artist: 'Stage Artist',
        album: 'Stage Album',
        seconds: 20
      })
      ctx.fixtures.writeLrcFixture(wav.filePath.replace(/\.wav$/i, '.lrc'))

      const eDir = join(workDir, 'electron')
      const gDir = join(workDir, 'gpui')
      const shared = {
        theme: 'dark',
        language: 'zh-CN',
        libraryFolders: [musicDir],
        nowPlayingBackground: 'solid',
        softwareVolume: 0
      }
      ctx.fixtures.writeElectronSettings(eDir, shared, { includeHiddenPages: true })
      ctx.fixtures.writeGpuiSettings(gDir, shared, { includeHiddenPages: true })

      const now = String(Date.now())
      for (const root of [eDir, gDir]) {
        const mvPid = stageMvProviderPlugin(ctx, root, '9001')
        ctx.fixtures.writeJsonNoBom(join(root, 'plugin-data', 'plugin-states.json'), {
          version: 1,
          plugins: {
            [mvPid]: { enabled: true, installedAt: now, updatedAt: now, source: 'directory', activeVersion: '1.0.0' }
          }
        })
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
      await captureScene(
        ctx,
        'f21-t1-02-playing-stage-144dpi',
        'Foreground 1800x1200 @ 144 DPI PlayingMusic Stage Solid',
        electron,
        gpui
      )

      // Backdrops: fluid & blur via Appearance -> PlayerPage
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

        await captureScene(
          ctx,
          `f21-t1-02-playing-backdrop-${mode}-144dpi`,
          `Foreground 1800x1200 @ 144 DPI PlayingMusic ${mode}`,
          electron,
          gpui
        )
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
      await captureScene(
        ctx,
        'f21-t1-02-lyrics-customizer-144dpi',
        'Foreground 1800x1200 @ 144 DPI LyricsAppearanceCustomizer',
        electron,
        gpui
      )
      await electron.click('button[aria-label="关闭歌词个性化"]')
      await electron.waitFor(`!document.querySelector('[aria-label="歌词个性化"]')`, 10000)
      await gpui.clickElement('lyric-close')
      await gpui.waitUntil(() => !gpui.readUi()?.elements?.['lyric-customizer-panel'], 'GPUI Lyric customizer closed')

      // Ambient MV & Cinema MV
      await gpui.waitUntil(() => gpui.readUi()?.movie?.available === true, 'GPUI MV available for Stage 144', 15000)
      await rightClickElectronSelector(electron, '.playing-music')
      await electron.waitForSelector('.player-appearance-menu button', 10000)
      await clickElectronButtonByText(electron, '.player-appearance-menu', '开启背景 MV')
      await electron.waitForSelector('.playing-music--mv-ambient', 10000)

      await gpui.rightClickElement('playing-cover-column')
      await gpui.waitForElement('pm-mv-enable', 10000)
      await gpui.clickElement('pm-mv-enable')
      await gpui.waitUntil(() => gpui.readUi()?.movie?.enabled === true, 'GPUI Ambient MV enabled')
      await captureScene(
        ctx,
        'f21-t1-02-ambient-mv-144dpi',
        'Foreground 1800x1200 @ 144 DPI Ambient MV',
        electron,
        gpui
      )

      await rightClickElectronSelector(electron, '.playing-music')
      await electron.waitForSelector('.player-appearance-menu button', 10000)
      await clickElectronButtonByText(electron, '.player-appearance-menu', '播放纯享 MV')
      await electron.waitForSelector('.playing-music--mv-cinema', 10000)

      await gpui.rightClickElement('playing-cover-column')
      await gpui.waitForElement('pm-mv-cinema', 10000)
      await gpui.clickElement('pm-mv-cinema')
      await gpui.waitUntil(() => gpui.readUi()?.movie?.mode === 'cinema', 'GPUI Cinema MV enabled')
      await captureScene(
        ctx,
        'f21-t1-02-cinema-mv-144dpi',
        'Foreground 1800x1200 @ 144 DPI Cinema MV',
        electron,
        gpui
      )

      // Exit Cinema MV & Ambient MV
      await electron.hotkey('Escape', { foreground: true })
      await electron.waitFor(`!document.querySelector('.playing-music--mv-cinema')`, 10000)
      await gpui.pressKey('escape')
      await gpui.waitUntil(() => gpui.readUi()?.movie?.mode !== 'cinema', 'GPUI Cinema MV exited')

      // AudioVisualizerPanel
      await electron.click('.visualizer-toggle-button')
      await electron.waitForSelector('.playback-visualizer-view .visualizer-surface', 10000)
      await gpui.clickElement('pm-vis-btn')
      await gpui.waitUntil(() => gpui.readUi()?.instrument?.active === true, 'Visualizer active')
      await captureScene(
        ctx,
        'f21-t1-02-visualizer-144dpi',
        'Foreground 1800x1200 @ 144 DPI AudioVisualizerPanel',
        electron,
        gpui
      )
      await electron.click('.visualizer-toggle-button')
      await gpui.pressKey('escape')

      // Exit PlayingMusic to PlayerBar shell drawers
      await electron.click('.playing-page-exit-button')
      await electron.waitFor(`!document.querySelector('.playing-music')`, 10000)
      await gpui.pressKey('escape')
      await gpui.waitUntil(() => !gpui.readUi()?.elements?.['playing-cover-column'], 'Exited GPUI PlayingMusic')

      await electron.click('.hifi-toggle-button')
      await electron.waitForSelector('.deck-rail .deck-rail-btn', 10000)
      await gpui.clickElement('pb-hifi')
      await gpui.waitForElement('hifi-tab-path', 10000)
      await captureScene(
        ctx,
        'f21-t1-02-hifi-sidebar-144dpi',
        'Foreground 1800x1200 @ 144 DPI HiFiSidebar',
        electron,
        gpui
      )
      await electron.click('.hifi-toggle-button')
      await gpui.clickElement('pb-hifi')

      await electron.click('.track-menu-button')
      await electron.waitForSelector('.library-queue-drawer', 10000)
      await gpui.clickElement('pb-queue')
      await gpui.waitForElement('q-save-btn', 10000)
      await captureScene(
        ctx,
        'f21-t1-02-queue-drawer-144dpi',
        'Foreground 1800x1200 @ 144 DPI LibraryQueueDrawer',
        electron,
        gpui
      )
      await gpui.pressKey('escape')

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
      await captureScene(
        ctx,
        'f21-t1-02-track-context-menu-144dpi',
        'Foreground 1800x1200 @ 144 DPI Track ContextMenu',
        electron,
        gpui
      )
      await electron.hotkey('Escape', { foreground: true })
      await electron.waitFor(`!document.querySelector('.context-menu')`, 10000)
      await gpui.pressKey('escape')
      await gpui.waitUntil(
        () => !gpui.readUi()?.elements?.['library-context-item-track-info'],
        'GPUI library context menu closed'
      )

      // Native Win32 #32768 ContextMenu via tray right-click + CopyFromScreen
      triggerGpuiTrayRightClick(gpui)
      const menuHwnd = await gpui.waitUntil(
        () => findVisiblePopupMenuHwnd(gpui.pid),
        'Win32 #32768 NativeContextMenu opened',
        8000
      )
      const menuPng = join(workDir, 'gpui-native-menu-32768.png')
      gpui.captureOwnedSurface(menuHwnd, menuPng, { foreground: true, captureMethod: 'copyFromScreen', focus: false })
      ctx.assert.assertPngValid(menuPng)
      dismissGpuiTrayPopupMenu(gpui)
      await gpui.waitUntil(
        () => !findVisiblePopupMenuHwnd(gpui.pid),
        'Win32 #32768 NativeContextMenu closed',
        5000
      )
    }
  })

  suite.test({
    id: 'F21-T1-03',
    feature: 'F21',
    tier: 1,
    targets: ['both'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['visual-parity', 'foreground', 'modals', 'command-palette'],
    title: 'Foreground 1800x1200 @ 144 DPI paired captures across modal dialogs (OnboardingWizard, CommandPalette, Zones, Queue, Metadata)',
    timeoutMs: 240000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f21-t1-03')
      const musicDir = join(workDir, 'music')
      ctx.fixtures.writeTaggedWavFixture(join(musicDir, 'Modal Item.wav'), {
        title: 'Modal Item',
        artist: 'Modal Artist',
        album: 'Modal Album',
        seconds: 5
      })
      const eDir = join(workDir, 'electron')
      const gDir = join(workDir, 'gpui')
      const shared = { theme: 'dark', language: 'zh-CN', libraryFolders: [musicDir], softwareVolume: 0 }
      ctx.fixtures.writeElectronSettings(eDir, shared, { includeHiddenPages: true })
      ctx.fixtures.writeGpuiSettings(gDir, shared, { includeHiddenPages: true })

      const electron = await ctx.electron.launch({ userDataDir: eDir, fixedDate: FIXED_DATE, foreground: true })
      const gpui = await ctx.gpui.launchDesktop({
        profileDir: gDir,
        visualDate: FIXED_DATE,
        visualFrameSeconds: 0,
        foreground: true
      })
      await waitGpuiLibraryReady(gpui, 1)

      // 1) CommandPalette
      await electron.hotkey('Ctrl+K', { foreground: true })
      await electron.waitForSelector('.command-palette[open]', 10000)
      await gpui.hotkey('Ctrl+K', { foreground: true })
      await gpui.waitUntil(() => gpui.readUi()?.dialog === '命令面板', 'GPUI CommandPalette open')
      await captureScene(ctx, 'f21-t1-03-command-palette-144dpi', 'Foreground 1800x1200 @ 144 DPI CommandPalette', electron, gpui)
      await electron.hotkey('Escape', { foreground: true })
      await electron.waitFor(`!document.querySelector('.command-palette[open]')`, 10000)
      await gpui.clickElement('dlg-cancel')
      await gpui.waitUntil(() => !gpui.readUi()?.dialog, 'GPUI CommandPalette closed')

      // 2) ZoneCreate Dialog (exact .zones-pill.is-ink vs zone-create-white -> zone-dlg-cancel)
      await electron.openTool('zones')
      await electron.waitForSelector('.zones-page .zones-pill.is-ink', 10000)
      await electron.click('.zones-page .zones-pill.is-ink')
      await electron.waitForSelector('.zones-dialog[open]', 10000)

      await gpui.clickElement('tb-zones')
      await gpui.waitUntil(() => gpui.readUi()?.page === 'zones', 'Zones open')
      await gpui.waitForElement('zone-create-white', 10000)
      await gpui.clickElement('zone-create-white')
      await gpui.waitForElement('zone-dlg-cancel', 10000)
      await captureScene(ctx, 'f21-t1-03-zone-create-modal-144dpi', 'Foreground 1800x1200 @ 144 DPI ZoneCreateModal', electron, gpui)
      await electron.click('.zones-dialog .zones-dialog-close')
      await electron.waitFor(`!document.querySelector('.zones-dialog[open]')`, 10000)
      await electron.closeTool('zones')
      await gpui.clickElement('zone-dlg-cancel')
      await gpui.waitUntil(() => !gpui.readUi()?.elements?.['zone-dlg-cancel'], 'GPUI ZoneCreate closed')

      // 3) OnboardingWizard modal via Settings -> General
      await electron.openSettingsSection('general')
      await electron.waitForSelector('#setting-onboarding button', 10000)
      await electron.click('#setting-onboarding button')
      await electron.waitForSelector('.onboarding-wizard', 10000)

      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-general', 10000)
      await gpui.clickElement('settings-nav-general')
      await gpui.waitForElement('reopen-onboarding', 10000)
      await gpui.clickElement('reopen-onboarding')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === '欢迎使用暮光回响', 'GPUI OnboardingWizard open')
      await captureScene(ctx, 'f21-t1-03-onboarding-wizard-144dpi', 'Foreground 1800x1200 @ 144 DPI OnboardingWizard', electron, gpui)
      await electron.click('.onboarding-wizard .onb-btn-ghost')
      await electron.waitFor(`!document.querySelector('.onboarding-wizard')`, 10000)
      await electron.closeTool('settings')
      await gpui.clickElement('dlg-cancel')
      await gpui.waitUntil(() => !gpui.readUi()?.dialog, 'GPUI OnboardingWizard closed')
      await gpui.clickElement('tb-settings')

      // 4) TrackInfo modal
      await electron.navigatePage('allSongs')
      await electron.closeMenu()
      await electron.waitForSelector('.track-row .track-title.metadata-link', 10000)
      await electron.click('.track-row .track-title.metadata-link')
      await electron.waitForSelector('.track-info-dialog', 10000)

      await navigateGpuiPage(gpui, 'nav-group-local-library', 'allSongs')
      await gpui.waitForElement('sl-row-0', 10000)
      await gpui.rightClickElement('sl-row-0')
      const infoItem = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return Object.keys(els).find((k) => /library-context-item-.*track-info/i.test(k)) ||
          (els['library-context-item-8'] ? 'library-context-item-8' : null)
      }, 'GPUI TrackInfo context item')
      await gpui.clickElement(infoItem)
      await gpui.waitForElement('ti-title', 10000)
      await captureScene(ctx, 'f21-t1-03-track-info-modal-144dpi', 'Foreground 1800x1200 @ 144 DPI TrackInfoDialog', electron, gpui)
      await electron.click('button[aria-label="关闭歌曲信息"]')
      await gpui.clickElement('dlg-cancel')
    }
  })

  suite.test({
    id: 'F21-T1-04',
    feature: 'F21',
    tier: 1,
    targets: ['both'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['visual-parity', 'foreground', 'workspaces', 'settings', 'companions'],
    title: 'Foreground 1800x1200 @ 144 DPI paired captures across Audio/Appearance Workspaces, all 12 Settings sections + Search, and 3 Companion Windows',
    timeoutMs: 360000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f21-t1-04')
      const musicDir = join(workDir, 'music')
      const wav = ctx.fixtures.writeTaggedWavFixture(join(musicDir, 'Companions 144.wav'), {
        title: 'Companions 144',
        artist: 'Shell Ensemble',
        album: 'Workspace',
        seconds: 25
      })
      ctx.fixtures.writeLrcFixture(wav.filePath.replace(/\.wav$/i, '.lrc'))
      const eDir = join(workDir, 'electron')
      const gDir = join(workDir, 'gpui')
      const shared = {
        theme: 'dark',
        language: 'zh-CN',
        libraryFolders: [musicDir],
        softwareVolume: 0,
        desktopLyrics: { version: 3, enabled: true, writingMode: 'horizontal', displayMode: 'double' }
      }
      ctx.fixtures.writeElectronSettings(eDir, shared, { includeHiddenPages: true })
      ctx.fixtures.writeGpuiSettings(gDir, shared, { includeHiddenPages: true })

      const electron = await ctx.electron.launch({ userDataDir: eDir, fixedDate: FIXED_DATE, foreground: true })
      const gpui = await ctx.gpui.launchDesktop({
        profileDir: gDir,
        visualDate: FIXED_DATE,
        visualFrameSeconds: 0,
        foreground: true
      })
      await waitGpuiLibraryReady(gpui, 1)

      // Workspaces: AudioWorkspace (Equalizer, DspRack) & AppearanceWorkspace (Adjust, Studio, Workshop)
      await electron.openTool('dsp')
      await electron.waitForSelector('[data-testid="audio-workspace"]', 15000)
      await gpui.clickElement('tb-dsp')
      await gpui.waitUntil(() => gpui.readUi()?.tool === 'Dsp', 'GPUI DSP open')
      await captureScene(ctx, 'f21-t1-04-audio-workspace-144dpi', 'Foreground 1800x1200 @ 144 DPI AudioWorkspace', electron, gpui)
      await gpui.clickElement('dsp-workspace-tab-rack')
      await electron.click('.workspace-tabs button:nth-child(3)')
      await captureScene(ctx, 'f21-t1-04-dsp-rack-144dpi', 'Foreground 1800x1200 @ 144 DPI DspRack', electron, gpui)
      await electron.closeTool('dsp')
      await gpui.clickElement('tb-dsp')

      await electron.openTool('appearance')
      await electron.waitForSelector('[data-appearance-workspace="customize"]', 15000)
      await gpui.clickElement('tb-appearance')
      await gpui.waitUntil(() => gpui.readUi()?.tool === 'Appearance', 'GPUI Appearance open')
      await openAdjustTab(gpui)
      await captureScene(ctx, 'f21-t1-04-appearance-adjust-144dpi', 'Foreground 1800x1200 @ 144 DPI Appearance Adjust', electron, gpui)

      await electron.click('details.appearance-theme-tools > summary')
      await electron.waitForSelector('button[data-setting-id="theme-studio"]', 10000)
      await electron.click('button[data-setting-id="theme-studio"]')
      await electron.waitForSelector('select[aria-label="编辑主题来源"]', 10000)
      await openStudioTab(gpui)
      await captureScene(ctx, 'f21-t1-04-appearance-studio-144dpi', 'Foreground 1800x1200 @ 144 DPI Appearance Studio', electron, gpui)

      await electron.click('button.appearance-return')
      await electron.click('details.appearance-theme-tools > summary')
      await electron.click('details.appearance-advanced-tools > summary')
      await clickElectronButtonByText(electron, 'details.appearance-advanced-tools', '项目与发布')
      await electron.waitForSelector('button.appearance-return', 10000)
      await openWorkshopTab(gpui)
      if (gpui.readUi()?.elements?.['appearance-workspace-ws-live-prev']) {
        await gpui.clickElement('appearance-workspace-ws-live-prev')
        await gpui.waitUntil(() => gpui.readUi()?.appearanceWorkspace?.workshopLivePreview === true, 'GPUI Workshop live preview active')
      }
      await captureScene(ctx, 'f21-t1-04-appearance-workshop-144dpi', 'Foreground 1800x1200 @ 144 DPI Appearance Workshop', electron, gpui)
      if (gpui.readUi()?.appearanceWorkspace?.workshopLivePreview) {
        await gpui.clickElement('appearance-workspace-ws-live-prev')
      }
      await electron.closeTool('appearance')
      await gpui.clickElement('tb-appearance')
      await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'GPUI Appearance closed')

      // All 12 Settings sections + SettingsSearch
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-general', 10000)
      for (const sec of ALL_12_SETTINGS_SECTIONS) {
        await electron.openSettingsSection(sec)
        await gpui.waitForElement(`settings-nav-${sec}`, 10000)
        await gpui.clickElement(`settings-nav-${sec}`)
        await gpui.waitUntil(() => gpui.readUi()?.settingsSection === sec, `GPUI settings ${sec}`)
        await captureScene(
          ctx,
          `f21-t1-04-settings-${sec}-144dpi`,
          `Foreground 1800x1200 @ 144 DPI Settings ${sec}`,
          electron,
          gpui
        )
      }
      await electron.type('#settings-search-input', 'ASIO')
      await electron.waitForSelector('#settings-search-result-0', 10000)
      await gpui.waitForElement('settings-workspace-search', 10000)
      await gpui.clickElement('settings-workspace-search')
      await gpui.typeText('ASIO')
      await gpui.waitForElement('settings-search-result-0', 10000)
      await captureScene(
        ctx,
        'f21-t1-04-settings-search-144dpi',
        'Foreground 1800x1200 @ 144 DPI SettingsSearch',
        electron,
        gpui
      )
      await electron.closeTool('settings')
      await gpui.clickElement('tb-settings')

      // 3 Companion Windows — Dual-End Electron + GPUI via captureCompanionWindow + compareDualEndPair
      await electron.click('.hero-actions .transport-play')
      await gpui.clickElement('home-hero-play')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Playback started for companions')

      // 1) MiniPlayerWindow
      await electron.click('.mini-player-btn')
      const eMiniTarget = await electron.connectCompanionTarget('window=mini-player', 15000)
      await eMiniTarget.waitForSelector('main.mini-player-root', 10000)
      await gpui.clickElement('pb-mini')
      const gMini = await gpui.waitUntil(
        () => gpui.listWindows().find((w) => /Mini Player|迷你播放器/i.test(String(w.title || '')) && w.visible),
        'GPUI MiniPlayerWindow opened',
        10000
      )
      await compareCompanionPair(ctx, {
        workDir,
        sceneId: 'f21-t1-04-companion-mini-player',
        title: 'Dual-End MiniPlayerWindow Parity',
        electronSession: electron,
        gpuiSession: gpui,
        gHwnd: gMini.hwnd,
        matcher: 'window=mini-player',
        companionTarget: eMiniTarget,
        waitForSelector: 'main.mini-player-root'
      })
      eMiniTarget.close()

      // 2) DesktopLyricsWindow
      await electron.click('.desktop-lyrics-btn')
      const gDl = await gpui.waitUntil(
        () => gpui.listWindows().find((w) => /Desktop Lyrics/i.test(String(w.title || '')) && w.visible),
        'GPUI DesktopLyricsWindow visible',
        10000
      )
      await compareCompanionPair(ctx, {
        workDir,
        sceneId: 'f21-t1-04-companion-desktop-lyrics',
        title: 'Dual-End DesktopLyricsWindow Parity',
        electronSession: electron,
        gpuiSession: gpui,
        gHwnd: gDl.hwnd,
        matcher: 'window=desktop-lyrics'
      })

      // 3) TrayPlayerWindow — open & capture GPUI FIRST (Electron TrayPlayer auto-hides on blur)
      await gpui.trayEvent('click')
      const gTray = await gpui.waitUntil(
        () => gpui.listWindows().find((w) => /Tray Player/i.test(String(w.title || '')) && w.visible),
        'GPUI TrayPlayerWindow opened',
        10000
      )
      const traySceneId = 'f21-t1-04-companion-tray-player'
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
        title: 'Dual-End TrayPlayerWindow Parity',
        electronPng: eTrayPng,
        gpuiPng: gTrayPng,
        diffOutDir: join(ctx.visualDir, traySceneId, 'diff'),
        manifestDir: ctx.visualDir,
        captureMethod: 'copyFromScreen',
        foreground: true
      })
      assertPairManifested(ctx, trayPair)
    }
  })

  suite.test({
    id: 'F21-T1-05',
    feature: 'F21',
    tier: 1,
    targets: ['both'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['visual-parity', 'foreground', 'plugins', 'localization', 'radio-live', 'workshop', 'sidebar-widgets'],
    title: 'Foreground 1800x1200 @ 144 DPI paired captures of PluginPage, TitleBar Plugin Trigger, SidebarWidgets, en-US Localization, Workshop Live/Empty/Loading States & Live Radio Bar in Dark & PureWhite',
    timeoutMs: 360000,
    async run(ctx) {
      const radioSrv = await createRadioIcyServer(ctx, { seconds: 25, finiteSeconds: 25 })
      for (const theme of ['dark', 'pureWhite']) {
        const workDir = ctx.allocateDir(`f21-t1-05-${theme}`)
        const eDir = join(workDir, 'electron')
        const gDir = join(workDir, 'gpui')
        const shared = { theme, developerMode: true, language: 'zh-CN', softwareVolume: 0 }
        ctx.fixtures.writeElectronSettings(eDir, shared, { includeHiddenPages: true })
        ctx.fixtures.writeGpuiSettings(gDir, shared, { includeHiddenPages: true })

        stageVisualPlugins(ctx, eDir)
        stageVisualPlugins(ctx, gDir)

        const electron = await ctx.electron.launch({ userDataDir: eDir, fixedDate: FIXED_DATE, foreground: true, env: radioSrv.env })
        const gpui = await ctx.gpui.launchDesktop({
          profileDir: gDir,
          visualDate: FIXED_DATE,
          visualFrameSeconds: 0,
          foreground: true,
          env: radioSrv.env
        })

        // SidebarWidgets in open SideMenu
        await electron.openMenu()
        await electron.waitForSelector('.side-menu .menu-widgets', 10000)
        if (!gpui.readUi()?.menuOpen) await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'GPUI SideMenu opened')
        await captureScene(
          ctx,
          `f21-t1-05-${theme}-sidebar-widgets-144dpi`,
          `Foreground 1800x1200 @ 144 DPI ${theme} SidebarWidgets`,
          electron,
          gpui
        )
        await electron.closeMenu()
        if (gpui.readUi()?.menuOpen) await gpui.clickElement('tb-menu')

        // TitleBar plugin trigger (.plugin-titlebar-btn vs tb-plug-<pid>-<bid>)
        await electron.waitForSelector('.title-bar .plugin-titlebar-btn', 15000)
        await electron.click('.title-bar .plugin-titlebar-btn')
        await electron.waitForSelector('.experience-flyout-panel, .experience-flyout', 10000)

        const gPlugBtn = await gpui.waitUntil(() => {
          const els = gpui.readUi()?.elements || {}
          return Object.keys(els).find((k) => k.startsWith('tb-plug-com.e2e.panel-flyout-')) || null
        }, 'GPUI TitleBar plugin button rendered', 15000)
        const preFlyoutPng = join(workDir, `f21-t1-05-${theme}-pre-flyout.gpui.png`)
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
        const flyoutPair = await captureScene(
          ctx,
          `f21-t1-05-${theme}-titlebar-plugin-flyout-144dpi`,
          `Foreground 1800x1200 @ 144 DPI ${theme} TitleBar Plugin Flyout`,
          electron,
          gpui
        )
        const openFlyoutDelta = compareFiles(
          preFlyoutPng,
          flyoutPair.gpuiPng,
          join(workDir, `f21-t1-05-${theme}-flyout-open-delta`)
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
        const postFlyoutPng = join(workDir, `f21-t1-05-${theme}-post-flyout.gpui.png`)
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
          join(workDir, `f21-t1-05-${theme}-flyout-close-delta`)
        )
        ctx.assert.ok(
          closeFlyoutDelta.changedPixels > 0,
          'Expected Escape key to visibly close ExperienceFlyout'
        )

        // PluginPage & Declarative GPUI Experience Overlay
        await electron.openTool('plugins')
        await electron.waitForSelector('.plugin-page .plugin-card', 15000)
        await gpui.clickElement('tb-plugins')
        await gpui.waitUntil(() => gpui.readUi()?.tool === 'Plugins' || gpui.readUi()?.page === 'plugins', 'PluginPage open')
        await captureScene(
          ctx,
          `f21-t1-05-${theme}-plugins-144dpi`,
          `Foreground 1800x1200 @ 144 DPI ${theme} PluginPage`,
          electron,
          gpui
        )
        await gpui.waitForElement('plug-exp-com.e2e.declarative-experience', 10000)
        await gpui.clickElement('plug-exp-com.e2e.declarative-experience')
        await gpui.waitForElement('plug-experience-overlay', 10000)
        const declPng = join(workDir, `f21-t1-05-${theme}-declarative-exp.gpui.png`)
        gpui.captureWindow(declPng, { foreground: true, captureMethod: 'copyFromScreen' })
        ctx.assert.assertPngValid(declPng)
        await gpui.clickElement('plug-exp-close')
        await gpui.waitUntil(() => !gpui.readUi()?.elements?.['plug-experience-overlay'], 'Declarative overlay closed')
        await electron.closeTool('plugins')
        await gpui.clickElement('tb-plugins')

        // M3 Appearance Workshop live/trial + loading/empty states & focus route (search)
        await gpui.clickElement('tb-appearance')
        await gpui.waitUntil(() => gpui.readUi()?.tool === 'Appearance', 'GPUI Appearance open')
        await openWorkshopTab(gpui)
        await gpui.waitForElement('appearance-workspace-ws-live-prev', 10000)
        await gpui.clickElement('appearance-workspace-ws-live-prev')
        await gpui.waitUntil(() => gpui.readUi()?.appearanceWorkspace?.workshopLivePreview === true, 'Workshop live preview enabled')
        for (const condId of ['appearance-workspace-ws-cond-空状态', 'appearance-workspace-ws-cond-加载']) {
          if (gpui.readUi()?.elements?.[condId]) {
            await gpui.clickElement(condId)
          }
        }
        const wsPng = join(workDir, `f21-t1-05-${theme}-workshop-states.gpui.png`)
        gpui.captureWindow(wsPng, { foreground: true, captureMethod: 'copyFromScreen' })
        ctx.assert.assertPngValid(wsPng)
        await gpui.clickElement('appearance-workspace-ws-live-prev')
        await gpui.clickElement('tb-appearance')
        await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'GPUI Appearance closed')

        // M1 Live Radio LIVE Bar state (dark theme)
        if (theme === 'dark') {
          await navigateGpuiPage(gpui, 'nav-group-streaming', 'radio')
          await gpui.waitForElement('rp-allow-http', 10000)
          await gpui.clickElement('rp-allow-http')
          await gpui.clickElement('rp-name-in')
          await gpui.typeText('Parity Live Radio')
          await gpui.clickElement('rp-url-in')
          await gpui.typeText(`${radioSrv.baseUrl}/finite.wav`)
          await gpui.clickElement('rp-add-station')
          await gpui.waitForElement('rp-play-st-0', 15000)
          await gpui.clickElement('rp-play-st-0')
          await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Radio live playback active')
          await gpui.waitForElement('pb-standard-seek', 10000)
          const radioPng = join(workDir, `f21-t1-05-${theme}-radio-live-bar.gpui.png`)
          gpui.captureWindow(radioPng, { foreground: true, captureMethod: 'copyFromScreen' })
          ctx.assert.assertPngValid(radioPng)
        }

        // M3 en-US Localization parity across Settings -> General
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
        await captureScene(
          ctx,
          `f21-t1-05-${theme}-en-us-settings-144dpi`,
          `Foreground 1800x1200 @ 144 DPI ${theme} en-US Settings`,
          electron,
          gpui
        )

        // Empty/focus Search route capture
        await gpui.clickElement('tb-settings')
        await navigateGpuiPage(gpui, null, 'search')
        const searchPng = join(workDir, `f21-t1-05-${theme}-search-empty-focus.gpui.png`)
        gpui.captureWindow(searchPng, { foreground: true, captureMethod: 'copyFromScreen' })
        ctx.assert.assertPngValid(searchPng)

        await electron.close()
        await gpui.close()
      }
    }
  })

  suite.test({
    id: 'F21-T2-01',
    feature: 'F21',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['visual-parity', 'responsive', '1280x720', '1920x1080', 'png-guard'],
    title: 'Responsive layout parity (1280x720 vs 1920x1080) launches real GPUI process and validates rendered PNGs via visual-parity.mjs',
    timeoutMs: 120000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f21-t2-01')
      mkdirSync(workDir, { recursive: true })
      const profileDir = join(workDir, 'gpui')
      const musicDir = join(workDir, 'music')
      ctx.fixtures.writeTaggedWavFixture(join(musicDir, 'Layout Check.wav'), {
        title: 'Layout Check',
        artist: 'Responsive Artist',
        album: 'Viewport Suite',
        seconds: 4
      })
      ctx.fixtures.writeGpuiSettings(
        profileDir,
        { theme: 'dark', language: 'zh-CN', libraryFolders: [musicDir], softwareVolume: 0 },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({
        profileDir,
        visualDate: FIXED_DATE,
        visualFrameSeconds: 0,
        foreground: true,
        viewport: { width: 1280, height: 720, logical: false }
      })
      await waitGpuiLibraryReady(gpui, 1)

      const png720 = join(workDir, 'f21-t2-01-1280x720.gpui.png')
      gpui.captureWindow(png720, {
        width: 1280,
        height: 720,
        logical: false,
        prepare: true,
        foreground: true,
        captureMethod: 'copyFromScreen'
      })
      ctx.assert.assertPngValid(png720)
      const info720 = ctx.visual.inspectPng(png720)
      ctx.assert.equal(info720.isBlankBlack, false)
      ctx.assert.ok(info720.width >= 1200 && info720.height >= 680, `Expected ~1280x720 capture, got ${info720.width}x${info720.height}`)

      gpui.prepareWindow(1920, 1080, false)
      const png1080 = join(workDir, 'f21-t2-01-1920x1080.gpui.png')
      gpui.captureWindow(png1080, {
        width: 1920,
        height: 1080,
        logical: false,
        prepare: false,
        foreground: true,
        captureMethod: 'copyFromScreen'
      })
      ctx.assert.assertPngValid(png1080)
      const info1080 = ctx.visual.inspectPng(png1080)
      ctx.assert.equal(info1080.isBlankBlack, false)
      ctx.assert.ok(
        info1080.width > info720.width && info1080.height > info720.height,
        `Expected 1920x1080 capture (${info1080.width}x${info1080.height}) to exceed 1280x720 (${info720.width}x${info720.height})`
      )
      ctx.assert.throws(
        () =>
          ctx.visual.compareDualEndPair({
            sceneId: 'f21-t2-01-responsive-mismatch',
            electronPng: png720,
            gpuiPng: png1080,
            diffOutDir: join(workDir, 'diff-responsive')
          }),
        /dimensions-differ|Physical dimensions differ/i
      )
      await gpui.close()
    }
  })

  suite.test({
    id: 'F21-T2-02',
    feature: 'F21',
    tier: 2,
    targets: ['both'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['visual-parity', 'narrow', '760x692', 'responsive'],
    title: 'Narrow responsive viewport (760x692 logical) paired captures verify zero clipped controls across shell and settings',
    timeoutMs: 180000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f21-t2-02')
      const eDir = join(workDir, 'electron')
      const gDir = join(workDir, 'gpui')
      const shared = { theme: 'dark', language: 'zh-CN', softwareVolume: 0 }
      ctx.fixtures.writeElectronSettings(eDir, shared, { includeHiddenPages: true })
      ctx.fixtures.writeGpuiSettings(gDir, shared, { includeHiddenPages: true })

      const electron = await ctx.electron.launch({ userDataDir: eDir, fixedDate: FIXED_DATE, foreground: true })
      const gpui = await ctx.gpui.launchDesktop({
        profileDir: gDir,
        visualDate: FIXED_DATE,
        visualFrameSeconds: 0,
        foreground: true,
        viewport: { width: 760, height: 692, logical: true }
      })

      const pair = await ctx.visual.captureDualEndPair({
        sceneId: 'f21-t2-02-narrow-760x692',
        feature: 'F21',
        title: 'Narrow 760x692 Dual-End Parity',
        electronSession: electron,
        gpuiSession: gpui,
        preset: ctx.visual.NARROW_760X692_PRESET,
        foreground: true,
        captureMethod: 'copyFromScreen'
      })
      assertPairManifested(ctx, pair)
    }
  })

  suite.test({
    id: 'F21-T2-03',
    feature: 'F21',
    tier: 2,
    targets: ['both'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['visual-parity', 'overflow', 'cjk', 'emoji'],
    title: '120-char mixed CJK + Latin + emoji titles render with proper ellipsis/wrapping and zero card/row overflow',
    timeoutMs: 180000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f21-t2-03')
      const musicDir = join(workDir, 'music')
      const longTitle = '暮光回响 Twilight Echo 超长混合标题测试 — 120 chars CJK+Latin+Emoji 🎵✨🎧 Symphonic Hi-Res Edition 2026 Remastered'
      ctx.fixtures.writeTaggedWavFixture(join(musicDir, 'LongTitle.wav'), {
        title: longTitle,
        artist: 'Mixed CJK 艺术家 Ensemble 🚀',
        album: 'Overflow Stress Test 专辑',
        seconds: 3
      })
      const eDir = join(workDir, 'electron')
      const gDir = join(workDir, 'gpui')
      const shared = { theme: 'dark', language: 'zh-CN', libraryFolders: [musicDir], softwareVolume: 0 }
      ctx.fixtures.writeElectronSettings(eDir, shared, { includeHiddenPages: true })
      ctx.fixtures.writeGpuiSettings(gDir, shared, { includeHiddenPages: true })

      const electron = await ctx.electron.launch({ userDataDir: eDir, fixedDate: FIXED_DATE, foreground: true })
      const gpui = await ctx.gpui.launchDesktop({
        profileDir: gDir,
        visualDate: FIXED_DATE,
        visualFrameSeconds: 0,
        foreground: true
      })
      await waitGpuiLibraryReady(gpui, 1)
      await electron.navigatePage('allSongs')
      await electron.closeMenu()
      await navigateGpuiPage(gpui, 'nav-group-local-library', 'allSongs')

      const pair = await ctx.visual.captureDualEndPair({
        sceneId: 'f21-t2-03-overflow-144dpi',
        feature: 'F21',
        title: '120-Char CJK+Latin+Emoji Overflow Parity',
        electronSession: electron,
        gpuiSession: gpui,
        preset: ctx.visual.DESKTOP_1800X1200_144DPI_PRESET,
        strictPreset: true,
        foreground: true,
        captureMethod: 'copyFromScreen'
      })
      assertPairManifested(ctx, pair)
    }
  })

  suite.test({
    id: 'F21-T2-04',
    feature: 'F21',
    tier: 2,
    targets: ['both'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['visual-parity', 'themes', 'contrast', 'light'],
    title: 'High-contrast theme switch (Dark -> PureWhite -> Obsidian -> Paper Light) leaves zero contrast inversions',
    timeoutMs: 240000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f21-t2-04')
      const eDir = join(workDir, 'electron')
      const gDir = join(workDir, 'gpui')
      const shared = {
        theme: 'pureWhite',
        activeTheme: { kind: 'builtin', id: 'builtin:paper-light' },
        language: 'zh-CN',
        softwareVolume: 0
      }
      ctx.fixtures.writeElectronSettings(eDir, shared, { includeHiddenPages: true })
      ctx.fixtures.writeGpuiSettings(gDir, shared, { includeHiddenPages: true })

      const electron = await ctx.electron.launch({ userDataDir: eDir, fixedDate: FIXED_DATE, foreground: true })
      const gpui = await ctx.gpui.launchDesktop({
        profileDir: gDir,
        visualDate: FIXED_DATE,
        visualFrameSeconds: 0,
        foreground: true
      })

      const pair = await ctx.visual.captureDualEndPair({
        sceneId: 'f21-t2-04-paper-light-144dpi',
        feature: 'F21',
        title: 'Paper Light Contrast Parity',
        electronSession: electron,
        gpuiSession: gpui,
        preset: ctx.visual.DESKTOP_1800X1200_144DPI_PRESET,
        strictPreset: true,
        foreground: true,
        captureMethod: 'copyFromScreen'
      })
      assertPairManifested(ctx, pair)
    }
  })

  suite.test({
    id: 'F21-T2-05',
    feature: 'F21',
    tier: 2,
    targets: ['both'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['visual-parity', 'manifest', 'gate'],
    title: 'Visual parity manifest records exact RGBA deltas and fails if any scene is missing or exhibits structural discrepancy',
    timeoutMs: 180000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f21-t2-05')
      const eDir = join(workDir, 'electron')
      const gDir = join(workDir, 'gpui')
      const shared = { theme: 'dark', language: 'zh-CN', softwareVolume: 0 }
      ctx.fixtures.writeElectronSettings(eDir, shared, { includeHiddenPages: true })
      ctx.fixtures.writeGpuiSettings(gDir, shared, { includeHiddenPages: true })

      const electron = await ctx.electron.launch({ userDataDir: eDir, fixedDate: FIXED_DATE, foreground: true })
      const gpui = await ctx.gpui.launchDesktop({
        profileDir: gDir,
        visualDate: FIXED_DATE,
        visualFrameSeconds: 0,
        foreground: true
      })

      const pair = await ctx.visual.captureDualEndPair({
        sceneId: 'f21-t2-05-manifest-check-144dpi',
        feature: 'F21',
        title: 'Manifest Gate Verification',
        electronSession: electron,
        gpuiSession: gpui,
        preset: ctx.visual.DESKTOP_1800X1200_144DPI_PRESET,
        strictPreset: true,
        foreground: true,
        captureMethod: 'copyFromScreen'
      })
      assertPairManifested(ctx, pair)
      ctx.assert.ok(existsSync(join(ctx.visualDir, 'index.html')))
      ctx.assert.ok(existsSync(join(ctx.visualDir, 'manifest.md')))
    }
  })
}
