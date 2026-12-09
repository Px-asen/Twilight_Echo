import { createExperienceMusic } from '../../src/core/plugins/experienceMusic.ts'
import { createLegacyMusicLookupProvider } from '../../src/core/plugins/legacyMusicLookupProvider.ts'
export function rhineServices(port, fetcher, config, tasks) {
  globalThis.__rhineFile = (operation, args) => port('rhine.file', { operation, args })
  const plugins = { list: () => port('rhine.plugins', null) }
  const document = Object.assign(
    (id, update, restore, automatic = false) =>
      port('rhine.document', { pluginId: id, update, restore, automatic }),
    {
      automatic: (id, update) => port('rhine.document', { pluginId: id, update, automatic: true }),
      migrationStatus: (id) => port('rhine.inspect', { pluginId: id, operation: 'migrationStatus', args: {} }),
      inventory: (id, offset, limit) =>
        port('rhine.inspect', { pluginId: id, operation: 'inventory', args: { offset, limit } }),
      history: (id, offset, limit) =>
        port('rhine.inspect', { pluginId: id, operation: 'history', args: { offset, limit } }),
      historyRead: (id, revision) =>
        port('rhine.inspect', { pluginId: id, operation: 'history.read', args: { revision } }),
      provenanceList: (id, args) =>
        port('rhine.inspect', { pluginId: id, operation: 'provenance.list', args: args ?? {} }),
      provenanceRead: (id, albumId, snapshotRevision) =>
        port('rhine.inspect', {
          pluginId: id,
          operation: 'provenance.read',
          args: { albumId, snapshotRevision }
        }),
      provenanceReview: (id, args) =>
        port('rhine.inspect', { pluginId: id, operation: 'provenance.review', args }),
      restore: (id, revision, expectedRevision) =>
        port('rhine.document', {
          pluginId: id,
          update: { revision: expectedRevision, value: {} },
          restore: revision
        })
    }
  )
  const music = createExperienceMusic(plugins, document, tasks)
  const lookup = createLegacyMusicLookupProvider({
    plugins,
    fetcher,
    disabled: (operation) =>
      config().env.TWILIGHT_METADATA_ENABLED === '0'
        ? 'metadata_disabled'
        : operation === 'introductions' && config().env.TWILIGHT_METADATA_WIKIPEDIA_TEXT === '0'
          ? 'wikipedia_text_disabled'
          : null
  })
  return {
    lookup,
    stop: () => music.shutdown(),
    operate: async (q) => {
      const pluginId = q.pluginId ?? 'com.twilightecho.experience.rhine-lab'
      const albums = await port('rhine.albums', { pluginId })
      return music(pluginId, q.operation, albums, q.args ?? {})
    }
  }
}
