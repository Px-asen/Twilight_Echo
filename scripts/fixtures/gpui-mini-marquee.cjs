'use strict'
const fs = require('node:fs')
const assert = require('node:assert/strict')
module.exports = async function ({ win, js, wait, sleep, file, state }) {
  const title='长夜电台 · Northern Observatory — live at the eastern waterfront, second movement'
  const artist='Sofia Lin / North Pier Chamber Ensemble & the Midnight Broadcasting Orchestra'
  const records={}
  await wait('document.querySelector(".mini-artist .te-scroll-text")')
  await js('document.fonts.ready.then(()=>true)')
  for(const [name,mode,phase,w,h,long] of [
    ['reading','full',.25,440,184,true],['travelling','full',.7,440,184,true],['tail','full',.94,440,184,true],
    ['loop','full',1,440,184,true],['reduced','reduced',.7,440,184,true],['off','off',.7,440,184,true],
    ['wide','full',.7,640,260,true],['compact','full',.7,360,88,true],['short','full',.7,440,184,false]
  ]){
    win.setContentSize(w,h)
    await js('window.compactFixture.mini('+JSON.stringify({...state,isPlaying:false,track:{...state.track,title:long?title:'Home',artist:long?artist:'Sofia'}})+','+JSON.stringify(mode)+')')
    await sleep(name==='reading'?950:520)
    const record=await js(`(async()=>{const p=${phase};const result={};for(const role of ['title','artist']) {
      const root=document.querySelector('.mini-'+role+' .te-scroll-text');const inner=root?.querySelector('.te-scroll-text-inner')
      if(!inner){result[role]=null;continue}
      const item=root.querySelector('.te-scroll-text-item'); const long=root.classList.contains('is-overflowing');
      const both=[...root.getAnimations(),...inner.getAnimations()].filter(a=>a.animationName);
      for(const a of both){a.pause();a.currentTime=p*a.effect.getTiming().duration}
      await new Promise(r=>requestAnimationFrame(r));
      const box=e=>{const b=e.getBoundingClientRect();return[b.x,b.y,b.width,b.height]};
      result[role]={text:item.textContent,width:box(item)[2]-(long?48:0),rect:box(root),overflow:long,duration:both[0]?.effect.getTiming().duration/1000||0, x:new DOMMatrix(getComputedStyle(inner).transform).e,left:parseFloat(getComputedStyle(root).getPropertyValue('--te-scroll-fade-start'))||0, font:getComputedStyle(root).font,spacing:getComputedStyle(root).letterSpacing}
    }const header=document.querySelector('.mini-title-lines');if(header){result.headline={rect:header.getBoundingClientRect().toJSON(),font:getComputedStyle(header).font,text:header.innerText};}
    return result})()`)
    assert.equal(record.artist.overflow,long,name);assert.equal(record.title===null,name==='wide',name);
    records[name]=record
    fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG())
  }
  fs.writeFileSync(file('marquee.json'),JSON.stringify(records,null,2))
}
