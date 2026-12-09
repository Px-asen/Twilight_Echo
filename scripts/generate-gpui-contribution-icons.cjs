'use strict'
const fs = require('node:fs')
const path = require('node:path')
const root = path.resolve(__dirname, '..')
const css = fs.readFileSync(require.resolve('@phosphor-icons/web/regular/style.css'), 'utf8')
const rows = [...css.matchAll(/\.ph\.ph-([\w-]+):before\s*\{\s*content:\s*"\\([a-f0-9]+)"/g)]
if (!rows.some(([, key]) => key === 'headphones')) throw Error('Missing Phosphor glyphs')
fs.writeFileSync(path.join(root, 'crates/twilight-ui/src/icons_phosphor_classes.tsv'), rows.map(([, key, hex]) => key + '\t' + String.fromCodePoint(parseInt(hex, 16))).join('\n') + '\n')
