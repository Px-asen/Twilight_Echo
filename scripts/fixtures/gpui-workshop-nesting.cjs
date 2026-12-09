'use strict'
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const original=require('./titlebar-source.cjs')
exports.create=original.create
exports.prepareProject=p=>{p=original.prepareProject(p);p.name='嵌套的通知按钮';return p}
exports.importAsset=original.importAsset
const nestedCss=`.title-bar, #workshop-specificity-anchor {
  --author-idle: #245b70;
  --author-hot: #d29140;
  & .notification-btn {
    background-color: var(--author-idle) !important;
    color: #f5faf2 !important;
    opacity: .78 !important;
    border: 2px solid #19404f !important;
    transition: background-color 520ms linear, opacity 520ms linear !important;
    &::before, &::after { opacity: 0 !important; }
    &:hover { background-color: var(--author-hot) !important; opacity: 1 !important; }
    &[aria-expanded="true"] { border-color: #7846ba !important; }
    @media (max-width: 900px) { --author-idle: #62517a; }
  }
}
.title-bar .notification-btn { background-color: #ff007f !important; }`
const featureCss=`@layer capabilities, fallback;
@layer fallback { .title-bar .notification-btn { background-color: #ff007f !important; } }
@layer capabilities {
  @supports (backdrop-filter:blur(1px)) and selector(button:hover) {
    ${nestedCss.replace('--author-idle: #62517a','--author-idle: var(--narrow-material-fallback, #ff007f)')}
  }
  @supports not (backdrop-filter:blur(1px)) { .title-bar { --author-idle: #ff007f; } }
  @supports (te-unknown-widget:one) or (color:#123456) { @supports not (te-unknown-widget:one) { .title-bar { --narrow-material-fallback: #62517a; } } }
  @supports selector(::-webkit-scrollbar) { .title-bar .notification-btn { border-radius: 13px !important; } }
  @supports not selector(::-webkit-scrollbar) { .title-bar .notification-btn { border-radius: 3px !important; } }
}`
// A built-in Workshop author project: preview the linear-light blend, then resize
// to compare a long hue arc. The pink fallback makes an unpainted branch obvious.
const gradientSpaceCss = `
:is(#author-shell,.title-bar-background).title-bar-background {
  backdrop-filter:none !important;
  background:#ba106a !important;
}
@supports (background-image:linear-gradient(90deg in srgb-linear,red,blue)) {
  :is(#author-shell,.title-bar-background).title-bar-background {
    color:#742faa !important;
    background:linear-gradient(90deg in srgb-linear,currentColor,#e69528 47%,rgb(40 158 185 / .5)) #263452 !important;
    background-size:192px 40px !important;
  }
}
@supports (background-image:conic-gradient(in oklch increasing hue,red,blue)) {
  .title-bar .notification-btn:hover {
    background-image:conic-gradient(from .125turn in oklch increasing hue,#efba55,#546bf0,#efba55) !important;
  }
}
@media (max-width:900px) {
  @supports (background-image:radial-gradient(in hsl longer hue,red,blue)) {
    :is(#author-shell,.title-bar-background).title-bar-background {
      background: radial-gradient(ellipse 96px 56px at 35% center in hsl longer hue,#e7a442,#43ad9b) !important;
      background-size:192px 40px !important;
    }
  }
}`
exports.run=async({win,js,wait,sleep,file})=>{
  const feature=!!process.env.TWILIGHT_GPUI_WORKSHOP_FEATURE_QUERIES;const durationMs=Number(process.env.TWILIGHT_GPUI_NESTING_CAPTURE_MS??520);assert(Number.isInteger(durationMs)&&durationMs>=520&&durationMs<=3000);const conic=!!process.env.TWILIGHT_GPUI_WORKSHOP_CONIC;const gradientSpace=!!process.env.TWILIGHT_GPUI_WORKSHOP_GRADIENT_SPACE;const css=(feature?featureCss:nestedCss).replaceAll('520ms',durationMs+'ms')+(conic?require('./conic-author.cjs').styles(process.env.TWILIGHT_WORKSHOP_REFERENCE_SOURCE):'')+(gradientSpace?gradientSpaceCss:'');
  win.setContentSize(1180,727);win.webContents.setFrameRate(60);await sleep(400)
  const click=async sel=>{await js('document.querySelector('+JSON.stringify(sel)+').click()');await sleep(275)}
  const button=async(label,scope='document')=>{await js(`(()=>{const n=[...${scope}.querySelectorAll('button,summary')].find(n=>n.getClientRects().length&&getComputedStyle(n).visibility!=='hidden'&&n.textContent.trim()===${JSON.stringify(label)});if(!n||n.disabled)throw Error('unavailable '+${JSON.stringify(label)});n.click()})()`);await sleep(280)}
  const write=async(sel,v,event)=>{await js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});e.value=${JSON.stringify(v)};e.dispatchEvent(new Event(${JSON.stringify(event)},{bubbles:true}))})()`);await sleep(320)}
  const close=async()=>{if(await js('!!document.querySelector(".workshop-workspace:popover-open")'))await click('[data-workshop-context-close]')}
  const target='.title-bar .notification-btn'
  const state=()=>js(`(()=>{const e=document.querySelector(${JSON.stringify(target)}),s=getComputedStyle(e),r=e.getBoundingClientRect();return {bg:s.backgroundColor,images:[getComputedStyle(document.querySelector('.title-bar-background')).backgroundImage,s.backgroundImage],opacity:+s.opacity,border:s.borderTopColor,radius:s.borderTopLeftRadius,color:s.color,hover:e.matches(':hover'),expanded:e.getAttribute('aria-expanded'),box:[r.x,r.y,r.width,r.height],width:innerWidth,delay:s.transitionDelay,duration:s.transitionDuration,trial:!!document.getElementById('workshop-trial')}})()`)
  const rows={}
  const snap=async(name,pose)=>{const v=pose??await state();rows[name]=v;fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG());return v}
  const hover=async on=>{const {box:b}=await state();win.webContents.sendInputEvent({type:'mouseMove',x:on?Math.round(b[0]+b[2]/2):15,y:on?Math.round(b[1]+b[3]/2):74})}
  const initial=await snap('baseline')
  try {
    await click('.appearance-btn');await wait('document.querySelector(".appearance-page")');await click('[aria-label="主题选项"]');await button('高级工具');await button('项目与发布');await close()
    await click('[data-creator-part="inner-panel"]');await wait('document.querySelector(".workshop-context-bar")');await button('更多','document.querySelector(".workshop-context-bar")')
    await write('[aria-label="调整分组"]','高级 CSS','change');
    await write('[aria-label="高级 CSS"]','@import "not-in-project.css";','input');await sleep(220)
    const disabled=await js('(()=>{const b=[...document.querySelectorAll(".appearance-creation-actions button")].find(e=>e.textContent.trim()==="整窗试用");return b?.disabled===true})()');assert(disabled,'unsafe standalone draft allowed trial');rows.invalid={disabled};await write('[aria-label="高级 CSS"]',css,'input');await close()
    const find=()=>{const pf=fs.readdirSync(file('.')).find(n=>n.startsWith('profile-'));if(!pf)return;const d=file(pf+'/appearance-workshop');if(!fs.existsSync(d))return;for(const n of fs.readdirSync(d).filter(n=>/^[a-f0-9-]{36}\.json$/.test(n))){const p=JSON.parse(fs.readFileSync(path.join(d,n)));if(p.css===css)return p}}
    for(let i=0;i<45&&!find();i++)await sleep(100);const project=find();assert(project,'advanced editor did not persist author CSS')
    fs.writeFileSync(file('project.json'),JSON.stringify(project,null,2))
    await button('整窗试用','document.querySelector(".appearance-creation-actions")');await wait('document.getElementById("workshop-trial")');await hover(false);await sleep(durationMs+130)
    assert.equal((await snap('trial-wide')).bg,'rgb(36, 91, 112)');if(gradientSpace)assert.match(rows['trial-wide'].images[0],/linear-gradient\(.*in srgb-linear/);if(conic)assert.match(rows['trial-wide'].images[0],/^conic-gradient\(from 18deg at 72% 18%/)
    if(feature){
      assert.equal(rows['trial-wide'].radius,'13px','Chromium should match its real scrollbar pseudo');
      win.setContentSize(820,727);await sleep(700);assert.equal((await snap('narrow')).bg,'rgb(98, 81, 122)','not(unknown) fallback was absent');
      await button('退出主题试用 · Esc');await wait('!document.getElementById("workshop-trial")');await sleep(550);
      assert.equal((await snap('restored')).bg,initial.bg);fs.writeFileSync(file('receipt.json'),JSON.stringify({feature:true,css,project,rows},null,2));return
    }
    if(process.env.TWILIGHT_GPUI_NESTING_MATCH){
      const native=JSON.parse(fs.readFileSync(process.env.TWILIGHT_GPUI_NESTING_MATCH,'utf8')),phase=(native.motion.opacity-0.78)/0.22
      assert(phase>0&&phase<1);await hover(true);
      await js(`new Promise((resolve,reject)=>{let tries=0;const step=()=>{const a=document.querySelector(".title-bar .notification-btn").getAnimations().filter(t=>['background-color','opacity'].includes(t.transitionProperty));if(a.length!==2){if(++tries>40)return reject(Error("missing both live CSS transitions"));return requestAnimationFrame(step)}for(const t of a){t.pause();t.currentTime=Number(t.effect.getTiming().duration)*${phase}}requestAnimationFrame(()=>requestAnimationFrame(()=>resolve(true)))};requestAnimationFrame(step)})`)
      const mid=await snap('matched-phase');assert(Math.abs(mid.opacity-native.motion.opacity)<.001)
      fs.writeFileSync(file('phase.json'),JSON.stringify({phase,source:mid,sourceWide:rows['trial-wide'],native:{motion:native.motion,box:native.box,width:native.width}},null,2));return
    }
    await hover(true);let mid
    for(let i=0;i<32;i++){const v=await state();if(v.opacity>.81&&v.opacity<.97){mid=await snap('hover-mid',v);break;}await sleep(13)}
    assert(mid,'no actual hover midframe');await sleep(durationMs+60);const hot=await snap('hover-end');assert.equal(hot.bg,'rgb(210, 145, 64)');if(gradientSpace)assert.match(hot.images[1],/in oklch increasing hue/)
    const b=hot.box;for(const type of ['mouseDown','mouseUp'])win.webContents.sendInputEvent({type,x:Math.round(b[0]+b[2]/2),y:Math.round(b[1]+b[3]/2),button:'left',clickCount:1});await sleep(360);const opened=await snap('expanded');assert.equal(opened.expanded,'true');assert.equal(opened.border,'rgb(120, 70, 186)')
    await click(target);await hover(false);win.setContentSize(820,727);await sleep(durationMs+180);assert.equal((await snap('narrow')).bg,'rgb(98, 81, 122)');if(gradientSpace)assert.match(rows.narrow.images[0],/in hsl longer hue/);if(conic)assert.match(rows.narrow.images[0],/^repeating-conic-gradient\(from 45deg at 42%/)
    await button('退出主题试用 · Esc');await wait('!document.getElementById("workshop-trial")');await sleep(durationMs+100);const back=await snap('restored');assert.equal(back.bg,initial.bg)
    fs.writeFileSync(file('receipt.json'),JSON.stringify({conic,gradientSpace,css,project,rows},null,2))
  }catch(e){await snap('failure');fs.writeFileSync(file('failure.json'),JSON.stringify({rows,current:await state(),text:await js('document.body.innerText.slice(-2500)')},null,2));throw e}
}
