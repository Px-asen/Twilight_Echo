// Headless interchange: never opens the UI or initializes a hardware/OS adapter.
import fs from 'node:fs'
import path from 'node:path'
import { pathToFileURL } from 'node:url'
import assert from 'node:assert/strict'
const [root, file, out] = process.argv.slice(2).map((p) => path.resolve(p))
const source = (f) => import(pathToFileURL(path.join(root, 'src', f)))
await source('adapters-node/index.ts')
const { CoreSettingsRepository } = await source('core/persistence/settingsRepository.ts'),
  { CoreSettingsService } = await source('core/settings/service.ts'),
  { CoreSettingsBackupService } = await source('core/settings/backupService.ts'),
  { ThemeLibraryRepository } = await source('core/persistence/themeLibraryRepository.ts'),
  { createDefaultThemeLibraryDocument } = await source('shared/theme.ts')
const profile = fs.mkdtempSync(path.join(out, 'source-readback-')),
  wire = fs.readFileSync(file, 'utf8'),
  doc = JSON.parse(wire)
const repository = new CoreSettingsRepository({
  changed: () => {},
  filePath: path.join(profile, 'settings.json'),
  environment: {
    platform: 'win32',
    defaultCachePath: path.join(profile, 'cache'),
    resolvePath: path.resolve
  }
})
// A preset configuration is an object with a custom list, not an iterable list.
const presetConfig = structuredClone(repository.read().lyricsPresets)
assert.equal(typeof presetConfig.activeId, 'string')
assert(Array.isArray(presetConfig.custom))
repository.update({
  developerMode: true,
  softwareVolume: 0.28,
  onlineLyricsFallback: true,
  lightAccentColor: 'rose',
  language: 'zh-CN'
})
assert.deepEqual(repository.read().lyricsPresets, presetConfig)
const themes = new ThemeLibraryRepository(
    path.join(profile, 'theme-library.json'),
    createDefaultThemeLibraryDocument
  ),
  receipts = []
const settings = new CoreSettingsService({
  repository,
  authorizePaths: async (p) => {
    assert.equal(p.libraryFolders.length, 0)
    return { ...p, musicCachePath: path.join(profile, 'cache'), downloadFolder: '' }
  },
  configureLibrary: async () => {},
  serialize: (fn) => fn(),
  schedule: () => () => {},
  failed: (e) => {
    throw e
  },
  audio: {
    setAutoMixMode: async () => true,
    invalidateAutoMixSource: () => undefined,
    stop: async () => {}
  },
  importEffects: { prepare: async (v) => v, apply: async () => ({}), rollback: async () => {} }
})
const service = new CoreSettingsBackupService({
  settings,
  themes,
  normalize: (v) => repository.normalize(v),
  validateThemeAssets: async () => false,
  pluginTheme: async () => null,
  themesChanged: (t) => receipts.push(t.revision)
})
const result = await service.import(
  { revision: settings.state().revision, json: wire },
  new AbortController().signal
)
const reexport = JSON.parse(await service.export())
assert.equal(result.settings.developerMode, true)
assert.equal(reexport.schemaVersion, 2)
assert.deepEqual(reexport.themeLibrary, doc.themeLibrary)
assert.equal(reexport.themeLibrary.profileHistory['user:backup'][0].profile.name, 'Earlier Backup')
await service.shutdown()
fs.writeFileSync(
  path.join(out, 'source-readback.json'),
  JSON.stringify(
    {
      sourceProfile: profile,
      schemaVersion: reexport.schemaVersion,
      activeTheme: reexport.themeLibrary.activeTheme,
      preservedProfile: reexport.themeLibrary.profiles[0].name,
      history: reexport.themeLibrary.profileHistory['user:backup'][0].profile.name,
      settingsRevision: result.revision,
      themeRevision: receipts.at(-1)
    },
    null,
    2
  )
)
