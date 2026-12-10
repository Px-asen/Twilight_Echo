'use strict'
const fs = require('node:fs')
const path = require('node:path')
// Read-only instrumentation of DOM measurements; the pinned implementation is unchanged.
module.exports = async function (openCase, sleep, out) {
  const inputs = path.resolve(__dirname, '../../.cache/parity/batch100-20261129/rhine-titles-reference-r1/fixtures')
  const library = JSON.parse(fs.readFileSync(path.join(inputs, 'library-titles.json')))
  library.albums = [library.albums[0], library.albums[7], library.albums[8], library.albums[9]]
  library.total = library.albums.length
  for (const i of [0, 7, 8, 9]) fs.copyFileSync(path.join(inputs, `cover-${i}.png`), path.join(out, 'fixtures', `cover-${i}.png`))
  const c = await openCase('title-trace', { library, reduced: true, settings: true }, [1440, 960])
  await c.key('.rhine-loading', 'Enter'); await c.ready()
  await c.js(`(() => {
    const log=[]; const rect=Element.prototype.getBoundingClientRect, rangeRect=Range.prototype.getBoundingClientRect, style=window.getComputedStyle;
    const target=e=>e.closest?.('.music-title-probe');
    const detail=e=>({class:e.className, candidate:e.closest?.('.music-title-candidate')?.style.fontSize, text:e.textContent?.slice(0,40)});
    Element.prototype.getBoundingClientRect=function(){const r=rect.call(this);if(log.length<700&&target(this))log.push({type:'rect',...detail(this),box:[r.x,r.y,r.width,r.height]});return r};
    Range.prototype.getBoundingClientRect=function(){const r=rangeRect.call(this),e=this.startContainer.parentElement;if(log.length<700&&e&&target(e))log.push({type:'range',...detail(e),text:this.toString(),box:[r.x,r.y,r.width,r.height]});return r};
    window.getComputedStyle=function(e,p){const s=style.call(window,e,p);if(log.length<700&&target(e))log.push({type:'style',...detail(e),font:s.fontSize,line:s.lineHeight,weight:s.fontWeight});return s};
    window.titleMeasurementTrace={log,restore(){Element.prototype.getBoundingClientRect=rect;Range.prototype.getBoundingClientRect=rangeRect;window.getComputedStyle=style}};
    document.querySelector('#music-browse').dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowDown',bubbles:true,cancelable:true}));
  })()`)
  await sleep(1000)
  const take = () => c.js(`(() => {const t=window.titleMeasurementTrace;const log=t.log.splice(0);return {log,selected:rhineMusic.selectedAlbum.id,viewport:[innerWidth,innerHeight],title:document.querySelector('#selection-title').style.cssText,slots:[...document.querySelectorAll('#selection-title .music-title-slot')].filter(s=>getComputedStyle(s).visibility!=='hidden').map(s=>({text:s.textContent,font:s.style.fontSize,faces:[...s.querySelectorAll('.music-title-face')].map(f=>({text:f.textContent,font:f.style.font,box:[f.getBoundingClientRect().x,f.getBoundingClientRect().y,f.getBoundingClientRect().width,f.getBoundingClientRect().height]}))}))}})()`)
  const trace = await take(), transitions = []
  await c.shot('long-title-trace')
  const key = async value => { await c.key('#music-browse', value); await sleep(700) }
  c.w.setContentSize(390, 844); await sleep(700); transitions.push({ name: 'portrait-long', ...await take() })
  await key('ArrowDown'); transitions.push({ name: 'portrait-graphemes', ...await take() })
  c.w.setContentSize(700, 390); await sleep(200); await key('ArrowDown'); transitions.push({ name: 'short-long', ...await take() })
  c.w.setContentSize(1100, 700); await sleep(200); await key('ArrowUp'); transitions.push({ name: 'compact-graphemes', ...await take() })
  await c.js('window.titleMeasurementTrace.restore()')
  await c.finish({ trace, transitions })
}
