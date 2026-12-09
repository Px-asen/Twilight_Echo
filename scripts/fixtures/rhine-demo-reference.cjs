'use strict'
const assert = require('node:assert/strict')
const fixture = require('./rhine-reference-host.cjs')
module.exports = async function (openCase, sleep) {
  const c = await openCase('demo-day', { library: fixture.library(0), reduced: true, developer: true, settings: true }), records = []
  const read = () => c.js(`(()=>{const selectors=['#music-empty','.album-callout','#selection-title','#selection-artist','#selection-meta','.selection-rule','.music-navigation','.music-counter','.open-album','#library-status','#library-count','#album-detail-content','.empty-tracks'];const result={};for(const s of selectors){const e=document.querySelector(s);if(!e)continue;const b=e.getBoundingClientRect(),c=getComputedStyle(e);result[s]={text:e.textContent,box:[b.x,b.y,b.width,b.height],hidden:e.hidden,font:c.font,fontSize:c.fontSize,lineHeight:c.lineHeight,marginTop:c.marginTop,marginBottom:c.marginBottom,padding:c.padding,display:c.display,overflow:c.overflow,custom:Object.fromEntries(['--portrait-callout-height','--portrait-callout-top','--callout-bottom','--album-title-size'].map(k=>[k,c.getPropertyValue(k)]))};}return{selected:window.rhineMusic.selectedAlbum,libraryCount:window.rhineMusic.library.albums.length,elements:result,layout:document.querySelector('#stage').dataset.layout,viewport:[innerWidth,innerHeight]}})()`)
  const shot = async name => { c.w.webContents.invalidate(); await sleep(600); records.push({ name, ...await read() }); await c.shot(name) }
  const closed = async () => c.until('!document.querySelector(".music-settings-panel") || document.querySelector(".music-settings-panel").closest("[hidden]")!==null')
  await c.key('.rhine-loading', 'Enter')
  // The original skips its music-boot state machine for an empty library.
  // Verify the actual empty-state controls are visible and interactive instead.
  await c.until(`(()=>{const b=document.querySelector('#music-empty [data-action="demo"]');return window.rhineMusic?.stats()?.loaded && window.rhineMusic.presentation.archiveReady && document.querySelector('.rhine-loading').hidden && document.querySelector('.music-boot-overlay').hidden && b && !b.disabled && !b.closest('[inert], [hidden]') && b.getBoundingClientRect().width>0 && getComputedStyle(b).pointerEvents!=='none'})()`)
  await shot('empty-day')
  assert.equal((await read()).elements['#music-empty'].hidden, false)
  await c.click('#music-empty [data-action="library"]'); await c.until('!!document.querySelector("#settings-tab-library")'); await shot('empty-settings')
  await c.key('.music-settings-panel', 'Escape'); await closed(); await shot('cancelled-empty')
  await c.click('#music-empty [data-action="demo"]'); await c.until('window.rhineMusic.selectedAlbum?.id==="demo-sun"'); await shot('demo-day')
  assert.equal((await read()).elements['#library-count'].text, 'DEMONSTRATION')
  await c.click('[data-action="open"]'); await c.until('window.rhineMusic.presentation.phase==="detail"'); await sleep(500); await shot('demo-square-detail')
  assert.ok((await read()).elements['.empty-tracks'].text.includes('这是一张封面演示卡片'))
  await c.click('[data-action="back"]'); await c.until('window.rhineMusic.presentation.phase==="archive"'); await c.click('.album-stepper [data-action="next"]'); await sleep(300); await c.click('[data-action="open"]'); await c.until('window.rhineMusic.presentation.phase==="detail"'); await shot('demo-portrait-detail')
  await c.click('[data-action="back"]'); await c.until('window.rhineMusic.presentation.phase==="archive"'); await c.click('[data-action="genre-next"]'); await sleep(300); await c.click('[data-action="open"]'); await c.until('window.rhineMusic.presentation.phase==="detail"'); await shot('demo-landscape-detail')
  await c.click('.empty-tracks [data-action="library"]'); await c.until('!!document.querySelector("#settings-tab-library")'); await shot('demo-library')
  assert.equal(await c.js('document.querySelector("#library-album-count").textContent'), '0')
  await c.js('document.querySelector("#introduction-ai-details").open=true'); assert.equal(await c.js('document.querySelector("[data-intro-export]").disabled'), true)
  await c.key('.music-settings-panel', 'Escape'); await closed(); await c.click('[data-action="back"]'); await c.until('window.rhineMusic.presentation.phase==="archive"')
  await c.click('.theme-switch [data-theme="night"]'); c.w.setContentSize(390, 844); await shot('demo-night-portrait')
  const real = fixture.library(12); real.revision = 2
  await c.parent(`reference.replaceLibrary(${JSON.stringify(real)})`)
  await c.click('.music-topnav [data-action="settings"]'); await c.until('!!document.querySelector("#settings-tab-library")'); await c.click('#settings-tab-library'); await c.click('[data-action="rescan"]')
  await c.until('window.rhineMusic.library.albums.length===12'); await c.key('.music-settings-panel', 'Escape'); await closed(); await shot('real-night-portrait')
  assert.ok(!(await read()).selected.id.startsWith('demo-'))
  c.w.setContentSize(1440, 960); await c.click('.theme-switch [data-theme="day"]'); await shot('real-day')
  const empty = fixture.library(0); empty.revision = 3
  await c.parent(`reference.replaceLibrary(${JSON.stringify(empty)})`)
  await c.click('.music-topnav [data-action="settings"]'); await c.until('!!document.querySelector("#settings-tab-library")'); await c.click('#settings-tab-library'); await c.click('[data-action="rescan"]')
  await c.until('window.rhineMusic.library.albums.length===0'); await c.key('.music-settings-panel', 'Escape'); await closed(); await shot('empty-again')
  assert.equal((await read()).elements['#music-empty'].hidden, false)
  const calls = await c.parent('reference.snapshot().calls')
  assert.ok(!calls.some(r => ['player.play','player.toggle'].includes(r.method)))
  await c.finish({ records, hidden: true, noAudioPlayback: true, demoMetadataIsolated: true, realCatalogExitsDemo: true })
}
