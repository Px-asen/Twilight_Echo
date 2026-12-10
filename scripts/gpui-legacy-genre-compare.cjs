'use strict'
const assert = require('node:assert/strict'),
  fs = require('node:fs'),
  { DatabaseSync } = require('node:sqlite')
const [source, destination, out] = process.argv.slice(2)
const orig = new DatabaseSync(source, { readOnly: true }),
  native = new DatabaseSync(destination, { readOnly: true })
try {
  const entries = [
    [
      'nodes',
      'SELECT id,name,name_en,parent_id,dictionary_version,user_modified FROM music_genres ORDER BY id',
      'SELECT g.id,g.name,g.name_en,e.parent_genre_id AS parent_id,g.dictionary_version,g.user_modified FROM music_genres g LEFT JOIN music_genre_edges e ON e.child_genre_id=g.id ORDER BY g.id'
    ],
    [
      'aliases',
      'SELECT provider,normalized,value,genre_id,ignored,normalization_version,user_modified FROM music_genre_aliases ORDER BY provider,normalized',
      'SELECT provider,normalized,raw_value AS value,genre_id,ignored,normalization_version,user_modified FROM music_genre_scoped_aliases ORDER BY provider,normalized'
    ],
    [
      'sourceFacts',
      'SELECT target_kind,target_id,evidence_key,provider,origin,provenance,raw,values_json FROM music_genre_evidence ORDER BY target_kind,target_id,evidence_key',
      'SELECT target_kind,target_id,evidence_key,provider,origin,provenance,raw_json AS raw,values_json FROM music_genre_evidence ORDER BY target_kind,target_id,evidence_key'
    ],
    [
      'manualOverrides',
      'SELECT target_kind,target_id,genre_ids FROM music_genre_overrides ORDER BY target_kind,target_id',
      'SELECT target_kind,target_id,genre_ids_json AS genre_ids FROM music_genre_overrides ORDER BY target_kind,target_id'
    ]
  ]
  const report = {}
  for (const [key, a, b] of entries) {
    const s = orig.prepare(a).all(),
      n = native.prepare(b).all()
    assert.deepEqual(n, s, key)
    report[key] = s.length
  }
  const facts = native
    .prepare(
      'SELECT target_kind,target_id,evidence_key,provider,raw_json AS raw,values_json FROM music_genre_evidence ORDER BY provider,target_kind,target_id,evidence_key'
    )
    .all()
  fs.writeFileSync(
    out,
    JSON.stringify(
      {
        compared: report,
        sourceFacts: facts,
        profileSource: 'original Electron genre-workspace interaction fixture',
        matched: true
      },
      null,
      2
    )
  )
} finally {
  orig.close()
  native.close()
}
