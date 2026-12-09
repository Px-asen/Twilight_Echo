'use strict'
// Drives the original pinned plugin through its controls and its fixture host.
// Playback and document replacements stay inside this hidden Electron instance.
const assert = require('node:assert/strict')

module.exports = async function (openCase, sleep) {
  const c = await openCase('reader', { reduced: true })
  const shot = async name => {
    // Let Chromium present the WebGL/composited frame carrying the DOM we
    // just observed; capturePage can otherwise lag the offscreen guest.
    await c.js('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(()=>requestAnimationFrame(r))))')
    await sleep(450)
    await c.shot(name)
  }
  await c.key('.rhine-loading', 'Enter')
  await c.ready()
  await c.click('[data-action="open"]')
  await c.until('window.rhineMusic.presentation.phase==="detail"')
  await c.click('#open-lyrics')
  await c.until('document.querySelector("#music-lyrics").dataset.transition==="open" && window.rhineMusic.lyrics().rendered>0')
  await sleep(600)
  await shot('lyrics-day')
  await c.parent('reference.publish({currentTime:24})')
  await c.until('document.querySelector(".lyrics-sync-status").textContent.includes("INSTRUMENTAL") && document.querySelector(".lyrics-time").textContent==="0:24"')
  await shot('lyrics-timed-interlude')
  await c.click('[data-lyric-index="5"]')
  await c.until('document.querySelector(".lyrics-time").textContent==="0:22"')
  await c.parent('reference.publish({currentTime:24})')
  // The host accepted the row seek; use the same settled 24s comparison before scrolling.
  await sleep(800)
  await c.parent('reference.publish({currentTime:24})')
  await c.until('document.querySelector(".lyrics-time").textContent==="0:24"')
  await c.js('(()=>{const v=document.querySelector(".lyrics-viewport");v.dispatchEvent(new WheelEvent("wheel",{deltaY:110,bubbles:true})); v.scrollTop+=110})()')
  await c.until('!document.querySelector(".lyrics-follow").hidden')
  await shot('lyrics-manual-follow')
  await c.click('.lyrics-follow')
  await c.until('document.querySelector(".lyrics-follow").hidden')
  const plain = Array.from({length:18},(_,i)=>'自由阅读 · 第 '+(i+1)+' 行').join('\n')
  await c.parent(`reference.config.lyricDocument={lyrics:${JSON.stringify(plain)},translatedLyrics:""};reference.publish({currentTime:0});reference.emit("lyrics",{})`)
  await c.until('document.querySelector(".lyrics-format").textContent==="TEXT ARCHIVE" && document.querySelector(".lyric-row")?.textContent.includes("自由阅读")')
  assert.equal(await c.js('document.querySelector(".lyric-row").tagName'), 'DIV')
  await shot('lyrics-plain')
  await c.parent('delete reference.config.lyricDocument;reference.publish({currentTime:13});reference.emit("lyrics",{})')
  await c.until('document.querySelector(".lyrics-format").textContent==="LINE SYNC"')
  await c.click('.lyrics-title')
  await c.until('window.rhineMusic.presentation.phase==="detail" && document.querySelector("#music-detail").dataset.transition==="open"')
  await sleep(650)
  await shot('lyrics-located-album')
  await c.finish({ lineSeek:22, instrumentalAt:24, plainLines:18, locatedPlayingAlbum:true })
}
