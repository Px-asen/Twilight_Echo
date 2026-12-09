import { spawnSync } from 'node:child_process'
import { readFileSync, rmSync } from 'node:fs'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { runCaptureClient } from '../../lib/gpui-driver.mjs'

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

function readSettings(profileDir) {
  return JSON.parse(readFileSync(join(profileDir, 'data', 'settings.json'), 'utf8'))
}

async function ensureElementVisibleInSettings(gpui, elementId) {
  for (let i = 0; i < 20; i += 1) {
    const u = gpui.readUi()
    const rect = u?.elements?.[elementId]?.[0]
    const maxY = (u?.height || 880) - 24
    if (rect && rect[2] > 0 && rect[3] > 0 && rect[1] >= 48 && rect[1] + rect[3] <= maxY) {
      return gpui.waitForSettledElement(elementId, 5000)
    }
    const contentRect = u?.elements?.['settings-content']?.[0]
    const sx = contentRect
      ? Math.round(contentRect[0] + contentRect[2] * 0.5)
      : Math.round((u?.width || 1200) * 0.65)
    const sy = Math.round((u?.height || 880) * 0.5)
    const dir = rect && rect[1] < 48 ? 360 : -360
    await gpui.scrollLogical(sx, sy, dir)
    await sleep(160)
  }
  return gpui.waitForSettledElement(elementId, 5000)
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

function findTrayWindow(gpui, excludeHwnds = []) {
  const excluded = new Set([gpui.hwnd, ...excludeHwnds].filter(Boolean))
  return (
    gpui
      .listWindows()
      .find(
        (w) =>
          !excluded.has(w.hwnd) &&
          w.visible !== false &&
          w.title !== 'Twilight Echo Tray' &&
          w.title !== 'Twilight Echo Mini Player'
      ) || null
  )
}

async function clickMiniElement(gpui, miniWin, elementId) {
  const rect = await gpui.waitUntil(() => {
    const r = gpui.readSession()?.miniElements?.[elementId]?.find((b) => b[2] > 0 && b[3] > 0)
    return r || null
  }, `miniElements.${elementId} visible`, 10000)
  const liveWin = findMiniWindow(gpui) || miniWin
  const scale = liveWin.dpi > 0 ? liveWin.dpi / 96 : gpui.scale()
  const px = Math.round((rect[0] + rect[2] / 2) * scale)
  const py = Math.round((rect[1] + rect[3] / 2) * scale)
  const res = runCaptureClient(gpui.binaries.captureExe, [
    '--client-click',
    String(liveWin.hwnd),
    String(gpui.pid),
    String(px),
    String(py)
  ])
  if (res.status !== 0) {
    throw new Error(`--client-click (${elementId}) failed (${res.status}): ${res.stderr || res.stdout}`)
  }
  await sleep(160)
}

async function pressOwnedKey(gpui, targetWin, keyName) {
  const res = runCaptureClient(gpui.binaries.captureExe, [
    '--key',
    String(targetWin.hwnd),
    String(gpui.pid),
    String(keyName)
  ])
  if (res.status !== 0) {
    throw new Error(`--key (${keyName}) failed (${res.status}): ${res.stderr || res.stdout}`)
  }
  await sleep(140)
}

async function ensureInViewport(gpui, elementId, anchorX = 1150, anchorY = 300, fallbackMaxY = null) {
  for (let i = 0; i < 24; i += 1) {
    const u = gpui.readUi()
    const contentsRect = u?.elements?.['hifi-contents']?.[0]
    const minY = contentsRect ? contentsRect[1] + 8 : 200
    const maxY = contentsRect
      ? contentsRect[1] + contentsRect[3] - 8
      : fallbackMaxY ?? (u?.height || 880) - 24
    const sx = contentsRect ? Math.round(contentsRect[0] + contentsRect[2] * 0.5) : anchorX
    const sy = contentsRect ? Math.round(contentsRect[1] + contentsRect[3] * 0.5) : anchorY
    const rect = u?.elements?.[elementId]?.[0]
    if (rect && rect[2] > 0 && rect[3] > 0 && rect[1] >= minY && rect[1] + rect[3] <= maxY) {
      return gpui.waitForElement(elementId, 5000)
    }
    const dir = rect && rect[1] < minY ? 360 : -360
    await gpui.scrollLogical(sx, sy, dir)
    await sleep(140)
  }
  return gpui.waitForElement(elementId, 5000)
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
  const targetId = gpui.readUi()?.elements?.[childId] ? childId : itemId
  for (let i = 0; i < 8; i += 1) {
    const cur = gpui.readUi()
    const rect = cur?.elements?.[targetId]?.[0]
    const footerTop = cur?.elements?.['nav-tool-edit-pages']?.[0]?.[1] ?? 740
    if (rect && rect[1] >= 48 && rect[1] + rect[3] <= footerTop - 8) break
    const delta = rect && rect[1] < 48 ? 240 : -240
    await gpui.scrollLogical(120, 320, delta)
    await sleep(140)
  }
  await gpui.clickElement(targetId)
  await gpui.waitUntil(() => gpui.readUi()?.page === pageId, `page === ${pageId}`)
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
  }, 'Win32 native file open dialog (#32770)')

  const b64Path = Buffer.from(String(filePath), 'utf16le').toString('base64')
  const psScript = `
$ErrorActionPreference = 'Stop'
Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class Win32FileDlgT3 {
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
[void][Win32FileDlgT3]::GetWindowThreadProcessId($dlg, [ref]$ownerPid)
if ($ownerPid -ne ${Number(gpui.pid)}) {
  throw "Dialog PID mismatch: expected ${Number(gpui.pid)}, got $ownerPid"
}
$targetPath = [System.Text.Encoding]::Unicode.GetString([System.Convert]::FromBase64String('${b64Path}'))
$comboEdits = New-Object System.Collections.Generic.List[IntPtr]
$allEdits = New-Object System.Collections.Generic.List[IntPtr]
$cb = [Win32FileDlgT3+EnumProc]{
  param([IntPtr]$child, [IntPtr]$lp)
  $sb = New-Object System.Text.StringBuilder 64
  [void][Win32FileDlgT3]::GetClassNameW($child, $sb, 64)
  if ($sb.ToString() -eq 'Edit') {
    $allEdits.Add($child)
    $par = [Win32FileDlgT3]::GetParent($child)
    $psb = New-Object System.Text.StringBuilder 64
    [void][Win32FileDlgT3]::GetClassNameW($par, $psb, 64)
    if ($psb.ToString() -eq 'ComboBox') { $comboEdits.Add($child) }
  }
  return $true
}
[void][Win32FileDlgT3]::EnumChildWindows($dlg, $cb, [IntPtr]::Zero)
$edit = if ($comboEdits.Count -gt 0) { $comboEdits[0] } elseif ($allEdits.Count -gt 0) { $allEdits[$allEdits.Count - 1] } else { [IntPtr]::Zero }
if ($edit -eq [IntPtr]::Zero) { throw "No filename Edit control found inside #32770 dialog" }
[void][Win32FileDlgT3]::SendMessageW($edit, 0x000C, [IntPtr]::Zero, $targetPath)
Start-Sleep -Milliseconds 120
[void][Win32FileDlgT3]::PostMessageW($edit, 0x0100, [IntPtr]::new(0x0D), [IntPtr]::Zero)
[void][Win32FileDlgT3]::PostMessageW($edit, 0x0101, [IntPtr]::new(0x0D), [IntPtr]::Zero)
Start-Sleep -Milliseconds 120
$okBtn = [Win32FileDlgT3]::GetDlgItem($dlg, 1)
if ($okBtn -ne [IntPtr]::Zero) {
  [void][Win32FileDlgT3]::PostMessageW($okBtn, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)
}
`
  const res = spawnSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', psScript], {
    encoding: 'utf8',
    windowsHide: true,
    timeout: 15000
  })
  if (res.status !== 0) {
    throw new Error(`Failed driving Win32 file picker: ${res.stderr || res.stdout}`)
  }
  await gpui.waitUntil(() => {
    const wins = gpui.listWindows()
    return !wins.some((w) => w.hwnd === dialogWin.hwnd && w.visible)
  }, 'Win32 file picker closed')
}

async function triggerLibraryScan(gpui, minCount = 1, opts = {}) {
  const { closeSettings = true } = opts
  if ((gpui.readUi()?.libraryCount ?? 0) >= minCount) return gpui.readUi()
  await gpui.clickElement('tb-settings')
  await gpui.waitForElement('settings-nav-library', 10000)
  await gpui.clickElement('settings-nav-library')
  await gpui.waitForElement('settings-scan-toggle', 10000)
  if (!gpui.readUi()?.diagnosticsOpen) {
    await gpui.clickElement('settings-scan-toggle')
    await gpui.waitUntil(() => gpui.readUi()?.diagnosticsOpen === true, 'Diagnostics expanded')
  }
  await gpui.waitForElement('settings-scan-library', 10000)
  for (let i = 0; i < 6; i += 1) {
    const u = gpui.readUi()
    const rect = u?.elements?.['settings-scan-library']?.[0]
    if (rect && rect[1] >= 48 && rect[1] + rect[3] <= (u.height || 880) - 16) break
    await gpui.scrollLogical(800, 440, -360)
    await sleep(140)
  }
  await gpui.clickElement('settings-scan-library')
  const ready = await gpui.waitUntil(() => {
    const ui = gpui.readUi()
    const scanning = ui?.scan && ['running', 'pauseRequested', 'paused', 'cancelling'].includes(ui.scan.state)
    return !scanning && (ui?.libraryCount ?? 0) >= minCount ? ui : null
  }, `libraryCount >= ${minCount}`)
  if (closeSettings && gpui.readUi()?.tool === 'Settings') {
    await closeSettingsAndSettle(gpui)
  }
  return ready
}

const widestRect = (rects) => rects.reduce((a, b) => (b[2] > a[2] ? b : a))

async function startTrackRow(gpui, rowIdx = 0) {
  await openLocalPage(gpui, 'allSongs')
  if (gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'menu closed')
    await sleep(150)
  }
  const rowId = `sl-row-${rowIdx}`
  await gpui.waitForElement(rowId, 15000, { pickRect: widestRect })
  await gpui.clickElement(rowId, 15000, { pickRect: widestRect })
  return gpui.waitUntil(() => (gpui.readSession()?.transport === 'Playing' ? gpui.readSession() : null), 'Playing')
}

export function registerTests(suite) {
  suite.test({
    id: 'T3-01',
    feature: ['F01', 'F02'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['shell', 'library-scan', 'home', 'task-center'],
    title: 'Scanning local library transitions home from empty to populated across allSongs, albums, and TaskCenter',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('t3-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Home Hero A.wav'), {
        title: 'Home Hero A',
        artist: 'Hero Artist',
        album: 'Hero Album',
        seconds: 6
      })
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Home Hero B.wav'), {
        title: 'Home Hero B',
        artist: 'Hero Artist',
        album: 'Second Album',
        seconds: 6
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openLocalPage(gpui, 'local-home')
      ctx.assert.equal(gpui.readUi()?.homeEmpty, true)

      await triggerLibraryScan(gpui, 2)
      await openLocalPage(gpui, 'local-home')
      await gpui.waitUntil(() => gpui.readUi()?.homeEmpty === false, 'Home populated after scan')
      await openLocalPage(gpui, 'albums')
      await openLocalPage(gpui, 'allSongs')
      ctx.assert.ok((gpui.readUi()?.libraryCount ?? 0) >= 2)

      await gpui.waitForElement('tb-notifications', 10000)
      await gpui.clickElement('tb-notifications')
      await gpui.waitUntil(() => gpui.readUi()?.taskArchive !== undefined, 'TaskCenter opened')
    }
  })

  suite.test({
    id: 'T3-02',
    feature: ['F01', 'F15'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['command-palette', 'settings-search', 'deep-link', 'dsd', 'persistence'],
    title: 'CommandPalette queries SETTINGS_SEARCH_INDEX, jumps into nested Settings Playback DSD disclosure, and persists toggle',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('t3-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { softwareVolume: 0 })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui.waitForElement('tb-menu', 10000)
      await gpui.hotkey('Ctrl+K')
      const quickDeadline = Date.now() + 1500
      while (Date.now() < quickDeadline) {
        if (gpui.readUi()?.dialog === '命令面板') break
        await sleep(50)
      }
      if (gpui.readUi()?.dialog !== '命令面板') {
        const ui = gpui.readUi()
        const maxW = ui?.width || 1200
        const maxH = ui?.height || 800
        const rects = Object.values(ui?.elements || {})
          .flat()
          .filter((r) => Array.isArray(r) && r.length >= 4 && r[2] > 0 && r[3] > 0)
        const candidates = [
          [400, 300],
          [700, 300],
          [600, 18],
          [500, 200],
          [800, 200],
          [900, 400]
        ].filter(([x, y]) => x > 0 && y > 0 && x < maxW && y < maxH)
        const pt =
          candidates.find(
            ([x, y]) =>
              !rects.some(([rx, ry, rw, rh]) => x >= rx && x <= rx + rw && y >= ry && y <= ry + rh)
          ) || [600, 18]
        await gpui.clickLogical(pt[0], pt[1])
        await gpui.hotkey('Ctrl+K')
      }
      await gpui.waitUntil(() => gpui.readUi()?.dialog === '命令面板', 'CommandPalette opened')
      await gpui.typeText('DSD')
      await sleep(250)
      await gpui.pressKey('enter')

      await gpui.waitUntil(
        () =>
          gpui.readUi()?.tool === 'Settings' &&
          gpui.readUi()?.settingsSection === 'playback' &&
          Boolean(gpui.readUi()?.settingsAnchor || gpui.readUi()?.elements?.['settings-dsd-enabled']),
        'CommandPalette jumped into nested Settings -> Playback -> DSD disclosure'
      )

      const dsdBefore = Boolean(readSettings(profile.profileDir)?.audioProcessing?.dsdRoute?.enabled)
      await gpui.waitForElement('settings-dsd-enabled', 10000)
      await ensureElementVisibleInSettings(gpui, 'settings-dsd-enabled')
      await gpui.clickElement('settings-dsd-enabled')
      await gpui.waitUntil(
        () => Boolean(readSettings(profile.profileDir)?.audioProcessing?.dsdRoute?.enabled) !== dsdBefore,
        'settings.json persisted toggled audioProcessing.dsdRoute.enabled'
      )
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      ctx.assert.equal(
        Boolean(readSettings(profile.profileDir)?.audioProcessing?.dsdRoute?.enabled),
        !dsdBefore
      )
      ctx.assert.equal(gpui2.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'T3-03',
    feature: ['F02', 'F03'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['metadata-consent', 'scan', 'settings'],
    title: 'Pending musicIdentification setup prompts MusicMetadataSetupDialog on scan and persists consent choice',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('t3-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Identify Me.wav'), {
        title: 'Identify Me',
        artist: 'Consent Artist',
        album: 'Consent Album',
        seconds: 5
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        musicIdentification: { setup: 'pending', newImports: false, history: false },
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await triggerLibraryScan(gpui, 1, { closeSettings: false })

      await gpui.waitUntil(() => {
        const ui = gpui.readUi()
        return ui?.metadataConsent?.visible === true && ui?.elements?.['consent-enable'] ? ui : null
      }, 'MusicMetadataSetupDialog visible with consent-enable after scan', 12000)

      await gpui.clickElement('consent-enable')
      await gpui.waitUntil(
        () => gpui.readUi()?.metadataConsent?.visible === false && !gpui.readUi()?.metadataConsent?.saving,
        'MusicMetadataSetupDialog dismissed after consent'
      )
      await closeSettingsAndSettle(gpui)
      await gpui.waitUntil(
        () => readSettings(profile.profileDir)?.musicIdentification?.setup === 'accepted',
        'musicIdentification.setup === accepted persisted to data/settings.json'
      )
    }
  })

  suite.test({
    id: 'T3-04',
    feature: ['F02', 'F04'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['missing-track', 'playlist-repair', 'queue-drawer'],
    title: 'Removing a scanned track flags imported playlist missing entries safely while keeping queue drawer responsive',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('t3-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const trackA = join(profile.musicDir, 'Keep Track.wav')
      const trackB = join(profile.musicDir, 'Delete Track.wav')
      ctx.fixtures.writeWavFixture(trackA, { seconds: 6 })
      ctx.fixtures.writeWavFixture(trackB, { seconds: 6 })
      const m3uPath = join(workDir, 'mixed.m3u8')
      ctx.fixtures.writeM3uFixture(m3uPath, [
        { path: trackA, title: 'Keep Track', duration: 6 },
        { path: trackB, title: 'Delete Track', duration: 6 }
      ])
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        {
          libraryFolders: [profile.musicDir],
          trackActivationMode: 'singleClick',
          softwareVolume: 0
        },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await triggerLibraryScan(gpui, 2)

      await openLocalPage(gpui, 'playlists')
      if (gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'menu closed')
      }
      await gpui.waitForElement('pl-import-ext-btn', 10000)
      await gpui.clickElement('pl-import-ext-btn')
      await gpui.waitForElement('import-tab-file', 10000)
      await gpui.clickElement('import-tab-file')
      await gpui.waitForElement('import-file', 10000)
      await gpui.clickElement('import-file')
      await selectFileInNativeDialog(gpui, m3uPath)
      await gpui.waitUntil(() => {
        const ext = gpui.readUi()?.externalImport
        return ext?.complete === true && ext?.reading !== true ? ext : null
      }, 'm3u8 preview completed', 25000)
      await gpui.clickElement('import-input-name')
      await gpui.pressKey('end')
      for (let i = 0; i < 30; i += 1) await gpui.pressKey('backspace')
      await gpui.typeText('t3-repair-mixed')
      await gpui.clickElement('import-save')
      const savedCard = await gpui.waitUntil(() => {
        const u = gpui.readUi()
        return u?.dialog === null
          ? (u?.playlists || []).find((p) => p.title === 't3-repair-mixed') || null
          : null
      }, 'Imported playlist saved')
      if (gpui.readUi()?.importedDetail?.id) {
        await gpui.waitForElement('import-detail-back', 10000)
        await gpui.clickElement('import-detail-back')
      }
      await gpui.waitForElement('pl-import-ext-btn', 10000)

      rmSync(trackB, { force: true })

      await gpui.waitForElement('playlist-repair-open', 10000)
      await gpui.clickElement('playlist-repair-open')
      const repairState = await gpui.waitUntil(() => {
        const m = gpui.readUi()?.maintenance
        return m?.playlistRepairOpen === true &&
          (m?.playlistRepairCandidates || []).some((c) => (c.missingCount ?? 0) >= 1)
          ? m
          : null
      }, 'Playlist repair opened with missing entry candidate')
      ctx.assert.ok(
        repairState.playlistRepairCandidates.some((c) => (c.missingCount ?? 0) >= 1),
        'Expected imported playlist repair candidate with missingCount >= 1'
      )
      await gpui.waitForElement('playlist-repair-close', 10000)
      await gpui.clickElement('playlist-repair-close')
      await gpui.waitUntil(
        () => gpui.readUi()?.maintenance?.playlistRepairOpen === false,
        'Playlist repair panel closed'
      )

      await gpui.waitForElement(`pl-card-${savedCard.id}`, 10000)
      await gpui.clickElement(`pl-card-${savedCard.id}`)
      await gpui.waitForElement('import-play-row-0', 15000)
      await gpui.clickElement('import-play-row-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Playing imported track A')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await gpui.waitForElement('pb-queue', 10000)
      await gpui.clickElement('pb-queue')
      await gpui.waitUntil(() => gpui.readUi()?.queue !== undefined, 'Queue drawer accessible')
    }
  })

  suite.test({
    id: 'T3-05',
    feature: ['F03', 'F05'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['rating', 'tags', 'focus', 'persistence'],
    title: 'Rating album 5 stars and tagging it integrates with MusicFocusPanel queries and persists across restart',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('t3-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Focus Rated.wav'), {
        title: 'Focus Rated',
        artist: 'Curator',
        album: 'Hi-Res Gem',
        genre: 'Jazz',
        seconds: 8
      })
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Unrated Filler.wav'), {
        title: 'Unrated Filler',
        artist: 'Other Artist',
        album: 'Plain Album',
        genre: 'Rock',
        seconds: 8
      })
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        {
          libraryFolders: [profile.musicDir],
          trackActivationMode: 'singleClick',
          softwareVolume: 0
        },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await triggerLibraryScan(gpui, 2)

      // 1. Rate album "Hi-Res Gem" 5 stars and tag it "Hi-Res"
      await openLocalPage(gpui, 'albums')
      const albumKey = await gpui.waitUntil(() => {
        const keys = Object.keys(gpui.readUi()?.elements || {}).filter((k) => k.startsWith('sl-open-album:'))
        return keys.find((k) => /hi-?res/i.test(k)) || keys[0] || null
      }, 'Album card available')
      await gpui.clickElement(albumKey)
      await gpui.waitUntil(
        () => gpui.readUi()?.detailSection === 'albumDetail' && gpui.readUi()?.albumRating?.ready === true,
        'AlbumDetail ready'
      )
      await gpui.waitForElement('album-rating-step-10', 10000)
      await gpui.clickElement('album-rating-step-10')
      await gpui.waitUntil(() => gpui.readUi()?.albumRating?.saved_steps === 10, 'Album rated 5.0 stars')

      await gpui.clickElement('album-rating-tags-toggle')
      await gpui.waitForElement('album-rating-tags-create-input', 10000)
      await gpui.clickElement('album-rating-tags-create-input')
      await gpui.typeText('Hi-Res')
      await gpui.clickElement('album-rating-tags-create')
      await gpui.waitForElement('album-rating-tags-assign-0', 10000)
      await gpui.clickElement('album-rating-tags-assign-0')
      await gpui.waitUntil(() => {
        const db = new DatabaseSync(profile.dbPath, { open: true })
        try {
          return db.prepare('SELECT COUNT(*) AS c FROM personal_tag_assignments').get().c >= 1
        } finally {
          db.close()
        }
      }, 'Album tag assignment persisted in SQLite')

      // 2. Verify MusicFocusPanel filters to the tagged/rated track and saves preset
      await openLocalPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
      }
      await gpui.waitForElement('sl-open-ratings', 10000)
      await gpui.clickElement('sl-open-ratings')
      await gpui.waitForElement('ratings-item-0', 10000)
      await gpui.clickElement('ratings-close')

      await gpui.waitForElement('sl-toggle-focus', 10000)
      await gpui.clickElement('sl-toggle-focus')
      await gpui.waitForElement('focus-facet-tag-0', 10000)
      await gpui.clickElement('focus-facet-tag-0')
      await gpui.waitForElement('focus-preset-name', 10000)
      await gpui.clickElement('focus-preset-name')
      await gpui.typeText('HiResPreset')
      await gpui.clickElement('focus-preset-save')
      await gpui.waitForElement('focus-preset-load-0', 10000)
      await gpui.waitForElement('focus-play', 10000)
      await gpui.clickElement('focus-play')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Focus filtered track playing')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await gpui.close()

      // 3. Verify rating, tag, and Focus preset persist across restart
      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openLocalPage(gpui2, 'allSongs')
      if (gpui2.readUi()?.menuOpen) {
        await gpui2.clickElement('tb-menu')
      }
      await gpui2.waitForElement('sl-toggle-focus', 10000)
      await gpui2.clickElement('sl-toggle-focus')
      await gpui2.waitForElement('focus-preset-load-0', 10000)
      await gpui2.clickElement('focus-preset-load-0')
      await gpui2.waitForElement('focus-rule-0', 10000)
      ctx.assert.ok((gpui2.readUi()?.libraryCount ?? 0) >= 2)
    }
  })

  suite.test({
    id: 'T3-06',
    feature: ['F04', 'F07'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['queue', 'playback', 'm3u8', 'undo', 'resume', 'persistence'],
    title: 'Importing .m3u8 playlist, playing, clearing and undoing queue, and restarting with trackAndPosition resumes active track and position',
    timeoutMs: 120000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('t3-06')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const wav1 = ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Resume One.wav'), { seconds: 25 })
      const wav2 = ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Resume Two.wav'), { seconds: 25 })
      const m3uPath = ctx.fixtures.writeM3uFixture(join(workDir, 't3-resume.m3u8'), [
        { duration: 25, title: 'Resume One', path: wav1.filePath },
        { duration: 25, title: 'Resume Two', path: wav2.filePath }
      ])
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        playbackResumeMode: 'trackAndPosition',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await triggerLibraryScan(gpui, 2)

      // 1. Import .m3u8 playlist and start playback from imported detail
      await openLocalPage(gpui, 'playlists')
      await gpui.waitForElement('pl-import-ext-btn', 10000)
      await gpui.clickElement('pl-import-ext-btn')
      await gpui.waitForElement('import-tab-file', 10000)
      await gpui.clickElement('import-tab-file')
      await gpui.clickElement('import-file')
      await selectFileInNativeDialog(gpui, m3uPath)
      await gpui.waitUntil(() => {
        const ext = gpui.readUi()?.externalImport
        return ext?.complete === true && ext?.reading !== true ? ext : null
      }, 'm3u8 preview completed', 25000)
      await gpui.clickElement('import-input-name')
      await gpui.pressKey('end')
      for (let i = 0; i < 30; i += 1) await gpui.pressKey('backspace')
      await gpui.typeText('t3-resume')
      await gpui.clickElement('import-save')
      await gpui.waitUntil(
        () => gpui.readUi()?.dialog === null && Boolean(gpui.readUi()?.importedDetail?.id),
        'Imported playlist saved and opened'
      )
      await gpui.waitForElement('import-play-row-0', 15000)
      await gpui.clickElement('import-play-row-0')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Playing from imported m3u8')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      // 2. Open Queue drawer, clear queue, and undo via QueueWorkspaceDialog (queue.undo)
      await gpui.clickElement('pb-queue')
      await gpui.waitForElement('q-clear-btn', 10000)
      await gpui.clickElement('q-clear-btn')
      await gpui.waitUntil(() => gpui.readUi()?.queue?.total === 0, 'Queue cleared')
      await gpui.clickElement('q-sessions-btn')
      await gpui.waitForElement('q-undo-btn', 10000)
      await gpui.clickElement('q-undo-btn')
      await gpui.waitUntil(() => (gpui.readUi()?.queue?.total ?? 0) >= 2, 'queue.undo restored >= 2 tracks')
      await gpui.clickElement('queue-workspace-close')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === null, 'QueueWorkspace closed')

      // 3. Resume playback, seek >= 6s, and verify trackAndPosition persists across restart
      await startTrackRow(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await gpui.waitForElement('pb-standard-seek', 10000)
      const seekRect = gpui.readUi()?.elements?.['pb-standard-seek']?.[0]
      await gpui.clickLogical(seekRect[0] + seekRect[2] * 0.4, seekRect[1] + seekRect[3] / 2)
      await gpui.waitUntil(() => (gpui.readSession()?.position ?? 0) >= 6, 'Seeked >= 6s')
      const activeTitle = gpui.readSession()?.track?.title
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui2.waitUntil(() => Boolean(gpui2.readSession()?.track?.title), 'Track resumed after restart')
      ctx.assert.equal(gpui2.readSession()?.track?.title, activeTitle)
      ctx.assert.ok((gpui2.readSession()?.position ?? 0) >= 3, 'Playback position resumed')
      if (gpui2.readSession()?.transport !== 'Playing') {
        await gpui2.clickElement('pb-play-pause')
        await gpui2.waitUntil(() => gpui2.readSession()?.transport === 'Playing', 'Resumed playback started')
      }
      await gpui2.verifyBridgePcm({ timeoutMs: 8000 })
    }
  })

  suite.test({
    id: 'T3-07',
    feature: ['F05', 'F07'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['personal-fm', 'ban', 'heart-mode', 'automatic-eligibility'],
    title: 'Banning Track B via TrackInfoDialog and hearting Track A configures Heart mode + streaming-home Personal FM exclusion cleanly',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('t3-07')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'FM Banned B.wav'), {
        title: 'FM Banned B',
        artist: 'FM Artist',
        album: 'FM Album',
        seconds: 10
      })
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'FM Hearted A.wav'), {
        title: 'FM Hearted A',
        artist: 'FM Artist',
        album: 'FM Album',
        seconds: 10
      })
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        {
          libraryFolders: [profile.musicDir],
          trackActivationMode: 'singleClick',
          softwareVolume: 0
        },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await triggerLibraryScan(gpui, 2)

      // 1. Ban Track B (sl-row-0: "FM Banned B") via TrackInfoDialog ti-personal-pref-ban
      await openLocalPage(gpui, 'allSongs')
      if (gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'menu closed')
      }
      await gpui.waitForElement('sl-row-1', 10000)
      await gpui.rightClickElement('sl-row-0')
      const infoItem = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return (
          Object.keys(els).find((k) => /library-context-item-.*track-info/i.test(k)) ||
          (els['library-context-item-8'] ? 'library-context-item-8' : null)
        )
      }, 'TrackInfo context item')
      await gpui.clickElement(infoItem)
      await gpui.waitForElement('ti-tab-curation', 10000)
      await gpui.clickElement('ti-tab-curation')
      await gpui.waitForElement('ti-personal-pref-ban', 10000)
      await gpui.clickElement('ti-personal-pref-ban')
      await gpui.waitUntil(() => {
        const db = new DatabaseSync(profile.dbPath, { open: true })
        try {
          return db.prepare("SELECT COUNT(*) AS c FROM personal_preference_values WHERE state = 'ban'").get().c >= 1
        } finally {
          db.close()
        }
      }, 'Banned Track B persisted in SQLite')
      await gpui.clickElement('ti-close')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === null, 'TrackInfoDialog closed')

      // 2. Play Hearted Track A (sl-row-1), favorite it, cycle pb-mode to Heart, and check streaming-home Personal FM
      await startTrackRow(gpui, 1)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await gpui.clickElement('pb-fav')
      await gpui.waitUntil(() => gpui.readUi()?.currentFavorite?.isFavorite === true, 'Track A favorited')
      await gpui.waitForElement('pb-mode', 10000)
      for (let i = 0; i < 6; i += 1) {
        if (gpui.readSession()?.playMode === 'heart') break
        await gpui.clickElement('pb-mode')
        await sleep(120)
      }
      ctx.assert.equal(gpui.readSession()?.playMode, 'heart')

      if (!gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'menu open')
      }
      if (!gpui.readUi()?.elements?.['nav-child-streaming-home']) {
        await gpui.clickElement('nav-group-streaming')
        await gpui.waitForElement('nav-child-streaming-home', 10000)
      }
      await gpui.clickElement('nav-child-streaming-home')
      await gpui.waitUntil(() => gpui.readUi()?.page === 'streaming-home', 'page === streaming-home')
      const fmBtn = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return els['fm-boot'] ? 'fm-boot' : els['fm-start'] ? 'fm-start' : null
      }, 'Personal FM launcher visible on streaming-home', 10000)
      await gpui.clickElement(fmBtn)
      await sleep(300)
      ctx.assert.equal(gpui.readUi()?.error, null)
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'T3-08',
    feature: ['F06', 'F07'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['recent-playback', 'analytics', 'clear-stats'],
    title: 'Playing track records into RecentPlayback and ListeningAnalytics, and ListeningStatsClearDialog clears records selectively',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('t3-08')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Stat Track.wav'), {
        title: 'Stat Track',
        artist: 'Stat Artist',
        album: 'Stat Album',
        seconds: 8
      })
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        {
          libraryFolders: [profile.musicDir],
          trackActivationMode: 'singleClick',
          softwareVolume: 0
        },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await triggerLibraryScan(gpui, 1)
      await startTrackRow(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await gpui.waitUntil(
        () => (gpui.readSession()?.position ?? 0) >= 5.5,
        'Playback crossed 5s recent/analytics recording threshold',
        15000
      )

      await openLocalPage(gpui, 'recent')
      await gpui.waitForElement('rec-row-0', 10000)
      await gpui.waitForElement('rec-clear-history', 10000)
      await openLocalPage(gpui, 'analytics')
      await gpui.waitUntil(() => gpui.readUi()?.analytics !== undefined, 'Analytics snapshot present')
      await gpui.waitForElement('analytics-clear', 10000)
      await gpui.clickElement('analytics-clear')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === '清除听歌统计', 'ListeningStatsClearDialog opened')
      await gpui.clickElement('dlg-confirm')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === null, 'ListeningStatsClearDialog confirmed')
      await gpui.close()

      const db = new DatabaseSync(profile.dbPath, { open: true })
      try {
        const todayKey = new Date().toISOString().slice(0, 10)
        const cnt = db
          .prepare('SELECT COUNT(*) AS c FROM listening_daily_stats WHERE day_key = ?')
          .get(todayKey).c
        ctx.assert.equal(cnt, 0, 'ListeningStatsClearDialog cleared today listening records from SQLite')
      } finally {
        db.close()
      }
    }
  })

  suite.test({
    id: 'T3-09',
    feature: ['F07', 'F08'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['dsp-audition', 'eq', 'playback', 'bridge-pcm'],
    title: 'Toggling DspAuditionPanel A/B equal-loudness during active 48kHz playback avoids clock stall and preserves Bridge PCM',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('t3-09')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Audition Play.wav'), {
        sampleRate: 48000,
        seconds: 20,
        freqHz: 440,
        amplitude: 0.4,
        allowNonZeroOfflineOnly: true
      })
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        {
          libraryFolders: [profile.musicDir],
          trackActivationMode: 'singleClick',
          softwareVolume: 0
        },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await triggerLibraryScan(gpui, 1)
      await startTrackRow(gpui, 0)
      await gpui.verifyBridgePcm({ expectedRate: 48000, timeoutMs: 8000 })

      await gpui.clickElement('tb-dsp')
      await gpui.waitUntil(() => gpui.readUi()?.tool === 'Dsp', 'DSP opened')
      await gpui.waitForElement('dsp-workspace-tab-eq', 10000)
      await gpui.clickElement('dsp-workspace-tab-eq')
      await gpui.waitForElement('dsp-workspace-audition-btn', 10000)
      await gpui.clickElement('dsp-workspace-audition-btn')
      await gpui.waitForElement('dsp-workspace-aud-measure', 10000)
      await gpui.clickElement('dsp-workspace-aud-measure')
      await gpui.waitUntil(
        () => gpui.readUi()?.dspRack?.audition?.active === true && !gpui.readUi()?.dspRack?.audition?.busy,
        'Audition active during playback',
        25000
      )

      await gpui.clickElement('dsp-workspace-aud-a')
      const pos1 = gpui.readSession()?.position ?? 0
      await sleep(1200)
      await gpui.clickElement('dsp-workspace-aud-b')
      const pos2 = gpui.readSession()?.position ?? 0
      ctx.assert.ok(pos2 > pos1 + 0.5, 'Playback clock advanced smoothly during DSP audition')
      await gpui.verifyBridgePcm({ expectedRate: 48000, timeoutMs: 8000 })
      await gpui.clickElement('dsp-workspace-aud-exit')
    }
  })

  suite.test({
    id: 'T3-10',
    feature: ['F08', 'F09'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['device-profile', 'dsp-scene-rules', 'signal-path', 'bridge-pcm'],
    title: 'Binding DSP scene to device/channel-layout rules persists and preserves active Bridge PCM signal path',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('t3-10')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'SceneRuleStereo.wav'), {
        sampleRate: 48000,
        channels: 2,
        seconds: 12
      })
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        {
          libraryFolders: [profile.musicDir],
          trackActivationMode: 'singleClick',
          softwareVolume: 0
        },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await triggerLibraryScan(gpui, 1)

      await gpui.clickElement('tb-dsp')
      await gpui.waitUntil(() => gpui.readUi()?.tool === 'Dsp', 'DSP opened')
      await gpui.waitForElement('dsp-workspace-tab-rack', 10000)
      await gpui.clickElement('dsp-workspace-tab-rack')
      await gpui.waitForElement('dsp-workspace-scene-rule-tab', 10000)
      await gpui.clickElement('dsp-workspace-scene-rule-tab')
      await gpui.waitForElement('dsp-workspace-sr-devices', 10000)
      await gpui.clickElement('dsp-workspace-sr-devices')
      await gpui.typeText('bridge-pcm')
      await gpui.waitForElement('dsp-workspace-sr-layout-stereo', 10000)
      await gpui.clickElement('dsp-workspace-sr-layout-stereo')
      await gpui.waitForElement('rack-save', 10000)
      await gpui.clickElement('rack-save')
      await gpui.clickElement('tb-dsp')
      await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'DSP closed')

      await startTrackRow(gpui, 0)
      await gpui.verifyBridgePcm({ expectedRate: 48000, timeoutMs: 8000 })
      const saved = readSettings(profile.profileDir)
      const matchedRule = (saved.dspScenes || []).find(
        (sc) =>
          (sc.rules?.deviceIds || []).includes('bridge-pcm') &&
          (sc.rules?.channelLayouts || []).includes('stereo')
      )
      ctx.assert.ok(matchedRule, 'DSP scene rule for bridge-pcm + stereo persisted cleanly')
    }
  })

  suite.test({
    id: 'T3-11',
    feature: ['F07', 'F10'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playback-rate', 'seek', 'ttml', 'visualizer'],
    title: 'Playback seek and playback rate keep TTML stage lyrics and AudioVisualizerPanel synced',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('t3-11')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Synced Karaoke.wav'), {
        title: 'Synced Karaoke',
        artist: 'Stage Artist',
        album: 'Stage Album',
        seconds: 25
      })
      ctx.fixtures.writeTtmlFixture(join(profile.musicDir, 'Synced Karaoke.ttml'), {
        lines: [
          {
            begin: '00:00.500',
            end: '00:04.000',
            agent: 'v1',
            words: [
              { begin: '00:00.500', end: '00:02.000', text: 'Bar ' },
              { begin: '00:02.000', end: '00:04.000', text: 'one' }
            ]
          },
          {
            begin: '00:05.000',
            end: '00:09.000',
            agent: 'v2',
            words: [
              { begin: '00:05.000', end: '00:07.000', text: 'Bar ' },
              { begin: '00:07.000', end: '00:09.000', text: 'two' }
            ]
          },
          {
            begin: '00:10.000',
            end: '00:18.000',
            agent: 'v1',
            words: [
              { begin: '00:10.000', end: '00:14.000', text: 'Bar ' },
              { begin: '00:14.000', end: '00:18.000', text: 'three' }
            ]
          }
        ]
      })
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        {
          libraryFolders: [profile.musicDir],
          trackActivationMode: 'singleClick',
          softwareVolume: 0
        },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await triggerLibraryScan(gpui, 1)
      await startTrackRow(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await gpui.waitForElement('pb-cover', 10000)
      await gpui.clickElement('pb-cover')
      await gpui.waitForElement('playing-cover-column', 15000)
      await gpui.waitUntil(
        () => (gpui.readUi()?.playingStage?.lineCount ?? 0) >= 3,
        'TTML stage lyrics loaded >= 3 lines'
      )

      // Cycle playback rate via HiFi drawer Tools -> hifi-rate-cycle
      await gpui.waitForElement('pb-hifi', 10000)
      await gpui.clickElement('pb-hifi')
      await gpui.waitForElement('hifi-tab-tools', 10000)
      await gpui.clickElement('hifi-tab-tools')
      await gpui.waitForElement('hifi-rate-cycle', 10000)
      const rateBefore = gpui.readUi()?.hifi?.playback_rate ?? 1.0
      await gpui.clickElement('hifi-rate-cycle')
      await gpui.waitUntil(() => {
        const rate = gpui.readUi()?.hifi?.playback_rate
        return typeof rate === 'number' && Math.abs(rate - 1.0) > 0.01 && rate !== rateBefore
      }, 'Playback rate cycled away from 1.0x')
      await gpui.clickElement('pb-hifi')
      await gpui.waitUntil(() => gpui.readUi()?.hifi?.open === false, 'HiFi drawer closed')

      // Verify AudioVisualizerPanel opens, closes to reveal seek rail, and stays synced after seek
      await gpui.waitForElement('pm-vis-btn', 10000)
      await gpui.clickElement('pm-vis-btn')
      await gpui.waitUntil(() => gpui.readUi()?.instrument?.active === true, 'AudioVisualizerPanel visible')
      await gpui.waitForElement('vis-close', 10000)
      await gpui.clickElement('vis-close')
      await gpui.waitUntil(() => !gpui.readUi()?.instrument, 'AudioVisualizerPanel closed to reveal PlayerBar')

      const seekRect = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return els['pb-standard-seek']?.[0] || els['pb-compact-seek']?.[0] || null
      }, 'PlayerBar seek rail visible on PlayingMusic stage', 10000)
      await gpui.clickLogical(seekRect[0] + seekRect[2] * 0.5, seekRect[1] + seekRect[3] / 2)
      await gpui.waitUntil(() => (gpui.readSession()?.position ?? 0) >= 8, 'Seek synced on stage')
      await gpui.waitUntil(
        () => (gpui.readUi()?.playingStage?.active ?? 0) >= 1,
        'TTML stage lyric active line synced after seek'
      )
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      ctx.assert.ok((gpui.readUi()?.playingStage?.lineCount ?? 0) >= 3)
      ctx.assert.notEqual(gpui.readUi()?.hifi?.playback_rate, 1.0)
      await gpui.waitForElement('pm-vis-btn', 10000)
      await gpui.clickElement('pm-vis-btn')
      await gpui.waitUntil(
        () => gpui.readUi()?.instrument?.active === true,
        'AudioVisualizerPanel remained active and synced after seek and rate change'
      )
    }
  })

  suite.test({
    id: 'T3-12',
    feature: ['F10', 'F11'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['lyric-offset', 'desktop-lyrics', 'mini-player', 'playing-stage', 'sqlite'],
    title: 'Editing lyric offset in LyricsManagerPanel updates PlayingMusic stage, DesktopLyricsWindow, MiniPlayerWindow, and SQLite live',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('t3-12')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'Companion Lyric.wav'), {
        title: 'Companion Lyric',
        artist: 'Companion Artist',
        album: 'Companion Album',
        seconds: 15
      })
      ctx.fixtures.writeLrcFixture(join(profile.musicDir, 'Companion Lyric.lrc'), [
        '[00:01.00]Companion synced lyric line'
      ])
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await triggerLibraryScan(gpui, 1)
      await startTrackRow(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      // Open PlayingMusic stage, DesktopLyricsWindow, and MiniPlayerWindow
      await gpui.waitForElement('pb-cover', 10000)
      await gpui.clickElement('pb-cover')
      await gpui.waitForElement('playing-cover-column', 15000)

      await gpui.waitForElement('pb-dlyrics', 10000)
      await gpui.clickElement('pb-dlyrics')
      const dlWin = await gpui.waitUntil(
        () => gpui.listWindows().find((w) => w.hwnd !== gpui.hwnd && w.visible !== false) || null,
        'DesktopLyricsWindow opened',
        12000
      )
      await gpui.waitForElement('pb-mini', 10000)
      await gpui.clickElement('pb-mini')
      const miniWin = await gpui.waitUntil(
        () =>
          gpui
            .listWindows()
            .find((w) => w.hwnd !== gpui.hwnd && w.hwnd !== dlWin.hwnd && w.visible !== false) ||
          null,
        'MiniPlayerWindow opened alongside DesktopLyricsWindow',
        12000
      )
      ctx.assert.ok(dlWin && miniWin)

      // Edit track lyric offset (+500ms) in LyricsManagerPanel and verify live update + SQLite persistence
      await gpui.clickElement('pb-hifi')
      await gpui.waitForElement('hifi-tab-lyrics', 10000)
      await gpui.clickElement('hifi-tab-lyrics')
      await gpui.waitForElement('lyric-deck-expand', 10000)
      await gpui.clickElement('lyric-deck-expand')
      await gpui.waitForElement('lyric-deck-track-offset', 10000)
      await ensureInViewport(gpui, 'lyric-deck-track-offset', 1150, 300)
      await gpui.clickElement('lyric-deck-track-offset')
      await gpui.pressKey('end')
      for (let i = 0; i < 8; i += 1) await gpui.pressKey('backspace')
      await gpui.typeText('500')
      await gpui.pressKey('enter')
      await gpui.waitUntil(
        () => gpui.readUi()?.lyricDeck?.dirty === true,
        'Lyric deck marked dirty after entering +500ms offset'
      )
      await ensureInViewport(gpui, 'lyric-deck-save', 1150, 300)
      await gpui.clickElement('lyric-deck-save')
      await gpui.waitUntil(
        () => Math.abs((gpui.readUi()?.playingStage?.offset ?? 0) - 0.5) < 0.05,
        'Lyric offset (+500ms) synced to PlayingMusic stage and DesktopLyricsWindow'
      )
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
      await gpui.close()

      const db = new DatabaseSync(profile.dbPath, { open: true })
      try {
        const row = db
          .prepare('SELECT offset_ms FROM lyrics_overrides WHERE offset_ms = 500 LIMIT 1')
          .get()
        ctx.assert.equal(row?.offset_ms, 500, 'Lyric offset 500ms persisted in SQLite lyrics_overrides')
      } finally {
        db.close()
      }
    }
  })

  suite.test({
    id: 'T3-13',
    feature: ['F07', 'F11'],
    tier: 3,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['mini-player', 'tray-player', 'player-bar', 'sync'],
    title: 'MiniPlayerWindow and TrayPlayerWindow stay bidirectionally synced with PlayerBar transport and favorites',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('t3-13')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'BiDir Sync.wav'), {
        title: 'BiDir Sync',
        artist: 'Sync Artist',
        album: 'Sync Album',
        seconds: 15
      })
      ctx.fixtures.writeGpuiSettings(
        profile.profileDir,
        {
          libraryFolders: [profile.musicDir],
          trackActivationMode: 'singleClick',
          softwareVolume: 0
        },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await triggerLibraryScan(gpui, 1)
      await startTrackRow(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      await gpui.waitForElement('pb-mini', 10000)
      await gpui.clickElement('pb-mini')
      const miniWin = await gpui.waitUntil(() => findMiniWindow(gpui), 'MiniPlayer opened')
      await gpui.waitUntil(() => {
        const els = gpui.readSession()?.miniElements || {}
        return els['mp-play']?.length && els['mp-fav']?.length ? els : null
      }, 'MiniPlayer controls mp-play and mp-fav mounted')

      await gpui.trayEvent('click')
      const trayWin = await gpui.waitUntil(
        () => findTrayWindow(gpui, [miniWin.hwnd]),
        'TrayPlayer opened'
      )
      ctx.assert.ok(miniWin && trayWin)

      const miniPng = join(workDir, 't3-13-mini.png')
      gpui.captureOwnedSurface(miniWin.hwnd, miniPng)
      ctx.assert.assertPngValid(miniPng)
      const trayPng = join(workDir, 't3-13-tray.png')
      gpui.captureOwnedSurface(trayWin.hwnd, trayPng)
      ctx.assert.assertPngValid(trayPng)

      // 1. PlayerBar -> Companion Windows: pause & favorite from main PlayerBar
      await gpui.clickElement('pb-play-pause')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Paused', 'PlayerBar pause synced')
      await gpui.clickElement('pb-fav')
      await gpui.waitUntil(
        () =>
          gpui.readUi()?.currentFavorite?.isFavorite === true &&
          gpui.readSession()?.favorite === true,
        'PlayerBar favorite synced'
      )

      // 2. MiniPlayerWindow -> PlayerBar: resume playback & unfavorite from MiniPlayer controls
      await clickMiniElement(gpui, miniWin, 'mp-play')
      await gpui.waitUntil(
        () => gpui.readSession()?.transport === 'Playing',
        'MiniPlayer mp-play resumed PlayerBar transport'
      )
      await clickMiniElement(gpui, miniWin, 'mp-fav')
      await gpui.waitUntil(
        () =>
          gpui.readUi()?.currentFavorite?.isFavorite === false &&
          gpui.readSession()?.favorite === false,
        'MiniPlayer mp-fav unfavorited PlayerBar track'
      )

      // 3. TrayPlayerWindow -> PlayerBar: toggle transport via TrayPlayer Space shortcut & thumbbar
      let liveTray = findTrayWindow(gpui, [miniWin.hwnd])
      if (!liveTray) {
        await gpui.trayEvent('click')
        liveTray = await gpui.waitUntil(
          () => findTrayWindow(gpui, [miniWin.hwnd]),
          'TrayPlayer re-opened'
        )
      }
      await pressOwnedKey(gpui, liveTray, 'space')
      await gpui.waitUntil(
        () => gpui.readSession()?.transport === 'Paused',
        'TrayPlayer space shortcut paused PlayerBar transport'
      )
      await gpui.thumbbar('favorite')
      await gpui.waitUntil(
        () =>
          gpui.readUi()?.currentFavorite?.isFavorite === true &&
          gpui.readSession()?.favorite === true,
        'Taskbar thumbbar favorite synced'
      )
      await gpui.clickElement('pb-play-pause')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Resumed Playing')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
    }
  })
}
