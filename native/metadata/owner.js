// Runs only on TwilightDb's serialized writer in a separate, immutable first-party realm.
// Provider code and provider responses never become SQL, filenames or executable JS here.
import { LibraryDatabaseEntityMetadata } from '../../src/main/library/libraryDatabaseEntityMetadata.ts'
import { LibraryDatabaseExploration } from '../../src/main/library/libraryDatabaseExploration.ts'
import { LibraryDatabaseIdentificationSchedule } from '../../src/main/library/libraryDatabaseIdentificationSchedule.ts'
import { taskArchive } from './archive.js'
import { explorationReads } from './exploration_reads.js'
import { artistProfileOperations } from './artist_profile.js'
import { rhineDocumentOperations, rhineRepository } from './rhine.js'
let rhineUnit
const rhine = () => (rhineUnit ??= rhineRepository(owner))
const graphChanged = () => {
  sql.prepare('UPDATE music_exploration_state SET revision=revision+1 WHERE id=1').run()
  sql.prepare("UPDATE browse_revisions SET revision=revision+1 WHERE scope='catalog'").run()
}
const sql = {
  isTransaction: true,
  exec(statement) {
    // The graph owner explicitly invalidates its read token when a referenced entity is renamed.
    if (
      statement.trim() ===
      "UPDATE music_exploration_state SET revision=revision+1 WHERE id=1;\n  UPDATE catalog_state SET value=CAST(value AS INTEGER)+1 WHERE key='revision';"
    )
      return graphChanged()
    throw Error('Unsupported metadata transaction command')
  },
  prepare(statement) {
    const text = statement
      .replace(
        'SELECT value FROM catalog_state WHERE key=\x27revision\x27',
        'SELECT revision AS value FROM browse_revisions WHERE scope=\x27catalog\x27'
      )
      .replace(/\bcatalog_entity_sources\b/g, 'catalog_native_entity_sources')
      .replace(/\bmetadata_entities\b/g, 'identity_targets')
      .replace(/\bcatalog_bindings\b/g, 'catalog_native_bindings')
    const query = (mode, args) => {
      const out = JSON.parse(globalThis.__metadataSql(mode, text, JSON.stringify(args)))
      if (out.error) throw Error(out.error)
      if (mode === 'run') return out
      const objects = out.rows.map((row) =>
        Object.fromEntries(out.columns.map((name, i) => [name, row[i]]))
      )
      return mode === 'get' ? objects[0] : objects
    }
    return {
      get: (...args) => query('get', args),
      all: (...args) => query('all', args),
      run: (...args) => query('run', args)
    }
  }
}
const owner = {
  sql,
  workScope: 'requested',
  historyCatalog: 'native_metadata_history_catalog',
  music: () => rhine().repository,
  albumAliases: (id) => rhine().aliases.get(id) ?? [id],
  transaction: (fn) => fn(),
  contentRevision: () =>
    sql.prepare("SELECT revision FROM browse_revisions WHERE scope='library'").get().revision,
  metadataRevision: () =>
    sql.prepare('SELECT revision FROM browse_revisions WHERE scope=\x27metadata\x27').get()
      .revision,
  exploration: () => explore
}
const explore = new LibraryDatabaseExploration(owner)
const repo = new LibraryDatabaseEntityMetadata(owner)
const library = new LibraryDatabaseEntityMetadata({
  ...owner,
  workScope: 'library'
})
const nativeSchedule = new LibraryDatabaseIdentificationSchedule(sql, library, owner.transaction)
const importedSchedule = new LibraryDatabaseIdentificationSchedule(
  sql,
  library,
  owner.transaction,
  'native_imported_history_catalog'
)
function scheduleOwner() {
  return sql
    .prepare('SELECT 1 FROM metadata_history_imports WHERE horizon IS NOT NULL LIMIT 1')
    .get()
    ? importedSchedule
    : nativeSchedule
}
// Explicit work retains its original entry points even while an older profile
// is waiting for the source sequences or a staged platform import to resolve.
function barrier() {
  return sql.prepare('SELECT reason FROM native_metadata_auto_barrier').get().reason
}
const executor = (ready) => (ready === false || barrier() ? repo : library)
const ops = {
  refreshCandidateNames: (id, ids) => repo.identification.refreshCandidateNames(id, ids),
  healthRead: (operation, ...args) => {
    if (operation === 'detail') return repo.detail(...args)
    if (operation === 'candidates') return repo.identification.candidates(...args)
    if (operation === 'artwork') return repo.artwork(...args)
    throw Error('Unknown library health read')
  },
  healthEdit: (operation, request, now) => {
    let result
    if (operation === 'text') result = repo.override(request, now)
    else if (operation === 'source') result = repo.sourcePreference(request, now)
    else if (operation === 'artwork') result = repo.artworkOverride(request, now)
    else throw Error('Unknown library health edit')
    sql.prepare("UPDATE browse_revisions SET revision=revision+1 WHERE scope='metadata'").run()
    return result
  },
  trackMetadataRead: (id, language, sourceProvider, offset = 0, revision) => {
    const detail = repo.detail(id, language, { sourceProvider })
    const credits = detail.link?.state === 'confirmed' && detail.targetId
      ? repo.credits({ entityId: id, entityRevision: detail.revision, offset, limit: 20, ...(revision ? { revision } : {}) })
      : null
    return { detail, credits }
  },
  ...rhineDocumentOperations(owner, rhine),
  legacyBegin: (q, now) => library.legacy.begin(q, now),
  legacyStage: (id, entries, now) => library.legacy.stage(id, entries, now),
  legacyPublish: (id, now) => library.legacy.publish(id, now),
  legacyStatus: (id, op) => library.legacy.status(id, op),
  legacyCancel: (id, op, now) => library.legacy.cancel(id, op, now),
  ...explorationReads(owner),
  ...artistProfileOperations(sql, repo, explore),
  scheduleStatus: () => ({ ...nativeSchedule.status(), blocker: barrier() }),
  schedule: (q, now, ready) =>
    ready === false || barrier()
      ? { ...nativeSchedule.status(), processed: 0, more: false }
      : scheduleOwner().advance(q, now, true),
  libraryRecover: (now) => library.recover(now),
  libraryClaim: (now, ready) => executor(ready).claim(now),
  libraryDue: (ready) => executor(ready).nextAttempt(),
  libraryFinish: (work, result, now, configuration, ready) =>
    library.finish(work, result, now, configuration, ready === false || !!barrier()),
  archive: (q) => taskArchive(sql, repo, q),
  input: (id) => repo.identification.input(id),
  identity: (id) => repo.identification.detail(id),
  enqueueIdentify: (q, now) => repo.enqueueIdentification(q, now),
  enqueueEnrich: (q, now) => repo.enqueue(q, now),
  recover: (now) => repo.recover(now),
  claim: (now) => repo.claim(now),
  finish: (work, result, now) => repo.finish(work, result, now),
  cancel: (id, batch, now, generation) => repo.cancel(id, batch, now, generation),
  due: () => repo.nextAttempt(),
  jobs: (q) => repo.jobs(q),
  sources: (q) => repo.taskSources(q),
  requery: (q, contexts, now) => repo.requery(q, contexts, now)
}
globalThis.__metadataDispatch = (op, arg) => {
  try {
    rhineUnit = undefined
    const result = ops[op](...JSON.parse(arg)) ?? null
    rhineUnit?.flush()
    return JSON.stringify({ result })
  } catch (e) {
    return JSON.stringify({ error: e.message, code: e.code })
  } finally {
    rhineUnit = undefined
  }
}
