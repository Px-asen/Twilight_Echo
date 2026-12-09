'use strict'
// Extract the shipping SQLite seed, not a translated or hand-maintained genre list.
const { DatabaseSync } = require('node:sqlite')
const fs = require('node:fs'),
  path = require('node:path'),
  { pathToFileURL } = require('node:url')
async function run(reference, out) {
  const { GENRE_SCHEMA_SQL } = await import(
    pathToFileURL(path.resolve(reference, 'src/main/library/libraryDatabaseGenres.ts')).href
  )
  const db = new DatabaseSync(':memory:')
  try {
    db.exec(
      'CREATE TABLE catalog_sources(id TEXT); CREATE TABLE catalog_memberships(source_id TEXT);' +
        GENRE_SCHEMA_SQL
    )
    const nodes = db
      .prepare(
        'SELECT id,name,name_en AS english,parent_id AS parent,dictionary_version AS version FROM music_genres ORDER BY rowid'
      )
      .all()
    const aliases = db.prepare(
      "SELECT value FROM music_genre_aliases WHERE provider='*' AND genre_id=? ORDER BY rowid"
    )
    for (const n of nodes) n.aliases = aliases.all(n.id).map((a) => a.value)
    fs.writeFileSync(out, JSON.stringify(nodes, null, 2) + '\n')
  } finally {
    db.close()
  }
}
run(...process.argv.slice(2)).catch((e) => {
  console.error(e)
  process.exitCode = 1
})
