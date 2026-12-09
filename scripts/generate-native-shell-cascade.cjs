'use strict'
// Preserve Vue scoped-selector specificity while native builders paint their
// established default styles. Scope attribute names are stable native aliases.
const fs = require('node:fs')
const path = require('node:path')
const { createRequire } = require('node:module')
const source = path.resolve(process.argv[2])
const output = path.resolve(process.argv[3])
const req = createRequire(path.join(source, 'package.json'))
const { parse, compileStyle } = req('@vue/compiler-sfc')
const components = [
  ['PlayerBar.vue', 'data-v-te-player-bar'],
  ['SideMenu.vue', 'data-v-te-side-menu'],
  ['TitleBar.vue', 'data-v-te-title-bar'],
  ['PageDock.vue', 'data-v-te-page-dock'],
  ['icons/TitleBarIcon.vue', 'data-v-te-title-bar-icon']
]
const styles = []
const globalBase = fs.readFileSync(path.join(source, 'src/renderer/src/assets/base.css'), 'utf8')
const disabledControl = globalBase.match(/:where\(button, \[role='button'\], \[role='switch'\], \[data-te-interactive\]\):is\(\s*:disabled,\s*\[aria-disabled='true'\]\s*\)\s*\{[^}]+\}/)
if (!disabledControl) throw Error('Original disabled-control rule moved')
styles.push('/* base.css: caption disabled controls, preserving original specificity */\n' + disabledControl[0].replace(/\)\s*\{/, '):where([data-v-te-title-bar]) {'))
const activeControl = globalBase.match(/:where\(button, \[role='button'\], \[role='switch'\], \[data-te-interactive\]\):where\([\s\S]*?\)\s*\{\s*opacity:\s*0\.8;\s*\}/)
if (!activeControl) throw Error('Original active-control rule moved')
styles.push('/* base.css: caption press feedback, preserving original specificity */\n' + activeControl[0].replace(/\)\s*\{/, '):where([data-v-te-title-bar]) {'))
for (const match of globalBase.matchAll(/(:root(?:\[data-theme='dark'\])?)\s*\{([^}]+)\}/g)) {
  const declarations = [...match[2].matchAll(/--te-chrome-frosted-(?:solid|surface)\s*:[^;]+;/g)].map(value => value[0])
  if (declarations.length) styles.push(`/* base.css: shared caption material */\n${match[1]}{${declarations.join('\n')}}`)
}
for (const [name, id] of components) {
  const file = path.join(source, 'src/renderer/src/components', name)
  const { descriptor, errors } = parse(fs.readFileSync(file, 'utf8'), { filename: file })
  if (errors.length) throw Error(errors.join('\n'))
  for (const style of descriptor.styles) {
    const filename = style.src ? path.resolve(path.dirname(file), style.src) : file
    const css = style.src ? fs.readFileSync(filename, 'utf8') : style.content
    const result = compileStyle({ source: css, filename, id, scoped: style.scoped })
    if (result.errors.length) throw Error(result.errors.join('\n'))
    styles.push(`/* ${name}: ${id} */\n${result.code}`)
  }
}
fs.writeFileSync(output, '/* Generated from the original shell components by scripts/generate-native-shell-cascade.cjs. */\n' + styles.join('\n'))
console.log(output)
