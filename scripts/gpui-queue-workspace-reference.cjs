'use strict'
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),{createRequire}=require('node:module'),{pathToFileURL}=require('node:url')
const [source,destination,theme='pureWhite']=process.argv.slice(2),root=path.resolve(source),out=path.resolve(destination)
assert(['dark','pureWhite'].includes(theme))
const sample=require('./fixtures/queue-workspace-sample.cjs').document
async function main(){
 assert(!fs.existsSync(out),'use fresh capture directory');fs.mkdirSync(out,{recursive:true});const req=createRequire(path.join(root,'package.json'))
 const {build}=await import(pathToFileURL(req.resolve('vite')).href),vue=(await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')).href)).default
 const entry=path.join(out,'entry.mjs');fs.writeFileSync(entry,require('node:fs').readFileSync(path.join(__dirname,'fixtures/queue-workspace-source.mjs'),'utf8'))
 await build({configFile:false,root,logLevel:'error',plugins:[vue()],resolve:{alias:{'@renderer':path.join(root,'src/renderer/src'),'@core':path.join(root,'src/core'),vue:req.resolve('vue/dist/vue.esm-bundler.js')}},define:{'process.env.NODE_ENV':'"production"'},build:{outDir:path.join(out,'bundle'),emptyOutDir:false,minify:false,lib:{entry,name:'QueueReference',formats:['iife'],fileName:'runtime'}}})
 const assets=fs.readdirSync(path.join(out,'bundle')),built=path.join(root,'out/renderer'),css=fs.readdirSync(path.join(built,'assets')).find(s=>/^index-.*\.css$/.test(s));assert(css)
 const html=path.join(out,'index.html');fs.writeFileSync(html,'<!doctype html><html lang="zh-CN" data-theme="'+theme+'"><head><meta charset="utf-8"><link rel="stylesheet" href="'+pathToFileURL(path.join(built,'font/misans/misans.css'))+'"><link rel="stylesheet" href="'+pathToFileURL(path.join(built,'assets',css))+'"><link rel="stylesheet" href="bundle/'+assets.find(s=>s.endsWith('.css'))+'"></head><body><button id="opener">队列与会话</button><div id="app"></div><pre id="error"></pre><script>window.queueFixture='+JSON.stringify(sample)+'</script><script src="bundle/'+assets.find(s=>s.endsWith('.js'))+'"></script></body></html>')
 await require('./fixtures/gpui-sandboxed-component-browser.cjs').run({html,out,width:1100,height:800,browser:process.env.CHROME_PATH||'C:/Program Files/Google/Chrome/Application/chrome.exe'},async({ask,evalPage:js,wait,sleep,win})=>{
  const pos=expr=>js('(()=>{const e='+expr+';if(!e)throw Error("missing target");const r=e.getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2}})()')
  const q=s=>'document.querySelector('+JSON.stringify(s)+')',btn=t=>'Array.from(document.querySelectorAll("button")).find(b=>b.innerText.trim()==='+JSON.stringify(t)+')'
  async function click(expr){const pt=await pos(expr);for(const kind of ['mouseMoved','mousePressed','mouseReleased'])await ask('Input.dispatchMouseEvent',{type:kind,...pt,button:kind==='mouseMoved'?'none':'left',clickCount:kind==='mouseMoved'?0:1});await sleep(220)}
  async function wheel(sel,dy){await ask('Input.dispatchMouseEvent',{type:'mouseWheel',...await pos(q(sel)),deltaX:0,deltaY:dy});await sleep(280)}
  async function key(key,code,vk){for(const type of ['rawKeyDown','keyUp'])await ask('Input.dispatchKeyEvent',{type,key,code,windowsVirtualKeyCode:vk});await sleep(330)}
  async function shot(tag){const value=await js('(()=>{const out={};for(const sel of ["dialog","header","nav",".workspace-body",".session-list",".history-list",".session-actions",".delete-confirm","input"]){const el=document.querySelector(sel);if(el){const r=el.getBoundingClientRect();out[sel]=[r.x,r.y,r.width,r.height]}}const rows=Array.from(document.querySelectorAll("[data-playback-history-row]"));return {bounds:out,focus:document.activeElement.className||document.activeElement.id,rows:rows.map(r=>r.innerText),scroll:document.querySelector(".history-list")?.scrollTop??document.querySelector(".session-list")?.scrollTop,state:queueState(),text:document.querySelector("dialog")?.innerText}})()')
   fs.writeFileSync(path.join(out,tag+'.json'),JSON.stringify(value,null,2));fs.writeFileSync(path.join(out,tag+'.png'),(await win.webContents.capturePage()).toPNG());return value}
  await wait('window.queueState');await click(q('#opener'));await wait('queueState().sessions===18 && document.activeElement===document.querySelector("input")')
  await shot('01-sessions');await wheel('.session-list',2500);await click(q('.session-row:last-child'));await wait('document.querySelector(".session-actions").innerText.includes("18")');await shot('02-selected')
  await click(btn('删除会话'));await shot('03-confirm');await click(btn('取消'));await click(q('input'))
  await ask('Input.dispatchKeyEvent',{type:'rawKeyDown',key:'a',code:'KeyA',windowsVirtualKeyCode:65,modifiers:2})
  await ask('Input.dispatchKeyEvent',{type:'keyUp',key:'a',code:'KeyA',windowsVirtualKeyCode:65,modifiers:2})
  await ask('Input.insertText',{text:'夜航录音'});await click(btn('应用新名称'))
  await wait('JSON.parse(localStorage.getItem("qws-fixture-v1")).data.sessions.some(s=>s.id==="set-17"&&s.name==="夜航录音")')
  await shot('03b-renamed');await click(btn('实际播放顺序'))
  const top=await shot('04-history');assert(top.rows[0].includes('199'));await click(q('.history-list'));await key('PageDown','PageDown',34);const mid=await shot('05-page-down');assert(mid.scroll>0)
  await key('End','End',35);const tail=await shot('06-tail');assert.equal(tail.scroll,200*54-324)
  await key('Home','Home',36);await wheel('.history-list',840);await shot('07-wheel');await key('Escape','Escape',27);assert.equal(await js('queueState().open'),false);assert.equal(await js('document.activeElement.id'),'opener')
  fs.writeFileSync(path.join(out,'result.json'),JSON.stringify({history:top.state.history,sessions:top.state.sessions,rowsRendered:[top.rows.length,mid.rows.length,tail.rows.length],head:top.rows[0],tail:tail.rows.at(-1)??null,oldestVisibleAtEnd:!!tail.rows.at(-1)?.includes('000'),escapeFocus:'opener'},null,2))
 })
}
main().catch(e=>{console.error(e);process.exitCode=1})
