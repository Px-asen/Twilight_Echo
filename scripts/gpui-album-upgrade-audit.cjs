// Verify a release upgrade on a read-only SQLite backup, never on its source.
'use strict'
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { DatabaseSync, backup } = require('node:sqlite')
const { execFileSync } = require('node:child_process')
async function main() {
  const [source, output, mode] = process.argv.slice(2)
  const upgrades = new Map([['--ratings', 7], ['--catalog', 8], ['--preferences', 9], ['--tags', 10], ['--versions', 11]])
  if (!source || !output || fs.existsSync(output) || (mode && !upgrades.has(mode)))
    throw Error('Supply a SQLite file and a new evidence directory; --ratings (7 → 8), --catalog (8 → 9), --preferences (9 → 10), --tags (10 → 11), or --versions (11 → 12)')
  const from = upgrades.get(mode) ?? 6
  const to = from + 1
  fs.mkdirSync(output, { recursive: true })
  const frozen = path.resolve(output, 'before.sqlite'),
    candidate = path.resolve(output, 'after.sqlite')
  const original = new DatabaseSync(source, { readOnly: true })
  try {
    assert.equal(original.prepare('PRAGMA user_version').get().user_version, from)
    await backup(original, frozen)
  } finally {
    original.close()
  }
  fs.copyFileSync(frozen, candidate)
  const helpers = {
    '--tags': '.cache/recovery/release-tags-schema11',
    '--preferences': '.cache/recovery/hifi-schema10',
    '--catalog': '.cache/recovery/native-index-schema9',
    '--ratings': '.cache/recovery/release-rating-schema8'
  }
  const helper = process.env.TWILIGHT_GPUI_CATALOG_AUDIT || path.resolve(__dirname, '..',
    mode === '--versions' ? 'target/debug/examples' : (helpers[mode] || '.cache/recovery/album-actions-schema7'),
    'catalog_query_audit.exe')
  let failedUpgradeRolledBack
  if (mode === '--tags') {
    // Intentionally collide with a late DDL statement in a second copy.
    const partial = path.join(output,'interrupted.sqlite')
    fs.copyFileSync(frozen,partial)
    const damaged = new DatabaseSync(partial)
    damaged.exec('CREATE TABLE tag_import_baselines(preexisting INTEGER)')
    damaged.close()
    assert.throws(()=>execFileSync(helper,[partial,path.join(output,'unexpected.json')],{stdio:'pipe',windowsHide:true}), error=>error.status!==0 && String(error.stderr).includes('tag_import_baselines'))
    const inspected = new DatabaseSync(partial,{readOnly:true})
    try {
      assert.equal(inspected.prepare('PRAGMA user_version').get().user_version,10)
      assert(!inspected.prepare('PRAGMA table_info(personal_tags)').all().some(c=>c.name==='members_revision'||c.name==='name_revision'))
      assert.equal(inspected.prepare("SELECT count(*) n FROM sqlite_schema WHERE name='tags_created'").get().n,0)
      failedUpgradeRolledBack=true
    } finally { inspected.close() }
  }
  if(mode==='--versions'){
    const partial=path.join(output,'interrupted.sqlite')
    fs.copyFileSync(frozen,partial)
    const damaged=new DatabaseSync(partial)
    damaged.exec('CREATE TABLE version_playlist_sources(preexisting INTEGER)')
    damaged.close()
    assert.throws(()=>execFileSync(helper,[partial,path.join(output,'unexpected.json')],{stdio:'pipe',windowsHide:true}),e=>e.status!==0&&String(e.stderr).includes('version_playlist_sources'))
    const inspect=new DatabaseSync(partial,{readOnly:true})
    try{
      assert.equal(inspect.prepare('PRAGMA user_version').get().user_version,11)
      assert.equal(inspect.prepare("SELECT count(*) n FROM sqlite_schema WHERE name='version_import_baselines'").get().n,0)
      failedUpgradeRolledBack=true
    }finally{inspect.close()}
  }
  execFileSync(
    helper,
    [candidate, path.resolve(output, 'catalog.json')],
    { windowsHide: true }
  )
  const db = new DatabaseSync(candidate, { readOnly: true })
  try {
    db.prepare('ATTACH ? AS previous').run(frozen)
    assert.equal(db.prepare('PRAGMA main.user_version').get().user_version, to)
    assert.equal(db.prepare('PRAGMA main.integrity_check').get().integrity_check, 'ok')
    assert.equal(db.prepare('PRAGMA main.foreign_key_check').all().length, 0)
    const rows = {}
    if(mode==='--versions'){
      const imported=db.prepare("SELECT d.payload_json,w.watermark_revision FROM previous.app_kv_domains d JOIN previous.legacy_sync_watermarks w ON w.domain='core_versions' WHERE d.domain='core:versions'").get()
      const base=db.prepare("SELECT payload_json,revision watermark_revision FROM version_import_baselines WHERE origin=''").get()
      assert.deepEqual(base,imported)
    }
    for (const table of [
      'tracks',
      'physical_files',
      'catalog_entities',
      'catalog_sources',
      'catalog_aliases',
      ...(mode === '--versions' ? ['catalog_versions','catalog_version_sources','catalog_import_rows','metadata_identification_inputs','tag_import_baselines'] : []),
      'queues',
      'queue_entries',
      'queue_snapshots',
      'playlists',
      'playlist_items',
      'personal_tags',
      'personal_tag_assignments',
      'personal_tag_history',
      'app_kv_domains',
      'listening_track_stats',
      ...(mode ? ['personal_rating_values', 'personal_rating_history'] : []),
      ...(from >= 8 ? ['catalog_memberships','catalog_release_projects','catalog_import_rows','metadata_identity_links','catalog_version_sources'] : []),
      ...(from >= 9 ? ['personal_preference_values','personal_preference_history','native_catalog_progress'] : [])
    ]) {
      // v8 adds provenance, but old history values, IDs and order must survive intact.
      const columns = mode === '--ratings' && table === 'personal_rating_history' ? 'id,target_key,steps,changed_at,source'
        : mode==='--tags' && table==='personal_tags' ? 'id,normalized_name,display_name,color,created_at,updated_at'
        : mode === '--preferences' && table === 'personal_preference_history' ? 'id,target_key,state,changed_at,source' : '*'
      assert.equal(
        db
          .prepare(
            `SELECT count(*) n FROM (SELECT ${columns} FROM previous.${table} EXCEPT SELECT ${columns} FROM main.${table})`
          )
          .get().n,
        0,
        table + ' missing'
      )
      assert.equal(
        db
          .prepare(
            `SELECT count(*) n FROM (SELECT ${columns} FROM main.${table} EXCEPT SELECT ${columns} FROM previous.${table})`
          )
          .get().n,
        0,
        table + ' extra'
      )
      rows[table] = db.prepare(`SELECT count(*) n FROM main.${table}`).get().n
    }
    fs.writeFileSync(
      path.join(output, 'result.json'),
      JSON.stringify({ passed: true, from, to, rows, failedUpgradeRolledBack }, null, 2)
    )
  } finally {
    db.close()
  }
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
