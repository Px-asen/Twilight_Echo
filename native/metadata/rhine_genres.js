// The source compatibility owner keeps its revision, evidence and conflict rules.
// This adapter writes the existing native genre tables and portable import domain.
import { LibraryDatabaseGenreLegacy } from '../../src/main/library/libraryDatabaseGenreLegacy.ts'
import { MAX_GENRE_ID_LENGTH, normalizeGenreAlias } from '../../src/shared/musicGenres.ts'

export function rhineGenres(owner, collections) {
  const sql = owner.sql
  const raw = sql
    .prepare("SELECT payload_json FROM app_kv_domains WHERE domain='backup:music-transport'")
    .get()?.payload_json
  const data = raw ? JSON.parse(raw) : {}
  const tables = [
    'music_genre_import_nodes',
    'music_genre_alias_bridges',
    'music_genre_import_overrides'
  ]
  const initial = JSON.stringify(data)
  const rows = (name) => (data[name] ??= [])
  let changed = false
  const exists = (id) => collections.some((c) => c.collectionId === id)
  const genres = {
    importNodes(provider, nodes) {
      const originalIds = new Set(nodes.map((n) => n.id))
      data.music_genre_import_nodes = rows(tables[0]).filter(
        (n) => n.provider !== provider || originalIds.has(n.original_id)
      )
      sql
        .prepare('DELETE FROM music_genre_scoped_aliases WHERE provider=? AND user_modified=0')
        .run(provider)
      const result = {}
      for (const node of nodes) {
        const found = rows(tables[0]).find(
          (n) => n.provider === provider && n.original_id === node.id
        )
        if (found?.genre_id === null) continue
        const owned = `genre:import:${encodeURIComponent(provider)}:${encodeURIComponent(node.id)}`
        const id = found?.genre_id ?? owned
        if (id.length > MAX_GENRE_ID_LENGTH) throw Error('无效的流派分类参数')
        const current = sql.prepare('SELECT user_modified FROM music_genres WHERE id=?').get(id)
        if (!current) {
          const now = Date.now()
          sql
            .prepare(
              'INSERT INTO music_genres(id,slug,name,name_en,is_builtin,dictionary_version,user_modified,created_at,updated_at) VALUES(?,?,?,?,0,0,0,?,?)'
            )
            .run(id, id, node.name, node.nameEn || node.name, now, now)
        } else if (id === owned && !current.user_modified) {
          sql
            .prepare('UPDATE music_genres SET name=?,name_en=? WHERE id=?')
            .run(node.name, node.nameEn || node.name, id)
        }
        if (!found) rows(tables[0]).push({ provider, original_id: node.id, genre_id: id })
        for (const value of [node.name, ...(node.aliases ?? [])])
          sql
            .prepare('INSERT OR IGNORE INTO music_genre_scoped_aliases VALUES(?,?,?,?,0,1,0)')
            .run(provider, normalizeGenreAlias(value), value, id)
        result[node.id] = id
      }
      changed = true
      return result
    },
    projectImportedNodes(provider) {
      return rows(tables[0])
        .filter((n) => n.provider === provider)
        .sort((a, b) =>
          a.original_id < b.original_id ? -1 : a.original_id > b.original_id ? 1 : 0
        )
        .flatMap((n) => {
          const g = sql
            .prepare('SELECT id,name,name_en FROM music_genres WHERE id=?')
            .get(n.genre_id)
          return g
            ? [
                {
                  originalId: n.original_id,
                  id: g.id,
                  name: g.name,
                  nameEn: g.name_en,
                  aliases: sql
                    .prepare(
                      'SELECT raw_value FROM music_genre_scoped_aliases WHERE provider=? AND genre_id=? ORDER BY normalized'
                    )
                    .all(provider, g.id)
                    .map((a) => a.raw_value)
                }
              ]
            : []
        })
    },
    bridgeImportedAliases(importProvider, sourceProvider) {
      data.music_genre_alias_bridges = rows(tables[1]).filter(
        (r) => r.import_provider !== importProvider || r.provider !== sourceProvider
      )
      for (const r of sql
        .prepare(
          'SELECT normalized,raw_value,genre_id,ignored FROM music_genre_scoped_aliases WHERE provider=? AND user_modified=0'
        )
        .all(importProvider))
        rows(tables[1]).push({
          import_provider: importProvider,
          provider: sourceProvider,
          normalized: r.normalized,
          value: r.raw_value,
          genre_id: r.genre_id,
          ignored: r.ignored
        })
    },
    setImportedOverride(target, ids, key) {
      if (ids !== null) {
        if (target.kind !== 'collection' || !exists(target.id)) throw Error('专辑集合不存在')
        for (const id of ids)
          if (!sql.prepare('SELECT 1 FROM music_genres WHERE id=?').get(id))
            throw Error('流派不存在')
      }
      data.music_genre_import_overrides = rows(tables[2]).filter(
        (r) => r.target_kind !== target.kind || r.target_id !== target.id || r.import_key !== key
      )
      if (ids !== null)
        rows(tables[2]).push({
          target_kind: target.kind,
          target_id: target.id,
          import_key: key,
          genre_ids: JSON.stringify([...new Set(ids)].sort())
        })
    },
    evidence({ target }) {
      const row = sql
        .prepare(
          'SELECT genre_ids_json FROM music_genre_overrides WHERE target_kind=? AND target_id=?'
        )
        .get(target.kind, target.id)
      return { selection: { override: row ? JSON.parse(row.genre_ids_json) : null } }
    }
  }
  const legacy = new LibraryDatabaseGenreLegacy({
    ...owner,
    genres,
    albumCollections: () => collections.map((c) => ({ id: c.collectionId }))
  })
  return {
    legacy,
    flush() {
      const payload = JSON.stringify(data)
      if (payload !== initial) {
        sql
          .prepare(
            "INSERT INTO app_kv_domains(domain,revision,payload_json,updated_at) VALUES('backup:music-transport',1,?,?) ON CONFLICT(domain) DO UPDATE SET revision=revision+1,payload_json=excluded.payload_json,updated_at=excluded.updated_at"
          )
          .run(payload, Date.now())
        changed = true
      }
      if (changed)
        sql
          .prepare(
            "UPDATE browse_revisions SET revision=revision+1,updated_at=? WHERE scope='genres'"
          )
          .run(Date.now())
    }
  }
}
