'use strict'
// Behavioral oracle: the reference's actual genre service over its own schema and an ephemeral SQLite.
const fs = require('node:fs'),
  path = require('node:path'),
  { pathToFileURL } = require('node:url'),
  { DatabaseSync } = require('node:sqlite')
async function run(reference, out) {
  const { LibraryDatabaseGenres, GENRE_SCHEMA_SQL } = await import(
    pathToFileURL(path.resolve(reference, 'src/main/library/libraryDatabaseGenres.ts')).href
  )
  const sql = new DatabaseSync(':memory:')
  try {
    sql.exec(
      'CREATE TABLE catalog_sources(id TEXT);CREATE TABLE catalog_memberships(source_id TEXT);' +
        GENRE_SCHEMA_SQL
    )
    const service = new LibraryDatabaseGenres({
      sql,
      transaction(fn) {
        sql.exec('BEGIN')
        try {
          const v = fn()
          sql.exec('COMMIT')
          return v
        } catch (e) {
          sql.exec('ROLLBACK')
          throw e
        }
      },
      collectionExists: () => true
    })
    const evidence = [
      ['a', 'first', 'local', ['Dream Pop', 'Dream Pop', '摇滚乐']],
      ['a', 'second', 'local', ['dream pop']],
      ['b', 'first', 'local', ['Dream Pop']],
      ['b', 'remote', 'qq', ['Dream Pop', 'Blue Velvet']]
    ]
    for (const [id, key, provider, values] of evidence)
      service.ingest({
        target: { kind: 'collection', id },
        key,
        provider,
        origin: 'source',
        provenance: 'fixture',
        raw: { format: 'array', values }
      })
    const both = (t, u) => ({ tree: service.tree(t), unmapped: service.unmapped(u) })
    const result = {
      evidence,
      initial: both({ parentId: null, offset: 2, limit: 4 }, {}),
      children: both({ parentId: 'genre:rock' }, { provider: 'qq', search: 'dream' })
    }
    service.map({
      revision: service.revision(),
      provider: 'qq',
      value: 'Dream Pop',
      genreId: null,
      ignored: true
    })
    result.ignored = both({ search: 'ja' }, { includeIgnored: true })
    const { genreId } = service.map({
      revision: service.revision(),
      provider: 'local',
      value: 'Dream Pop',
      create: { name: '梦幻流行', nameEn: 'Dream Pop', parentId: 'genre:pop' }
    })
    result.created = both({ parentId: 'genre:pop' }, { includeIgnored: true })
    service.edit({
      action: 'update',
      revision: service.revision(),
      genreId,
      name: '梦流行',
      parentId: 'genre:rock'
    })
    result.moved = both({ search: 'dream' }, {})
    service.edit({
      action: 'delete',
      revision: service.revision(),
      genreId,
      replacement: 'genre:pop'
    })
    result.deleted = both({ parentId: 'genre:rock' }, { includeIgnored: true })
    fs.writeFileSync(out, JSON.stringify(result, null, 2).replaceAll(genreId, '<new-genre>') + '\n')
  } finally {
    sql.close()
  }
}
run(...process.argv.slice(2)).catch((e) => {
  console.error(e)
  process.exitCode = 1
})
