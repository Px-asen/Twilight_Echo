'use strict'
// Preserve the exact icon font and codepoints used by the pinned Electron reference.
const fs = require('node:fs'),
  path = require('node:path')
const root = path.resolve(__dirname, '..'),
  reference = process.env.TWILIGHT_REFERENCE_ROOT || 'D:/Project/Twilight_Echo'
const css = fs.readFileSync(path.join(reference, 'src/renderer/src/assets/primeicons.css'), 'utf8')
const codes = new Map(
  [...css.matchAll(/\.pi-([\w-]+):before\s*\{\s*content:\s*['"]\\([a-f0-9]+)['"]/g)].map((m) => [
    m[1],
    m[2]
  ])
)
const names = [...codes.keys()].sort()
const entries = names.map((name) => {
  const code = codes.get(name)
  if (!code) throw Error(name)
  return `        "${name}" => '\\u{${code}}',`
})
fs.copyFileSync(
  path.join(reference, 'node_modules/primeicons/fonts/primeicons.ttf'),
  path.join(root, 'resources/font/native/primeicons.ttf')
)
fs.copyFileSync(
  path.join(reference, 'node_modules/primeicons/LICENSE'),
  path.join(root, 'resources/font/PrimeIcons-LICENSE')
)
fs.writeFileSync(
  path.join(root, 'crates/twilight-ui/src/icons_prime_data.rs'),
  `// Generated from the fixed Electron reference's PrimeIcons CSS/font. See resources/font/PrimeIcons-LICENSE.\npub fn codepoint(name: &str) -> Option<char> {\n    Some(match name {\n${entries.join('\n')}\n        _ => return None,\n    })\n}\n`
)
