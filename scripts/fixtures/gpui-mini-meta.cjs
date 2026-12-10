'use strict'
const fs = require('node:fs')
const assert = require('node:assert/strict')
module.exports=async function ({win,js,wait,sleep,file,state}) {
  const only=process.env.TWILIGHT_GPUI_MINI_META_ONLY
  const result=only&&fs.existsSync(file('meta.json'))?JSON.parse(fs.readFileSync(file('meta.json'))):{}
  const push=(key,label,mode)=>js('window.compactFixture.mini('+JSON.stringify({...state,isPlaying:false,track:{...state.track,id:key,title:label,artist:label+' ensemble'}})+','+JSON.stringify(mode)+')')
  await wait('document.querySelector(".mini-track-meta")')
  await js('document.fonts.ready.then(()=>true)')
  const read=()=>js(`(()=>{const e=document.querySelector('.mini-track-meta'), s=getComputedStyle(e),r=e.querySelector('.mini-title').getBoundingClientRect();return {text:e.querySelector('.mini-title').innerText,rect:[r.x,r.y,r.width,r.height],alpha:+s.opacity,dy:new DOMMatrix(s.transform).f,transitions:e.getAnimations().map(a=>[a.transitionProperty,a.currentTime,a.effect.getTiming().duration,a.effect.getTiming().easing])}})()`)
  const take=async(name)=>{
    for(let i=0;i<4;i++){
      await js('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))')
      const v=await read(), image=await win.webContents.capturePage(), data=image.toBitmap()
      const {width}=image.getSize();const [x,y,w,h]=v.rect;let peak=0
      for(let py=Math.ceil(y+1);py<Math.floor(y+h-1);py++)for(let px=Math.ceil(x+2);px<Math.floor(x+w-2);px++)peak=Math.max(peak,data[4*(py*width+px)+2])
      if(Math.abs(peak-(14+241*v.alpha))<=12){v.peak=peak;fs.writeFileSync(file(name+'.png'),image.toPNG());return v}
      win.webContents.invalidate()
    }
    throw Error('compositor did not paint measured title opacity: '+name)
  }
  for(const [mode,dur] of [['full',140],['reduced',120],['off',0]]){
    const records=result[mode]||[]
    for(const [phase,ms] of [['leave',dur/2],['enter',55],['settled',400]]){
      if(only&&only!==mode+'-'+phase)continue
      await push('A','Old Signal','off');await sleep(500);await push('A','Old Signal',mode);await sleep(500)
      if(mode==='full'&&phase==='leave'){
        const b=await js("(()=>{const r=document.querySelector('[aria-label=下一首]').getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2]})()")
        const count=()=>js('window.shellDiagnostics().calls["miniPlayer.command"]||0')
        const old=await count();for(const type of ['mouseDown','mouseUp']) win.webContents.sendInputEvent({type,x:Math.round(b[0]),y:Math.round(b[1]),button:'left',clickCount:1})
        await sleep(60);assert.equal(await count(),old+1);result.next=1
      }
      const next=JSON.stringify({...state,isPlaying:false,track:{...state.track,id:'B',title:'New Horizon',artist:'New Horizon ensemble'}})
      const changed=await js(`(async()=>{window.compactFixture.mini(${next},${JSON.stringify(mode)});
        if(${mode==='off'||phase==='settled'}) return true;
        for(let i=0;i<100;i++){await new Promise(requestAnimationFrame); const e=document.querySelector('.mini-track-meta'); if(!e)continue;
         const a=e.getAnimations().filter(a=>a.transitionProperty); if(e.classList.contains('mini-meta-swap-${phase}-active')&&a.length) {
          for(const tr of a){tr.pause();tr.currentTime=${ms}}return true;
         }}
        return false})()`);assert.ok(changed,mode+' '+phase+' missing actual transition')
      if(mode==='off'||phase==='settled')await sleep(820)
      const r=await take(mode+'-'+phase);assert.equal(r.text,(mode!=='off'&&phase==='leave')?'Old Signal':'New Horizon',mode+' '+phase);records[['leave','enter','settled'].indexOf(phase)]=r
    }
    result[mode]=records
  }
  fs.writeFileSync(file('meta.json'),JSON.stringify(result,null,2))
}
