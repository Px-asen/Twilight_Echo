'use strict'
const fs = require('node:fs'), path = require('node:path'), vm = require('node:vm'), ts = require('typescript')
const root = path.resolve(__dirname, '..'), reference = process.env.TWILIGHT_REFERENCE_ROOT || 'D:/Project/Twilight_Echo'
const text = fs.readFileSync(path.join(reference, 'src/renderer/src/components/settings-page/types.ts'), 'utf8')
const fragment = text.slice(text.indexOf('export const SETTINGS_SEARCH_INDEX'), text.indexOf('export function settingsDisclosurePath')).replace('export const SETTINGS_SEARCH_INDEX', 'const SETTINGS_SEARCH_INDEX')
const javascript = ts.transpileModule(fragment + '\nJSON.stringify(SETTINGS_SEARCH_INDEX)', {compilerOptions: {target: ts.ScriptTarget.ES2020}}).outputText
const entries = JSON.parse(vm.runInNewContext(javascript, {}, {timeout: 1000}))
const literal = value => JSON.stringify(value || '')
const lines = entries.map(item => {
  const section = item.section[0].toUpperCase() + item.section.slice(1)
  const paths = item.disclosureIds || (item.disclosureId ? [item.disclosureId] : [])
  return `    SettingsSearchItem { id: ${literal(item.id)}, section: SettingsSectionKey::${section}, title: ${literal(item.title)}, description: ${literal(item.match)}, keywords: ${literal(item.terms)}, disclosure_ids: &[${paths.map(literal).join(',')}], fallback_id: ${item.fallbackId ? 'Some('+literal(item.fallbackId)+')' : 'None'}, fallback_reason: ${item.fallbackReason ? 'Some('+literal(item.fallbackReason)+')' : 'None'} },`
})
fs.writeFileSync(path.join(root, 'crates/twilight-ui/src/workspaces/settings_search_data.rs'), '// Generated from the fixed Electron SETTINGS_SEARCH_INDEX, including relocation and disclosure rules.\n&[\n'+lines.join('\n')+'\n]\n')
console.log(JSON.stringify({entries: entries.length, sections:[...new Set(entries.map(e=>e.section))]}))
