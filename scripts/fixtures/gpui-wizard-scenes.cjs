'use strict'
const fs=require('node:fs'), assert=require('node:assert/strict')
module.exports=async({win,js,wait,sleep,file,settings,settingsSnapshot,snap})=>{
  await sleep(950)
  const readRise=stage=>{
    const node=(e,kind,i)=>{const s=getComputedStyle(e),t=new DOMMatrix(s.transform),b=e.getBoundingClientRect(),a=e.getAnimations().find(a=>a.animationName==='onb-rise');return {kind,n:i+1,cls:e.className,alpha:+s.opacity,y:t.f,scale:t.a,blur:parseFloat(s.filter.match(/blur\(([^)]+)/)?.[1]??'0'),delay:parseFloat(s.animationDelay)*1000,age:a?.currentTime??null,box:[b.x,b.y,b.width,b.height]}}
    return [...[...stage.children].map((e,i)=>node(e,'row',i)),...[...stage.querySelectorAll(':scope > .onb-cards > .onb-card')].map((e,i)=>node(e,'card',i))]
  }
  const samples=async(name,selector)=>{
    await js('(()=>{const readRise='+readRise.toString()+';const data=[];const sample=t=>{const stage=document.querySelector(".onb-viewport")?.firstElementChild;if(stage){const s=getComputedStyle(stage),m=new DOMMatrix(s.transform),r=stage.getBoundingClientRect();const num=document.querySelector(".onb-scene-no span"),ns=getComputedStyle(num),nm=new DOMMatrix(ns.transform);data.push({t,rise:readRise(stage),scene:stage.dataset.scene,number:{text:num.textContent,cls:num.className,y:nm.f,alpha:+ns.opacity,filter:ns.filter,font:parseFloat(ns.fontSize)},cls:stage.className,text:stage.textContent.trim().slice(0,28),opacity:+s.opacity,scale:m.a,y:m.f,filter:s.filter,rect:[r.x,r.y,r.width,r.height]})}if(performance.now()-start<1550)requestAnimationFrame(sample)};const start=performance.now();window.wizardSceneFrames=data;document.querySelector('+JSON.stringify(selector)+').click();requestAnimationFrame(sample);return true})()')
    const seen=new Set(), captures=[]
    const until=Date.now()+1750
    while(Date.now()<until){
      const s=await js('window.wizardSceneFrames.at(-1)??null')
      const phase=s?.cls?.includes('leave-active')?'leave':s?.cls?.includes('enter-active')?'enter':null
      const labels=[]
      if(phase && s.opacity>0.12 && s.opacity<0.85 && !seen.has(phase))labels.push(phase)
      if(name==='next' && s?.scene==='02'){
        const children=s.rise, title=children.find(c=>c.cls.split(' ').includes('onb-title')),cards=children.filter(c=>c.kind==='card'), container=children.find(c=>c.cls.split(' ').includes('onb-cards'))
        let tag;if(title&&title.alpha>0.68&&title.alpha<0.95&&container?.alpha<0.14)tag='title'
        else if(!seen.has('rise-cards')&&cards.length===3&&cards[2].alpha>0.22&&cards[0].alpha-cards[2].alpha>0.12&&container?.alpha>0.55)tag='cards'
        else if(cards.length===3&&cards.every(c=>c.age===null)&&container?.age===null)tag='settled'
        if(tag&&!seen.has('rise-'+tag))labels.push('rise-'+tag)
      }
      if(labels.length){
        const image=await win.webContents.capturePage()
        for(const label of labels){seen.add(label);captures.push([label,image])}
        if(labels.includes('rise-cards')){
          const p=await js('(()=>{const b=document.querySelector(".onb-cards .onb-card").getBoundingClientRect();return {x:Math.round(b.x+b.width/2),y:Math.round(b.y+b.height/2)}})()')
          for(const type of ['mouseMove','mouseDown','mouseUp'])win.webContents.sendInputEvent({type,...p,...(type==='mouseMove'?{}:{button:'left',clickCount:1})})
        }
      }else await sleep(8)
    }
    for(const [label,image] of captures)fs.writeFileSync(file('wizard-'+name+'-'+label+'.png'),image.toPNG())
    const rows=await js('window.wizardSceneFrames')
    fs.writeFileSync(file('wizard-'+name+'.json'),JSON.stringify(rows,null,2))
    if(name==='next'||name==='back'){
      assert.ok(rows.some(s=>s.y>0.5)&&rows.some(s=>s.y<-.5),'missing depth motion: '+name)
      assert(seen.has('leave')&&seen.has('enter'),'missing actual compositor frame: '+name)
      if(name==='next'){const row=rows.find(r=>r.scene==='02'&&r.rise.length===7);assert(row);assert.deepEqual(row.rise.map(n=>Math.round(n.delay)),[0,80,160,240,160,230,300]);assert(['rise-title','rise-cards','rise-settled'].every(i=>seen.has(i)),JSON.stringify([...seen]));assert(rows.some(r=>r.scene==='02'&&r.rise.find(n=>n.kind==='card'&&n.n===1)?.cls.includes('is-selected')),'moving source card was not selected')}
    }
  }
  await wait('document.querySelector(".onb-btn-primary")')
  if(process.env.TWILIGHT_GPUI_WIZARD_USAGE){
    await js('document.querySelector(".onb-btn-primary").click()');await wait("document.querySelector('.onb-stage')?.dataset.scene==='02'");await sleep(1200)
    const read=()=>{const stage=document.querySelector('.onb-stage'),group=stage.querySelector('.onb-cards'),box=e=>{const r=e.getBoundingClientRect();return [r.x,r.y,r.width,r.height]},node=e=>{const s=getComputedStyle(e);return {box:box(e),width:e.offsetWidth,height:e.offsetHeight,background:s.backgroundColor,border:s.borderColor,shadow:s.boxShadow,alpha:s.opacity,trans:s.transform,icon:box(e.querySelector('.onb-card-icon')),title:box(e.querySelector('.onb-card-title')),desc:box(e.querySelector('.onb-card-desc')),checked:e.getAttribute('aria-checked'),check:e.querySelector('.onb-card-check')?box(e.querySelector('.onb-card-check')):null}},title=group.querySelector('.onb-card-title');return {group:box(group),cards:[...group.children].map(node),kicker:box(stage.children[0]),title:box(stage.children[1]),desc:box(stage.children[2]),gap:getComputedStyle(group).gap,body:getComputedStyle(title).fontFamily}};
    const capture=async tag=>{const v=await js('('+read.toString()+')()');fs.writeFileSync(file('usage-'+tag+'.json'),JSON.stringify(v,null,2));fs.writeFileSync(file('usage-'+tag+'.png'),(await win.webContents.capturePage()).toPNG());return v}
    win.webContents.sendInputEvent({type:'mouseMove',x:8,y:160});await sleep(420);await capture('default')
    await js('document.querySelector(".onb-card").click()');await sleep(600);await capture('selected')
    win.setContentSize(760,720);await sleep(500);const min=await capture('minimum');assert(Math.abs(min.group[2]-540)<1&&min.cards.every(n=>n.width===168))
    return
  }
  if(process.env.TWILIGHT_GPUI_WIZARD_FINISH){
    const feature=!!process.env.TWILIGHT_GPUI_WIZARD_FINISH_FEATURE;for(const scene of (feature?['02','03','04','05','06','07','08']:['02','03','05','06','07','08'])){
      await js('document.querySelector(".onb-btn-primary").click()')
      await wait("document.querySelector('.onb-stage')?.dataset.scene==="+JSON.stringify(scene))
      await sleep(760)
      if(scene==='02')await js('document.querySelectorAll(".onb-cards .onb-card")['+(feature?2:0)+'].click()')
    }
    if(feature){
      win.setContentSize(1040,1040);await sleep(850)
      const states=[]
      for(const [name,on] of [['off',false],['on',true],['restored',false]]){
        if(name!=='off')await js('document.querySelector(".onb-feature.is-action").click()')
        await wait('document.querySelector(".onb-feature.is-action").getAttribute("aria-checked")==='+JSON.stringify(String(on)))
        const r=await js('(()=>{const g=document.querySelector(".onb-feature-grid");const node=e=>{const b=e.getBoundingClientRect(),s=getComputedStyle(e);return {box:[b.x,b.y,b.width,b.height],bg:s.backgroundColor,color:s.color,border:s.borderColor,caption:e.textContent.trim(),checked:e.getAttribute("aria-checked")}};return {lyrics:node(g.querySelector(".onb-feature")),state:node(g.querySelector(".onb-feature-state")),alternative:node(g.querySelector(".onb-btn-ghost")),icon:g.querySelector(".onb-feature i").className,arrow:g.querySelector(".onb-btn-ghost i").className}})()')
        assert.equal(r.lyrics.checked,String(on));states.push(r);await sleep(250)
        if(name!=='restored')fs.writeFileSync(file('finish-feature-'+name+'.png'),(await win.webContents.capturePage()).toPNG())
      }
      fs.writeFileSync(file('finish-features.json'),JSON.stringify(states,null,2));return
    }
    const pose=()=>{const stage=document.querySelector('.onb-stage[data-scene="08"]'),read=(e)=>{const s=getComputedStyle(e),m=new DOMMatrix(s.transform),anim=e.getAnimations().find(a=>a.animationName?.startsWith('onb-')),b=e.getBoundingClientRect();return {age:anim?.currentTime??null,y:m.f,deg:Math.atan2(m.b,m.a)*180/Math.PI,scaleY:Math.hypot(m.c,m.d),alpha:+s.opacity,delay:parseFloat(s.animationDelay)*1000,height:parseFloat(s.height),size:parseFloat(s.fontSize),left:s.left,box:[b.x,b.y,b.width,b.height]}};return {notes:[...stage.querySelectorAll('.onb-notes i')].map(read),eq:[...stage.querySelectorAll('.onb-eq span')].map(read),status:stage.querySelector('.onb-scan-status')?.textContent.trim()??null,other:[...stage.querySelectorAll('.onb-feature-grid button')].map(x=>x.textContent.trim()),rect:stage.getBoundingClientRect().toJSON()}}
    const get=()=>js('('+pose.toString()+')()')
    const capture=async n=>fs.writeFileSync(file('finish-'+n+'.png'),(await win.webContents.capturePage()).toPNG())
    await capture("compact");fs.writeFileSync(file("finish-compact.json"),JSON.stringify(await get()));win.setContentSize(1040,1040);await sleep(300)
    const frames=[]
    const end=Date.now()+7800;await capture('normal')
    while(Date.now()<end){frames.push(await get());await sleep(150)}
    await capture('float')
    fs.writeFileSync(file('finish-full.json'),JSON.stringify(frames,null,2))
    assert(frames.every(s=>s.notes.length===6&&s.eq.length===5&&s.other.length===1))
    for(let i=0;i<6;i++)assert(frames.some(s=>s.notes[i].y < -9))
    for(let i=0;i<5;i++)assert(frames.some(s=>s.eq[i].scaleY<0.7)&&frames.some(s=>s.eq[i].scaleY>0.9))
    if(process.env.TWILIGHT_GPUI_MATCH_SCAN){
      const {job}=JSON.parse(fs.readFileSync(process.env.TWILIGHT_GPUI_MATCH_SCAN,'utf8')),s=snap();
      // Replay the native isolated worker's actual counters through the renderer's real core subscription.
      s.sequence+=1;s.scan={jobId:job.jobId,state:job.state,phase:job.progress.phase,checkedFiles:job.progress.checkedFiles,parsedFiles:job.progress.parsedFiles,failedFiles:job.progress.failedFiles,roots:job.roots}
      await js('window.compactFixture.publish('+JSON.stringify(s)+')');await wait('document.querySelector(".onb-scan-status")?.textContent.includes("正在整理曲库")');await sleep(400);await capture('scanning')
      fs.writeFileSync(file('finish-active-scan.json'),JSON.stringify({input:s.scan,screen:await get()},null,2))
    }
    for(const mode of ['reduced','off']){
      settings.motionPreference=mode;await js('window.compactFixture.settings('+JSON.stringify(settingsSnapshot())+')');await wait('document.querySelector(".onboarding-wizard").dataset.motion==='+JSON.stringify(mode));await sleep(200)
      const samples=[];for(let i=0;i<5;i++){samples.push(await get());await sleep(60)}
      fs.writeFileSync(file('finish-'+mode+'.json'),JSON.stringify(samples,null,2))
    }
    return
  }
  if(process.env.TWILIGHT_GPUI_WIZARD_MODES){
    for(const [mode,button] of [['reduced','.onb-btn-primary'],['off','[data-te-back-button=pill]']]){
      settings.motionPreference=mode
      await js('window.compactFixture.settings('+JSON.stringify(settingsSnapshot())+')')
      await wait('document.querySelector(".onboarding-wizard").dataset.motion==='+JSON.stringify(mode))
      await samples(mode,button)
    }
    return
  }
  await samples('next','.onb-btn-primary')
  await samples('back','[data-te-back-button=pill]')
}
