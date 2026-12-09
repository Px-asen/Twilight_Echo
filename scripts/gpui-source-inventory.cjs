'use strict'

const fs = require('node:fs')
const path = require('node:path')
const { execFileSync } = require('node:child_process')
const ts = require('typescript')

const target = path.resolve(__dirname, '..')
const reference = path.resolve(process.env.TWILIGHT_REFERENCE_ROOT || 'D:/Project/Twilight_Echo')
const commit = execFileSync('git', ['rev-parse', 'HEAD'], {
  cwd: reference,
  encoding: 'utf8'
}).trim()
if (commit !== '14834fe4e5ab2e80b83f3ca98cfc0d43e3bab864')
  throw new Error('Reference revision changed')
const configPath = path.join(reference, 'tsconfig.node.json')
const config = ts.readConfigFile(configPath, ts.sys.readFile)
const parsed = ts.parseJsonConfigFileContent(config.config, ts.sys, reference)
const roots = [
  'src/preload/index.d.ts',
  'src/shared/coreProtocol.ts',
  'src/shared/appSettings.ts',
  'src/shared/playerShortcuts.ts',
  'src/shared/shortcutPreferences.ts',
  'src/renderer/src/app/navigationPages.ts',
  'src/renderer/src/components/settings-page/types.ts'
].map((file) => path.join(reference, file))
const program = ts.createProgram(roots, { ...parsed.options, noEmit: true })
const checker = program.getTypeChecker()
const entries = new Map()
const location = (node) => {
  const file = node.getSourceFile()
  return {
    file: path.relative(reference, file.fileName).replaceAll('\\', '/'),
    line: file.getLineAndCharacterOfPosition(node.getStart()).line + 1
  }
}
const add = (kind, name, node, detail = {}) =>
  entries.set(`${kind}:${name}`, {
    ...detail,
    id: `${kind}:${name}`,
    kind,
    name,
    source: location(node)
  })
function declaration(file, name) {
  const source = program.getSourceFile(path.join(reference, file))
  const node = source.statements.find((node) => node.name?.text === name)
  if (!node) throw new Error(`Missing declaration ${file}:${name}`)
  return node
}
function properties(type, prefix, kind, depth, seen = new Set()) {
  if (seen.has(type)) return
  const stack = new Set([...seen, type])
  for (const symbol of type.getProperties()) {
    const node = symbol.valueDeclaration || symbol.declarations?.[0]
    if (!node) continue
    const name = prefix ? `${prefix}.${symbol.name}` : symbol.name
    const value = checker.getNonNullableType(checker.getTypeOfSymbolAtLocation(symbol, node))
    const source = location(node)
    if (!source.file.startsWith('src/')) continue
    const nested =
      depth > 0 &&
      !value.getCallSignatures().length &&
      !checker.isArrayType(value) &&
      !value.getStringIndexType() &&
      value.getProperties().length &&
      value.flags & ts.TypeFlags.Object
    if (nested) properties(value, name, kind, depth - 1, stack)
    else add(kind, name, node, { contract: node.getText().trim() })
  }
}
for (const [file, type, kind, prefix, depth] of [
  ['src/preload/index.d.ts', 'WindowAPI', 'preload', 'window.api', 3],
  ['src/shared/coreProtocol.ts', 'CoreCommands', 'core-command', '', 0],
  ['src/shared/coreProtocol.ts', 'CoreQueries', 'core-query', '', 0],
  ['src/shared/appSettings.ts', 'AppSettings', 'setting', '', 4]
]) {
  const node = declaration(file, type)
  properties(checker.getTypeAtLocation(node), prefix, kind, depth)
}
const navigation = program.getSourceFile(
  path.join(reference, 'src/renderer/src/app/navigationPages.ts')
)
function visitNavigation(node) {
  if (ts.isVariableDeclaration(node) && node.name.getText() === 'BUILTIN_NAVIGATION_PAGES') {
    for (const item of node.initializer.elements) {
      const data = Object.fromEntries(
        item.properties
          .filter(ts.isPropertyAssignment)
          .map((p) => [
            p.name.getText(),
            ts.isStringLiteral(p.initializer) ? p.initializer.text : p.initializer.getText()
          ])
      )
      add('navigation', data.id, item, data)
    }
  }
  ts.forEachChild(node, visitNavigation)
}
visitNavigation(navigation)
const sections = declaration('src/renderer/src/components/settings-page/types.ts', 'SectionKey')
for (const member of sections.type.types) add('settings-section', member.literal.text, member)
function files(directory) {
  return fs.readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const file = path.join(directory, entry.name)
    return entry.isDirectory() ? files(file) : [file]
  })
}
for (const file of files(path.join(reference, 'src/renderer/src')).filter((file) =>
  file.endsWith('.vue')
)) {
  const relative = path.relative(reference, file).replaceAll('\\', '/')
  const content = fs.readFileSync(file, 'utf8')
  const source = ts.createSourceFile(file, content, ts.ScriptTarget.Latest)
  add('vue-surface', relative, source, {
    visibleButtonCount: [...content.matchAll(/<button\b/g)].length,
    hasDialog: /role="dialog"|NativeDialogTransition|Modal/.test(content)
  })
}
const indexPath = path.join(reference, 'resources/plugin-index/plugins.json')
const pluginIndex = JSON.parse(fs.readFileSync(indexPath, 'utf8'))
for (const plugin of pluginIndex.plugins)
  entries.set(`official-plugin:${plugin.id}`, {
    id: `official-plugin:${plugin.id}`,
    kind: 'official-plugin',
    name: plugin.id,
    source: { file: 'resources/plugin-index/plugins.json', line: 1 },
    version: plugin.version,
    title: plugin.name,
    sourceUrl: plugin.sourceUrl,
    contributions: plugin.contributes || null,
    packageChecksum: plugin.checksumSha256
  })
for (const file of files(path.join(reference, 'resources/plugins')).filter((file) =>
  /(?:manifest|plugin)\.json$/.test(file)
)) {
  const plugin = JSON.parse(fs.readFileSync(file, 'utf8'))
  entries.set(`bundled-plugin:${plugin.id}`, {
    id: `bundled-plugin:${plugin.id}`,
    kind: 'bundled-plugin',
    name: plugin.id,
    version: plugin.version,
    title: plugin.name,
    source: { file: path.relative(reference, file).replaceAll('\\', '/'), line: 1 }
  })
}
const items = [...entries.values()].sort((a, b) => a.id.localeCompare(b.id))
const counts = items.reduce(
  (counts, item) => ({ ...counts, [item.kind]: (counts[item.kind] || 0) + 1 }),
  {}
)
const output = path.join(target, 'docs/GPUI_SOURCE_INVENTORY.json')
fs.writeFileSync(
  output,
  JSON.stringify(
    {
      schemaVersion: 1,
      reference: 'Px-asen/Twilight_Echo',
      commit,
      counts,
      acceptance:
        'Electron source declarations and their locations at the reference revision.',
      remainingInventory: [
        'Supported operations of the eight pinned music providers',
        'Native interfaces and workflows of the pinned non-provider plugins',
        'Complete appearance editing and effective authored theme rendering',
        'Native menus and OS shortcuts',
        'Database schema/identity/revision migration',
        'Per-surface loading/error/focus/hover/selection/animation states',
        'Same-state source/native visual acceptance for the 52 mapped tour slots and additional reachable states'
      ],
      items
    },
    null,
    2
  ) + '\n'
)
console.log(JSON.stringify({ output, counts, total: items.length }, null, 2))
