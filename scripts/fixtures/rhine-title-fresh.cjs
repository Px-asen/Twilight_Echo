'use strict'
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
module.exports = async function (openCase, sleep, out) {
  const inputs = path.resolve(__dirname, '../../.cache/parity/batch100-20261129/rhine-titles-reference-r1/fixtures')
  const base = JSON.parse(fs.readFileSync(path.join(inputs, 'library-titles.json')))
  for (const [name, index, size] of [['fresh-portrait-long', 7, [390, 844]], ['fresh-short-long', 9, [700, 390]], ['fresh-compact-graphemes', 8, [1100, 700]]]) {
    const library = { ...base, albums: [base.albums[index]], total: 1 }
    fs.copyFileSync(path.join(inputs, `cover-${index}.png`), path.join(out, 'fixtures', `cover-${index}.png`))
    const c = await openCase(name, { library, reduced: true, settings: true }, size)
    await c.key('.rhine-loading', 'Enter'); await c.ready(); await sleep(500)
    const data = await c.js(`(() => {
      const rect=e=>{const r=e.getBoundingClientRect();return [r.x,r.y,r.width,r.height]};
      const read=e=>{const s=getComputedStyle(e);return {text:e.textContent,box:rect(e),font:s.fontSize,weight:s.fontWeight,line:s.lineHeight,tracking:s.letterSpacing,label:e.getAttribute('aria-label')}};
      const title=document.querySelector('#selection-title');
      return {selected:rhineMusic.selectedAlbum.id,title:read(title),artist:read(document.querySelector('#selection-artist')),meta:read(document.querySelector('#selection-meta')),open:read(document.querySelector('.open-album')),slots:[...title.querySelectorAll('.music-title-slot')].filter(s=>getComputedStyle(s).visibility!=='hidden').map(s=>({font:s.style.fontSize,faces:[...s.querySelectorAll('.music-title-face')].filter(f=>f.textContent).map(read)}))};
    })()`)
    assert.equal(data.title.label, library.albums[0].title)
    assert.equal(data.selected, library.albums[0].id)
    await c.shot(name)
    await c.finish({ data, hidden: true })
  }
}
