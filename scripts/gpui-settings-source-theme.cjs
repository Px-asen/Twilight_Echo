'use strict'
// Stage the original bundled renderer stylesheet and original default dark + blue tokens
// in a disposable settings host. Call applyDefaultTheme after prepareSettingsEvidence.
const fs = require('node:fs')
const path = require('node:path')
const { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')
const assert = require('node:assert/strict')
function stageDefaultTheme(reference, out, tone = 'dark') {
  assert(tone === 'dark' || tone === 'pureWhite')
  const renderer = path.join(reference, 'out/renderer')
  const links = [
    ...fs
      .readFileSync(path.join(renderer, 'index.html'), 'utf8')
      .matchAll(/<link\s+rel="stylesheet"[^>]+href="([^"]+)"/g)
  ].map(
    ([, href]) =>
      '<link rel="stylesheet" href="' + pathToFileURL(path.join(renderer, href)).href + '">'
  )
  assert(links.length > 0, 'Build the reference renderer first')
  const html = path.join(out, 'index.html')
  fs.writeFileSync(html, fs.readFileSync(html, 'utf8').replace('<head>', '<head>' + links.join('')))
  // Use the original token generator for the configured (blue) accent, not the
  // amber CSS bootstrap fallback or the organization fixture's example palette.
  fs.writeFileSync(path.join(out, 'tokens.json'), defaultThemeTokens(reference, tone))
}
function defaultThemeTokens(reference, tone = 'dark') {
  assert(tone === 'dark' || tone === 'pureWhite')
  return execFileSync(
    process.execPath,
    [
      '--experimental-strip-types',
      '--input-type=module',
      '-e',
      "import { TWILIGHT_DEFAULT_THEME,themeTokensToCssVariables,createThemeAccentTokenOverrides } from './src/shared/theme.ts';import {resolveAppAccentColor} from './src/shared/appAccent.ts';const tone=" + JSON.stringify(tone) + ";const t=TWILIGHT_DEFAULT_THEME.variants[tone].tokens; console.log(JSON.stringify(themeTokensToCssVariables({...t,...createThemeAccentTokenOverrides(resolveAppAccentColor('blue'),tone,t['surface.app'])})))"
    ],
    { cwd: reference, encoding: 'utf8' }
  )
}
function applyDefaultTheme(out) {
  return `document.documentElement.removeAttribute('style');for(const [k,v] of Object.entries(${fs.readFileSync(path.join(out, 'tokens.json'), 'utf8')}))document.documentElement.style.setProperty(k,v);document.body.style.background='var(--te-app-bg)';document.fonts.ready`
}
module.exports = { stageDefaultTheme, applyDefaultTheme, defaultThemeTokens }
