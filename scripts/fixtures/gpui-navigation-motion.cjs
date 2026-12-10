'use strict'
const fs = require('node:fs')
const assert = require('node:assert/strict')

exports.exercise = async ({ win, js, wait, sleep, file, snap }) => {
  win.webContents.setFrameRate(60)
  win.setContentSize(1040, 720)
  const nav = '.side-menu', menu = '.title-bar .menu-btn'
  const click = async (selector) => {
    const [x, y] = await js('(()=>{const b=document.querySelector('+JSON.stringify(selector)+').getBoundingClientRect();return [Math.round(b.x+b.width/2),Math.round(b.y+b.height/2)]})()')
    for (const type of ['mouseMove', 'mouseDown', 'mouseUp']) {
      win.webContents.sendInputEvent({type, x, y, ...(type === 'mouseMove' ? {} : {button:'left', clickCount:1})})
    }
  }
  await wait('document.querySelector(".side-menu") && document.querySelector(".title-bar .menu-btn")')
  if (!await js('document.querySelector(".side-menu").classList.contains("open")')) await click(menu)
  await sleep(650)
  const measure = `(()=>{
    const sidebar=document.querySelector('.side-menu'), marker=sidebar.querySelector('.navigation-indicator'),
      selected=[...sidebar.querySelectorAll('.menu-item.active')].find(e=>e.getClientRects().length),
      rect=e=>{if(!e)return null;const r=e.getBoundingClientRect();return [r.x,r.y,r.width,r.height]},
      content=document.querySelector('.main-content')
    return { sidebar:rect(sidebar), marker:rect(marker), target:rect(selected), open:sidebar.classList.contains('open'),
      labelOpacity:+getComputedStyle(sidebar.querySelector('.item-label')).opacity,
      labelDuration:getComputedStyle(sidebar.querySelector('.item-label')).transitionDuration,
      padding:parseFloat(getComputedStyle(content).paddingLeft), mode:document.documentElement.dataset.teMotion,
      hidden:document.hidden, duration:getComputedStyle(sidebar).transitionDuration, inert:sidebar.inert }
  })()`
  const shoot=async (name,selector) => {
    if(selector) await click(selector)
    const frames=[], start=performance.now()
    do {
      const state=await js(measure)
      const image=await win.webContents.capturePage()
      frames.push({state,ms:performance.now()-start,image})
      await sleep(12)
    } while(performance.now()-start < 650)
    const result=frames.map(({state,ms,image},i)=>{
      const path=name+'-'+String(i).padStart(2,'0')+'.png'
      fs.writeFileSync(file(path),image.toPNG())
      return {...state,ms,file:path}
    })
    fs.writeFileSync(file(name+'.json'),JSON.stringify(result,null,2))
    return result
  }
  await shoot('initial')
  let searchSelector = nav+' [data-page-id="search"]'
  if (!await js('!!document.querySelector('+JSON.stringify(searchSelector)+')')) {
    await js(`(()=>{const e=[...document.querySelectorAll('.side-menu button')].find(e=>e.textContent.trim()==='搜索');e.dataset.motionSearch='yes';return true})()`)
    searchSelector='[data-motion-search]'
  }
  const search=await shoot('search',searchSelector), close=await shoot('close',menu), open=await shoot('open',menu)
  assert(search.some(f=>f.target && Math.abs(f.marker[1]-f.target[1])>0.5))
  assert(close.some(f=>f.inert && f.padding>0 && f.padding<200))
  assert(open.some(f=>f.open && f.padding>0 && f.padding<200))
  for(const [series,goal] of [[open,1],[close,0]]){
    assert(series.some(s=>s.labelOpacity>0 && s.labelOpacity<1 && Math.abs(s.labelOpacity-s.padding/208)>0.01))
    assert.equal(series.at(-1).labelOpacity,goal)
    assert.equal(series.at(-1).labelDuration,'0.2s')
  }
  await click('.player-bar [aria-label="播放列表"]')
  await wait('document.querySelector(".playing-bars i")')
  await sleep(350)
  const heights = 'Array.from(document.querySelectorAll(".playing-bars i"), e => {const r=e.getBoundingClientRect();return [r.x,r.y,r.width,r.height]})'
  const samples=[]
  const sample=async name=>{
    const bars=await js(heights)
    assert.equal(bars.length,3)
    fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG())
    samples.push({file:name+'.png',bars})
  }
  await sample('queue-paused')
  const state=snap()
  state.sequence+=1
  state.playback={...state.playback,state:'playing'}
  await js('window.compactFixture.publish('+JSON.stringify(state)+')')
  await wait('document.querySelector(".playing-bars:not(.paused) i")?.getAnimations().length')
  for(const ms of [0,150,300,525,810]){
    await js('(()=>{for(const e of document.querySelectorAll(".playing-bars i")){const a=e.getAnimations()[0];a.pause();a.currentTime='+ms+'}return true})()')
    await sleep(40)
    await sample('queue-phase-'+ms)
  }
  fs.writeFileSync(file('queue.json'),JSON.stringify(samples,null,2))

}
