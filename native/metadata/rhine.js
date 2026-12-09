// The original revisioned document owner runs inside the same SQLite transaction
// as the native catalog. Collection bindings are supplied only by the host.
import { LibraryDatabaseLegacyMusic } from '../../src/main/library/libraryDatabaseLegacyMusic.ts'
import { rhineGenres } from './rhine_genres.js'

export function rhineRepository(owner) {
  const collections = JSON.parse(globalThis.__metadataRhineCollections())
  if (collections.error) throw Error(collections.error)
  const aliases = new Map(collections.map((item) => [item.collectionId, item.aliases]))
  const genreOwner = rhineGenres(owner, collections)
  const repository = new LibraryDatabaseLegacyMusic({
    ...owner,
    albumAliases: (id) => aliases.get(id) ?? [id],
    genres: genreOwner.legacy
  })
  return {
    collections,
    aliases,
    repository,
    flush() {
      while (genreOwner.legacy.advance(200).pending) {
        /* One publication transaction. */
      }
      genreOwner.flush()
    }
  }
}
export function rhineDocumentOperations(owner, unit) {
  return {
    rhineDocument: (operation, pluginId, input) => {
      const { collections, repository } = unit()
      const revision = owner.contentRevision()
      const execute = () => {
        switch (operation) {
          case 'read':
            return repository.read(pluginId)
          case 'open': {
            const current = repository.read(pluginId)
            if (current) return current
            const { albums, ...base } = input.value
            const entries = Object.entries(albums ?? {})
            if (entries.length > 100000) throw Error('Invalid music library')
            const ids = new Map(collections.map((item) => [item.id, item.collectionId]))
            repository.begin(
              pluginId,
              input.revision,
              albums === undefined ? base : { ...base, albums: {} },
              entries.length,
              revision
            )
            for (let offset = 0; offset < entries.length; offset += 100)
              repository.stage({
                pluginId,
                sourceRevision: input.revision,
                contentRevision: revision,
                entries: entries
                  .slice(offset, offset + 100)
                  .map(([id, value]) => ({ id, value, collectionId: ids.get(id) }))
              })
            repository.publish(pluginId, input.revision, revision)
            return repository.read(pluginId)
          }
          case 'edit':
            return repository.edit(pluginId, input, { contentRevision: revision, collections })
          case 'automatic': {
            const current = repository.read(pluginId)
            for (const [id, incoming] of Object.entries(input.value.albums ?? {})) {
              const old = current?.value.albums?.[id]
              if (
                old?.descriptionSource?.method === 'external-ai' &&
                incoming &&
                typeof incoming === 'object'
              ) {
                for (const key of ['description', 'descriptionSource']) {
                  if (Object.hasOwn(old, key)) incoming[key] = old[key]
                  else delete incoming[key]
                }
              }
            }
            return repository.edit(pluginId, input, {
              contentRevision: revision,
              collections,
              descriptionOrigin: 'provider'
            })
          }
          case 'status':
            return repository.status(pluginId)
          case 'inventory':
            return repository.inventory(pluginId, input.offset, input.limit)
          case 'history':
            return repository.history(pluginId, input.offset, input.limit)
          case 'history.read':
            return repository.historyRead(pluginId, input.revision)
          case 'restore':
            return repository.restore(pluginId, input.revision, input.expectedRevision)
          case 'provenance.list':
            return repository.provenanceList(pluginId, input)
          case 'provenance.read':
            return repository.provenanceRead(pluginId, input.albumId, input.snapshotRevision)
          case 'provenance.review':
            return repository.provenanceReview(pluginId, input)
          default:
            throw Error('Unknown music metadata operation')
        }
      }
      return execute()
    }
  }
}
