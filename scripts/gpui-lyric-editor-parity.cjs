// Exercise the two real editors; optional input-only runs do not capture windows.
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path')
module.exports=async function({ref,sclick,hit,el,call,nw,sw,ui,record,until,captureOne,nativeProfile,referenceProfile,sleep}){
 const panel='.lyrics-customizer',z=nw.dpi/96
 const src=path.join(referenceProfile,'settings.json'),dst=path.join(nativeProfile,'data/settings.json')
 const settings=f=>{try{return JSON.parse(fs.readFileSync(f,'utf8'))}catch{return {}}}
 const same=async(check,label)=>until(()=>{const a=settings(src),b=settings(dst);return a.lyricsAppearance&&b.lyricsAppearance&&check(a)&&check(b)},label,9000)
 const restore=async w=>{
   const win=JSON.parse(call('--list',w.pid)).find(x=>x.hwnd===w.hwnd)
   if(!win)throw Error('fixture window closed')
   if(!win.visible||win.width<500||win.height<400){call('--window-state',w.hwnd,w.pid,'restore');await sleep(300)}
 }
 const snap=async tag=>{if(process.env.TWILIGHT_GPUI_LYRIC_EDITOR_INPUT_ONLY==='1')return
   await restore(sw);await restore(nw);await sleep(260);captureOne(sw,'electron-'+tag);captureOne(nw,'gpui-'+tag)
 }
 const button=async(label,selector='button')=>{const q=JSON.stringify(panel+' '+selector),l=JSON.stringify(label);await ref("(()=>{const e=[...document.querySelectorAll("+q+")].find(e=>e.textContent.trim()==="+l+"||e.querySelector('strong')?.textContent==="+l+");if(!e)throw Error("+l+");e.scrollIntoView({block:'nearest'});e.click()})()")}
 const nativeScroll=(r,delta)=>call('--scroll',nw.hwnd,nw.pid,Math.round((r[0]+r[2]*.5)*z),Math.round((r[1]+r[3]*.5)*z),Math.round(delta))
 async function expose(id,reset=false){
   const r=await until(()=>el('lyric-editor-scroll'),'native editor scroll frame',6000)
   if(reset){nativeScroll(r,12000);await sleep(220)}
   for(let i=0;i<29;i++){const b=el(id),cy=b&&b[1]+b[3]/2;if(b&&cy>r[1]+6&&cy<r[1]+r[3]-6)return b
     const delta=b?Math.max(-1080,Math.min(1080,(r[1]+r[3]/2-cy)*2.5)):-480
     nativeScroll(r,delta);await sleep(115)
   }
   throw Error('native control unreachable: '+id+' viewport='+r+' last='+el(id))
 }
 const tap=async(id,reset=false)=>{await expose(id,reset);await hit(id)}
 const sourceMenu=await ref("document.querySelector('.player-appearance-menu').innerText")
 await ref("[...document.querySelectorAll('.player-appearance-menu button')].find(b=>b.textContent.includes('个性化歌词')).click()");await hit('pm-edit-lyrics')
 await restore(sw);await until(()=>ref("(()=>{const r=document.querySelector('.lyrics-customizer')?.getBoundingClientRect();return !!r&&Math.abs(r.x)<0.1})()"),'source drawer reached its resting position')
 const facts=await ref("(()=>{const e=document.querySelector('.lyrics-customizer'),r=e.getBoundingClientRect(),box=e=>[e.x,e.y,e.width,e.height];return {rect:box(r),tabs:[...e.querySelectorAll('[role=tab] strong')].map(n=>n.textContent),sections:[...e.querySelectorAll('h3')].map(n=>n.textContent),status:e.querySelector('.customizer-status').innerText,parts:Object.fromEntries(['.customizer-header','.customizer-status','.style-tabs','.live-preview','.customizer-scroll'].map(k=>[k,box(e.querySelector(k).getBoundingClientRect())]))}})()")
 const bounds=await until(()=>el('lyric-customizer-panel'),'native editor');assert(Math.abs(bounds[0])<2 && Math.abs(bounds[2]-facts.rect[2])<2,'left 460px drawer')
 record('editor-reference',{...facts,native:bounds,nativeScroll:el('lyric-editor-scroll')});await snap('lyric-editor')
 await button('当前歌词','[role=tab]');await hit('lyric-target-active')
 await ref("(()=>{const i=document.querySelector('.range-field--font-size input');i.value='20';i.dispatchEvent(new Event('input',{bubbles:true}))})()")
 const b=await expose('lyric-slider-size');call('--client-click',nw.hwnd,nw.pid,Math.round((b[0]+b[2]*8/36)*z),Math.round((b[1]+b[3]/2)*z))
 await same(s=>s.lyricsAppearance.styles.active.fontSize===20,'both saved the 20 px active layer')
 record('saved-lyric-style',{sourceMenu,source:settings(src).lyricsAppearance.styles.active,native:settings(dst).lyricsAppearance.styles.active})
 if(process.env.TWILIGHT_GPUI_VERIFY_LYRIC_EDITOR==='1'){
   await button('大字无障碍','.preset-chip');await tap('lyric-preset-large-type',true)
   await same(s=>s.lyricsPresets?.activeId==='large-type'&&s.lyricsAppearance.styles.active.fontSize===32&&s.lyricsAppearance.styles.normal.fontSize===28,'large type preset')
   await button('翻译歌词','[role=tab]');await hit('lyric-target-translation')
   await button('斜体');await tap('lyric-italic')
   await same(s=>s.lyricsAppearance.styles.translation.fontStyle==='italic'&&s.lyricsAppearance.styles.active.fontStyle==='normal','independent translation style')
   await button('恢复本项默认');await tap('lyric-reset-layer',true)
   await same(s=>s.lyricsAppearance.styles.translation.fontSize===14&&s.lyricsAppearance.styles.translation.fontStyle==='normal'&&s.lyricsAppearance.styles.active.fontSize===32,'only translation reset')
   const name='Night reading'
   await ref("(()=>{const i=document.querySelector('.preset-save input');i.value='Night reading';i.dispatchEvent(new Event('input',{bubbles:true}))})()")
   await tap('lyric-name-field',true);call('--text',nw.hwnd,nw.pid,name)
   await button('存为方案');await tap('lyric-save-preset')
   const isNamed=s=>s.lyricsPresets?.custom?.some(p=>p.name===name&&s.lyricsPresets.activeId===p.id)
   await same(isNamed,'custom named profile saved')
   const id=settings(dst).lyricsPresets.activeId
   await ref("document.querySelector('.customizer-scroll').scrollTop=0");nativeScroll(el('lyric-editor-scroll'),12000);await sleep(200);await snap('lyric-editor-named')
   await button('默认','.preset-chip');await tap('lyric-preset-default',true)
   await same(s=>s.lyricsPresets.activeId==='default'&&s.lyricsAppearance.styles.active.fontSize===18,'default profile')
   await ref("[...document.querySelectorAll('.preset-chip')].find(e=>e.textContent.includes('Night reading')).click()");await tap('lyric-preset-'+id)
   await same(s=>isNamed(s)&&s.lyricsAppearance.styles.active.fontSize===32,'custom profile reapplied')
   await ref("[...document.querySelectorAll('.preset-chip')].find(e=>e.textContent.includes('Night reading')).querySelector('[aria-label]').click()")
   await tap('lyric-remove-'+id,true)
   await same(s=>!s.lyricsPresets.custom.some(p=>p.name===name)&&s.lyricsPresets.activeId==='default'&&s.lyricsAppearance.styles.active.fontSize===32,'deleting active label keeps appearance')
   await button('罗马音','[role=tab]');await hit('lyric-target-romanization')
   await button('3行');await tap('lyric-focus-Three')
   await same(s=>s.lyricsAppearance.focusLineCount===3,'numeric focus setting persisted')
   await button('显示罗马音');await tap('lyric-romanization')
   await until(async()=>ui()?.playingStage?.firstLines?.some(l=>l.romanization)&&await ref("!!document.querySelector('.playing-music .lyric-romanization')"),'romanization appears on actual timed track',9000)
   await button('当前歌词','[role=tab]');await hit('lyric-target-active')
   let nFont=await expose('lyric-font-menu',true);const view=el('lyric-editor-scroll')
   for(let j=0;j<4;j++){const diff=(view[1]+45)-(nFont[1]+nFont[3]/2);if(Math.abs(diff)<12)break;nativeScroll(view,diff*2.5);await sleep(180);nFont=el('lyric-font-menu')||nFont;}
   await ref("(()=>{const sc=document.querySelector('.customizer-scroll'),b=document.querySelector('.font-trigger').getBoundingClientRect();sc.scrollTop+=b.y+b.height/2-sc.getBoundingClientRect().y-"+(nFont[1]+nFont[3]/2-view[1])+"})()")
   await sclick('.font-trigger');await hit('lyric-font-menu')
   await until(()=>el('lyric-font-builtin-1'),'installed and bundled font picker');await snap('lyric-editor-fonts')
   await button('系统默认','.font-option');await hit('lyric-font-builtin-1')
   await same(s=>s.lyricsAppearance.styles.active.fontFamily==='system','selected actual font')
   await button('自定义');await tap('lyric-ink-custom',true)
   await ref("(()=>{const i=document.querySelector('.lyrics-customizer .color-field input');i.value='#76b59a';i.dispatchEvent(new Event('input',{bubbles:true}))})()")
   await tap('lyric-text-color');const dialog=await until(()=>JSON.parse(call('--list',nw.pid)).find(d=>d.visible&&d.hwnd!==nw.hwnd&&d.width>240&&d.height>175&&d.title),'native RGB dialog',7000)
   call('--color-choice',dialog.hwnd,dialog.pid,'76b59a')
   await same(s=>s.lyricsAppearance.styles.active.color.toLowerCase()==='#76b59a','color picker committed')
   await button('渐变');await tap('lyric-bg-Gradient')
   await button('描边');await tap('lyric-effect-Outline')
   await same(s=>s.lyricsAppearance.styles.active.backgroundStyle==='gradient'&&s.lyricsAppearance.styles.active.highlightEffect==='outline','surface and stroke selections')
   record('editor-behavior',{source:settings(src).lyricsAppearance,native:settings(dst).lyricsAppearance,sourceProfiles:settings(src).lyricsPresets,nativeProfiles:settings(dst).lyricsPresets})
   const inkControl=el('lyric-effect-Outline'),scroll=el('lyric-editor-scroll');
   if(inkControl&&scroll)await ref("(()=>{const view=document.querySelector('.customizer-scroll'),b=[...view.querySelectorAll('button')].find(e=>e.textContent.trim()==='描边');view.scrollTop+=b.getBoundingClientRect().y-view.getBoundingClientRect().y-"+(inkControl[1]-scroll[1])+"})()")
   await sleep(160);await snap('lyric-editor-behavior')
   await hit('lyric-close');await sclick('[aria-label=关闭歌词个性化]')
   await until(()=>!el('lyric-customizer-panel'),'closed editor above playing page')
   await sleep(350)
   const visible=await ref("(()=>{const row=document.querySelector('.playing-music .lyric-row.active'),l=row?.querySelector('.lyric-text');let css=e=>Object.fromEntries(['color','fontSize','fontWeight','lineHeight','textShadow','webkitTextStroke','backgroundColor','backgroundImage','borderColor','opacity','--lyric-style-color','--lyric-style-active-color','--lyric-style-font-size','--lyric-style-background'].map(k=>[k,k.startsWith('--')?getComputedStyle(e).getPropertyValue(k):getComputedStyle(e)[k]]));return row&&l?{row:css(row),words:css(l),class:row.className,text:l.textContent}:null})()")
   record('live-style-oracle',{source:visible,native:ui().playingStage});await snap('lyric-editor-live-words')
   await ref("document.querySelector('.playing-music').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,clientX:240,clientY:145}))")
   await ref("[...document.querySelectorAll('.player-appearance-menu button')].find(b=>b.textContent.includes('个性化歌词')).click()")
   call('--client-right-click',nw.hwnd,nw.pid,Math.round(240*z),Math.round(145*z))
   await hit('pm-edit-lyrics');await until(()=>el('lyric-customizer-panel'),'reopened saved editor')
   // Reset only the appearance: the separate lyric-management flag remains set.
   await button('恢复全部默认');await hit('lyric-reset-all')
   await same(s=>s.lyricsAppearance.styles.active.fontSize===18&&s.lyricsAppearance.styles.active.highlightEffect==='none'&&s.lyricsAppearance.focusLineCount==='all','reset all layers and geometry')
   await until(async()=>ui()?.playingStage?.firstLines?.some(l=>l.romanization)&&await ref("!!document.querySelector('.playing-music .lyric-romanization')"),'reset did not clear managed romanization')
 }
 await hit('lyric-close');await sclick('[aria-label=关闭歌词个性化]')
 await until(()=>!el('lyric-customizer-panel'),'closed native editor')
}
