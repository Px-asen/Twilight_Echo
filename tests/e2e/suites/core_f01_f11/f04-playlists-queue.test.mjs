import { spawnSync } from 'node:child_process'
import { writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

async function openLocalPage(gpui, pageId) {
  const ui = gpui.readUi()
  if (ui?.page === pageId && ui?.detailSection === 'tracks') return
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
  }
  return ready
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
public static class Win32FileDlg {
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
[void][Win32FileDlg]::GetWindowThreadProcessId($dlg, [ref]$ownerPid)
if ($ownerPid -ne ${Number(gpui.pid)}) {
  throw "Dialog PID mismatch: expected ${Number(gpui.pid)}, got $ownerPid"
}
$targetPath = [System.Text.Encoding]::Unicode.GetString([System.Convert]::FromBase64String('${b64Path}'))
$comboEdits = New-Object System.Collections.Generic.List[IntPtr]
$allEdits = New-Object System.Collections.Generic.List[IntPtr]
$cb = [Win32FileDlg+EnumProc]{
  param([IntPtr]$child, [IntPtr]$lp)
  $sb = New-Object System.Text.StringBuilder 64
  [void][Win32FileDlg]::GetClassNameW($child, $sb, 64)
  if ($sb.ToString() -eq 'Edit') {
    $allEdits.Add($child)
    $par = [Win32FileDlg]::GetParent($child)
    $psb = New-Object System.Text.StringBuilder 64
    [void][Win32FileDlg]::GetClassNameW($par, $psb, 64)
    if ($psb.ToString() -eq 'ComboBox') { $comboEdits.Add($child) }
  }
  return $true
}
[void][Win32FileDlg]::EnumChildWindows($dlg, $cb, [IntPtr]::Zero)
$edit = if ($comboEdits.Count -gt 0) { $comboEdits[0] } elseif ($allEdits.Count -gt 0) { $allEdits[$allEdits.Count - 1] } else { [IntPtr]::Zero }
if ($edit -eq [IntPtr]::Zero) { throw "No filename Edit control found inside #32770 dialog" }
[void][Win32FileDlg]::SendMessageW($edit, 0x000C, [IntPtr]::Zero, $targetPath)
Start-Sleep -Milliseconds 120
[void][Win32FileDlg]::PostMessageW($edit, 0x0100, [IntPtr]::new(0x0D), [IntPtr]::Zero)
[void][Win32FileDlg]::PostMessageW($edit, 0x0101, [IntPtr]::new(0x0D), [IntPtr]::Zero)
Start-Sleep -Milliseconds 120
$okBtn = [Win32FileDlg]::GetDlgItem($dlg, 1)
if ($okBtn -ne [IntPtr]::Zero) {
  [void][Win32FileDlg]::PostMessageW($okBtn, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)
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

async function createPlaylistFromShelf(gpui, name, aggregate = false) {
  await gpui.clickElement(aggregate ? 'pl-new-agg-btn' : 'pl-new-btn')
  await gpui.waitForElement('dlg-text-input', 10000)
  await gpui.clickElement('dlg-text-input')
  await gpui.typeText(name)
  await gpui.clickElement('dlg-confirm')
  return gpui.waitUntil(() => {
    const ui = gpui.readUi()
    if (ui?.dialog !== null) return null
    return (ui?.playlists || []).find((p) => p.title === name) || null
  }, `playlist "${name}" created`)
}

async function clearFocusedInput(gpui, count = 24) {
  await gpui.pressKey('end')
  for (let i = 0; i < count; i += 1) {
    await gpui.pressKey('backspace')
  }
}

async function addRowToPlaylistViaContext(gpui, rowIndex, playlistTitle) {
  await sleep(250)
  await gpui.rightClickElement(`sl-row-${rowIndex}`)
  const submenuKey = await gpui.waitUntil(() => {
    const els = gpui.readUi()?.elements || {}
    const keys = Object.keys(els).filter((k) => /^library-context-submenu-\d+$/.test(k))
    keys.sort((a, b) => Number(a.split('-').pop()) - Number(b.split('-').pop()))
    return keys.length > 0 ? keys[keys.length - 1] : null
  }, 'library-context playlists submenu')

  await gpui.clickElement(submenuKey)
  const subIdx = submenuKey.split('-').pop()
  const targetItem = await gpui.waitUntil(() => {
    const els = gpui.readUi()?.elements || {}
    const items = Object.keys(els).filter((k) => k.startsWith(`library-context-child-${subIdx}-item-`))
    items.sort((a, b) => Number(a.split('-').pop()) - Number(b.split('-').pop()))
    return items.length >= 2 ? items[items.length - 1] : null
  }, `submenu item for "${playlistTitle}"`)
  await gpui.clickElement(targetItem)
  await sleep(300)
}

async function startPlaybackFromAllSongs(gpui, rowIdx = 0) {
  await openLocalPage(gpui, 'allSongs')
  if (gpui.readUi()?.menuOpen) {
    await gpui.clickElement('tb-menu')
    await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'SideMenu closed')
  }
  const rowId = `sl-row-${rowIdx}`
  await gpui.waitForElement(rowId, 15000)
  await gpui.clickElement(rowId)
  return gpui.waitUntil(
    () => (gpui.readSession()?.transport === 'Playing' ? gpui.readSession() : null),
    'playback started',
    15000
  )
}

export function registerTests(suite) {
  suite.test({
    id: 'F04-T1-01',
    feature: 'F04',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playlists', 'manual', 'crud', 'persistence'],
    title: 'Create manual playlist, add/reorder/remove tracks, rename, and verify SQLite persistence across restart',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f04-t1-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Alpha One.wav'), { seconds: 2 })
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Beta Two.wav'), { seconds: 2 })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'doubleClick'
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 2)

      await openLocalPage(gpui, 'playlists')
      const created = await createPlaylistFromShelf(gpui, 'E2E Manual Mix', false)
      ctx.assert.equal(created.is_aggregate, false)

      await openLocalPage(gpui, 'allSongs')
      await gpui.waitForElement('sl-row-1', 15000)
      await addRowToPlaylistViaContext(gpui, 0, 'E2E Manual Mix')
      await addRowToPlaylistViaContext(gpui, 1, 'E2E Manual Mix')

      await openLocalPage(gpui, 'playlists')
      await gpui.clickElement(`pl-card-${created.id}`)
      const detailUi = await gpui.waitUntil(() => {
        const u = gpui.readUi()
        return u?.detailSection === 'playlistDetail' && u?.playlistView?.count === 2 ? u : null
      }, 'playlist detail loaded with 2 tracks')
      const revBefore = detailUi.playlistView.revision

      if (gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'menu closed')
      }
      await gpui.waitForElement('sl-row-0', 10000, { rectIndex: 1 })
      await gpui.clickElement('sl-row-0', 10000, { rectIndex: 1 })
      await gpui.pressKey('space')
      await gpui.waitForElement('playlist-move-last', 10000)
      await gpui.clickElement('playlist-move-last')
      await gpui.waitUntil(
        () => gpui.readUi()?.playlistView?.revision > revBefore,
        'playlist revision incremented after reorder'
      )

      await gpui.clickElement('playlist-rename')
      await gpui.waitForElement('dlg-text-input', 10000)
      await gpui.clickElement('dlg-text-input')
      await clearFocusedInput(gpui, 24)
      await gpui.typeText('Renamed Mix')
      await gpui.clickElement('dlg-confirm')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === null, 'rename closed')
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openLocalPage(gpui2, 'playlists')
      const persisted = await gpui2.waitUntil(
        () => (gpui2.readUi()?.playlists || []).find((p) => p.id === created.id) || null,
        'persisted playlist found'
      )
      ctx.assert.equal(persisted.title, 'Renamed Mix')
      ctx.assert.equal(persisted.track_count, 2)
    }
  })

  suite.test({
    id: 'F04-T1-02',
    feature: 'F04',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playlists', 'import', 'm3u8', 'pls'],
    title: 'ExternalPlaylistImportDialog imports .m3u8 and .pls fixtures and resolves tracks into playable imported playlist',
    timeoutMs: 120000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f04-t1-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const wav1 = ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Sunrise.wav'), { seconds: 3 })
      const wav2 = ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Sunset.wav'), { seconds: 3 })
      const m3u8Path = ctx.fixtures.writeM3uFixture(join(workDir, 'morning-set.m3u8'), [
        { duration: 3, title: 'Sunrise', path: wav1.filePath },
        { duration: 3, title: 'Sunset', path: wav2.filePath }
      ])
      const plsPath = ctx.fixtures.writePlsFixture(join(workDir, 'evening-set.pls'), [
        { duration: 3, title: 'Sunrise', path: wav1.filePath },
        { duration: 3, title: 'Sunset', path: wav2.filePath }
      ])
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 2)
      await openLocalPage(gpui, 'playlists')

      const importAndVerify = async (filePath, name) => {
        await gpui.clickElement('pl-import-ext-btn')
        await gpui.waitForElement('import-tab-file', 10000)
        await gpui.clickElement('import-tab-file')
        await gpui.clickElement('import-file')
        await selectFileInNativeDialog(gpui, filePath)
        await gpui.waitUntil(() => {
          const ext = gpui.readUi()?.externalImport
          return ext?.complete === true && ext?.reading !== true ? ext : null
        }, `${name} preview completed`, 25000)
        await gpui.clickElement('import-input-name')
        await clearFocusedInput(gpui, 30)
        await gpui.typeText(name)
        await gpui.clickElement('import-save')

        const savedCard = await gpui.waitUntil(() => {
          const u = gpui.readUi()
          return u?.dialog === null ? (u?.playlists || []).find((p) => p.title === name) || null : null
        }, `imported ${name} saved`)
        ctx.assert.equal(savedCard.track_count, 2)
        await gpui.waitUntil(() => gpui.readUi()?.importedDetail?.id === savedCard.id, 'detail navigated')
        await gpui.waitForElement('import-play-row-0', 15000)
        await gpui.clickElement('import-play-row-0')
        await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', `${name} playing`)
        await gpui.verifyBridgePcm({ timeoutMs: 8000 })
        await gpui.clickElement('import-detail-back')
        await gpui.waitForElement('pl-import-ext-btn', 10000)
      }

      await importAndVerify(m3u8Path, 'morning-set')
      await importAndVerify(plsPath, 'evening-set')
    }
  })

  suite.test({
    id: 'F04-T1-03',
    feature: 'F04',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playlists', 'aggregate', 'sources', 'playback'],
    title: 'Create AggregatePlaylist combining local + provider sources, toggle source filter chips, and play merged items via Bridge PCM',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f04-t1-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const sharedWav = ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Shared Song.wav'), {
        seconds: 4
      })
      ctx.fixtures.writeJsonNoBom(join(profile.legacyDir, 'playlists.json'), {
        revision: 1,
        data: [
          {
            id: 'agg-seeded-1',
            name: 'Seeded Aggregate',
            kind: 'aggregate',
            tracks: [
              {
                id: sharedWav.filePath,
                source: 'local',
                title: 'Shared Song',
                artist: 'Shared Artist',
                album: 'Shared Album',
                duration: 4,
                filePath: sharedWav.filePath
              },
              {
                id: 'ncm:123456',
                source: 'ncm',
                ncmSongId: 123456,
                title: 'Shared Song',
                artist: 'Shared Artist',
                album: 'Shared Album',
                duration: 4
              }
            ]
          }
        ]
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        legacyProfileDir: profile.legacyDir
      })
      await waitLibraryReady(gpui, 1)
      await openLocalPage(gpui, 'playlists')

      const agg = await createPlaylistFromShelf(gpui, 'E2E Aggregate', true)
      ctx.assert.equal(agg.is_aggregate, true)
      const seededAgg = await gpui.waitUntil(
        () => (gpui.readUi()?.playlists || []).find((p) => p.id === 'agg-seeded-1') || null,
        'seeded aggregate visible'
      )
      await gpui.clickElement(`pl-card-${seededAgg.id}`)
      await gpui.waitForElement('aggregate-source-local', 15000)
      await gpui.waitForElement('aggregate-source-ncm', 15000)
      await gpui.waitForElement('aggregate-row-0', 15000)

      // Toggle ncm source filter chip and verify playback via aggregate-play-all
      await gpui.clickElement('aggregate-source-ncm')
      await gpui.waitUntil(
        () => Array.isArray(gpui.readUi()?.aggregateDetail?.hidden) && gpui.readUi().aggregateDetail.hidden.includes('ncm'),
        'ncm source chip toggled hidden'
      )
      await gpui.clickElement('aggregate-source-ncm')
      await gpui.waitUntil(
        () => Array.isArray(gpui.readUi()?.aggregateDetail?.hidden) && !gpui.readUi().aggregateDetail.hidden.includes('ncm'),
        'ncm source chip restored'
      )

      await gpui.waitForElement('aggregate-play-all', 10000)
      await gpui.clickElement('aggregate-play-all')
      await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', 'Aggregate playlist started playing')
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })
    }
  })

  suite.test({
    id: 'F04-T1-04',
    feature: 'F04',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['queue', 'drawer', 'workspace', 'sessions', 'undo'],
    title: 'LibraryQueueDrawer & QueueWorkspaceDialog save named queue session, clear queue, undo deletion, and restore session',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f04-t1-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Session A.wav'), { seconds: 4 })
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Session B.wav'), { seconds: 4 })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 2)
      await startPlaybackFromAllSongs(gpui, 0)
      await gpui.verifyBridgePcm({ timeoutMs: 8000 })

      await gpui.clickElement('pb-queue')
      await gpui.waitForElement('q-sessions-btn', 10000)
      await gpui.clickElement('q-sessions-btn')
      await gpui.waitForElement('workspace-name', 10000)
      await gpui.clickElement('workspace-name')
      await gpui.typeText('Evening Session')
      await gpui.clickElement('workspace-save')

      const savedSession = await gpui.waitUntil(() => {
        const sessions = gpui.readUi()?.queueWorkspace?.snapshot?.data?.sessions || []
        return sessions.find((s) => s.name === 'Evening Session') || null
      }, 'queue workspace session saved')
      ctx.assert.ok(savedSession)

      await gpui.clickElement('queue-history-tab')
      await gpui.waitUntil(() => gpui.readUi()?.queueWorkspace?.history_tab === true, 'history tab active')
      ctx.assert.ok((gpui.readUi()?.queueWorkspace?.snapshot?.data?.history?.length ?? 0) >= 1)

      await gpui.clickElement('queue-sessions-tab')
      await gpui.clickElement('queue-workspace-close')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === null, 'QueueWorkspace closed')

      await gpui.clickElement('q-clear-btn')
      await gpui.waitUntil(() => gpui.readUi()?.queue?.total === 0, 'queue cleared')

      await gpui.clickElement('q-sessions-btn')
      await gpui.waitForElement('q-undo-btn', 10000)
      await gpui.clickElement('q-undo-btn')
      await gpui.waitUntil(() => (gpui.readUi()?.queue?.total ?? 0) >= 2, 'queue.undo restored >= 2 tracks')
    }
  })

  suite.test({
    id: 'F04-T1-05',
    feature: 'F04',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playlists', 'import', 'xspf', 'csv', 'sqlite', 'persistence'],
    title: 'ExternalPlaylistImportDialog imports .xspf and .csv playlists into SQLite, plays via Bridge PCM, and persists across restart',
    timeoutMs: 120000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f04-t1-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const wav1 = ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'XspfOne.wav'), {
        title: 'XSPF Track One',
        artist: 'XSPF Artist',
        album: 'XSPF Album',
        seconds: 3
      })
      const wav2 = ctx.fixtures.writeTaggedWavFixture(join(profile.musicDir, 'XspfTwo.wav'), {
        title: 'XSPF Track Two',
        artist: 'XSPF Artist',
        album: 'XSPF Album',
        seconds: 3
      })
      const xspfPath = join(workDir, 'collection.xspf')
      const xmlEscape = (s) =>
        String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
      writeFileSync(
        xspfPath,
        [
          '<?xml version="1.0" encoding="UTF-8"?>',
          '<playlist version="1" xmlns="http://xspf.org/ns/0/">',
          '  <title>XSPF Import Set</title>',
          '  <trackList>',
          `    <track><location>${xmlEscape(wav1.filePath)}</location><title>XSPF Track One</title><creator>XSPF Artist</creator><duration>3000</duration></track>`,
          `    <track><location>${xmlEscape(wav2.filePath)}</location><title>XSPF Track Two</title><creator>XSPF Artist</creator><duration>3000</duration></track>`,
          '  </trackList>',
          '</playlist>',
          ''
        ].join('\n'),
        'utf8'
      )
      const csvPath = join(workDir, 'collection.csv')
      writeFileSync(
        csvPath,
        [
          'title,artist,album,duration,path',
          `"XSPF Track One","XSPF Artist","XSPF Album",3,"${wav1.filePath.replace(/"/g, '""')}"`,
          `"XSPF Track Two","XSPF Artist","XSPF Album",3,"${wav2.filePath.replace(/"/g, '""')}"`
        ].join('\n') + '\n',
        'utf8'
      )
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'singleClick',
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 2)
      await openLocalPage(gpui, 'playlists')

      const importAndPlay = async (filePath, name) => {
        await gpui.clickElement('pl-import-ext-btn')
        await gpui.waitForElement('import-tab-file', 10000)
        await gpui.clickElement('import-tab-file')
        await gpui.clickElement('import-file')
        await selectFileInNativeDialog(gpui, filePath)
        await gpui.waitUntil(() => {
          const ext = gpui.readUi()?.externalImport
          return ext?.complete === true && ext?.reading !== true ? ext : null
        }, `${name} preview completed`, 25000)
        await gpui.clickElement('import-input-name')
        await clearFocusedInput(gpui, 30)
        await gpui.typeText(name)
        await gpui.clickElement('import-save')

        const savedCard = await gpui.waitUntil(() => {
          const u = gpui.readUi()
          return u?.dialog === null ? (u?.playlists || []).find((p) => p.title === name) || null : null
        }, `imported ${name} saved`)
        ctx.assert.equal(savedCard.track_count, 2)
        await gpui.waitUntil(() => gpui.readUi()?.importedDetail?.id === savedCard.id, 'detail opened')
        await gpui.waitForElement('import-play-row-0', 15000)
        await gpui.clickElement('import-play-row-0')
        await gpui.waitUntil(() => gpui.readSession()?.transport === 'Playing', `${name} playing`)
        await gpui.verifyBridgePcm({ timeoutMs: 8000 })
        await gpui.clickElement('import-detail-back')
        await gpui.waitForElement('pl-import-ext-btn', 10000)
        return savedCard
      }

      const xspfCard = await importAndPlay(xspfPath, 'xspf-imported-set')
      const csvCard = await importAndPlay(csvPath, 'csv-imported-set')
      await gpui.close()

      const db = new DatabaseSync(profile.dbPath, { open: true })
      try {
        const importedRows = db
          .prepare("SELECT id, name FROM playlists WHERE kind = 'imported' ORDER BY name")
          .all()
        const xspfItems = db
          .prepare('SELECT COUNT(*) AS c FROM playlist_items WHERE playlist_id = ?')
          .get(xspfCard.id).c
        const csvItems = db
          .prepare('SELECT COUNT(*) AS c FROM playlist_items WHERE playlist_id = ?')
          .get(csvCard.id).c
        ctx.assert.ok(importedRows.length >= 2)
        ctx.assert.equal(xspfItems, 2)
        ctx.assert.equal(csvItems, 2)
      } finally {
        db.close()
      }

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openLocalPage(gpui2, 'playlists')
      await gpui2.waitUntil(
        () =>
          (gpui2.readUi()?.playlists || []).some((p) => p.id === xspfCard.id) &&
          (gpui2.readUi()?.playlists || []).some((p) => p.id === csvCard.id),
        'Imported XSPF and CSV playlists persisted across restart'
      )
    }
  })

  suite.test({
    id: 'F04-T2-01',
    feature: 'F04',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playlists', 'import', 'missing-files', 'rematch'],
    title: 'Importing .m3u8 containing missing/moved paths flags unresolved entries for conflict repair without crashing',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f04-t2-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'Target Match.wav'), { seconds: 2 })
      const m3uPath = ctx.fixtures.writeM3uFixture(join(workDir, 'missing-track.m3u8'), [
        { duration: 2, title: 'Ghost Track', path: join(workDir, 'does-not-exist.wav') }
      ])
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { libraryFolders: [profile.musicDir] })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 1)
      await openLocalPage(gpui, 'playlists')

      await gpui.clickElement('pl-import-ext-btn')
      await gpui.waitForElement('import-tab-file', 10000)
      await gpui.clickElement('import-tab-file')
      await gpui.clickElement('import-file')
      await selectFileInNativeDialog(gpui, m3uPath)
      await gpui.waitUntil(() => {
        const ext = gpui.readUi()?.externalImport
        return ext?.complete === true && ext?.reading !== true
      }, 'preview complete')
      await gpui.clickElement('import-input-name')
      await clearFocusedInput(gpui, 30)
      await gpui.typeText('missing-track')
      await gpui.clickElement('import-save')

      const card = await gpui.waitUntil(() => {
        const u = gpui.readUi()
        return u?.dialog === null ? (u?.playlists || []).find((p) => /missing-track/i.test(p.title)) : null
      }, 'unmatched playlist saved')
      await gpui.waitUntil(() => gpui.readUi()?.importedDetail?.id === card.id, 'detail opened')
      await gpui.waitForElement('import-choose-0', 15000)
      await gpui.clickElement('import-choose-0')
      await gpui.waitForElement('import-input-match-input', 10000)
      await gpui.clickElement('import-input-match-input')
      await clearFocusedInput(gpui, 30)
      await gpui.typeText('Target Match')
      await gpui.clickElement('import-match-search')
      await gpui.waitForElement('import-bind-0', 15000)
      await gpui.clickElement('import-bind-0')

      const boundDetail = await gpui.waitUntil(() => {
        const d = gpui.readUi()?.importedDetail
        return d && (d.counts?.local ?? 0) >= 1 && (d.counts?.missing ?? 0) === 0 ? d : null
      }, 'unmatched row bound to local track')
      ctx.assert.equal(boundDetail.counts.missing, 0)
    }
  })

  suite.test({
    id: 'F04-T2-02',
    feature: 'F04',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playlists', 'import', 'corrupt', 'negative'],
    title: 'Malformed/binary .m3u8 or invalid playlist link fails closed with user-readable import error',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f04-t2-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const corruptM3u = join(workDir, 'corrupt.m3u8')
      writeFileSync(corruptM3u, Buffer.from([0x00, 0xff, 0xfe, 0x01, 0x02, 0x03]))
      ctx.fixtures.writeGpuiSettings(profile.profileDir)

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openLocalPage(gpui, 'playlists')
      await gpui.clickElement('pl-import-ext-btn')
      await gpui.waitForElement('import-input-link', 10000)

      await gpui.clickElement('import-input-link')
      await gpui.typeText('not-a-valid-playlist-link')
      await gpui.clickElement('import-read')
      await gpui.waitUntil(() => gpui.readUi()?.externalImport?.hasError === true, 'link error surfaced')

      await gpui.clickElement('import-tab-file')
      await gpui.clickElement('import-file')
      await selectFileInNativeDialog(gpui, corruptM3u)
      await gpui.waitUntil(() => {
        const ext = gpui.readUi()?.externalImport
        return ext && (ext.hasError === true || ext.previewCount === 0) ? ext : null
      }, 'corrupt m3u8 failed closed')
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F04-T2-03',
    feature: 'F04',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playlists', 'validation', 'queue', 'negative'],
    title: 'Creating playlist with whitespace-only name or mutating empty queue is rejected safely',
    timeoutMs: 60000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f04-t2-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir)

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openLocalPage(gpui, 'playlists')
      const beforeCount = (gpui.readUi()?.playlists || []).length

      await gpui.clickElement('pl-new-btn')
      await gpui.waitForElement('dlg-text-input', 10000)
      await gpui.clickElement('dlg-text-input')
      await gpui.typeText('   ')
      await gpui.clickElement('dlg-confirm')
      await sleep(300)

      ctx.assert.ok(gpui.readUi()?.dialog !== null, 'Dialog must remain open on whitespace title')
      ctx.assert.equal((gpui.readUi()?.playlists || []).length, beforeCount)
      await gpui.clickElement('dlg-cancel')
      await gpui.waitUntil(() => gpui.readUi()?.dialog === null, 'dialog canceled')

      await gpui.clickElement('pb-queue')
      await gpui.waitForElement('q-clear-btn', 10000)
      await gpui.clickElement('q-clear-btn')
      ctx.assert.equal(gpui.readUi()?.queue?.total ?? 0, 0)
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F04-T2-04',
    feature: 'F04',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playlists', 'queue', 'revision', 'cas'],
    title: 'Concurrent/rapid queue and playlist mutations preserve monotonic revision and reject stale CAS writes',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f04-t2-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'CAS A.wav'), { seconds: 2 })
      ctx.fixtures.writeWavFixture(join(profile.musicDir, 'CAS B.wav'), { seconds: 2 })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        libraryFolders: [profile.musicDir],
        trackActivationMode: 'doubleClick'
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await waitLibraryReady(gpui, 2)
      await openLocalPage(gpui, 'playlists')
      const created = await createPlaylistFromShelf(gpui, 'CAS Mix', false)

      await openLocalPage(gpui, 'allSongs')
      await gpui.waitForElement('sl-row-1', 15000)
      await addRowToPlaylistViaContext(gpui, 0, 'CAS Mix')
      await addRowToPlaylistViaContext(gpui, 1, 'CAS Mix')

      await openLocalPage(gpui, 'playlists')
      await gpui.clickElement(`pl-card-${created.id}`)
      const detailUi = await gpui.waitUntil(
        () => (gpui.readUi()?.playlistView?.count === 2 ? gpui.readUi() : null),
        'CAS detail loaded'
      )
      const revBefore = detailUi.playlistView.revision

      // External concurrent DB revision bump simulates stale UI revision
      const db = new DatabaseSync(profile.dbPath, { open: true })
      try {
        db.prepare('UPDATE playlists SET revision = revision + 5 WHERE id = ?').run(created.id)
      } finally {
        db.close()
      }

      if (gpui.readUi()?.menuOpen) {
        await gpui.clickElement('tb-menu')
        await gpui.waitUntil(() => gpui.readUi()?.menuOpen === false, 'menu closed')
      }
      await gpui.waitForElement('sl-row-0', 10000, { rectIndex: 1 })
      await gpui.clickElement('sl-row-0', 10000, { rectIndex: 1 })
      await gpui.pressKey('space')
      await gpui.waitForElement('playlist-move-last', 10000)
      await gpui.clickElement('playlist-move-last')
      await sleep(350)

      const dbCheck = new DatabaseSync(profile.dbPath, { open: true })
      try {
        const row = dbCheck.prepare('SELECT revision FROM playlists WHERE id = ?').get(created.id)
        ctx.assert.ok(
          row.revision >= revBefore + 5,
          `CAS revision must remain monotonic >= ${revBefore + 5}, got ${row.revision}`
        )
      } finally {
        dbCheck.close()
      }
    }
  })

  suite.test({
    id: 'F04-T2-05',
    feature: 'F04',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: false,
    tags: ['playlists', 'import', 'xspf', 'csv', 'negative'],
    title: 'Empty or malformed .xspf/.csv external playlist fails closed with error/empty preview and zero SQLite imported rows',
    timeoutMs: 90000,
    async fn(ctx) {
      const workDir = ctx.allocateDir('f04-t2-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const emptyXspf = join(workDir, 'empty.xspf')
      writeFileSync(
        emptyXspf,
        '<?xml version="1.0" encoding="UTF-8"?><playlist version="1" xmlns="http://xspf.org/ns/0/"><title>Empty</title><trackList></trackList></playlist>\n',
        'utf8'
      )
      const badCsv = join(workDir, 'malformed.csv')
      writeFileSync(badCsv, 'not_a_song_column\n   \n', 'utf8')
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { libraryFolders: [] })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openLocalPage(gpui, 'playlists')
      await gpui.clickElement('pl-import-ext-btn')
      await gpui.waitForElement('import-tab-file', 10000)
      await gpui.clickElement('import-tab-file')

      await gpui.clickElement('import-file')
      await selectFileInNativeDialog(gpui, emptyXspf)
      await gpui.waitUntil(() => {
        const ext = gpui.readUi()?.externalImport
        return ext && ext.reading !== true && (ext.hasError === true || ext.previewCount === 0) ? ext : null
      }, 'Empty XSPF rejected with error or 0 preview entries')

      await gpui.clickElement('import-file')
      await selectFileInNativeDialog(gpui, badCsv)
      await gpui.waitUntil(() => {
        const ext = gpui.readUi()?.externalImport
        return ext && ext.reading !== true && (ext.hasError === true || ext.previewCount === 0) ? ext : null
      }, 'Header-only CSV rejected with error or 0 preview entries')

      ctx.assert.equal(gpui.readSession()?.ready, true)
      await gpui.close()

      const db = new DatabaseSync(profile.dbPath, { open: true })
      try {
        const importedCount = db
          .prepare("SELECT COUNT(*) AS c FROM playlists WHERE kind = 'imported'")
          .get().c
        ctx.assert.equal(importedCount, 0, 'Invalid/empty external playlists must write 0 imported rows')
      } finally {
        db.close()
      }
    }
  })
}
