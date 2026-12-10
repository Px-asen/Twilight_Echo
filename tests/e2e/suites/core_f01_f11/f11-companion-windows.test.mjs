import { spawnSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { runCaptureClient } from '../../lib/gpui-driver.mjs'
import { createRadioIcyServer } from '../../lib/loopback.mjs'

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

function readSettings(profileDir) {
  return JSON.parse(readFileSync(join(profileDir, 'data', 'settings.json'), 'utf8'))
}

async function closeSettingsAndSettle(gpui) {
  if (gpui.readUi()?.tool !== 'Settings') return
  await gpui.clickElement('tb-settings')
  await gpui.waitUntil(() => {
    const u = gpui.readUi()
    if (u?.tool !== null) return false
    if (Object.keys(u?.elements || {}).some((k) => k.startsWith('settings-nav-'))) return false
    if (
      u?.page === 'local-home' &&
      (u?.elements?.['tb-back'] || (u?.elements?.['tb-menu']?.[0]?.[0] ?? 99) >= 30)
    ) {
      return false
    }
    return true
  }, 'settings closed and titlebar settled')
  await sleep(150)
}

async function ensureElementVisibleInSettings(gpui, elementId) {
  for (let i = 0; i < 20; i += 1) {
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
  if (ui?.tool === 'Settings') {
    await closeSettingsAndSettle(gpui)
  }
  if (!gpui.readUi()?.menuOpen) {
    await gpui.waitForElement('tb-menu', 10000)
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'menu open')
  }
  const childId = `nav-child-${pageId}`
  const itemId = `nav-item-${pageId}`
  await gpui.waitUntil(
    () => gpui.readUi()?.elements?.['nav-group-local-library'] || gpui.readUi()?.elements?.[itemId],
    'side menu navigation entries mounted'
  )
  const curUi = gpui.readUi()
  const expanded = Array.isArray(curUi?.expandedGroups) ? curUi.expandedGroups : []
  if (!curUi?.elements?.[itemId] && !expanded.includes('local-library')) {
    await gpui.clickElement('nav-group-local-library')
    await gpui.waitUntil(
      () => (gpui.readUi()?.expandedGroups || []).includes('local-library'),
      'local-library group expanded'
    )
  }
  await gpui.waitUntil(
    () => gpui.readUi()?.elements?.[childId] || gpui.readUi()?.elements?.[itemId],
    `nav entry for ${pageId} visible`
  )
  await gpui.clickElement(gpui.readUi()?.elements?.[childId] ? childId : itemId)
  await gpui.waitUntil(() => gpui.readUi()?.page === pageId, `page === ${pageId}`)
}

async function openRadioPage(gpui) {
  const ui = gpui.readUi()
  if (ui?.page === 'radio') return
  if (ui?.tool === 'Settings') {
    await closeSettingsAndSettle(gpui)
  }
  if (!gpui.readUi()?.menuOpen) {
    await gpui.waitForElement('tb-menu', 10000)
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'menu open')
  }
  if (!gpui.readUi()?.elements?.['nav-child-radio']) {
    await gpui.clickElement('nav-group-streaming')
    await gpui.waitForElement('nav-child-radio', 10000)
  }
  await gpui.clickElement('nav-child-radio')
  await gpui.waitUntil(() => gpui.readUi()?.page === 'radio', 'page === radio')
  await gpui.waitForElement('rp-tab-radio', 15000)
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
    throw new Error('Expected rp-url-in and rp-add-station anchors around rp-allow-http')
  }
  await gpui.clickLogical(urlRect[0] + 24, (urlRect[1] + urlRect[3] + addRect[1]) / 2)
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
  await closeSettingsAndSettle(gpui)
  return ready
}

const widestRect = (rects) => rects.reduce((a, b) => (b[2] > a[2] ? b : a))

async function startPlayback(gpui, rowIdx = 0) {
  await openLocalPage(gpui, 'allSongs')
  if (gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'menu closed')
    await sleep(150)
  }
  const rowId = `sl-row-${rowIdx}`
  await gpui.waitForElement(rowId, 15000, { pickRect: widestRect })
  await gpui.clickElement(rowId, 15000, { pickRect: widestRect })
  await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Playing')
}

function getOwnedElementRect(gpui, elementId) {
  return (
    gpui.readSession()?.miniElements?.[elementId]?.find((r) => r[2] > 0 && r[3] > 0) ||
    gpui.readUi()?.elements?.[elementId]?.find((r) => r[2] > 0 && r[3] > 0) ||
    null
  )
}

function findMiniWindow(gpui) {
  return (
    gpui
      .listWindows()
      .find(
        (w) =>
          w.hwnd !== gpui.hwnd &&
          w.visible !== false &&
          w.title !== 'Twilight Echo Tray' &&
          w.title !== 'Twilight Echo Tray Player' &&
          (w.title === 'Twilight Echo Mini Player' || (w.width >= 200 && w.height >= 60))
      ) || null
  )
}

function findDesktopLyricsWindow(gpui, excludeHwnds = []) {
  const excluded = new Set([gpui.hwnd, ...excludeHwnds].filter(Boolean))
  return (
    gpui
      .listWindows()
      .find(
        (w) =>
          !excluded.has(w.hwnd) &&
          w.visible !== false &&
          w.title !== 'Twilight Echo Tray' &&
          w.title !== 'Twilight Echo Tray Player' &&
          w.title !== 'Twilight Echo Mini Player'
      ) || null
  )
}

function getMiniLogicalSize(gpui, w) {
  const scale = w?.dpi > 0 ? w.dpi / 96 : gpui.scale()
  return {
    width: w.width / scale,
    height: w.height / scale,
    scale
  }
}

async function waitMiniWindowGeometry(gpui, predicate, label, timeoutMs = 10000) {
  let prevDims = null
  let stable = 0
  return gpui.waitUntil(
    () => {
      const w = findMiniWindow(gpui)
      if (!w || w.width <= 0 || w.height <= 0) {
        prevDims = null
        stable = 0
        return null
      }
      const logical = getMiniLogicalSize(gpui, w)
      if (!predicate(w, logical)) {
        prevDims = null
        stable = 0
        return null
      }
      const key = `${w.width}x${w.height}`
      stable = key === prevDims ? stable + 1 : 1
      prevDims = key
      return stable >= 2 ? w : null
    },
    label,
    timeoutMs
  )
}

async function pollOwnedElement(gpui, elementId, winOrTimeout = null, timeoutMs = 10000) {
  const explicitWin = winOrTimeout && typeof winOrTimeout === 'object' ? winOrTimeout : null
  const effectiveTimeout = typeof winOrTimeout === 'number' ? winOrTimeout : timeoutMs
  const deadline = Date.now() + effectiveTimeout
  let liveWin = explicitWin || findMiniWindow(gpui)
  if (!liveWin || liveWin.width <= 0 || liveWin.height <= 0) {
    while (Date.now() < deadline) {
      if (gpui.child?.exitCode != null) {
        throw new Error(
          `GPUI PID ${gpui.pid} exited (code ${gpui.child.exitCode}) while waiting for owned element "${elementId}"`
        )
      }
      liveWin = findMiniWindow(gpui)
      if (liveWin && liveWin.width > 0 && liveWin.height > 0) break
      await sleep(100)
    }
  }
  while (Date.now() < deadline) {
    if (gpui.child?.exitCode != null) {
      throw new Error(
        `GPUI PID ${gpui.pid} exited (code ${gpui.child.exitCode}) while waiting for owned element "${elementId}"`
      )
    }
    const currentWin = findMiniWindow(gpui) || liveWin
    if (currentWin && currentWin.width > 0 && currentWin.height > 0) {
      const logical = getMiniLogicalSize(gpui, currentWin)
      const rect = getOwnedElementRect(gpui, elementId)
      if (rect) {
        const cx = rect[0] + rect[2] / 2
        const cy = rect[1] + rect[3] / 2
        if (cx >= 1 && cy >= 1 && cx < logical.width - 1 && cy < logical.height - 1) {
          return { rect, win: currentWin, logical }
        }
      }
    }
    await sleep(100)
  }
  return null
}

async function waitOwnedElement(gpui, elementId, winOrTimeout = null, timeoutMs = 10000) {
  const effectiveTimeout = typeof winOrTimeout === 'number' ? winOrTimeout : timeoutMs
  const hit = await pollOwnedElement(gpui, elementId, winOrTimeout, effectiveTimeout)
  if (!hit) {
    throw new Error(
      `Timed out after ${effectiveTimeout}ms waiting for owned element "${elementId}". See ${gpui.logPath}`
    )
  }
  return hit.rect
}

function postMiniMouseMove(gpui, miniWin, px = 12, py = 12) {
  const psScript = `
$ErrorActionPreference = 'Stop'
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class TwilightMiniHoverWin32 {
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
}
"@
$hwnd = [IntPtr]::new([Int64]$env:TWILIGHT_MINI_HWND)
$expectedPid = [UInt32]$env:TWILIGHT_MINI_PID
[uint32]$actualPid = 0
[void][TwilightMiniHoverWin32]::GetWindowThreadProcessId($hwnd, [ref]$actualPid)
if ($actualPid -ne $expectedPid) {
  throw "MiniPlayer HWND PID mismatch: expected $expectedPid, got $actualPid"
}
if (-not [TwilightMiniHoverWin32]::IsWindowVisible($hwnd)) {
  throw "MiniPlayer HWND $hwnd is not visible"
}
$lparam = [IntPtr]::new(([Int32]${Math.round(py)} -shl 16) -bor ([Int32]${Math.round(px)} -band 0xFFFF))
[void][TwilightMiniHoverWin32]::PostMessageW($hwnd, [uint32]0x0200, [IntPtr]::Zero, $lparam)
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

async function revealMiniToolbar(gpui, miniWin) {
  for (let attempt = 0; attempt < 2; attempt += 1) {
    const liveWin = findMiniWindow(gpui) || miniWin
    postMiniMouseMove(gpui, liveWin, 12 + attempt * 4, 12 + attempt * 4)
    if (attempt === 1) {
      const res = runCaptureClient(gpui.binaries.captureExe, [
        '--key',
        String(liveWin.hwnd),
        String(gpui.pid),
        'tab'
      ])
      if (res.status !== 0) {
        throw new Error(`--key tab on MiniPlayer failed (${res.status}): ${res.stderr || res.stdout}`)
      }
    }
    const hit = await pollOwnedElement(gpui, 'mp-cust-open', liveWin, 4000)
    if (hit) return hit.rect
  }
  throw new Error(`Timed out revealing MiniPlayer toolbar (mp-cust-open). See ${gpui.logPath}`)
}

async function clickOwnedPoint(gpui, win, lx, ly, label = 'point', foreground = false) {
  const liveWin = win
  const scale = liveWin.dpi > 0 ? liveWin.dpi / 96 : gpui.scale()
  const px = Math.max(1, Math.min(liveWin.width - 2, Math.round(lx * scale)))
  const py = Math.max(1, Math.min(liveWin.height - 2, Math.round(ly * scale)))
  const res = runCaptureClient(
    gpui.binaries.captureExe,
    ['--client-click', String(liveWin.hwnd), String(gpui.pid), String(px), String(py)],
    { foreground }
  )
  if (res.status !== 0) {
    throw new Error(`--client-click (${label}) failed (${res.status}): ${res.stderr || res.stdout}`)
  }
  await sleep(160)
}

async function dragOwnedPoints(gpui, win, lx1, ly1, lx2, ly2, label = 'drag', foreground = false) {
  const scale = win.dpi > 0 ? win.dpi / 96 : gpui.scale()
  const x1 = Math.max(1, Math.min(win.width - 2, Math.round(lx1 * scale)))
  const y1 = Math.max(1, Math.min(win.height - 2, Math.round(ly1 * scale)))
  const x2 = Math.max(1, Math.min(win.width - 2, Math.round(lx2 * scale)))
  const y2 = Math.max(1, Math.min(win.height - 2, Math.round(ly2 * scale)))
  const res = runCaptureClient(
    gpui.binaries.captureExe,
    ['--client-drag', String(win.hwnd), String(gpui.pid), String(x1), String(y1), String(x2), String(y2)],
    { foreground }
  )
  if (res.status !== 0) {
    throw new Error(`--client-drag (${label}) failed (${res.status}): ${res.stderr || res.stdout}`)
  }
  await sleep(160)
}

async function clickOwnedElement(gpui, win, elementId) {
  const rect = await waitOwnedElement(gpui, elementId, win, 10000)
  const liveWin = findMiniWindow(gpui) || win
  const scale = liveWin.dpi > 0 ? liveWin.dpi / 96 : gpui.scale()
  const lx = rect[0] + rect[2] / 2
  const ly = rect[1] + rect[3] / 2
  const px = Math.round(lx * scale)
  const py = Math.round(ly * scale)
  if (px < 0 || py < 0 || px >= liveWin.width || py >= liveWin.height) {
    throw new Error(
      `Owned element "${elementId}" click (${px}, ${py}) is outside live MiniPlayer client area ${liveWin.width}x${liveWin.height} (rect=${JSON.stringify(rect)}, scale=${scale})`
    )
  }
  const res = runCaptureClient(gpui.binaries.captureExe, [
    '--client-click',
    String(liveWin.hwnd),
    String(gpui.pid),
    String(px),
    String(py)
  ])
  if (res.status !== 0) {
    throw new Error(`--client-click failed (${res.status}): ${res.stderr || res.stdout}`)
  }
  await sleep(160)
}

export function registerTests(suite) {
  suite.test({
    id: 'F11-T1-01',
    feature: 'F11',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['mini-player', 'forms', 'owned-surface', 'sync'],
    title: 'MiniPlayerWindow opens, cycles layout forms with distinct dimensions, syncs transport, and renders valid owned-surface PNG',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f11-t1-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Mini Sync.wav'), {
        title: 'Mini Sync',
        artist: 'Mini Artist',
        album: 'Mini Album',
        seconds: 15
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await startPlayback(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      await gpui.waitForElement('pb-mini', 10000)
      await gpui.clickElement('pb-mini')

      const miniWin = await gpui.waitUntil(
        () => findMiniWindow(gpui),
        'MiniPlayerWindow HWND opened'
      )

      const miniPng = join(workDir, 'mini-player.png')
      gpui.captureOwnedSurface(miniWin.hwnd, miniPng)
      ctx.assert.assertPngValid(miniPng)

      await clickOwnedElement(gpui, miniWin, 'mp-play')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Paused', 'Paused synced')
      await clickOwnedElement(gpui, miniWin, 'mp-play')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Playing synced')

      await revealMiniToolbar(gpui, miniWin)
      await clickOwnedElement(gpui, miniWin, 'mp-form-next')
      await sleep(300)
      const updated = gpui.listWindows().find((w) => w.hwnd === miniWin.hwnd)
      ctx.assert.ok(updated && (updated.width !== miniWin.width || updated.height !== miniWin.height))
    }
  })

  suite.test({
    id: 'F11-T1-02',
    feature: 'F11',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['mini-player', 'customizer', 'taskbar', 'persistence'],
    title: 'MiniPlayerCustomizer presets and miniPlayer.showInTaskbar setting persist across restart',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f11-t1-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Mini Customizer.wav'), {
        title: 'Mini Customizer',
        artist: 'Mini Artist',
        album: 'Mini Album',
        seconds: 15
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        miniPlayer: { showInTaskbar: false },
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await startPlayback(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await gpui.waitForElement('pb-mini', 10000)
      await gpui.clickElement('pb-mini')
      const miniWin = await waitMiniWindowGeometry(
        gpui,
        (_w, logical) => logical.width >= 200 && logical.height >= 60,
        'MiniPlayerWindow opened'
      )

      ctx.assert.ok(Boolean(gpui.readSession()?.track?.title), 'Expected active track before pausing')
      await clickOwnedElement(gpui, miniWin, 'mp-play')
      await gpui.waitUntil(
        () => gpui.readSession()?.transport === 'Paused',
        'MiniPlayer paused before opening MiniPlayerCustomizer'
      )
      ctx.assert.ok(Boolean(gpui.readSession()?.track?.title), 'Track remains loaded while paused')

      await revealMiniToolbar(gpui, miniWin)
      await clickOwnedElement(gpui, miniWin, 'mp-cust-open')
      const expandedMiniWin = await waitMiniWindowGeometry(
        gpui,
        (_w, logical) => logical.width >= 510 && logical.height >= 330,
        'MiniPlayerCustomizer expanded >= 510x330 logical'
      )
      await waitOwnedElement(gpui, 'mp-cust-done', expandedMiniWin, 10000)
      await clickOwnedElement(gpui, expandedMiniWin, 'mp-editor-tab-layout')
      await waitOwnedElement(gpui, 'mp-layout-compact', expandedMiniWin, 10000)
      await clickOwnedElement(gpui, expandedMiniWin, 'mp-layout-compact')
      const mpSettings = await gpui.waitUntil(() => {
        const mp = readSettings(profile.profileDir)?.miniPlayer
        const activeId = mp?.activeStyleId || 'aurora-glass'
        return mp?.profiles?.[activeId]?.layout?.preference === 'compact' ? mp : null
      }, 'MiniPlayer compact layout preference persisted')
      ctx.assert.equal(
        mpSettings.profiles[mpSettings.activeStyleId || 'aurora-glass']?.layout?.preference,
        'compact',
        'MiniPlayer compact layout preference persisted'
      )

      const liveExpandedMiniWin = findMiniWindow(gpui) || expandedMiniWin
      await clickOwnedElement(gpui, liveExpandedMiniWin, 'mp-cust-done')
      const compactMiniWin = await waitMiniWindowGeometry(
        gpui,
        (_w, logical) => logical.height < 250,
        'MiniPlayerCustomizer closed'
      )

      await revealMiniToolbar(gpui, compactMiniWin)
      await clickOwnedElement(gpui, compactMiniWin, 'mp-return-main')
      await gpui.waitUntil(() => !findMiniWindow(gpui), 'Returned to main window from MiniPlayer')
      await gpui.waitForElement('tb-settings', 10000)
      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-interface', 10000)
      await gpui.clickElement('settings-nav-interface')
      await gpui.waitUntil(
        () => gpui.readUi()?.settingsSection === 'interface',
        'settingsSection === interface'
      )
      await ensureElementVisibleInSettings(gpui, 'settings-mini-taskbar')
      await gpui.clickElement('settings-mini-taskbar')
      await gpui.waitUntil(
        () => readSettings(profile.profileDir)?.miniPlayer?.showInTaskbar === true,
        'miniPlayer.showInTaskbar persisted as true'
      )
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const persisted = readSettings(profile.profileDir)
      ctx.assert.equal(persisted?.miniPlayer?.showInTaskbar, true)
      ctx.assert.equal(gpui2.readUi()?.pid, gpui2.pid)
    }
  })

  suite.test({
    id: 'F11-T1-03',
    feature: 'F11',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['desktop-lyrics', 'vertical', 'click-through', 'persistence'],
    title: 'DesktopLyricsWindow supports vertical layout (writingMode: vertical) and desktop-locked toggle persists across restart',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f11-t1-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Desktop Lyric.wav'), {
        title: 'Desktop Lyric',
        artist: 'Lyricist',
        album: 'Desktop Album',
        seconds: 15
      })
      ctx.fixtures.writeLrcFixture(join(profile.musicDir, 'Desktop Lyric.lrc'), [
        '[00:00.50]Floating desktop lyric line one',
        '[00:03.00]Floating desktop lyric line two'
      ])
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        desktopLyrics: {
          enabled: true,
          writingMode: 'vertical',
          windowWidth: 176,
          windowHeight: 610,
          locked: false
        },
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await startPlayback(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      let dlWin = findDesktopLyricsWindow(gpui)
      if (!dlWin) {
        await gpui.waitForElement('pb-dlyrics', 10000)
        await gpui.clickElement('pb-dlyrics')
        dlWin = await gpui.waitUntil(
          () => findDesktopLyricsWindow(gpui),
          'DesktopLyricsWindow opened'
        )
      }

      const verticalPng = join(workDir, 'desktop-lyrics-vertical.png')
      gpui.captureOwnedSurface(dlWin.hwnd, verticalPng)
      ctx.assert.assertPngValid(verticalPng)
      ctx.assert.ok(
        dlWin.height > dlWin.width,
        `Expected vertical DesktopLyricsWindow height > width, got ${dlWin.width}x${dlWin.height}`
      )

      await gpui.clickElement('tb-settings')
      await gpui.waitForElement('settings-nav-lyrics', 10000)
      await gpui.clickElement('settings-nav-lyrics')
      await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'lyrics', 'settingsSection === lyrics')
      await ensureElementVisibleInSettings(gpui, 'desktop-locked')
      await gpui.clickElement('desktop-locked')
      await gpui.waitUntil(
        () => readSettings(profile.profileDir)?.desktopLyrics?.locked === true,
        'desktopLyrics.locked persisted true'
      )
      await gpui.clickElement('desktop-locked')
      await gpui.waitUntil(
        () => readSettings(profile.profileDir)?.desktopLyrics?.locked === false,
        'desktopLyrics.locked persisted false'
      )
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const persisted = readSettings(profile.profileDir)
      ctx.assert.equal(persisted?.desktopLyrics?.writingMode, 'vertical')
      ctx.assert.equal(persisted?.desktopLyrics?.locked, false)
      ctx.assert.equal(gpui2.readUi()?.pid, gpui2.pid)
    }
  })

  suite.test({
    id: 'F11-T1-04',
    feature: 'F11',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['mini-player', 'live-stream', 'seek-disable', 'show-remaining', 'persistence', 'bridge-pcm'],
    title: 'MiniPlayer persists showRemaining across restart and disables mp-seek on live ICY radio streams',
    timeoutMs: 120000,
    async fn(ctx) {
      const radio = await createRadioIcyServer(ctx, {
        initialStreamTitle: 'Mini Live Show',
        seconds: 45,
        icyChunkCount: 700,
        chunkIntervalMs: 30
      })
      const workDir = ctx.allocateDir('f11-t1-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Mini Remaining.wav'), {
        title: 'Mini Remaining',
        artist: 'Mini Artist',
        album: 'Mini Album',
        seconds: 25,
        allowNonZeroOfflineOnly: true,
        amplitude: 0.25
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0.8
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: radio.env
      })
      await waitLibraryReady(gpui, 1)
      await startPlayback(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      await gpui.waitForElement('pb-mini', 10000)
      await gpui.clickElement('pb-mini')
      const miniWin = await gpui.waitUntil(() => findMiniWindow(gpui), 'MiniPlayer opened')
      const seekRect = await waitOwnedElement(gpui, 'mp-seek', miniWin, 10000)

      // Toggle remaining time via mp-time-trailing (or trailing label immediately right of mp-seek)
      const trailingRect = getOwnedElementRect(gpui, 'mp-time-trailing')
      const logical = getMiniLogicalSize(gpui, miniWin)
      const tx = trailingRect
        ? trailingRect[0] + trailingRect[2] / 2
        : Math.min(logical.width - 10, seekRect[0] + seekRect[2] + 18)
      const ty = trailingRect ? trailingRect[1] + trailingRect[3] / 2 : seekRect[1] + seekRect[3] / 2
      await clickOwnedPoint(gpui, miniWin, tx, ty, 'mp-time-trailing')
      await gpui.waitUntil(
        () =>
          readSettings(profile.profileDir)?.miniPlayer?.showRemaining === true ||
          gpui.readSession()?.miniPlayerState?.showRemaining === true,
        'MiniPlayer showRemaining toggled true',
        10000
      )
      await gpui.close()

      // Restart and verify showRemaining persisted, then test live radio seek-disable in MiniPlayer
      const gpui2 = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: radio.env
      })
      ctx.assert.equal(readSettings(profile.profileDir)?.miniPlayer?.showRemaining, true)

      await openRadioPage(gpui2)
      await enableAllowHttpStreams(gpui2)
      await gpui2.clickElement('rp-name-in')
      await gpui2.typeText('Mini Live FM')
      await gpui2.clickElement('rp-url-in')
      await gpui2.typeText(`${radio.baseUrl}/live.wav`)
      await gpui2.clickElement('rp-add-station')
      await gpui2.waitForElement('rp-play-st-0', 15000)
      await gpui2.clickElement('rp-play-st-0')
      await gpui2.waitUntil(() => gpui2.readSession()?.transport === 'Playing', 'Mini live radio playing', 20000)
      await gpui2.verifyBridgePcm({ timeoutMs: 8000 })

      await gpui2.waitForElement('pb-mini', 10000)
      await gpui2.clickElement('pb-mini')
      const liveMiniWin = await gpui2.waitUntil(() => findMiniWindow(gpui2), 'MiniPlayer opened for live stream')
      const liveSeekRect = await waitOwnedElement(gpui2, 'mp-seek', liveMiniWin, 10000)

      const before = gpui2.readSession()
      const posBefore = before?.native?.position ?? before?.position ?? 0
      const t0 = Date.now()
      await clickOwnedPoint(
        gpui2,
        liveMiniWin,
        liveSeekRect[0] + liveSeekRect[2] * 0.85,
        liveSeekRect[1] + liveSeekRect[3] / 2,
        'mp-seek live click'
      )
      await dragOwnedPoints(
        gpui2,
        liveMiniWin,
        liveSeekRect[0] + liveSeekRect[2] * 0.2,
        liveSeekRect[1] + liveSeekRect[3] / 2,
        liveSeekRect[0] + liveSeekRect[2] * 0.9,
        liveSeekRect[1] + liveSeekRect[3] / 2,
        'mp-seek live drag'
      )
      await sleep(250)
      const after = gpui2.readSession()
      const posAfter = after?.native?.position ?? after?.position ?? 0
      const elapsed = (Date.now() - t0) / 1000
      ctx.assert.equal(after?.transport, 'Playing')
      ctx.assert.ok(
        posAfter >= posBefore - 0.15 && posAfter - posBefore <= elapsed + 1.5,
        `MiniPlayer mp-seek must not jump on live radio (before=${posBefore.toFixed(2)}s, after=${posAfter.toFixed(2)}s)`
      )

      const miniLivePng = join(workDir, 'mini-live.png')
      gpui2.captureOwnedSurface(liveMiniWin.hwnd, miniLivePng)
      ctx.assert.assertPngValid(miniLivePng)
    }
  })

  suite.test({
    id: 'F11-T1-05',
    feature: 'F11',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['tray-player', 'owned-surface', 'tray-event'],
    title: 'TrayPlayerWindow opens via tray click event, renders valid owned-surface PNG, and keeps main PID alive',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f11-t1-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { softwareVolume: 0 })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui.trayEvent('click')

      const trayWin = await gpui.waitUntil(() => {
        const wins = gpui.listWindows()
        return wins.find((w) => w.hwnd !== gpui.hwnd && w.visible !== false && w.title !== 'Twilight Echo Tray') || null
      }, 'TrayPlayerWindow HWND opened')
      ctx.assert.ok(trayWin.width > 100 && trayWin.height > 80)

      const trayPng = join(workDir, 'tray-player.png')
      gpui.captureOwnedSurface(trayWin.hwnd, trayPng)
      ctx.assert.assertPngValid(trayPng)
      ctx.assert.equal(gpui.readUi()?.pid, gpui.pid)
    }
  })

  suite.test({
    id: 'F11-T2-01',
    feature: 'F11',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['quit', 'lifecycle', 'teardown', 'companion'],
    title: 'Quitting main window with MiniPlayerWindow open tears down all companion HWNDs cleanly with zero orphans',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f11-t2-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Quit Teardown.wav'), {
        title: 'Quit Teardown',
        artist: 'Mini Artist',
        album: 'Mini Album',
        seconds: 15
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        closeWindowBehavior: 'quit',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await startPlayback(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await gpui.waitForElement('pb-mini', 10000)
      await gpui.clickElement('pb-mini')
      await gpui.waitUntil(
        () => Boolean(findMiniWindow(gpui)),
        'MiniPlayer opened'
      )

      await gpui.close()
      ctx.assert.equal(
        gpui.listWindows().filter((w) => w.visible !== false).length,
        0,
        'All companion windows must be destroyed on quit'
      )
    }
  })

  suite.test({
    id: 'F11-T2-02',
    feature: 'F11',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['offscreen', 'clamping', 'geometry'],
    title: 'Off-screen saved DesktopLyrics and MiniPlayer coordinates clamp safely inside visible work area',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f11-t2-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Offscreen Clamp.wav'), {
        title: 'Offscreen Clamp',
        artist: 'Mini Artist',
        album: 'Mini Album',
        seconds: 15
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        miniPlayer: { windowX: 99999, windowY: 99999 },
        desktopLyrics: { windowX: -50000, windowY: -50000 },
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await startPlayback(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await gpui.waitForElement('pb-mini', 10000)
      await gpui.clickElement('pb-mini')
      const miniWin = await gpui.waitUntil(
        () => findMiniWindow(gpui),
        'MiniPlayer opened with clamped coordinates'
      )
      ctx.assert.ok(
        miniWin.x >= -32 && miniWin.x < 8000 && miniWin.y >= -32 && miniWin.y < 8000,
        `MiniPlayer coordinates must clamp on-screen, got (${miniWin.x}, ${miniWin.y})`
      )

      await gpui.waitForElement('pb-dlyrics', 10000)
      await gpui.clickElement('pb-dlyrics')
      const dlWin = await gpui.waitUntil(
        () => findDesktopLyricsWindow(gpui, [miniWin.hwnd]),
        'DesktopLyrics opened with clamped coordinates'
      )
      ctx.assert.ok(
        dlWin.x >= -32 && dlWin.x < 8000 && dlWin.y >= -32 && dlWin.y < 8000,
        `DesktopLyrics coordinates must clamp on-screen, got (${dlWin.x}, ${dlWin.y})`
      )
    }
  })

  suite.test({
    id: 'F11-T2-03',
    feature: 'F11',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['desktop-lyrics', 'overflow', 'layout'],
    title: 'Long unbroken 120-char lyric string renders safely inside DesktopLyricsWindow without unbounded width',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f11-t2-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const longToken = 'SupercalifragilisticexpialidociousLyricLineThatContainsOverOneHundredAndTwentyUnbrokenCharactersWithoutAnyWhitespaceAtAll123456'
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Long Lyric.wav'), {
        title: 'Long Lyric',
        artist: 'Overflow Artist',
        album: 'Overflow Album',
        seconds: 15
      })
      ctx.fixtures.writeLrcFixture(join(profile.musicDir, 'Long Lyric.lrc'), [
        `[00:00.50]${longToken}`
      ])
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await startPlayback(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await gpui.waitForElement('pb-dlyrics', 10000)
      await gpui.clickElement('pb-dlyrics')

      const dlWin = await gpui.waitUntil(
        () => findDesktopLyricsWindow(gpui),
        'DesktopLyricsWindow opened'
      )
      ctx.assert.ok(dlWin.width > 0 && dlWin.width <= 1920, `DesktopLyricsWindow width must stay bounded, got ${dlWin.width}`)
      ctx.assert.ok(dlWin.height > 0 && dlWin.height <= 1080, `DesktopLyricsWindow height must stay bounded, got ${dlWin.height}`)
      const pngPath = join(workDir, 'desktop-lyrics-long.png')
      gpui.captureOwnedSurface(dlWin.hwnd, pngPath)
      ctx.assert.assertPngValid(pngPath)
      ctx.assert.equal(gpui.readUi()?.pid, gpui.pid)

      await gpui.clickElement('pb-dlyrics')
      await gpui.waitUntil(
        () => !gpui.listWindows().some((w) => w.hwnd === dlWin.hwnd && w.visible !== false),
        'DesktopLyricsWindow closed cleanly via pb-dlyrics toggle'
      )
    }
  })

  suite.test({
    id: 'F11-T2-04',
    feature: 'F11',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['mini-player', 'shortcuts', 'tray-player', 'live-stream', 'seek-disable', 'bridge-pcm'],
    title: 'MiniPlayer keyboard shortcuts control transport/seek/volume/mute/favorite/close and TrayPlayer blocks scrub on live stream',
    timeoutMs: 120000,
    async fn(ctx) {
      const radio = await createRadioIcyServer(ctx, {
        initialStreamTitle: 'Tray Live Show',
        seconds: 45,
        icyChunkCount: 700,
        chunkIntervalMs: 30
      })
      const workDir = ctx.allocateDir('f11-t2-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Shortcut Track 1.wav'), {
        title: 'Shortcut Track 1',
        artist: 'Key Artist',
        album: 'Key Album',
        seconds: 30
      })
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Shortcut Track 2.wav'), {
        title: 'Shortcut Track 2',
        artist: 'Key Artist',
        album: 'Key Album',
        seconds: 30
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0.6
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: radio.env,
        foreground: true
      })
      await waitLibraryReady(gpui, 2)
      await startPlayback(gpui, 0)
      const firstTitle = gpui.readSession()?.track?.title
      ctx.assert.ok(firstTitle)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      await gpui.waitForElement('pb-mini', 10000)
      await gpui.clickElement('pb-mini')
      const miniWin = await gpui.waitUntil(() => findMiniWindow(gpui), 'MiniPlayer opened')

      // Space: Playing -> Paused -> Playing
      ctx.gpui.sendForegroundHotkey(miniWin.hwnd, 'Space')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Paused', 'Space paused MiniPlayer')
      ctx.gpui.sendForegroundHotkey(miniWin.hwnd, 'Space')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Space resumed MiniPlayer')

      // ArrowRight / ArrowLeft: +5s / -5s seek
      const pos0 = gpui.readSession()?.position ?? 0
      ctx.gpui.sendForegroundHotkey(miniWin.hwnd, 'Right')
      await gpui.waitUntil(() => (gpui.readSession()?.position ?? 0) >= pos0 + 3.0, 'ArrowRight sought forward')
      const posHigh = gpui.readSession()?.position ?? pos0 + 5
      ctx.gpui.sendForegroundHotkey(miniWin.hwnd, 'Left')
      await gpui.waitUntil(() => (gpui.readSession()?.position ?? 99) <= posHigh - 2.0, 'ArrowLeft sought backward')

      // Ctrl+ArrowRight / Ctrl+ArrowLeft: next / previous track
      ctx.gpui.sendForegroundHotkey(miniWin.hwnd, 'Ctrl+Right')
      await gpui.waitUntil(
        () => gpui.readSession()?.track?.title && gpui.readSession().track.title !== firstTitle,
        'Ctrl+ArrowRight switched to next track'
      )
      ctx.gpui.sendForegroundHotkey(miniWin.hwnd, 'Ctrl+Left')
      await gpui.waitUntil(
        () => gpui.readSession()?.track?.title === firstTitle,
        'Ctrl+ArrowLeft returned to first track'
      )

      // ArrowUp / ArrowDown: volume change
      const vol0 = gpui.readSession()?.volume ?? 0.6
      ctx.gpui.sendForegroundHotkey(miniWin.hwnd, 'Up')
      await gpui.waitUntil(() => (gpui.readSession()?.volume ?? vol0) > vol0 + 0.01, 'ArrowUp raised volume')
      const volUp = gpui.readSession()?.volume ?? vol0
      ctx.gpui.sendForegroundHotkey(miniWin.hwnd, 'Down')
      await gpui.waitUntil(() => (gpui.readSession()?.volume ?? 99) < volUp - 0.01, 'ArrowDown lowered volume')

      // M: mute toggle, then unmute
      ctx.gpui.sendForegroundHotkey(miniWin.hwnd, 'M')
      await gpui.waitUntil(() => (gpui.readSession()?.volume ?? 1) === 0, 'M muted volume')
      ctx.gpui.sendForegroundHotkey(miniWin.hwnd, 'M')
      await gpui.waitUntil(() => (gpui.readSession()?.volume ?? 0) > 0.1, 'M restored volume')

      // L: favorite toggle
      const fav0 = Boolean(gpui.readSession()?.favorite)
      ctx.gpui.sendForegroundHotkey(miniWin.hwnd, 'L')
      await gpui.waitUntil(() => Boolean(gpui.readSession()?.favorite) !== fav0, 'L toggled favorite')

      // Escape: returns to main window
      ctx.gpui.sendForegroundHotkey(miniWin.hwnd, 'Escape')
      await gpui.waitUntil(() => !findMiniWindow(gpui), 'Escape returned from MiniPlayer to main window')

      // TrayPlayer is_live seek-disable on live radio stream
      await openRadioPage(gpui)
      await enableAllowHttpStreams(gpui)
      await gpui.clickElement('rp-name-in')
      await gpui.typeText('Tray Live FM')
      await gpui.clickElement('rp-url-in')
      await gpui.typeText(`${radio.baseUrl}/live.wav`)
      await gpui.clickElement('rp-add-station')
      await gpui.waitForElement('rp-play-st-0', 15000)
      await gpui.clickElement('rp-play-st-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Tray live radio playing', 20000)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      await gpui.trayEvent('click')
      const trayWin = await gpui.waitUntil(
        () =>
          gpui
            .listWindows()
            .find((w) => w.hwnd !== gpui.hwnd && w.visible !== false && w.title !== 'Twilight Echo Tray') || null,
        'TrayPlayerWindow opened on live radio'
      )
      const trayPng = join(workDir, 'tray-live.png')
      gpui.captureOwnedSurface(trayWin.hwnd, trayPng, {
        foreground: true,
        captureMethod: 'copyFromScreen',
        focus: false
      })
      ctx.assert.assertPngValid(trayPng)

      // Attempt click/drag across TrayPlayer scrub rail area (~42% vertical height)
      const trayLogical = getMiniLogicalSize(gpui, trayWin)
      const scrubY = Math.round(trayLogical.height * 0.42)
      const before = gpui.readSession()
      const posBefore = before?.native?.position ?? before?.position ?? 0
      const t0 = Date.now()
      await clickOwnedPoint(gpui, trayWin, trayLogical.width * 0.85, scrubY, 'tray-scrub live click', true)
      await dragOwnedPoints(
        gpui,
        trayWin,
        trayLogical.width * 0.2,
        scrubY,
        trayLogical.width * 0.88,
        scrubY,
        'tray-scrub live drag',
        true
      )
      await sleep(250)
      const after = gpui.readSession()
      const posAfter = after?.native?.position ?? after?.position ?? 0
      const elapsed = (Date.now() - t0) / 1000
      ctx.assert.equal(after?.transport, 'Playing')
      ctx.assert.ok(
        posAfter >= posBefore - 0.15 && posAfter - posBefore <= elapsed + 1.5,
        `TrayPlayer scrub must not jump on live radio (before=${posBefore.toFixed(2)}s, after=${posAfter.toFixed(2)}s)`
      )
    }
  })

  suite.test({
    id: 'F11-T2-05',
    feature: 'F11',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['rapid-toggle', 'hwnd-leak', 'stability'],
    title: 'Rapid open/close cycling of MiniPlayerWindow leaves zero leaked duplicate HWNDs',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f11-t2-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Rapid Cycle.wav'), {
        title: 'Rapid Cycle',
        artist: 'Mini Artist',
        album: 'Mini Album',
        seconds: 15
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await startPlayback(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await gpui.waitForElement('pb-mini', 10000)

      for (let i = 0; i < 3; i += 1) {
        await gpui.waitForElement('pb-mini', 10000)
        await gpui.clickElement('pb-mini')
        const miniWin = await gpui.waitUntil(() => findMiniWindow(gpui), `MiniPlayer opened cycle ${i}`)
        await revealMiniToolbar(gpui, miniWin)
        await clickOwnedElement(gpui, miniWin, 'mp-return-main')
        await gpui.waitUntil(() => !findMiniWindow(gpui), `MiniPlayer closed cycle ${i}`)
      }

      const openCompanions = gpui
        .listWindows()
        .filter((w) => w.hwnd !== gpui.hwnd && w.visible !== false && (w.title === 'Twilight Echo Mini Player' || (w.width >= 200 && w.height >= 60)))
      ctx.assert.equal(
        openCompanions.length,
        0,
        `Expected 0 companion HWNDs after rapid open/close cycling, got ${openCompanions.length}`
      )
    }
  })
}
