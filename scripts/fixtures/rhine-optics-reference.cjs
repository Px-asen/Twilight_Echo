'use strict'
// Controlled optics evidence from the unchanged installed Rhine0.2.9 package.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const fixture = require('./rhine-reference-host.cjs')

module.exports = async function (openCase, sleep, out) {
  const coverDirectory = path.resolve(__dirname, '../../.cache/parity/batch75-20261128/rhine-transport-reference-r3/fixtures')
  const library = fixture.library(12)
  for (let i = 0; i < 12; i++) fs.copyFileSync(path.join(coverDirectory, `cover-${i}.png`), path.join(out, 'fixtures', `cover-${i}.png`))
  library.albums.forEach((album, i) => { album.coverUrl = `/fixtures/cover-${i % 12}.png` })
  const c = await openCase('optics', { library, reduced: true, developer: true, settings: true })
  const records = []
  const materialContract = { source: 'Pinned0.2.9 Ml/s9/rb seeds plus ob.setTheme overrides, derived from observed theme and cameraDetail; not live material introspection', ior: 1.46, attenuationColor: '#f3e9db', nightThemeOverrides: { Frosted_Polymer: { color: '#f6fbff', attenuationColor: '#dceafd' }, Ivory_Edges: { color: '#f6fbff', attenuationColor: '#dceafd' }, Optical_Diffuser: { color: '#c6d6e5' } }, thinLidPaperLodFactor: .16,
    Frosted_Polymer: { night: { roughness: .34, transmission: .96, thickness: .018, attenuationDistance: 5, color: '#fffdfa' }, day: { roughness: .4, transmission: .94, thickness: .022, attenuationDistance: 3.8, color: '#fffdf8' }, detailRoughness: { night: .27, day: .34 }, clearcoat: .08, clearcoatRoughness: .38 },
    Ivory_Edges: { night: { roughness: .25, transmission: .88, thickness: .06, attenuationDistance: 4.5, color: '#fffdfa' }, day: { roughness: .52, transmission: .64, thickness: .1, attenuationDistance: 2, color: '#e7e1d8' }, clearcoat: .16, clearcoatRoughness: .2 },
    Optical_Diffuser: { night: { roughness: .38, transmission: .8, thickness: .038, attenuationDistance: 4.5, color: '#fffdfa' }, day: { roughness: .46, transmission: .7, thickness: .05, attenuationDistance: 2, color: '#ece6dc' }, clearcoat: .08, clearcoatRoughness: .38 } }
  const shot = async (name, mode, phase) => {
    c.w.webContents.invalidate()
    await sleep(900)
    const state = await c.state()
    const preferences = await c.parent('JSON.parse(reference.snapshot().preferences.localPreferences["rhine-music-preferences"])')
    assert.equal(state.selected, 'album-0000')
    assert.equal(state.stats.selectionLight.experiment.mode, mode)
    assert.equal(state.presentation.phase, phase)
    assert.equal(state.stats.selectionPhase, 'settled')
    assert.equal(state.stats.musicPlacement.settled, true)
    assert.equal(preferences.quality, 'original')
    assert.equal(preferences.reduced, true)
    records.push({ name, camera: { position: state.stats.cameraPosition, aim: state.stats.cameraAim, fov: state.stats.fieldOfView, near: state.stats.cameraNear, far: state.stats.cameraFar }, selected: state.selected, viewport: state.viewport, phase, theme: state.stats.theme, detail: state.stats.cameraDetail, lighting: state.stats.selectionLight, quality: preferences.renderQuality, materialContract, stats: state.stats, preferences })
    await c.shot(name)
  }
  const lighting = async mode => {
    await c.click('[data-action="settings"]')
    await c.until('!!document.querySelector("#developer-mode")')
    await c.js('(()=>{const e=document.querySelector("#developer-mode");e.closest("details").open=true;e.scrollIntoView({block:"center"})})()')
    if (!await c.js('document.querySelector("#developer-mode").checked')) await c.click('#developer-mode')
    await c.click('[data-action="close-panel"]')
    await c.until('!document.querySelector(".lighting-lab:not(.motion-lab)").hidden')
    if (await c.js('document.querySelector(".lighting-lab:not(.motion-lab) .lighting-lab-heading").getAttribute("aria-expanded")==="false"')) await c.click('.lighting-lab:not(.motion-lab) .lighting-lab-heading')
    await c.click(`[data-light="${mode}"]`)
    await c.click('.lighting-lab:not(.motion-lab) .lighting-lab-close')
    await c.until('document.querySelector(".lighting-lab:not(.motion-lab)").hidden')
  }
  await c.key('.rhine-loading', 'Enter'); await c.ready()
  await shot('day-shelf', 'guided', 'archive')
  await c.click('[data-action="open"]'); await c.until('window.rhineMusic.presentation.phase==="detail"')
  await shot('day-detail', 'guided', 'detail')
  await lighting('baseline'); await shot('day-detail-baseline', 'baseline', 'detail')
  await c.click('.theme-switch button[data-theme="night"]'); await shot('night-detail-baseline', 'baseline', 'detail')
  await lighting('guided'); await shot('night-detail', 'guided', 'detail')
  await c.click('[data-action="back"]'); await c.until('window.rhineMusic.presentation.phase==="archive"')
  await shot('night-shelf', 'guided', 'archive')
  c.w.setContentSize(390, 844); await shot('night-shelf-portrait', 'guided', 'archive')
  await c.click('[data-action="open"]'); await c.until('window.rhineMusic.presentation.phase==="detail"')
  await shot('night-detail-portrait', 'guided', 'detail')
  const calls = await c.parent('reference.snapshot().calls')
  assert.ok(!calls.some(row => ['player.play', 'player.toggle'].includes(row.method)))
  await c.finish({ records, hidden: true, noAudioPlayback: true, coverDirectory, coverInput: 'The same12 PNG files used by native baseline and candidate, copied into this isolated fixture directory', materialContract, scope: 'Eight fixed-album optical states; original lighting controls, fixed camera and quality records' })
}
