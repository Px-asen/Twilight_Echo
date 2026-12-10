'use strict'
const path = require('node:path')
const { execFileSync } = require('node:child_process')
// Reuse the original complete renderer and host transport, with its own queue scenario.
execFileSync(
  process.execPath,
  [
    path.join(__dirname, 'gpui-preset-shell-reference.cjs'),
    ...process.argv.slice(2),
    '--queue-rows'
  ],
  { stdio: 'inherit', windowsHide: true }
)
