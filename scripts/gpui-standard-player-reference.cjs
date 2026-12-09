'use strict'
// Reuse the full original renderer host, with an explicit standard-bar playback
// contract. All windows, settings, favorites and input stay in this fresh fixture.
const fs = require('node:fs')
const path = require('node:path')
const { createRequire } = require('node:module')
const { execFileSync } = require('node:child_process')
const [source, base, output] = process.argv.slice(2, 5).map((p) => path.resolve(p))
const req = createRequire(path.join(source, 'package.json'))
fs.mkdirSync(path.dirname(output), { recursive: true })
fs.mkdirSync(output, { recursive: false })
for (const name of ['service.cjs', 'tracks.json'])
  fs.copyFileSync(path.join(base, name), path.join(output, name))
req('esbuild').buildSync({
  stdin: { contents: 'export {CorePlayerPresentationService} from ' + JSON.stringify(path.join(source, 'src/core/playback/presentationService.ts')), resolveDir: source },
  bundle: true, platform: 'node', target: 'es2022', format: 'cjs', external: ['electron', 'node:*'],
  outfile: path.join(output, 'presentation.cjs')
})
fs.copyFileSync(
  path.join(__dirname, 'fixtures/gpui-standard-player-contract.cjs'),
  path.join(output, 'compact-contract.cjs')
)
if (process.env.TWILIGHT_GPUI_PLAYING_BACKGROUND === '1') {
  fs.renameSync(path.join(output, 'compact-contract.cjs'), path.join(output, 'standard-contract.cjs'))
  fs.copyFileSync(path.join(__dirname, 'fixtures/gpui-playing-background-contract.cjs'), path.join(output, 'compact-contract.cjs'))
} else if (process.env.TWILIGHT_GPUI_PLAYING_CHROME === '1') {
  fs.renameSync(path.join(output, 'compact-contract.cjs'), path.join(output, 'standard-contract.cjs'))
  fs.copyFileSync(path.join(__dirname, 'fixtures/gpui-playing-chrome-contract.cjs'), path.join(output, 'compact-contract.cjs'))
}
let host = fs.readFileSync(path.join(__dirname, 'fixtures/gpui-preset-shell-electron.cjs'), 'utf8')
const marker = "win.loadFile(file('bundle/fixture.html'))"
if (!host.includes(marker)) throw Error('Original host marker moved')
host = host.replace(marker, 'win.loadFile(' + JSON.stringify(path.join(base, 'bundle/fixture.html')) + ')')
const mute = 'mute: { muted: false, userVolume: 0, lastAudibleVolume: 0.5 }'
if (!host.includes(mute)) throw Error('Original mute fixture marker moved')
host = host.replace(mute, 'mute: compactContract?.mute?.() ?? { muted: false, userVolume: 0, lastAudibleVolume: 0.5 }')
fs.writeFileSync(path.join(output, 'capture.cjs'), host)
const env = {
  ...process.env,
  NODE_PATH: path.join(source, 'node_modules'),
  TWILIGHT_GPUI_DEFAULT_HOME_PROBE: 'library',
  TWILIGHT_GPUI_COMPACT_CONTRACT: '1'
}
delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs')], {
  cwd: output,
  env,
  windowsHide: true,
  stdio: 'inherit',
  timeout: 90000
})
