// First-party indexing only. The host supplies a private SQLite copy, never the original.
import { LibraryDatabaseCatalog } from '../../src/main/library/libraryDatabaseCatalog.ts'

const sql = {
  prepare(text) {
    const query = (mode, args) => {
      const result = JSON.parse(globalThis.__legacySql(mode, text, JSON.stringify(args)))
      if (result.error) throw Error(result.error)
      if (mode === 'run') return result
      const rows = result.rows.map(row => Object.fromEntries(result.columns.map((key, i) => [key, row[i]])))
      return mode === 'get' ? rows[0] : rows
    }
    return { get: (...args) => query('get', args), all: (...args) => query('all', args), run: (...args) => query('run', args) }
  }
}
const catalog = new LibraryDatabaseCatalog({ sql, transaction: action => action() })
globalThis.__legacyComplete = () => {
  try {
    const before = catalog.status()
    const after = before.localPending ? catalog.advance(200) : before
    return JSON.stringify({ result: after })
  } catch (error) {
    return JSON.stringify({ error: String(error?.message ?? error) })
  }
}
globalThis.__legacyAbortImports = () => {
  const jobs = sql.prepare('SELECT id FROM catalog_imports').all()
  for (const job of jobs) catalog.sync({ kind: 'abort', id: job.id })
  return jobs.length
}
