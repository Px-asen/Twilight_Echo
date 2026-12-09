'use strict'
// Vue's real compiler preserves selector specificity, media/container queries,
// pseudo elements and scoped keyframe names. Native aliases are stable across
// source build hashes and are attached by the shared streaming components.
const fs = require('node:fs')
const path = require('node:path')
const { createRequire } = require('node:module')
const [source, output] = process.argv.slice(2, 4).map(value => path.resolve(value))
const req = createRequire(path.join(source, 'package.json'))
const { parse, compileStyle } = req('@vue/compiler-sfc')
const components = [
  ['StreamingHome.vue', 'data-v-te-streaming-home'],
  ['streaming-page/StreamingLoadingStage.vue','data-v-te-streaming-loading-stage'],
  ['StreamingSearch.vue', 'data-v-te-streaming-search'],
  ['StreamingPage.vue', 'data-v-te-streaming-page'],
  ['streaming-page/ProviderMusicHome.vue', 'data-v-te-provider-music-home'],
  ['streaming-page/StreamingDetailStage.vue', 'data-v-te-streaming-detail-stage'],
  ['streaming-page/StreamingTrackToolbar.vue', 'data-v-te-streaming-track-toolbar']
]
// Search rows also inherit the original global paper/dark table rules. Keep
// their selector weights and source order, guarded to this component only.
const postcss = req('postcss')
const globalRows = postcss.parse(fs.readFileSync(path.join(source,'src/renderer/src/assets/base.css'),'utf8'))
globalRows.walkComments(n=>n.remove())
globalRows.walkRules(rule=>{
  const selectors=rule.selectors.filter(s=>/\.(?:track-row|track-table-wrapper|track-table|track-playing|track-title|metadata-link)(?![\w-])/.test(s)
    || (s.includes('[data-te-interactive]') && s.endsWith(':focus-visible')))
  if(!selectors.length){rule.remove();return}
  rule.selectors=selectors.map(s=>s.replace(/(::[\w-]+(?:\([^)]*\))?)?$/,':where([data-v-te-streaming-search])$1'))
})
globalRows.walkAtRules(rule=>{if(!rule.nodes?.length)rule.remove()})
const styles = ['/* Global search table rules from base.css. */\n'+globalRows.toString()]
for (const [name, id] of components) {
  const file = path.join(source, 'src/renderer/src/components', name)
  const { descriptor, errors } = parse(fs.readFileSync(file, 'utf8'), { filename: file })
  if (errors.length) throw Error(errors.join('\n'))
  for (const style of descriptor.styles) {
    const filename = style.src ? path.resolve(path.dirname(file), style.src) : file
    const css = (style.src ? fs.readFileSync(filename, 'utf8') : style.content).replace(/^\uFEFF/, '')
    const result = compileStyle({ source: css, filename, id, scoped: style.scoped })
    if (result.errors.length) throw Error(result.errors.join('\n'))
    styles.push(`/* ${path.relative(source, filename).replaceAll('\\', '/')}: ${id} */\n${result.code}`)
  }
}
// ProviderMusicHome imports the global arrival stylesheet. Keep its original
// full/reduced guards and 160/120ms timings, limiting this baseline to the home
// component with a zero-specificity guard. Other pages own their own animation.
const arrivalPath = path.join(source, 'src/renderer/src/components/contentArrival.css')
const arrival = fs.readFileSync(arrivalPath, 'utf8').replace(/^\uFEFF/, '').replaceAll(
  '.te-content-arrival',
  '.te-content-arrival:where([data-v-te-provider-music-home])'
)
styles.push('/* ProviderMusicHome import: contentArrival.css */\n' + arrival)
fs.writeFileSync(output, '/* Generated from original streaming components by scripts/generate-native-streaming-cascade.cjs. */\n' + styles.join('\n'))
console.log(output)
