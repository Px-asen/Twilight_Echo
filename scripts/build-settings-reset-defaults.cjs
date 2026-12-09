// Evaluate the original settings page's four real reset actions at build time. Only patch values
// are embedded; a native reset therefore never replaces unrelated settings, scenes or local data.
const fs = require('node:fs'),
  path = require('node:path'),
  vm = require('node:vm'),
  ts = require('typescript'),
  { build } = require('esbuild')
module.exports = async (root, check) => {
  const sfc = fs.readFileSync(
    path.join(root, 'src/renderer/src/components/SettingsPage.vue'),
    'utf8'
  )
  const script = sfc.match(/<script setup lang="ts">([\s\S]*?)<\/script>/)[1]
  const ast = ts.createSourceFile('settings.ts', script, ts.ScriptTarget.Latest, true)
  const fn = ast.statements.find(
    (n) => ts.isFunctionDeclaration(n) && n.name?.text === 'resetSettingsGroup'
  )
  if (!fn) throw Error('Review the settings page reset actions')
  const source = `import {DEFAULT_DESKTOP_LYRICS_SETTINGS as RESET_DESKTOP_LYRICS} from './src/shared/desktopLyrics.ts'
 import {DEFAULT_LYRICS_APPEARANCE,cloneLyricsAppearance} from './src/shared/lyricsAppearance.ts'
 import {DEFAULT_PLAYER_BAR_SETTINGS,clonePlayerBarSettings} from './src/shared/playerBar.ts'
 let patch={};const settingsNotice={value:''},settingsError={value:''},window={confirm:()=>true},
 themeStore={setActive:async v=>{patch.activeTheme=v;patch.pluginThemeId=null}},updateSettings=async v=>{Object.assign(patch,v)},setAudioProcessing=async v=>{patch.audioProcessing=v}
 ${fn.getText(ast)}
 globalThis.groupPatches=async()=>{let result={};for(const g of ['appearance','playback','lyrics','desktopLyrics']){patch={};resetSettingsGroup(g);await Promise.resolve();await Promise.resolve();if(settingsError.value||!Object.keys(patch).length)throw Error('Invalid reset '+g);result[g]=patch;}return result}`
  const result = await build({
    stdin: { loader: 'ts', contents: source, resolveDir: root },
    bundle: true,
    write: false,
    platform: 'neutral',
    format: 'iife',
    target: 'es2020'
  })
  const context = vm.createContext({ structuredClone })
  vm.runInContext(result.outputFiles[0].text, context)
  const formatted = JSON.stringify(await context.groupPatches(), null, 2) + '\n'
  const out = path.join(root, 'crates/twilight-core/assets/settings-group-defaults.json')
  if (check) {
    if (fs.readFileSync(out, 'utf8') !== formatted) throw Error('Outdated settings reset defaults')
  } else if (!fs.existsSync(out) || fs.readFileSync(out, 'utf8') !== formatted)
    fs.writeFileSync(out, formatted)
}
