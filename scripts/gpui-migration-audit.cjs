'use strict'
// Read-only SQLite online backups; imports use only the copies and a fresh audit database.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { DatabaseSync, backup } = require('node:sqlite')
const root = path.resolve(__dirname, '..')
const source = path.resolve(process.argv[2])
const output = path.resolve(process.argv[3])
const snapshot = path.join(output, 'source')
const target = path.join(output, 'migrated.sqlite')
async function main() {
  assert(!fs.existsSync(output), 'audit directory must be new')
  fs.mkdirSync(snapshot, { recursive: true })
  const backups = []
  for (const file of ['music-library.sqlite', 'core-state.sqlite']) {
    const input = path.join(source, file)
    if (!fs.existsSync(input)) continue
    const db = new DatabaseSync(input, { readOnly: true })
    const start = new Date().toISOString()
    await backup(db, path.join(snapshot, file))
    db.close()
    backups.push({ file, startedAt: start, finishedAt: new Date().toISOString() })
  }
  // Only playlist migration fallback is needed; settings and credentials are not audit inputs.
  const input = path.join(source, 'playlists.json')
  if (fs.existsSync(input)) {
    const bytes = fs.readFileSync(input)
    assert(bytes.equals(fs.readFileSync(input)), 'source playlist changed during read')
    fs.writeFileSync(path.join(snapshot, 'playlists.json'), bytes)
  }
  fs.writeFileSync(
    path.join(output, 'environment.json'),
    JSON.stringify({ source, snapshot, target, backups }, null, 2)
  )
  const exe = path.join(root, 'target/debug/examples/legacy_migration_audit.exe')
  try {
    const raw = execFileSync(exe, [snapshot, target], {
      encoding: 'utf8',
      windowsHide: true,
      timeout: 180000
    })
    fs.writeFileSync(path.join(output, 'import.json'), raw)
    const sourceDb = new DatabaseSync(path.join(snapshot, 'music-library.sqlite'), {
      readOnly: true
    })
    const targetDb = new DatabaseSync(target, { readOnly: true })
    const tables = (db) =>
      new Set(
        db
          .prepare("SELECT name FROM sqlite_master WHERE type='table'")
          .all()
          .map((r) => r.name)
      )
    const sourceTables = tables(sourceDb),
      targetTables = tables(targetDb)
    const counts = []
    for (const [original, migrated] of [
      ['tracks', 'tracks'],
      ['files', 'physical_files'],
      ['cue_definitions', 'cue_sheets'],
      ['personal_rating_values', 'personal_rating_values'],
      ['personal_preference_values', 'personal_preference_values'],
      ['personal_tags', 'personal_tags'],
      ['personal_tag_members', 'personal_tag_assignments'],
      ['personal_focus_queries', 'personal_focus_presets'],
      ['queues', 'queues'],
      ['queue_entries', 'queue_entries']
    ]) {
      if (sourceTables.has(original) && targetTables.has(migrated))
        counts.push({
          source: original,
          target: migrated,
          sourceCount: sourceDb.prepare(`SELECT COUNT(*) AS n FROM ${original}`).get().n,
          targetCount: targetDb.prepare(`SELECT COUNT(*) AS n FROM ${migrated}`).get().n
        })
    }
    // Exact identity/sequence checks are retained separately from counts; no user song names are printed.
    const checks = []
    for (const [label, query] of [
      ['track identities', 'SELECT id FROM tracks ORDER BY id'],
      [
        'queue occurrences',
        'SELECT queue_id,position,entry_id,track_id,original_position FROM queue_entries ORDER BY queue_id,position'
      ]
    ]) {
      const a = sourceDb.prepare(query).all(),
        b = targetDb.prepare(query).all()
      checks.push({
        label,
        passed: JSON.stringify(a) === JSON.stringify(b),
        sourceRows: a.length,
        targetRows: b.length
      })
    }
    const targetTrack = targetDb.prepare(
      'SELECT codec,bits_per_sample,sample_rate,duration,cue_start_sec,cue_end_sec FROM tracks WHERE id=?'
    )
    const metadataDifferences = { codec: 0, bitDepth: 0, sampleRate: 0, duration: 0, cueRange: 0 }
    for (const row of sourceDb.prepare('SELECT id,payload FROM tracks').iterate()) {
      const original = JSON.parse(row.payload),
        migrated = targetTrack.get(row.id)
      if (!migrated) continue
      if (migrated.codec !== (original.format ?? original.codec ?? '')) metadataDifferences.codec++
      if (migrated.bits_per_sample !== (original.bitDepth ?? original.bitsPerSample ?? null))
        metadataDifferences.bitDepth++
      if (migrated.sample_rate !== (original.sampleRate ?? null)) metadataDifferences.sampleRate++
      if (migrated.duration !== (original.duration ?? 0)) metadataDifferences.duration++
      if (
        migrated.cue_start_sec !== (original.cueRange?.startSeconds ?? original.cueStart ?? null) ||
        migrated.cue_end_sec !== (original.cueRange?.endSeconds ?? original.cueEnd ?? null)
      )
        metadataDifferences.cueRange++
    }
    const fileLookup = targetDb.prepare(
      'SELECT size,mtime_ms,source_identity_json,source_metadata_json FROM physical_files WHERE file_key=?'
    )
    const fileDifferences = { size: 0, mtime: 0, rawIdentity: 0, rawMetadata: 0 }
    for (const row of sourceDb
      .prepare('SELECT file_key,identity,audio_metadata FROM files')
      .iterate()) {
      const identity = JSON.parse(row.identity || '{}'),
        metadata = JSON.parse(row.audio_metadata || '{}')
      const file = fileLookup.get(row.file_key)
      if (!file || file.size !== (identity.size ?? metadata.size ?? 0)) fileDifferences.size++
      if (!file || file.mtime_ms !== Math.floor(identity.mtimeMs ?? metadata.mtimeMs ?? 0))
        fileDifferences.mtime++
      if (!file || file.source_identity_json !== row.identity) fileDifferences.rawIdentity++
      if (!file || file.source_metadata_json !== row.audio_metadata) fileDifferences.rawMetadata++
    }
    sourceDb.close()
    targetDb.close()
    const passed =
      counts.every((c) => c.sourceCount === c.targetCount) &&
      checks.every((c) => c.passed) &&
      Object.values(metadataDifferences).every((n) => n === 0) &&
      Object.values(fileDifferences).every((n) => n === 0)
    const report = {
      passed,
      import: JSON.parse(raw),
      counts,
      checks,
      metadataDifferences,
      fileDifferences,
      completeMigrationAcceptance: false
    }
    fs.writeFileSync(path.join(output, 'report.json'), JSON.stringify(report, null, 2))
    console.log(
      JSON.stringify({ output, passed, counts, checks, metadataDifferences, fileDifferences })
    )
    if (!passed) process.exitCode = 1
  } catch (error) {
    fs.writeFileSync(path.join(output, 'failure.txt'), String(error))
    throw error
  }
}
main().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
