// Generate native seed values from the same portable defaults as the Electron wizard.
import fs from 'node:fs'
import { DEFAULT_PLAYER_BAR_SETTINGS as playerBar } from '../src/shared/playerBar.ts'
import { DEFAULT_MINI_PLAYER_SETTINGS as miniPlayer } from '../src/shared/miniPlayer.ts'
const file = new URL('../crates/twilight-core/assets/onboarding-defaults.json', import.meta.url)
const text = JSON.stringify({ playerBar, miniPlayer }, null, 2) + '\n'
if (process.argv.includes('--check')) {
  if (fs.readFileSync(file, 'utf8') !== text) throw Error('Native onboarding defaults are stale')
} else {
  fs.mkdirSync(new URL('.', file), { recursive: true })
  fs.writeFileSync(file, text)
}
