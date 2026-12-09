// The original SQL pager, evidence normalization, facets, licensing and token rules. The only
// host port is bound row queries on a private read-only WAL reader; there is no Node or file API.
import {
  LibraryDatabaseGenreBrowse,
  GENRE_PLATFORM_ALBUM_TARGET_SQL
} from '../../src/main/library/libraryDatabaseGenreBrowse.ts'
import { LibraryDatabaseGenres } from '../../src/main/library/libraryDatabaseGenres.ts'
import { LibraryDatabaseFocus } from '../../src/main/library/libraryDatabaseFocus.ts'
import { validCorePayload } from '../../src/shared/coreRequestValidation.ts'
import { validRemoteDspEdit } from '../../src/shared/remoteDsp.ts'
function query(mode, stmt, args) {
  const r = JSON.parse(globalThis.__genreRead(mode, stmt, JSON.stringify(args)))
  if (r.error) throw Error(r.error)
  const rows = r.rows.map((row) => Object.fromEntries(r.columns.map((k, i) => [k, row[i]])))
  return mode === 'get' ? rows[0] : rows
}
function services() {
  const sql = {
    isTransaction: true,
    function() {
      /* The Rust UDF reads a revision-scoped canonical album map. */
    },
    prepare: (stmt) => ({
      get: (...a) => query('get', stmt, a),
      all: (...a) => query('all', stmt, a)
    })
  }
  const owner = {
    sql,
    albumAliases: () => new Map(),
    contentRevision: () => globalThis.__genreRevision('library'),
    metadataRevision: () => globalThis.__genreRevision('metadata'),
    transaction: (f) => f(),
    resolve: (sourceId) => ({ id: sourceId }),
    collectionExists: (id) =>
      !!sql
        .prepare(
          `SELECT 1 FROM albums WHERE album_key=? UNION ALL SELECT 1 FROM catalog_sources s WHERE s.provider<>'local' AND s.album_key=? AND ${GENRE_PLATFORM_ALBUM_TARGET_SQL} AND EXISTS(SELECT 1 FROM catalog_memberships m WHERE m.source_id=s.id) LIMIT 1`
        )
        .get(id, id)
  }
  return {
    browser: new LibraryDatabaseGenreBrowse(owner),
    genres: new LibraryDatabaseGenres(owner),
    focus: new LibraryDatabaseFocus(owner)
  }
}
let service = services()
const run = (op, raw, options) => {
  const q = JSON.parse(raw),
    context = JSON.parse(options)
  if (context.reset) service = services()
  const { browser, genres, focus } = service
  switch (op) {
    case 'remote.validate':
      return JSON.stringify(validCorePayload(q.name, q.payload))
    case 'remote.dsp.validate':
      return JSON.stringify(validCorePayload(q.name, q.payload) && validRemoteDspEdit(q.payload))
    case 'focus.state':
      return JSON.stringify(focus.state())
    case 'focus.query':
      return JSON.stringify(focus.query(q, context))
    case 'focus.facets':
      return JSON.stringify(focus.facets(q, context))
    case 'focus.playback':
      return JSON.stringify(focus.playbackPage(q, context))
    case 'focus.saved.list':
      return JSON.stringify(focus.savedList(q))
    case 'tree':
      return JSON.stringify(genres.tree(q))
    case 'evidence':
      return JSON.stringify(genres.evidence(q))
    case 'browse':
      return JSON.stringify(browser.browse(q, context))
    case 'members':
      return JSON.stringify(browser.members(q, context))
    case 'facets':
      return JSON.stringify(browser.facets(q, context))
    case 'contains':
      return JSON.stringify(browser.containsSources(q.scope, q.ids, context))
    default:
      throw Error('未知的分类浏览读取')
  }
}

globalThis.runGenreRead = (op, raw, options) => {
  try {
    return run(op, raw, options)
  } catch (e) {
    if (e?.code === 'STALE_REVISION') return JSON.stringify({ nativeFailure: 'STALE_REVISION' })
    throw e
  }
}
