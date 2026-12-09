'use strict'
// Read-only original HTML / CSS oracle. Chrome runs with its normal sandbox;
// scoped live RPCs go to the original Electron worker in a disposable profile.
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),{spawn}=require('node:child_process')
const [source,archive,output]=process.argv.slice(2).map(v=>path.resolve(v)),out=output
const height=Number(process.env.TWILIGHT_ECHO_REFERENCE_HEIGHT || 620)
assert(Number.isInteger(height) && height>=400 && height<=1600,'reference panel height out of bounds')
const delay=n=>new Promise(r=>setTimeout(r,n))
const wait=async(fn,why,ms=12000)=>{let last;for(let n=0;n<ms/80;n++){try{const v=await fn();if(v)return v}catch(e){last=e}await delay(80)}throw Error(why+(last?': '+last:''))}
const chrome=process.env.CHROME_PATH||'C:/Program Files/Google/Chrome/Application/chrome.exe'
const req=require('node:module').createRequire(path.join(source,'package.json'))
const electron=req('electron'),workerFile=path.join(__dirname,'fixtures/gpui-echo-reference-worker.cjs')
async function run(){
 assert(!fs.existsSync(out),'use a fresh reference directory');fs.mkdirSync(out,{recursive:true})
 const log=fs.openSync(path.join(out,'reference.log'),'w')
 const worker=spawn(electron,[workerFile,source,archive,out],{stdio:['ignore',log,log],windowsHide:true})
 let browser,socket,ready
 try {
  ready=await wait(()=>JSON.parse(fs.readFileSync(path.join(out,'ready.json'))),'waiting for reviewed original worker',24000)
  const profile=path.join(out,'browser-profile')
  browser=spawn(chrome,['--headless=new','--disable-background-networking','--no-default-browser-check','--no-first-run','--window-size=800,720','--remote-debugging-port=0','--user-data-dir='+profile,'about:blank'],{stdio:['ignore',log,log],windowsHide:true})
  const port=await wait(()=>Number(fs.readFileSync(path.join(profile,'DevToolsActivePort'),'utf8').split(/\r?\n/)[0]),'missing Chrome endpoint',20000)
  const tabs=await(await fetch('http://127.0.0.1:'+port+'/json/list')).json()
  const WS=require('ws');socket=new WS(tabs.find(p=>p.type==='page').webSocketDebuggerUrl)
  await new Promise((r,j)=>{socket.once('open',r);socket.once('error',j)})
  let seq=0;const jobs=new Map(),contexts=new Map()
  socket.on('message',b=>{const m=JSON.parse(b);if(m.id){const j=jobs.get(m.id);if(j){jobs.delete(m.id);if(m.error)j.reject(Error(m.error.message));else j.resolve(m.result)}return}
   if(m.method==='Runtime.executionContextCreated'){const c=m.params.context;if(c.auxData?.isDefault)contexts.set(c.id,c.origin)}
   if(m.method==='Runtime.executionContextDestroyed')contexts.delete(m.params.executionContextId)
   if(m.method==='Runtime.executionContextsCleared')contexts.clear()
  })
  const ctl=(method,params={})=>new Promise((resolve,reject)=>{const id=++seq;jobs.set(id,{resolve,reject});socket.send(JSON.stringify({id,method,params}))})
  await ctl('Page.enable');await ctl('Runtime.enable')
  await ctl('Emulation.setDeviceMetricsOverride',{width:420,height,deviceScaleFactor:1,mobile:false})
  let context
  const js=async expression=>{const r=await ctl('Runtime.evaluate',{expression,contextId:context,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(r.exceptionDetails.exception?.description||r.exceptionDetails.text);return r.result.value}
  const pick=el=>'document.querySelector('+JSON.stringify(el)+')'
  const button=text=>"Array.from(document.querySelectorAll('button')).find(e=>!e.closest('[hidden]') &&e.innerText.trim().includes("+JSON.stringify(text)+'))'
  async function click(expr){
   const pos=await js(`(()=>{const e=${expr};if(!e)throw Error("control not found");const b=e.getBoundingClientRect();return {x:b.x+b.width/2,y:b.y+b.height/2}})()`)
   for(const type of ['mouseMoved','mousePressed','mouseReleased'])await ctl('Input.dispatchMouseEvent',{type,...pos,button:type==='mouseMoved'?'none':'left',clickCount:type==='mouseMoved'?0:1})
   await delay(100)
  }
  const reports={}
  async function capture(tag){
   await delay(260);const shot=await ctl('Page.captureScreenshot',{format:'png',fromSurface:true})
   fs.writeFileSync(path.join(out,tag+'.png'),Buffer.from(shot.data,'base64'))
   reports[tag]=await js(`(()=>{const sels=['.topbar','.header-main','.conversation-title','.header-controls','.welcome','.welcome-emblem','.welcome h1','.welcome-hint','.chat-scroll','.quick-tasks','.task-card','.welcome button','.local-note','.composer','textarea','.sheet-heading','.sheet-body','.history-row','.report-card'];const nodes={};for(const k of sels){const el=document.querySelector(k);if(!el)continue;const r=el.getBoundingClientRect(),s=getComputedStyle(el);nodes[k]={rect:[r.x,r.y,r.width,r.height],font:s.font,color:s.color,background:s.backgroundColor,text:el.innerText?.slice(0,170)}}return {scroll:document.querySelector('.chat-scroll')?.scrollTop,viewport:[innerWidth,innerHeight],body:document.body.innerText,font:getComputedStyle(document.body).font,background:getComputedStyle(document.documentElement).backgroundColor,colorscheme:getComputedStyle(document.documentElement).colorScheme,accent:getComputedStyle(document.documentElement).getPropertyValue("--accent").trim(),accentSolid:getComputedStyle(document.documentElement).getPropertyValue("--accent-solid").trim(),nodes}})()`)
   fs.writeFileSync(path.join(out,'screens.json'),JSON.stringify(reports,null,2))
  }
  for(const theme of ['light','dark']){
   contexts.clear();context=undefined
   await ctl('Page.navigate',{url:ready.url+'?theme='+theme})
   context=await wait(()=>[...contexts].find(a=>a[1]===ready.ui)?.[0],'missing isolated source iframe')
   await wait(()=>js("document.querySelector('.welcome h1')?.textContent === '从你的音乐库开始' && document.documentElement.dataset.theme==="+JSON.stringify(theme)),'welcome/theme '+theme)
   await capture(theme+'-welcome-auto')
   const scrollTop=async()=>{await ctl('Input.dispatchMouseEvent',{type:'mouseWheel',x:200,y:330,deltaX:0,deltaY:-610}); await wait(()=>js("document.querySelector('.chat-scroll').scrollTop<1"),'scroll to beginning')}
   await scrollTop(); await capture(theme+'-welcome')
   await click(pick('[aria-label="历史对话"]'))
   await wait(()=>js("document.body.innerText.includes('还没有对话')"),'empty history');await capture(theme+'-empty-history')
   await click(pick('[aria-label="关闭"]'))
   await click(pick('[aria-label="新对话"]'))
   await wait(()=>js("document.querySelector('.conversation-title')?.innerText==='新对话'"),'new session')
   await click(pick('[aria-label="历史对话"]'))
   await wait(()=>js("document.querySelector('.history-row .history-open strong')?.innerText==='新对话'"),'created history');await capture(theme+'-history')
   await click(pick('.history-row .history-open')); await wait(()=>js("!document.querySelector('.modal-overlay')"),'history closed')
   await click(button('曲库体检'))
   await wait(()=>js("document.querySelector('[data-report=quality]') && document.body.innerText.includes('2 / 2')"),'quality report')
   await capture(theme+'-report'); await scrollTop(); await capture(theme+'-report-top')
   await click(pick('[aria-label="历史对话"]'));await wait(()=>js("document.querySelector('.history-row')"),'history after report')
   await click(pick('[aria-label="删除对话"]'))
   await wait(()=>js("document.body.innerText.includes('删除这段对话？')"),'delete confirmation')
   await capture(theme+'-delete')
   await click(button('确认删除'))
   await wait(()=>js("document.body.innerText.includes('还没有对话')"),'deletion did not persist')
  }
  const rec=JSON.parse(fs.readFileSync(path.join(out,'worker.json')));assert.equal(rec.rpc.filter(v=>v==='workflow.start').length,2)
  console.log('Original Echo panel: '+Object.keys(reports).length+' actual 420×'+height+' states; '+rec.rpc.join(', '))
 } finally {if(ready)await fetch(ready.url+'/finish').catch(()=>{});socket?.close();browser?.kill();if(!ready)worker.kill();fs.closeSync(log)}
}
run().catch(e=>{console.error(e);process.exitCode=1})
