// Run the reviewed original package and the original durable playlist service in an isolated profile.
// This is a headless contract baseline; native GUI and package-host isolation are separate checks.
import assert from 'node:assert/strict'
import fs from 'node:fs/promises'
import path from 'node:path'
import { pathToFileURL } from 'node:url'
import { createRequire } from 'node:module'
import { createHash, randomUUID } from 'node:crypto'
import { EventEmitter } from 'node:events'
import { runInNewContext } from 'node:vm'

const [source, archive, out] = process.argv.slice(2).map((value) => path.resolve(value))
const adaptedProgram = process.argv[5] ? path.resolve(process.argv[5]) : null
assert(source && archive && out, 'usage: node gpui-playlist-bridge-source.mjs <Electron source> <2.0.0-or-2.0.1.tep> <new output>')
await fs.mkdir(out, { recursive: false })
const requireSource = createRequire(path.join(source, 'package.json'))
const yauzl = requireSource('yauzl')
const packageRoot = path.join(out, 'package')
const pluginId = 'com.github.iris-sci.playlist-bridge'
const archivePins = {
  '43d178001180c9b2ad2dc22b63406a39f134a2836cf09eb46c5f6eaa56b02f94': '2.0.0',
  '1e0093715eba4565ebea4f35189e9f05a8fa8b72c5c03612397b626c9adc2cff': '2.0.1'
}
const archivePin = createHash('sha256').update(await fs.readFile(archive)).digest('hex')
const pinnedVersion = archivePins[archivePin]
assert(pinnedVersion, 'archive does not match a reviewed fixed package')
await fs.mkdir(packageRoot)
await new Promise((resolve, reject) => {
  yauzl.open(archive, { lazyEntries: true }, (error, zip) => {
    if (error) return reject(error)
    zip.on('error', reject)
    zip.on('end', resolve)
    zip.on('entry', async (entry) => {
      try {
        const target = path.resolve(packageRoot, entry.fileName)
        assert(target.startsWith(packageRoot + path.sep), 'archive path outside isolated package')
        assert(entry.uncompressedSize <= 8 * 1024 * 1024, 'oversized package member')
        assert((entry.externalFileAttributes >>> 16 & 0xf000) !== 0xa000, 'archive symlink')
        if (entry.fileName.endsWith('/')) {
          await fs.mkdir(target, { recursive: true }); zip.readEntry(); return
        }
        zip.openReadStream(entry, async (streamError, stream) => {
          if (streamError) return reject(streamError)
          try {
            const chunks = []
            for await (const chunk of stream) chunks.push(chunk)
            await fs.mkdir(path.dirname(target), { recursive: true })
            await fs.writeFile(target, Buffer.concat(chunks))
            zip.readEntry()
          } catch (failure) { reject(failure) }
        })
      } catch (failure) { reject(failure) }
    })
    zip.readEntry()
  })
})
const manifest = JSON.parse(await fs.readFile(path.join(packageRoot, 'plugin.json'), 'utf8'))
assert.equal(manifest.id, pluginId)
assert.equal(manifest.version, pinnedVersion)
const entryPins = {}
for (const name of ['index.mjs', ...(await fs.readdir(path.join(packageRoot, 'lib'))).map((name) => `lib/${name}`)]) {
  entryPins[name] = createHash('sha256').update(await fs.readFile(path.join(packageRoot, name))).digest('hex')
}
const original = (name) => import(pathToFileURL(path.join(source, name)).href)
await original('scripts/register-renderer-aliases.mjs')
const { CorePlaylistService } = await original('src/core/playlists/service.ts')
const { VersionedDataStore } = await original('src/core/persistence/versionedDataStore.ts')
const { LibraryDatabase } = await original('src/main/library/libraryDatabase.ts')
const { createLogicalTrackModel } = await original('src/shared/logicalTrackModel.ts')
const { emptyMusicVersions } = await original('src/shared/musicVersions.ts')
const { normalizePluginPlaylistImportRequest } = await original('src/shared/pluginPlaylistImport.ts')
const { normalizeUiContribution } = await original('src/core/plugins/themeContribution.ts')
const { normalizePluginSettingsForm } = await original('src/renderer/src/components/settings-page/pluginSettingsForm.ts')
const ts = requireSource('typescript')
const managerSource = await fs.readFile(path.join(source, 'src/core/plugins/manager.ts'), 'utf8')
const ast = ts.createSourceFile('manager.ts', managerSource, ts.ScriptTarget.Latest, true)
const declaration = ast.statements.find((node) => ts.isClassDeclaration(node) && node.name?.text === 'TwilightPluginManager')
const methods = ['handleApiCall', 'requirePermission'].map((name) => {
  const method = declaration.members.find((node) => ts.isMethodDeclaration(node) && node.name.getText(ast) === name)
  assert(method, `original manager method ${name}`)
  return method.getText(ast)
})
const managerCode = ts.transpileModule(`class ImportManager extends EventEmitter {${methods.join('\n')}}`, {
  compilerOptions: { target: ts.ScriptTarget.ES2022 }
}).outputText
const ImportManager = runInNewContext(`${managerCode}\nImportManager`, {
  EventEmitter, Error, normalizePluginPlaylistImportRequest
})

const media = path.join(out, 'Music')
const lists = path.join(out, 'Playlists')
await fs.mkdir(media)
await fs.mkdir(path.join(lists, 'nested'), { recursive: true })
const physical = ['A.flac', 'B.flac', '中文.flac'].map((name) => path.join(media, name))
await Promise.all(physical.map((file) => fs.writeFile(file, 'playlist existence fixture; no audio playback')))
const location = (file) => pathToFileURL(file).href
const xml = (value) => value.replaceAll('&', '&amp;').replaceAll('"', '&quot;')
const u32 = (value) => { const bytes = Buffer.alloc(4); bytes.writeUInt32LE(value); return bytes }
const pool = Buffer.from(physical[0] + '\0')
const minimalFpl = Buffer.concat([
  Buffer.from('e1a09c91f83c7742852c3bcc1401d3f2', 'hex'), u32(pool.length), pool,
  u32(1), u32(0), u32(0), u32(0)
])
const fixtures = {
  'mix.m3u8': `#EXTM3U\n#EXTINF:1,Artist - A\n../Music/A.flac\n../Music/B.flac\n../Music/missing.flac\n`,
  'radio.pls': `[playlist]\nFile1=${physical[1]}\nTitle1=B\nLength1=1\nNumberOfEntries=1\nVersion=2\n`,
  'vlc.xspf': `<playlist xmlns="http://xspf.org/ns/0/"><trackList><track><location>${xml(location(physical[0]))}</location></track></trackList></playlist>`,
  'windows.wpl': `<smil><body><seq><media src="${xml(physical[1])}"/></seq></body></smil>`,
  'legacy.asx': `<asx><entry><ref href="${xml(physical[0])}"/></entry></asx>`,
  'foobar.fpl': minimalFpl,
  'playlist-7F9B1053-2F5A72E841C2.fplite': `\uFEFFfile://${physical[1]}\n`,
  'index.txt': '7F9B1053-2F5A72E841C2:Foobar named list\n',
  'ansi.m3u': Buffer.concat([Buffer.from('#EXTM3U\n../Music/'), Buffer.from([0xd6, 0xd0, 0xce, 0xc4]), Buffer.from('.flac\n')]),
  'nested/inner.m3u': '../../Music/A.flac\n',
  'repair.m3u': 'X:\\OldMusic\\B.flac\n',
  'hls.m3u8': '#EXTM3U\n#EXT-X-TARGETDURATION:10\nhttps://example.invalid/part.ts\n'
}
await Promise.all(Object.entries(fixtures).map(([name, data]) => fs.writeFile(path.join(lists, name), data)))
process.env.TWILIGHT_BRIDGE_FIXTURE = lists

const track = (i, filePath = path.join(out, 'Catalog', `${i}.flac`)) => ({
  id: `bridge:${i}`, title: `Track ${i}`, artist: 'Bridge baseline', album: 'Catalog',
  filePath, fileName: path.basename(filePath), duration: 180, size: 100, cover: null, lyrics: null, source: 'local'
})
const catalog = Array.from({ length: 50_050 }, (_, i) => track(i))
physical.forEach((file, i) => catalog.push(track(50_050 + i, file)))
catalog.push(track(50_053, path.join(out, 'Other', 'collision.flac')), track(50_054, path.join(out, 'Music', 'collision.flac')))
const db = new LibraryDatabase(path.join(out, 'library.sqlite'))
console.log(`Loading ${catalog.length} original SQLite library records`)
db.replaceDocument({ version: 2, revision: 0, folders: [], exclusions: [], tracks: catalog })
const playlistFile = path.join(out, 'playlists.json')
const repository = new VersionedDataStore({ filePath: playlistFile, label: 'playlists', maxBytes: 20 * 1024 * 1024,
  isData: Array.isArray, isLegacy: Array.isArray })
const pages = { lookup: 0, hydrate: 0, calls: 0 }
const service = new CorePlaylistService({
  runtime: { repository, now: Date.now, newId: randomUUID, clone: structuredClone, notify() { /* Headless service; manager notices are recorded below. */ },
    identity: createLogicalTrackModel(() => undefined), versions: { ensure() { /* No version overrides in this isolated catalog. */ }, revision: () => 0 } },
  database: {
    syncPlaylistView: async (request) => db.syncPlaylistView(request),
    queryTracks: async (query) => db.queryTracks(query),
    lookupTracksByPaths: async (paths, revision) => { pages.lookup = Math.max(pages.lookup, paths.length); pages.calls++; return db.lookupTracksByPaths(paths, revision) },
    getTracksByIds: async (ids, revision) => { pages.hydrate = Math.max(pages.hydrate, ids.length); return db.getTracksByIds(ids, revision) },
    getMetadata: async () => db.getMetadata()
  }, versions: { getRevision: () => 0, snapshot: emptyMusicVersions }, changed() { /* Persisted revisions are read after each operation. */ }
})
await service.initialize()
const manager = Object.assign(new ImportManager(), {
  running: new Map([[pluginId, { descriptor: manifest }]]),
  importPlaylists: (request) => service.importFromPlugin(request)
})
const hostNotices = []
manager.on('notice', (notice) => hostNotices.push(notice))
const dispatchImport = (payload) => manager.handleApiCall(pluginId, {
  namespace: 'library', method: 'importPlaylists', requestId: randomUUID(), args: [payload]
})
const commands = new Map(), contributions = [], pluginNotices = [], logs = [], imports = [], forms = []
const settingsFile = path.join(out, 'plugin-settings.json')
let settings = {}
let settingsWrite = Promise.resolve()
const context = {
  apiVersion: 3, storagePath: path.join(out, 'plugin-storage'),
  logger: Object.fromEntries(['debug', 'info', 'warn', 'error'].map((level) => [level, (message) => logs.push({ level, message })])),
  settings: {
    get: async (key) => structuredClone(settings[key]),
    set: async (key, value) => {
      settings[key] = structuredClone(value)
      const snapshot = JSON.stringify(settings, null, 2)
      settingsWrite = settingsWrite.then(() => fs.writeFile(settingsFile, snapshot)); await settingsWrite
    }
  },
  twilight: {
    ui: {
      register: async (raw) => contributions.push(normalizeUiContribution(manifest.type, manifest.permissions, raw)),
      onCommand: (id, handler) => { commands.set(id, handler); return () => commands.delete(id) },
      notify: async (notice) => pluginNotices.push(notice)
    },
    library: { importPlaylists: async (request) => {
      const response = await dispatchImport(request)
      imports.push({ request, response, savedRevision: service.getRevision() })
      if (!response.ok) throw new Error(response.error)
    } }
  }
}
if (adaptedProgram) {
  // Differential check of the bundled JavaScript; native capability enforcement has its own tests.
  globalThis.__playlist_bridge_decode = (bytes, label, ignoreBOM) => new TextDecoder(label, { ignoreBOM }).decode(bytes)
  globalThis.__playlist_bridge_expand = (value) => value === '.' ? process.cwd() : value.replace(/%([^%\\/;]+)%/g, (literal, name) => process.env[name] ?? process.env[name.toUpperCase()] ?? literal)
  globalThis.__playlist_bridge_call = async (op, input) => {
    try {
      let value
      if (op === 'read') value = (await fs.readFile(input)).toString('base64')
      else if (op === 'stat') { const stat = await fs.stat(input); value = { file: stat.isFile(), directory: stat.isDirectory(), size: stat.size } }
      else if (op === 'readdir') value = (await fs.readdir(input, { withFileTypes: true })).map(entry => ({ name: entry.name, file: entry.isFile(), directory: entry.isDirectory(), symlink: entry.isSymbolicLink() }))
      else throw Error('unknown adapter operation')
      return JSON.stringify({ ok: true, value })
    } catch (error) { return JSON.stringify({ ok: false, error: error.message }) }
  }
}
const plugin = await import(pathToFileURL(adaptedProgram ?? path.join(packageRoot, 'index.mjs')).href)
const loadForm = async (label) => {
  const raw = await commands.get('plfile.settings')({ source: 'settingsPanel' }, context)
  const normalized = normalizePluginSettingsForm(raw)
  assert(normalized && normalized.fields.length === 8, 'all original native form fields')
  forms.push({ label, form: raw }); return raw
}
async function waitFor(predicate, label) {
  const deadline = Date.now() + 15000
  while (!predicate()) {
    assert(Date.now() < deadline, `timeout: ${label}`)
    await new Promise((resolve) => setTimeout(resolve, 20))
  }
}
try {
  await plugin.activate(context)
  assert.equal(contributions[0].command, 'plfile.settings')
  await loadForm('empty')
  const values = { playlistDirs: '%TWILIGHT_BRIDGE_FIXTURE%', searchRoots: media,
    recursive: 'true', extensions: 'm3u8; m3u; pls; xspf; wpl; asx; fpl; fplite',
    encoding: 'auto', splitArtistTitle: 'true', skipMissing: 'true' }
  const saved = await commands.get('plfile.settings')(values, context)
  assert.match(saved.message, /已保存 1 个目录/)
  await waitFor(() => logs.some((log) => /后台扫描完成，共 11 个歌单文件/.test(log.message)), 'background scan')
  const scanned = await loadForm('scanned')
  assert.match(scanned.notice, /已索引 11 个歌单文件/)
  assert.deepEqual(settings.config.playlistDirs, [lists])
  const invokeImport = async (currentValues = values) => {
    const before = imports.length
    const reply = await commands.get('plfile.settings')({ action: 'importNow', values: currentValues }, context)
    assert.match(reply.message, /后台扫描并导入/)
    await waitFor(() => imports.length > before, 'durable import')
    assert(imports.at(-1).response.ok, JSON.stringify(imports.at(-1)))
    return JSON.parse(await fs.readFile(playlistFile, 'utf8'))
  }
  const first = await invokeImport()
  const firstLists = first.data.filter((item) => !item.isDefault)
  assert.equal(firstLists.length, 10, 'HLS skipped; nested and binary formats retained')
  assert(firstLists.find((item) => item.name === 'Foobar named list'))
  assert(firstLists.find((item) => item.name === 'repair').trackIds.includes('bridge:50051'))
  assert(firstLists.find((item) => item.name === 'ansi').trackIds.includes('bridge:50052'))
  const second = await invokeImport()
  assert.deepEqual(second.data, first.data, 'repeat import retains IDs and membership without touching unchanged records')
  const withMissing = await invokeImport({ ...values, skipMissing: 'false' })
  assert.equal(withMissing.data.find((item) => item.name === 'mix').trackIds.length, 2)
  assert(hostNotices.at(-1).message.includes('1 首不在本地音乐库中'))
  await settingsWrite
  await plugin.deactivate()
  settings = JSON.parse(await fs.readFile(settingsFile, 'utf8'))
  await plugin.activate(context)
  const reopened = await loadForm('reopened')
  assert.equal(reopened.fields.find((field) => field.key === 'playlistDirs').value, lists)

  const contracts = []
  const accepted = async (label, payload) => {
    const result = await dispatchImport(payload); assert(result.ok, `${label}: ${result.error}`)
    contracts.push({ label, result, revision: service.getRevision(), notice: hostNotices.at(-1) })
  }
  await accepted('beyond-50000-and-unique-suffix', { playlists: [{ name: 'Beyond first 50000', paths: [catalog[50049].filePath, 'music/a.flac', 'collision.flac'] }] })
  const beyond = JSON.parse(await fs.readFile(playlistFile, 'utf8')).data.find((item) => item.name === 'Beyond first 50000')
  assert.deepEqual(beyond.trackIds, ['bridge:50049', 'bridge:50050'])
  await accepted('same-name-one-batch', { playlists: [{ name: 'Same batch', paths: [physical[0]] }, { name: 'Same batch', paths: [physical[1], physical[0]] }] })
  const same = JSON.parse(await fs.readFile(playlistFile, 'utf8')).data.filter((item) => item.name === 'Same batch')
  assert.equal(same.length, 1); assert.deepEqual(same[0].trackIds, ['bridge:50050', 'bridge:50051'])
  const base = { name: 'Valid first', paths: [physical[0]] }
  for (const [label, payload] of [
    ['bad-last-name-zero-write', { playlists: [base, { name: 'x'.repeat(81), paths: [physical[1]] }] }],
    ['bad-last-paths-zero-write', { playlists: [base, { name: 'Bad', paths: 'not-an-array' }] }],
    ['empty-request', { playlists: [] }],
    ['over-1000-playlists', { playlists: Array.from({ length: 1001 }, (_, i) => ({ ...base, name: `Limit ${i}` })) }],
    ['over-20000-per-playlist', { playlists: [{ ...base, paths: Array(20001).fill(physical[0]) }] }],
    ['over-200000-total-paths', { playlists: Array.from({ length: 11 }, (_, i) => ({ name: `Total ${i}`, paths: Array(20000).fill(physical[0]) })) }]
  ]) {
    const diskBefore = await fs.readFile(playlistFile, 'utf8'), revision = service.getRevision()
    const result = await dispatchImport(payload)
    assert.equal(result.ok, false, label)
    assert.equal(service.getRevision(), revision, label)
    assert.equal(await fs.readFile(playlistFile, 'utf8'), diskBefore, label)
    contracts.push({ label, result, zeroWrite: true, revision })
  }
  for (const [label, payload, count] of [
    ['exact-1000-playlists', { playlists: Array(1000).fill(base) }, 1000],
    ['exact-20000-per-playlist', { playlists: [{ ...base, paths: Array(20000).fill(physical[0]) }] }, 1],
    ['exact-200000-total-paths', { playlists: Array.from({ length: 10 }, (_, i) => ({ name: `Boundary ${i}`, paths: Array(20000).fill(physical[0]) })) }, 10]
  ]) {
    assert.equal(normalizePluginPlaylistImportRequest(payload).playlists.length, count)
    contracts.push({ label, validatorAccepted: true, scope: 'Original validator only; no import mutation for limit-sized payload' })
  }
  const reset = await commands.get('plfile.settings')(context)
  assert.match(reset.message, /已恢复默认/)
  await loadForm('reset')
  await settingsWrite
  assert.deepEqual(JSON.parse(await fs.readFile(settingsFile, 'utf8')).config.playlistDirs, [])
  assert(pages.lookup <= 200 && pages.hydrate <= 200)
  const receipt = { package: { id: pluginId, version: manifest.version, archive, checksumSha256: archivePin, entryPins,
    fixedIndexVersion: '2.0.0', fixedIndexArchiveObtained: false },
    source, adaptedProgram, isolated: true, audioEngine: false, renderer: false,
    scope: `${adaptedProgram ? 'Generated pinned-package program with Node adapter stubs' : 'Original package activate/commands/parsers'} and original manager API branch, CorePlaylistService, LibraryDatabase and VersionedDataStore; injected host context, no plugin worker or GUI.`,
    catalogCount: catalog.length, pages, contributions, forms, imports, hostNotices, pluginNotices, logs, contracts,
    firstPlaylists: firstLists.map(({ id, name, trackIds }) => ({ id, name, trackIds })),
    persistence: { firstRevision: first.revision, repeatedRevision: second.revision, resetSaved: true } }
  await fs.writeFile(path.join(out, 'receipt.json'), JSON.stringify(receipt, null, 2))
  console.log(`PASS: original ${pinnedVersion} imported ${firstLists.length} formats/workflows; ${contracts.length} host contracts`)
} finally {
  await plugin.deactivate()
  await service.shutdown()
  db.close()
}
