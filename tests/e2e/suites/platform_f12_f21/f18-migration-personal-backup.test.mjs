import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { join, relative } from 'node:path'
import { DatabaseSync } from 'node:sqlite'

const SECRET_KEYS_PATTERN =
  /"(cookie|cookies|password|authorization|accessToken|refreshToken|secret|apiKey|headers|credentials|privateKey)"\s*:/i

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
public static class Win32BackupDlg {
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
[void][Win32BackupDlg]::GetWindowThreadProcessId($dlg, [ref]$ownerPid)
if ($ownerPid -ne ${Number(gpui.pid)}) {
  throw "Dialog PID mismatch: expected ${Number(gpui.pid)}, got $ownerPid"
}
$targetPath = [System.Text.Encoding]::Unicode.GetString([System.Convert]::FromBase64String('${b64Path}'))
$comboEdits = New-Object System.Collections.Generic.List[IntPtr]
$allEdits = New-Object System.Collections.Generic.List[IntPtr]
$cb = [Win32BackupDlg+EnumProc]{
  param([IntPtr]$child, [IntPtr]$lp)
  $sb = New-Object System.Text.StringBuilder 64
  [void][Win32BackupDlg]::GetClassNameW($child, $sb, 64)
  if ($sb.ToString() -eq 'Edit') {
    $allEdits.Add($child)
    $par = [Win32BackupDlg]::GetParent($child)
    $psb = New-Object System.Text.StringBuilder 64
    [void][Win32BackupDlg]::GetClassNameW($par, $psb, 64)
    if ($psb.ToString() -eq 'ComboBox') { $comboEdits.Add($child) }
  }
  return $true
}
[void][Win32BackupDlg]::EnumChildWindows($dlg, $cb, [IntPtr]::Zero)
$edit = if ($comboEdits.Count -gt 0) { $comboEdits[0] } elseif ($allEdits.Count -gt 0) { $allEdits[$allEdits.Count - 1] } else { [IntPtr]::Zero }
if ($edit -eq [IntPtr]::Zero) { throw "No filename Edit control found inside #32770 dialog" }
[void][Win32BackupDlg]::SendMessageW($edit, 0x000C, [IntPtr]::Zero, $targetPath)
Start-Sleep -Milliseconds 120
$okBtn = [Win32BackupDlg]::GetDlgItem($dlg, 1)
if ($okBtn -ne [IntPtr]::Zero) {
  [void][Win32BackupDlg]::PostMessageW($okBtn, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)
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

function writeRichLegacyElectronProfileFixture(ctx, legacyDir, opts = {}) {
  const legacy = ctx.fixtures.writeLegacyElectronProfileFixture(legacyDir, opts)
  const now = opts.nowMs ?? Date.parse('2026-04-01T12:00:00.000Z')

  const db = new DatabaseSync(legacy.dbPath)
  try {
    db.exec(`
      CREATE TABLE IF NOT EXISTS cue_definitions (cue_key TEXT PRIMARY KEY, audio_key TEXT NOT NULL, definition TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS library_history (id TEXT PRIMARY KEY, last_played INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS catalog_state (key TEXT PRIMARY KEY, value TEXT);
      CREATE TABLE IF NOT EXISTS catalog_entities (id TEXT PRIMARY KEY, kind TEXT NOT NULL, title TEXT NOT NULL, artist TEXT NOT NULL, identity TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS catalog_sources (id TEXT PRIMARY KEY, source_key TEXT NOT NULL, provider TEXT NOT NULL, track_id TEXT NOT NULL, recording_id TEXT NOT NULL, release_id TEXT, album_key TEXT, payload TEXT NOT NULL, availability TEXT NOT NULL DEFAULT 'indexed');
      CREATE TABLE IF NOT EXISTS catalog_versions (scope TEXT NOT NULL, id TEXT NOT NULL, entity_id TEXT NOT NULL, label TEXT NOT NULL, preferred_source TEXT, PRIMARY KEY (scope, id));
      CREATE TABLE IF NOT EXISTS personal_ratings_state (profile_id TEXT PRIMARY KEY, revision INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS personal_rating_values (profile_id TEXT NOT NULL, target_key TEXT NOT NULL, kind TEXT NOT NULL, steps INTEGER, revision INTEGER NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY (profile_id, target_key));
      CREATE TABLE IF NOT EXISTS personal_rating_history (seq INTEGER PRIMARY KEY, profile_id TEXT NOT NULL, target_key TEXT NOT NULL, steps INTEGER, revision INTEGER NOT NULL, updated_at INTEGER NOT NULL, reason TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS personal_preferences_state (profile_id TEXT PRIMARY KEY, revision INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS personal_preference_values (profile_id TEXT NOT NULL, target_key TEXT NOT NULL, kind TEXT NOT NULL, state TEXT NOT NULL, revision INTEGER NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY (profile_id, target_key));
      CREATE TABLE IF NOT EXISTS personal_preference_history (seq INTEGER PRIMARY KEY, profile_id TEXT NOT NULL, target_key TEXT NOT NULL, state TEXT NOT NULL, revision INTEGER NOT NULL, updated_at INTEGER NOT NULL, reason TEXT NOT NULL);
    `)

    db.prepare('INSERT OR REPLACE INTO cue_definitions (cue_key, audio_key, definition) VALUES (?, ?, ?)').run(
      'cue-legacy-1',
      'fk-legacy-1',
      JSON.stringify({
        identity: { filePath: join(legacy.musicDir, 'Legacy One.cue'), mtimeMs: now },
        definition: { tracks: [{ trackNumber: 1, title: 'Cue Part 1', startSeconds: 0 }] }
      })
    )
    db.prepare('INSERT OR REPLACE INTO library_history (id, last_played) VALUES (?, ?)').run(
      'legacy-track-1',
      now
    )
    db.prepare('INSERT OR REPLACE INTO catalog_state (key, value) VALUES (?, ?)').run('revision', '1')
    db.prepare('INSERT OR REPLACE INTO catalog_entities (id, kind, title, artist, identity) VALUES (?, ?, ?, ?, ?)').run(
      'rec-legacy-1',
      'recording',
      'Legacy Song One',
      'Legacy Artist',
      'source'
    )
    db.prepare('INSERT OR REPLACE INTO catalog_entities (id, kind, title, artist, identity) VALUES (?, ?, ?, ?, ?)').run(
      'rel-legacy-1',
      'release',
      'Legacy Album',
      'Legacy Artist',
      'source'
    )
    db.prepare('INSERT OR REPLACE INTO catalog_entities (id, kind, title, artist, identity) VALUES (?, ?, ?, ?, ?)').run(
      'art-legacy-1',
      'artist',
      'Legacy Artist',
      '',
      'source'
    )
    db.prepare(
      'INSERT OR REPLACE INTO catalog_sources (id, source_key, provider, track_id, recording_id, release_id, album_key, payload, availability) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)'
    ).run(
      'src-legacy-1',
      'local:legacy-track-1',
      'local',
      'legacy-track-1',
      'rec-legacy-1',
      'rel-legacy-1',
      'album',
      JSON.stringify({ title: 'Legacy Song One' }),
      'indexed'
    )
    db.prepare(
      'INSERT OR REPLACE INTO catalog_versions (scope, id, entity_id, label, preferred_source) VALUES (?, ?, ?, ?, ?)'
    ).run('recording', 'vg-legacy-1', 'rec-legacy-1', 'Original Mix', 'src-legacy-1')

    const targetKey = JSON.stringify(['entity', 'recording', 'rec-legacy-1'])
    db.prepare('INSERT OR REPLACE INTO personal_ratings_state (profile_id, revision) VALUES (?, ?)').run('default', 1)
    db.prepare(
      'INSERT OR REPLACE INTO personal_rating_values (profile_id, target_key, kind, steps, revision, updated_at) VALUES (?, ?, ?, ?, ?, ?)'
    ).run('default', targetKey, 'recording', 8, 1, now)
    db.prepare(
      'INSERT OR REPLACE INTO personal_rating_history (seq, profile_id, target_key, steps, revision, updated_at, reason) VALUES (?, ?, ?, ?, ?, ?, ?)'
    ).run(1, 'default', targetKey, 8, 1, now, 'set')

    db.prepare('INSERT OR REPLACE INTO personal_preferences_state (profile_id, revision) VALUES (?, ?)').run('default', 1)
    db.prepare(
      'INSERT OR REPLACE INTO personal_preference_values (profile_id, target_key, kind, state, revision, updated_at) VALUES (?, ?, ?, ?, ?, ?)'
    ).run('default', targetKey, 'recording', 'favorite', 1, now)
    db.prepare(
      'INSERT OR REPLACE INTO personal_preference_history (seq, profile_id, target_key, state, revision, updated_at, reason) VALUES (?, ?, ?, ?, ?, ?, ?)'
    ).run(1, 'default', targetKey, 'favorite', 1, now, 'set')
  } finally {
    db.close()
  }

  if (legacy.coreDbPath && existsSync(legacy.coreDbPath)) {
    const coreDb = new DatabaseSync(legacy.coreDbPath)
    try {
      coreDb.prepare('INSERT OR REPLACE INTO core_domain_revisions (domain, revision) VALUES (?, ?)').run('versions', 1)
      coreDb.prepare('INSERT OR REPLACE INTO core_state (domain, key, value) VALUES (?, ?, ?)').run(
        'versions',
        'bindings',
        JSON.stringify([{ trackId: 'legacy-track-1', groupId: 'vg-legacy-1' }])
      )
      coreDb.prepare('INSERT OR REPLACE INTO core_domain_revisions (domain, revision) VALUES (?, ?)').run('inbox', 1)
      coreDb.prepare('INSERT OR REPLACE INTO core_state (domain, key, value) VALUES (?, ?, ?)').run(
        'inbox',
        'items',
        JSON.stringify([])
      )
    } finally {
      coreDb.close()
    }
  }

  ctx.fixtures.writeJsonNoBom(join(legacy.legacyDir, 'lyrics-management.json'), {
    overrides: {
      'legacy-track-1': {
        lrcPath: join(legacy.musicDir, 'Legacy One.lrc'),
        offsetMs: 0,
        format: 'lrc'
      }
    }
  })
  ctx.fixtures.writeJsonNoBom(join(legacy.legacyDir, 'playback-bookmarks.json'), {
    bookmarks: [
      {
        id: 'bm-legacy-1',
        trackId: 'legacy-track-1',
        title: 'Legacy Intro',
        positionSec: 0.5,
        createdAt: now
      }
    ]
  })
  ctx.fixtures.writeJsonNoBom(join(legacy.legacyDir, 'playback-session.json'), {
    track: {
      id: 'legacy-track-1',
      title: 'Legacy Song One',
      artist: 'Legacy Artist',
      duration: 1
    },
    positionSec: 0,
    playMode: 'sequence',
    updatedAt: now
  })

  return legacy
}

function snapshotDirHashes(rootDir) {
  const hashes = {}
  const sidecars = []
  const walk = (dir) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = join(dir, entry.name)
      const rel = relative(rootDir, full).replaceAll('\\', '/')
      if (entry.isDirectory()) {
        walk(full)
      } else if (entry.isFile()) {
        if (/-(wal|shm)$/i.test(entry.name)) {
          sidecars.push(rel)
        }
        hashes[rel] = createHash('sha256').update(readFileSync(full)).digest('hex')
      }
    }
  }
  walk(rootDir)
  return { hashes, sidecars }
}

async function openSystemSettings(gpui) {
  await gpui.clickElement('tb-settings')
  await gpui.waitForElement('settings-nav-system', 10000)
  await gpui.clickElement('settings-nav-system')
  await gpui.waitUntil(() => gpui.readUi()?.settingsSection === 'system', 'settingsSection === system')
}

export function registerTests(suite) {
  suite.test({
    id: 'F18-T1-01',
    feature: 'F18',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['migration', 'legacy-profile', 'sqlite', 'read-only-source'],
    title: 'Rich Electron userData fixture hydrates 14+ twilight.sqlite tables, plugins, and themes with zero source dir or WAL mutation',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f18-t1-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const legacy = writeRichLegacyElectronProfileFixture(ctx, profile.legacyDir, {
        musicDir: profile.musicDir,
        includeCoreState: true,
        includeKvDomains: true,
        includePlugin: true,
        includeTheme: true
      })
      ctx.assert.ok(existsSync(legacy.dbPath))

      const before = snapshotDirHashes(profile.legacyDir)
      ctx.assert.deepStrictEqual(before.sidecars, [], 'Fixture legacy dir must start with zero -wal/-shm sidecars')

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        legacyProfileDir: profile.legacyDir
      })

      const ui = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur && typeof cur.libraryCount === 'number' && cur.libraryCount >= 2 ? cur : null
      }, 'migrated libraryCount >= 2', 30000)

      ctx.assert.ok(ui.libraryCount >= 2)
      ctx.assert.equal(ui.trackActivation, 'singleClick')
      ctx.assert.ok(
        Array.isArray(ui.playlists) && ui.playlists.some((p) => p.title === 'Legacy Favorites Mix'),
        'Expected migrated playlist "Legacy Favorites Mix"'
      )
      ctx.assert.ok(
        existsSync(join(profile.dataDir, 'plugins', 'legacy-sample-plugin')) ||
          existsSync(join(profile.dataDir, 'plugins', 'com.legacy.sample')),
        'Expected legacy plugins/ hydrated into GPUI data/plugins'
      )

      await gpui.close()

      // Verify 14+ populated tables in <data_dir>/twilight.sqlite via node:sqlite
      const db = new DatabaseSync(profile.dbPath, { readOnly: true })
      const populatedTables = []
      try {
        const expectedTables = [
          'physical_files',
          'cue_sheets',
          'tracks',
          'playlists',
          'playlist_items',
          'catalog_recordings',
          'catalog_releases',
          'catalog_artists',
          'catalog_track_bindings',
          'catalog_entity_sources',
          'version_groups',
          'personal_rating_values',
          'personal_rating_history',
          'personal_preference_values',
          'personal_preference_history',
          'personal_focus_presets',
          'music_genres',
          'listening_daily_stats',
          'lyrics_overrides',
          'bookmarks',
          'app_kv_domains',
          'legacy_sync_watermarks'
        ]
        for (const tbl of expectedTables) {
          const row = db.prepare(`SELECT COUNT(*) AS c FROM "${tbl}"`).get()
          if ((row?.c ?? 0) >= 1) {
            populatedTables.push(tbl)
          }
        }
      } finally {
        db.close()
      }

      ctx.assert.ok(
        populatedTables.length >= 14,
        `Expected >= 14 populated tables in twilight.sqlite, got ${populatedTables.length}: ${JSON.stringify(populatedTables)}`
      )

      // Assert zero -wal/-shm sidecars and unchanged SHA-256 hashes in source Electron directory
      const after = snapshotDirHashes(profile.legacyDir)
      ctx.assert.deepStrictEqual(
        after.sidecars,
        [],
        `Source Electron directory must have zero -wal/-shm sidecars after migration, found: ${JSON.stringify(after.sidecars)}`
      )
      ctx.assert.deepStrictEqual(
        after.hashes,
        before.hashes,
        'Source Electron directory files must remain byte-for-byte unchanged (SHA-256 match)'
      )
    }
  })

  suite.test({
    id: 'F18-T1-02',
    feature: 'F18',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['backup', 'personal-backup', '11-domains', 'export'],
    title: 'PersonalBackup v2 exports all 11 canonical domains with valid twilight-personal-data schema',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f18-t1-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      writeRichLegacyElectronProfileFixture(ctx, profile.legacyDir, {
        musicDir: profile.musicDir,
        includeCoreState: true,
        includeKvDomains: true
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        legacyProfileDir: profile.legacyDir
      })
      await gpui.waitUntil(() => (gpui.readUi()?.libraryCount ?? 0) >= 2, 'rich profile hydrated', 30000)

      await openSystemSettings(gpui)
      await gpui.waitForElement('backup-export-options', 10000)
      await gpui.clickElement('backup-export-options')
      for (const domain of ctx.fixtures.PERSONAL_BACKUP_DOMAINS) {
        await gpui.waitForElement(`backup-export-${domain}`, 10000)
      }
      await gpui.waitForElement('backup-export', 10000)

      const exportPath = join(workDir, 'exported-personal-backup-v2.json')
      await gpui.clickElement('backup-export')
      await driveNativeFileDialog(gpui, exportPath)
      await gpui.waitUntil(() => existsSync(exportPath), 'PersonalBackup JSON written to disk', 15000)

      const exported = JSON.parse(readFileSync(exportPath, 'utf8'))
      ctx.assert.equal(exported.format, 'twilight-personal-data')
      ctx.assert.equal(exported.version, 2)
      ctx.assert.equal(ctx.fixtures.PERSONAL_BACKUP_DOMAINS.length, 11)
      for (const domain of ctx.fixtures.PERSONAL_BACKUP_DOMAINS) {
        ctx.assert.ok(
          Object.prototype.hasOwnProperty.call(exported.data || {}, domain),
          `Expected canonical domain "${domain}" in exported PersonalBackup JSON`
        )
      }
    }
  })

  suite.test({
    id: 'F18-T1-03',
    feature: 'F18',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['backup', 'personal-backup', 'path-remap', 'use-backup'],
    title: 'Preview, path-remap, stage, and restart-restore PersonalBackup v2 with conflictMode=use-backup',
    timeoutMs: 120000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f18-t1-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const remappedMusicDir = join(workDir, 'NewMusic')
      mkdirSync(remappedMusicDir, { recursive: true })
      ctx.fixtures.writeTaggedWavFixture(join(remappedMusicDir, 'Remapped Song.wav'), {
        title: 'Remapped Song',
        artist: 'Remap Artist',
        seconds: 2
      })

      const backupFile = join(workDir, 'personal-backup-v2.json')
      ctx.fixtures.writePersonalBackupFixture(backupFile, {
        version: 2,
        libraryFolders: ['C:\\OldMusic'],
        playlists: [{ id: 'pb-pl-1', name: 'Remapped Mix', trackIds: [] }]
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {})

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openSystemSettings(gpui)
      await gpui.waitForElement('backup-select', 10000)
      await gpui.clickElement('backup-select')
      await driveNativeFileDialog(gpui, backupFile)

      await gpui.waitForElement('backup-stage', 15000)

      // Remap C:\OldMusic -> remappedMusicDir via directory picker
      await gpui.waitForElement('backup-root-0', 10000)
      await gpui.clickElement('backup-root-0')
      await driveNativeFileDialog(gpui, remappedMusicDir)

      // Select conflictMode=use-backup via BohrSelect (opt-1)
      await gpui.waitForElement('backup-policy-trigger', 10000)
      await gpui.clickElement('backup-policy-trigger')
      await gpui.waitForElement('backup-policy-opt-1', 10000)
      await gpui.clickElement('backup-policy-opt-1')

      // Refresh preview after changing options/mappings, then stage
      await gpui.waitForElement('backup-refresh', 10000)
      await gpui.clickElement('backup-refresh')
      await gpui.waitForElement('backup-stage', 10000)
      await gpui.clickElement('backup-stage')
      await gpui.waitForElement('backup-restart', 15000)
      await gpui.close()

      // Relaunch GPUI so staged restore commits on startup
      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui2.waitUntil(() => {
        const settings = JSON.parse(readFileSync(profile.settingsPath, 'utf8'))
        const playlists = gpui2.readUi()?.playlists || []
        return (
          (settings.libraryFolders || []).some((f) => f.toLowerCase() === remappedMusicDir.toLowerCase()) &&
          playlists.some((p) => p.title === 'Remapped Mix' || p.name === 'Remapped Mix')
        )
      }, 'PersonalBackup staged restore committed Remapped Mix and remapped C:\\OldMusic path', 25000)
    }
  })

  suite.test({
    id: 'F18-T1-04',
    feature: 'F18',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['backup', 'personal-backup', 'keep-local', 'merge'],
    title: 'Preview, stage, and restart-restore PersonalBackup with conflictMode=keep-local preserves local playlists while merging backup',
    timeoutMs: 120000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f18-t1-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const backupPath = join(workDir, 'keep-local-backup.json')
      ctx.fixtures.writePersonalBackupFixture(backupPath, {
        version: 2,
        playlists: [
          { id: 'pb-pl-1', name: 'Local Override Attempt', trackIds: [] },
          { id: 'pb-pl-2', name: 'Incoming Backup Mix', trackIds: [] }
        ]
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {})

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui.clickElement('tb-menu')
      await gpui.clickElement('nav-group-local-library')
      await gpui.clickElement('nav-child-playlists')
      await gpui.waitForElement('pl-new-btn', 10000)
      await gpui.clickElement('pl-new-btn')
      await gpui.waitForElement('dlg-text-input', 10000)
      await gpui.clickElement('dlg-text-input')
      await gpui.typeText('Local Existing Mix')
      await gpui.clickElement('dlg-confirm')
      await gpui.waitUntil(
        () => (gpui.readUi()?.playlists || []).some((p) => p.title === 'Local Existing Mix'),
        'Local Existing Mix created'
      )

      await openSystemSettings(gpui)
      await gpui.waitForElement('backup-select', 10000)
      await gpui.clickElement('backup-select')
      await driveNativeFileDialog(gpui, backupPath)

      await gpui.waitForElement('backup-stage', 15000)
      await gpui.waitForElement('backup-policy-trigger', 10000)
      await gpui.clickElement('backup-policy-trigger')
      await gpui.waitForElement('backup-policy-opt-0', 10000)
      await gpui.clickElement('backup-policy-opt-0')
      await gpui.waitForElement('backup-refresh', 10000)
      await gpui.clickElement('backup-refresh')
      await gpui.waitForElement('backup-stage', 10000)
      await gpui.clickElement('backup-stage')
      await gpui.waitForElement('backup-restart', 15000)
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui2.waitUntil(() => {
        const names = (gpui2.readUi()?.playlists || []).map((p) => p.title || p.name)
        return names.includes('Local Existing Mix') && names.includes('Incoming Backup Mix')
      }, 'keep-local preserved Local Existing Mix and merged Incoming Backup Mix', 25000)
    }
  })

  suite.test({
    id: 'F18-T1-05',
    feature: 'F18',
    tier: 1,
    targets: ['server'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['server', 'migration', 'export-migration', 'migrate', 'cli'],
    title: 'twilight-server.exe export-migration -> migrate --apply migrates offline desktop profile cleanly',
    timeoutMs: 60000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f18-t1-05')
      const fakeDesktop = join(workDir, 'fake-desktop')
      const musicDir = join(workDir, 'music')
      ctx.fixtures.writeTaggedWavFixture(join(musicDir, 'MigOne.wav'), {
        title: 'Migration Song One',
        artist: 'Mig Artist',
        album: 'Mig Album',
        seconds: 1
      })
      ctx.fixtures.writeGpuiSettings(fakeDesktop, {
        language: 'zh-CN',
        theme: 'dark',
        softwareVolume: 0,
        libraryFolders: [musicDir]
      })

      const bundleDir = join(workDir, 'migration-bundle')
      const expMig = ctx.gpui.runServerCli([
        'export-migration',
        '--from',
        join(fakeDesktop, 'data'),
        '--to',
        bundleDir,
        '--stopped'
      ])
      ctx.assert.equal(expMig.status, 0, `export-migration failed: ${expMig.stderr}`)
      ctx.assert.equal(expMig.json?.format, 'twilight-server-migration')

      const migTarget = join(workDir, 'migrated-srv')
      const migPrev = ctx.gpui.runServerCli(['migrate', '--from', bundleDir, '--data', migTarget])
      ctx.assert.equal(migPrev.status, 0, `migrate preview failed: ${migPrev.stderr}`)
      ctx.assert.equal(migPrev.json?.applied, false)

      const migApply = ctx.gpui.runServerCli(['migrate', '--from', bundleDir, '--data', migTarget, '--apply'])
      ctx.assert.equal(migApply.status, 0, `migrate --apply failed: ${migApply.stderr}`)
      ctx.assert.equal(migApply.json?.applied, true)
      ctx.assert.ok(existsSync(join(migTarget, 'server.json')))
    }
  })

  suite.test({
    id: 'F18-T2-01',
    feature: 'F18',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['backup', 'security', 'secret-stripping', 'personal-backup'],
    title: 'Exported PersonalBackup JSON strips/excludes all NAS credentials, cookies, tokens, and transient URLs',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f18-t2-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {})
      ctx.fixtures.writeJsonNoBom(join(profile.dataDir, 'network-sources', 'profiles.json'), {
        profiles: [
          {
            id: 'net-secret-test',
            name: 'Secret NAS',
            host: '127.0.0.1',
            password: 'super-secret-password',
            accessToken: 'secret-access-token',
            refreshToken: 'secret-refresh-token',
            cookies: 'MUSIC_U=secret',
            streamUrl: 'http://127.0.0.1/secret-stream.wav',
            headers: { Authorization: 'Bearer secret' }
          }
        ]
      })

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openSystemSettings(gpui)
      await gpui.waitForElement('backup-export', 10000)

      const exportPath = join(workDir, 'sanitized-personal-backup.json')
      await gpui.clickElement('backup-export')
      await driveNativeFileDialog(gpui, exportPath)
      await gpui.waitUntil(() => existsSync(exportPath), 'Exported PersonalBackup JSON written to disk', 15000)

      const rawExport = readFileSync(exportPath, 'utf8')
      const parsedExport = JSON.parse(rawExport)
      ctx.assert.equal(parsedExport.format, 'twilight-personal-data')
      ctx.assert.equal(
        SECRET_KEYS_PATTERN.test(rawExport),
        false,
        `Exported PersonalBackup JSON leaked sensitive key matching ${SECRET_KEYS_PATTERN}`
      )
      for (const secretVal of [
        'super-secret-password',
        'secret-access-token',
        'secret-refresh-token',
        'MUSIC_U=secret',
        'Bearer secret',
        'secret-stream.wav'
      ]) {
        ctx.assert.equal(rawExport.includes(secretVal), false, `Exported JSON leaked secret value "${secretVal}"`)
      }
    }
  })

  suite.test({
    id: 'F18-T2-02',
    feature: 'F18',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['backup', 'validation', 'corrupt', 'size-limit', 'negative'],
    title: 'Importing corrupt JSON, future version 99, or >180MiB PersonalBackup fails closed in preview without staging or mutating DB',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f18-t2-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {})
      const corruptBackup = join(workDir, 'corrupt-backup.json')
      writeFileSync(corruptBackup, '{corrupt-personal-backup!!!', 'utf8')
      const futureBackup = join(workDir, 'future-backup.json')
      ctx.fixtures.writeJsonNoBom(futureBackup, {
        format: 'twilight-personal-data',
        version: 99,
        data: {}
      })
      const oversizedBackup = join(workDir, 'oversized-backup.json')
      ctx.trackCleanup(() => rmSync(oversizedBackup, { force: true }))
      const pad = Buffer.alloc(181 * 1024 * 1024, 0x20)
      const head = Buffer.from('{"format":"twilight-personal-data","version":2,"data":{"pad":"', 'utf8')
      const tail = Buffer.from('"}}', 'utf8')
      writeFileSync(oversizedBackup, Buffer.concat([head, pad, tail]))

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      const beforeCount = gpui.readUi()?.libraryCount ?? 0
      await openSystemSettings(gpui)
      await gpui.waitForElement('backup-select', 10000)

      for (const [label, badPath] of [
        ['corrupt JSON', corruptBackup],
        ['future version 99', futureBackup],
        ['>180MiB oversized JSON', oversizedBackup]
      ]) {
        await gpui.clickElement('backup-select')
        await driveNativeFileDialog(gpui, badPath)
        await new Promise((r) => setTimeout(r, 500))
        ctx.assert.equal(
          gpui.readUi()?.elements?.['backup-cancel'],
          undefined,
          `Preview overlay (backup-cancel) must not open for ${label}`
        )
        ctx.assert.equal(
          gpui.readUi()?.elements?.['backup-stage'],
          undefined,
          `backup-stage must not appear for ${label}`
        )
        ctx.assert.equal(
          existsSync(join(profile.dataDir, 'gpui-personal-restore.pending.json')),
          false,
          `Pending restore journal must not be written for ${label}`
        )
        ctx.assert.equal(gpui.readUi()?.libraryCount ?? 0, beforeCount, `DB must remain unmutated after ${label}`)
      }
      rmSync(oversizedBackup, { force: true })
    }
  })

  suite.test({
    id: 'F18-T2-03',
    feature: 'F18',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['migration', 'utf8-bom', 'corrupt-json', 'idempotent'],
    title: 'Legacy migration with UTF-8 BOM settings.json and corrupt auxiliary JSON migrates tracks cleanly and is idempotent',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f18-t2-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeLegacyElectronProfileFixture(profile.legacyDir, {
        musicDir: profile.musicDir,
        settingsWithBom: true,
        settingsOverrides: { trackActivationMode: 'singleClick' }
      })
      writeFileSync(join(profile.legacyDir, 'music-library.json'), '{corrupt-json!!!', 'utf8')

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        legacyProfileDir: profile.legacyDir
      })
      const firstUi = await gpui.waitUntil(() => {
        const cur = gpui.readUi()
        return cur && cur.libraryCount >= 2 && cur.playlists?.length >= 1 ? cur : null
      }, 'BOM legacy profile migrated cleanly', 30000)
      const firstTracks = firstUi.libraryCount
      if (existsSync(profile.settingsPath)) {
        const bytes = readFileSync(profile.settingsPath)
        ctx.assert.notEqual(bytes[0], 0xef, 'Migrated settings.json must strip UTF-8 BOM')
      }
      await gpui.close()

      const second = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        legacyProfileDir: profile.legacyDir
      })
      const secondUi = await second.waitUntil(() => {
        const cur = second.readUi()
        return cur && cur.libraryCount >= 2 ? cur : null
      }, 'second boot settled')
      ctx.assert.equal(secondUi.libraryCount, firstTracks, 'Track count must not duplicate on repeat migration')
    }
  })

  suite.test({
    id: 'F18-T2-04',
    feature: 'F18',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['backup', 'dependencies', 'cancel', 'negative'],
    title: 'PersonalBackup overlay toggles domain dependencies (backup-restore-library) and backup-cancel leaves DB untouched',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f18-t2-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const depBackup = join(workDir, 'dep-cancel-backup.json')
      ctx.fixtures.writePersonalBackupFixture(depBackup, {
        version: 2,
        playlists: [{ id: 'pb-cancel-pl', name: 'Should Never Exist', trackIds: [] }],
        musicRecords: { ratings: [{ entityId: 't-1', rating: 5 }] }
      })
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {})

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openSystemSettings(gpui)
      await gpui.waitForElement('backup-select', 10000)
      await gpui.clickElement('backup-select')
      await driveNativeFileDialog(gpui, depBackup)

      await gpui.waitForElement('backup-stage', 15000)
      await gpui.waitForElement('backup-restore-library', 10000)
      await gpui.clickElement('backup-restore-library')
      await gpui.waitForElement('backup-refresh', 10000)
      await gpui.clickElement('backup-refresh')

      await gpui.waitForElement('backup-cancel', 10000)
      await gpui.clickElement('backup-cancel')
      await gpui.waitUntil(
        () => !gpui.readUi()?.elements?.['backup-cancel'] && !gpui.readUi()?.elements?.['backup-stage'],
        'PersonalBackup restore overlay dismissed after backup-cancel',
        10000
      )

      ctx.assert.equal(
        existsSync(join(profile.dataDir, 'gpui-personal-restore.pending.json')),
        false,
        'Cancel must not stage gpui-personal-restore.pending.json'
      )
      ctx.assert.equal(
        (gpui.readUi()?.playlists || []).some((p) => p.title === 'Should Never Exist' || p.name === 'Should Never Exist'),
        false,
        'Cancel must leave playlists untouched'
      )
      if (existsSync(profile.dbPath)) {
        const db = new DatabaseSync(profile.dbPath, { readOnly: true })
        try {
          const rows = db.prepare('SELECT steps FROM personal_rating_values').all()
          ctx.assert.equal(rows.length, 0)
        } finally {
          db.close()
        }
      }
    }
  })

  suite.test({
    id: 'F18-T2-05',
    feature: 'F18',
    tier: 2,
    targets: ['server'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['server', 'migrate', 'non-empty', 'negative'],
    title: 'twilight-server.exe migrate --apply targeting non-empty initialized --data directory refuses overwrite cleanly',
    timeoutMs: 60000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f18-t2-05')
      const fakeDesktop = join(workDir, 'fake-desktop')
      ctx.fixtures.writeGpuiSettings(fakeDesktop, { language: 'zh-CN', theme: 'dark', softwareVolume: 0 })

      const bundleDir = join(workDir, 'migration-bundle')
      const expMig = ctx.gpui.runServerCli([
        'export-migration',
        '--from',
        join(fakeDesktop, 'data'),
        '--to',
        bundleDir,
        '--stopped'
      ])
      ctx.assert.equal(expMig.status, 0)

      const occupied = join(workDir, 'occupied-server-data')
      mkdirSync(occupied, { recursive: true })
      const initRes = ctx.gpui.runServerCli(['init', '--data', occupied])
      ctx.assert.equal(initRes.status, 0)

      const migFail = ctx.gpui.runServerCli(['migrate', '--from', bundleDir, '--data', occupied, '--apply'])
      ctx.assert.notEqual(migFail.status, 0, 'migrate --apply into non-empty initialized --data must fail cleanly')
    }
  })
}
