const { buildReference } = require('./gpui-lyrics-settings-reference.cjs'),
  fs = require('node:fs'),
  path = require('node:path'),
  { execFileSync } = require('node:child_process'),
  { pathToFileURL } = require('node:url')
async function main() {
  const [ref, out] = process.argv.slice(2).map((v) => path.resolve(v))
  const req = await buildReference(ref, out)
  const ids = {
    CoreSettingsRepository: 'core/persistence/settingsRepository',
    ThemeLibraryRepository: 'core/persistence/themeLibraryRepository',
    CoreSettingsService: 'core/settings/service',
    CoreSettingsBackupService: 'core/settings/backupService',
    createDefaultThemeLibraryDocument: 'shared/theme'
  }
  const text =
    'import ' +
    JSON.stringify(path.join(ref, 'src/adapters-node/index.ts')) +
    ';' +
    Object.entries(ids)
      .map(
        ([name, file]) =>
          `export {${name}} from ${JSON.stringify(path.join(ref, 'src', file + '.ts'))}`
      )
      .join(';')
  req('esbuild').buildSync({
    stdin: { contents: text, resolveDir: ref },
    bundle: true,
    format: 'cjs',
    platform: 'node',
    target: 'es2022',
    define: {
      'import.meta.url': JSON.stringify(pathToFileURL(path.join(out, 'source-service.cjs')).href)
    },
    external: ['node:*', 'electron'],
    outfile: path.join(out, 'source-service.cjs')
  })
  fs.copyFileSync(
    path.join(__dirname, 'fixtures/settings-file-capture.cjs'),
    path.join(out, 'capture.cjs')
  )
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', path.join(out, 'capture.cjs')], {
    cwd: out,
    windowsHide: true,
    env,
    stdio: 'inherit',
    timeout: 90000
  })
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
