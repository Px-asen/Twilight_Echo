'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
exports.prepareProject=p=>{p.name='参数控件验收';p.editor=require('./gpui-workshop-parameters.json');return p}
exports.run=async({win,js,wait,sleep,file,settings})=>{
 const states=[],checks={},daily=JSON.stringify(settings)
 const click=async sel=>{await js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e||e.disabled)throw Error('missing enabled '+${JSON.stringify(sel)});e.click()})()`);await sleep(220)}
 const button=async(label,scope='document')=>{await js(`(()=>{const e=[...(${scope}).querySelectorAll('button,summary')].find(e=>e.getClientRects().length&&e.textContent.trim()===${JSON.stringify(label)});if(!e||e.disabled)throw Error('missing enabled '+${JSON.stringify(label)});e.click()})()`);await sleep(240)}
 const input=async(sel,value,event='input')=>{await js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e||e.disabled)throw Error('missing enabled field '+${JSON.stringify(sel)});e.value=${JSON.stringify(value)};e.dispatchEvent(new Event(${JSON.stringify(event)},{bubbles:true}))})()`);await sleep(350)}
 const search=id=>input('[aria-label="搜索参数"]',id)
 const token=id=>`[data-studio-setting="${id}"]`
 const control=id=>`[data-workshop-control="${id}"]`
 const stored=()=>{const profile=fs.readdirSync(file('.')).find(n=>n.startsWith('profile-'));if(!profile)return null;const dir=file(profile+'/appearance-workshop');if(!fs.existsSync(dir))return null;return fs.readdirSync(dir).filter(n=>/^[a-f0-9-]{36}\.json$/.test(n)).map(n=>JSON.parse(fs.readFileSync(dir+'/'+n))).sort((a,b)=>b.revision-a.revision)[0]||null}
 const saved=async fn=>{for(let i=0;i<80;i++){const p=stored();if(p&&fn(p))return p;await sleep(100)}throw Error('save predicate failed')}
 const shot=async name=>{await sleep(500);assert(!win.isVisible()&&!win.isFocused());const ui=await js(`(()=>{const p=document.querySelector('.workshop-workspace:popover-open');const rect=e=>{const r=e.getBoundingClientRect();return[r.x,r.y,r.width,r.height]};return{panel:rect(p),text:p.innerText,controls:[...p.querySelectorAll('button,input,select,output,summary')].filter(e=>e.getClientRects().length).map(e=>({tag:e.tagName,type:e.type,label:e.getAttribute('aria-label'),text:e.textContent.trim(),value:e.value,disabled:!!e.disabled,checked:e.checked,pressed:e.getAttribute('aria-pressed'),expanded:e.getAttribute('aria-expanded'),rect:rect(e)}))}})()`);const state={name,...ui,stored:stored()};states.push(state);fs.writeFileSync(file(name+'.json'),JSON.stringify(state,null,2));fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG())}
 try{
  await js('window.previewBoundary=true');await click('.appearance-btn');await wait('document.querySelector(".appearance-page")');const before=await js('window.shellDiagnostics().calls["settings.update"]||0');
  await click('[aria-label="主题选项"]');await button('高级工具');await button('项目与发布');await wait('document.querySelector(".workshop-workspace:popover-open")');await click('[data-workshop-context-close]');await click('[data-creator-part="navigation"]');await button('更多','document.querySelector(".workshop-context-bar")');
  await search('navigation.shadow');await shot('shadow-source');
  await button('柔和',`document.querySelector('${token('navigation.shadow')}')`);await saved(p=>p.tokens.pureWhite['navigation.shadow']==='0 10px 28px rgba(0, 0, 0, 0.2)');await shot('shadow-preset');
  await click(token('navigation.shadow')+' .studio-code-button');await input('[aria-label="导航阴影样式值"]','1px 2px 3px rgba(1, 2, 3, 0.4)','change');await saved(p=>p.tokens.pureWhite['navigation.shadow']==='1px 2px 3px rgba(1, 2, 3, 0.4)');await shot('shadow-raw');
  await click('[aria-label="恢复导航阴影"]');await saved(p=>p.tokens.pureWhite['navigation.shadow']===undefined);await shot('shadow-reset');checks.shadowResetToSource=true;
  await search('motion.soft');await button('匀速',`document.querySelector('${token('motion.soft')}')`);await saved(p=>p.tokens.pureWhite['motion.soft']==='linear');await shot('easing-preset');
  await search('playback.backdrop.filter');await input(token('playback.backdrop.filter')+' input[type=range]','12');await saved(p=>p.tokens.pureWhite['playback.backdrop.filter']==='blur(12px) saturate(1.22) brightness(0.52)');await shot('filter-blur');
  await search('playback.progress.fill');await input(token('playback.progress.fill')+' input[type=range][max="360"]','45');await saved(p=>p.tokens.pureWhite['playback.progress.fill']==='linear-gradient(45deg, #2563eb, #0d9488)');await shot('gradient-angle');
  await input(token('playback.progress.fill')+' input[type=color]','#123456');await saved(p=>p.tokens.pureWhite['playback.progress.fill']==='linear-gradient(45deg, #123456, #0d9488)');await shot('gradient-color');
  await search('material.surfaceOpacity');await input(token('material.surfaceOpacity')+' input[type=range]','57');await saved(p=>p.tokens.pureWhite['material.surfaceOpacity']==='57%');await shot('numeric-token');checks.tokenStringTypes=true;
  await search('sample-number');await shot('declared-number-source');await input('[aria-label="示例距离精确数值"]','23.5');await saved(p=>p.values.pureWhite['sample-number']==='23.5px');await shot('declared-number');
  await click('[aria-label="恢复示例距离"]');await saved(p=>p.values.pureWhite['sample-number']===undefined);await shot('declared-number-reset');
  await search('sample-flag');await click('[aria-label="示例开关"]');await saved(p=>p.values.pureWhite['sample-flag']==='on');await shot('declared-boolean');
  await search('sample-select');await input('[aria-label="示例样式"]','strong','change');await saved(p=>p.values.pureWhite['sample-select']==='strong');await shot('declared-select');
  await search('sample-text');await input('[aria-label="示例文字"]','保留文字');await saved(p=>p.values.pureWhite['sample-text']==='保留文字');await shot('declared-text');
  await search('sample-color');await button('颜色值',`document.querySelector('${control('sample-color')}')`);await input('[aria-label="示例颜色颜色值"]','rgba(35, 69, 103, 0.42)');await saved(p=>p.values.pureWhite['sample-color']==='rgba(35, 69, 103, 0.42)');await shot('declared-color-raw');
  await click('[aria-label="恢复示例颜色"]');await saved(p=>p.values.pureWhite['sample-color']===undefined);await shot('declared-color-reset');
  await search('sample-select');await button('浅色 → 深色');await saved(p=>p.values.dark['sample-select']==='strong');await shot('filtered-copy');
  await button('恢复当前分组');await saved(p=>p.values.pureWhite['sample-select']===undefined&&p.values.pureWhite['sample-flag']==='on');await shot('filtered-reset');checks.filteredResetIsolation=true;
  assert.equal(await js('window.shellDiagnostics().calls["settings.update"]||0'),before);assert.equal(JSON.stringify(settings),daily);
  fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,states,checks,settingsWrites:0,settingsUnchanged:true},null,2))
 }catch(error){fs.writeFileSync(file('failure.json'),JSON.stringify({error:String(error),states:states.map(s=>s.name)},null,2));fs.writeFileSync(file('failure.png'),(await win.webContents.capturePage()).toPNG());throw error}
}
