'use strict'
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const fixture = require('./rhine-reference-host.cjs')

function titleState() {
  const props = ['fontFamily', 'fontSize', 'fontWeight', 'lineHeight', 'letterSpacing', 'color', 'marginTop', 'marginBottom', 'paddingTop', 'paddingBottom', 'height', 'width', 'overflow', 'transform', 'clipPath', 'visibility', 'display']
  const read = e => { const b = e.getBoundingClientRect(), s = getComputedStyle(e); return { text: e.textContent, box: [b.x, b.y, b.width, b.height], style: Object.fromEntries(props.map(k => [k, s[k]])), title: e.title, label: e.getAttribute('aria-label') } }
  const selectors = ['.album-callout', '#selection-title', '.music-title-layout', '.music-title-slot', '.music-title-face', '#selection-artist', '#selection-meta', '.open-album', '.music-navigation', '#album-detail-content>h1', '#album-detail-content .music-title-main', '#album-detail-content .music-title-translation', '.detail-artist']
  const title = document.querySelector('#selection-title')
  const animations = title.getAnimations({ subtree: true }).map(a => ({ time: a.currentTime, duration: a.effect.getTiming().duration, target: a.effect.target.className, state: a.playState, rate: a.playbackRate, keyframes: a.effect.getKeyframes().map(k => ({ offset: k.offset, transform: k.transform, clipPath: k.clipPath, height: k.height })) }))
  const slots = [...title.querySelectorAll('.music-title-slot')].filter(e => getComputedStyle(e).visibility !== 'hidden').map(e => ({ ...read(e), faces: [...e.querySelectorAll('.music-title-face')].map(read) }))
  const active = [...document.querySelectorAll('.music-title-candidate')].filter(e => getComputedStyle(e).display !== 'none').map(e => ({ ...read(e), main: read(e.querySelector('.music-title-main')), translation: read(e.querySelector('.music-title-translation')) }))
  return { selected: window.rhineMusic.selectedAlbum.id, title: window.rhineMusic.selectedAlbum.title, viewport: [innerWidth, innerHeight], visibility: document.visibilityState, layout: document.querySelector('.music-app').dataset.layout, phase: window.rhineMusic.presentation.phase, activeElement: document.activeElement?.id, animations, slots, candidates: active, elements: Object.fromEntries(selectors.map(s => [s, [...document.querySelectorAll(s)].map(read)])) }
}
module.exports = async function (openCase, sleep, out) {
  const titles = [
    '晨雾之中的回声 (Echoes in Morning Mist)',
    '夜航（Night Voyage）',
    '远方（现场录音）',
    'Quiet Rooms (Live at Dawn)',
    '中文主标题 (An Echo (Live))',
    'ひかり (Hikari)',
    '𠀀远行 (Beyond the Horizon)',
    '山海之间很长很长的专辑名称直到晨光重新照亮归途（A Very Long Journey Between Mountains and Seas Until the Morning Returns）',
    '回声 A\u0301 👩🏽‍🚀 👨‍👩‍👧‍👦（Cafe\u0301 in Orbit）',
    '长夜没有尽头长夜没有尽头长夜没有尽头长夜没有尽头长夜没有尽头长夜没有尽头',
    '风起（2026）',
    '  星河 (Starlight)  '
  ]
  const library = fixture.library(12)
  library.genres = [library.genres[0]]
  const covers = path.resolve(__dirname, '../../.cache/parity/batch75-20261128/rhine-transport-reference-r3/fixtures')
  library.albums.forEach((a, i) => {
    a.title = titles[i]; a.genreId = 'g0'; a.rawGenres = ['Ambient']; a.coverUrl = `/fixtures/cover-${i}.png`
    a.artist = i === 7 ? 'SYNTHETIC ENSEMBLE WITH A VERY LONG ARTIST CREDIT' : `SYNTHETIC ENSEMBLE ${i + 1}`
    a.tracks.forEach(t => { t.album = a.title; t.artist = a.artist })
    fs.copyFileSync(path.join(covers, `cover-${i}.png`), path.join(out, 'fixtures', `cover-${i}.png`))
  })
  fs.writeFileSync(path.join(out, 'fixtures', 'library-titles.json'), JSON.stringify(library, null, 2))
  const c = await openCase('titles', { library, reduced: true, settings: true }, [1440, 960])
  const records = [], grammar = []
  const read = () => c.js(`(${titleState.toString()})()`)
  const shot = async name => { c.w.webContents.invalidate(); await sleep(650); records.push({ name, ...await read() }); await c.shot(name) }
  const key = async key => { await c.js(`document.querySelector('#music-browse').dispatchEvent(new KeyboardEvent('keydown',{key:${JSON.stringify(key)},bubbles:true,cancelable:true}))`); await sleep(100) }
  const waitTitle = async id => { await c.until(`rhineMusic.selectedAlbum.id===${JSON.stringify(id)} && document.querySelector('#selection-title').getAttribute('aria-label')===rhineMusic.selectedAlbum.title`); await sleep(150) }
  await c.key('.rhine-loading', 'Enter'); await c.ready(); await waitTitle('album-0000')
  await shot('desktop-bilingual-shelf')
  await c.click('[data-action=open]'); await c.until('rhineMusic.presentation.phase==="detail" && document.querySelector("#music-detail").dataset.transition==="open"'); await shot('desktop-bilingual-album')
  await c.key('#album-detail-content', 'Escape'); await c.until('rhineMusic.presentation.phase==="archive"')
  for (let i = 0; i < titles.length; i++) {
    if (i) { await key('ArrowDown'); await waitTitle(library.albums[i].id) }
    const state = await read(); grammar.push(state)
    assert.equal(state.title, titles[i]); assert.equal(state.elements['#selection-title'][0].label, titles[i])
    if ([1, 7, 8, 9].includes(i)) await shot(`desktop-title-${i}`)
  }
  // Real reverse keyboard navigation returns to the long bilingual title.
  for (let i = 11; i > 7; i--) { await key('ArrowUp'); await waitTitle(library.albums[i - 1].id) }
  c.w.setContentSize(390, 844); await shot('portrait-long-bilingual-shelf')
  await c.click('[data-action=open]'); await c.until('rhineMusic.presentation.phase==="detail"'); await shot('portrait-long-bilingual-album')
  await c.key('#album-detail-content', 'Escape'); await c.until('rhineMusic.presentation.phase==="archive"')
  await key('ArrowDown'); await waitTitle('album-0008'); await shot('portrait-graphemes')
  c.w.setContentSize(700, 390); await key('ArrowDown'); await waitTitle('album-0009'); await shot('short-long-title')
  c.w.setContentSize(1100, 700); await key('ArrowUp'); await waitTitle('album-0008'); await shot('compact-graphemes')
  c.w.setContentSize(1440, 960)
  for (let i = 8; i > 0; i--) { await key('ArrowUp'); await waitTitle(library.albums[i - 1].id) }
  await c.click('[data-action=settings]'); await c.click('#reduced-motion'); await c.click('[data-action=close-panel]'); await sleep(700)
  const motion = await c.js(`(async()=>{
    const samples=[];const take=()=>{const e=document.querySelector('#selection-title');return{at:performance.now(),selected:rhineMusic.selectedAlbum.id,label:e.getAttribute('aria-label'),animations:e.getAnimations({subtree:true}).map(a=>({time:a.currentTime,duration:a.effect.getTiming().duration,target:a.effect.target.className,state:a.playState})),slots:[...e.querySelectorAll('.music-title-slot')].filter(s=>getComputedStyle(s).visibility!=='hidden').slice(0,10).map(s=>({box:[s.getBoundingClientRect().x,s.getBoundingClientRect().y,s.getBoundingClientRect().width,s.getBoundingClientRect().height],transform:getComputedStyle(s).transform,reel:getComputedStyle(s.querySelector('.music-title-wheel')).transform,text:s.textContent}))}};
    const key=k=>document.querySelector('#music-browse').dispatchEvent(new KeyboardEvent('keydown',{key:k,bubbles:true,cancelable:true}));
    const start=performance.now();let step=0;key('ArrowDown');
    await new Promise(resolve=>{const tick=()=>{const elapsed=performance.now()-start;if(step===0&&elapsed>=100){key('ArrowDown');step=1}if(step===1&&elapsed>=180){key('ArrowUp');step=2}samples.push(take());if(elapsed<1200)requestAnimationFrame(tick);else resolve()};requestAnimationFrame(tick)});
    return samples;
  })()`)
  await waitTitle('album-0001'); await shot('desktop-interrupted-final')
  assert.ok(motion.some(s => s.animations.some(a => a.duration === 460)), 'No original 460ms rolling title animation observed')
  assert.equal(motion.at(-1).label, titles[1])
  assert.ok(motion.at(-1).animations.every(a => a.state !== 'running'))
  const calls = await c.parent('reference.snapshot().calls')
  assert.ok(!calls.some(c => ['player.play', 'player.toggle'].includes(c.method)))
  fs.writeFileSync(path.join(out, 'titles', 'title-motion.json'), JSON.stringify(motion, null, 2))
  await c.finish({ records, grammar, motionSamples: motion.length, checks: { keyboardNextPrevious: true, titleIdentity: true, graphemeFixtures: true, originalRolling460ms: true, interruptedFinal: true, noAudioPlayback: true }, hidden: true })
}
