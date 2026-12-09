'use strict'
const path = require('node:path')
const { execFileSync } = require('node:child_process')
execFileSync(process.execPath,[path.join(__dirname,'gpui-preset-shell-reference.cjs'),...process.argv.slice(2),'--manual-members'],{stdio:'inherit',windowsHide:true})
