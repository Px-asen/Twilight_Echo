'use strict'
// The two first-party programs share the checked-in Portable Core sources, not an Electron bridge.
const fs = require('node:fs'),
  path = require('node:path'),
  { build } = require('esbuild')
const root = path.resolve(__dirname, '..')
async function main() {
  const intro = fs.readFileSync(path.join(root, 'scripts/portable-core-intro.js'), 'utf8')
  for (const [entry, target] of [
    ['file', 'playlist-file'],
    ['session', 'playlist-import']
  ]) {
    const result = await build({
      absWorkingDir: root,
      entryPoints: ['native/playlist-import/' + entry + '.js'],
      bundle: true,
      platform: 'neutral',
      mainFields: ['module', 'main'],
      format: 'iife',
      target: 'es2020',
      minify: true,
      write: false,
      legalComments: 'none',
      banner: {
        js:
          (entry === 'file'
            ? "globalThis.TextDecoder=class {constructor(label='utf-8',options={}){this.label=label;this.fatal=!!options.fatal} decode(bytes){return __importDecode(bytes,this.label,this.fatal)}};\n"
            : '') +
          intro +
          ';'
      },
      plugins: [
        {
          name: 'playlist-text-port',
          setup(b) {
            b.onResolve({ filter: /\/ports\/index\.ts$/ }, (a) =>
              a.importer.endsWith('fileParser.ts')
                ? { path: path.join(root, 'native/playlist-import/text.js') }
                : undefined
            )
          }
        }
      ]
    })
    const code =
      '// Generated first-party playlist reader; build with node scripts/build-gpui-playlist-reader.cjs.\n' +
      result.outputFiles[0].text
    const output = path.join(root, 'crates/twilight-plugins/assets/' + target + '.js')
    if (process.argv.includes('--check')) {
      if (fs.readFileSync(output, 'utf8') !== code) throw Error('Outdated ' + target + ' program')
    } else fs.writeFileSync(output, code)
  }
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
