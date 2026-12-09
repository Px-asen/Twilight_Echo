'use strict'
// Render the upstream MIT panel assets in sandboxed Chromium. The parent
// speaks the real Bridge 2 protocol; sensor values below are controlled input.
const fs=require('node:fs'),path=require('node:path'),http=require('node:http'),{spawn}=require('node:child_process')
const {CdpClient,evaluate}=require('./theme-visual-regression.cjs')
const [original,out]=process.argv.slice(2).map(p=>path.resolve(p))
const browser=[process.env.CHROME_PATH,process.env.ProgramFiles&&path.join(process.env.ProgramFiles,'Google/Chrome/Application/chrome.exe'),process.env['ProgramFiles(x86)']&&path.join(process.env['ProgramFiles(x86)'],'Microsoft/Edge/Application/msedge.exe')].find(p=>p&&fs.existsSync(p))
if(!browser)throw Error('No installed Chromium')
const sleep=ms=>new Promise(r=>setTimeout(r,ms))
const tone=process.env.POWERPULSE_REFERENCE_TONE==='dark'?'dark':'light'
const denied='尚未允许读取设备电量。请在「设置 → 插件 → PowerPulse」中开启只读访问。'
const form=(a,b)=>({config:{updatedAt:'2026-12-02T06:20:00Z',intervalSec:60},devices:[{name:'本机电池',kind:'system',level:a,charging:true},{name:'Studio Headphones',kind:'bluetooth',level:b,low:b<=20}]})
const states={denied:{devices:[],error:denied,config:{intervalSec:60}},normal:form(75,42),low:form(80,12),empty:{devices:[],config:{intervalSec:60,updatedAt:'2026-12-02T06:20:00Z'}},'read-error':{devices:[],error:'Windows 拒绝读取蓝牙电量'}}
async function main(){
  fs.mkdirSync(out,{recursive:true})
  const profile=fs.mkdtempSync(path.join(out,'profile-'))
  const host='<!doctype html><meta charset=utf-8><style>html,body{margin:0;background:{{canvas}}}iframe{display:block;width:100vw;height:100vh;border:none}</style><iframe src="/panel.html"></iframe><script>let state="denied";const states='+JSON.stringify(states)+';window.framesSeen=[];window.addEventListener("message",e=>{if(e.source!==frames[0]||e.origin!==location.origin||e.data.type!=="twilight-experience-ready")return;const p=new MessageChannel();p.port1.onmessage=e=>{framesSeen.push(e.data);setTimeout(()=>p.port1.postMessage({id:e.data.id,value:states[state]}),100)};frames[0].postMessage({type:"twilight-experience-connect"},location.origin,[p.port2])});window.switchState=n=>{state=n;frames[0].document.querySelector("#refresh").click()};</script>'
  const files={'/panel.html':['text/html','panel.html'],'/panel.css':['text/css','panel.css'],'/panel.js':['text/javascript','panel.js']}
  const server=http.createServer((req,res)=>{if(req.url==='/'){res.writeHead(200,{'Content-Type':'text/html; charset=utf-8'});res.end(host.replace('{{canvas}}',tone==='dark'?'#15161b':'#f9fafb'));return}const f=files[req.url];if(!f){res.writeHead(404);res.end();return}res.writeHead(200,{'Content-Type':f[0]+'; charset=utf-8'});res.end(fs.readFileSync(path.join(original,f[1])))})
  await new Promise(r=>server.listen(0,'127.0.0.1',r));const url='http://127.0.0.1:'+server.address().port+'/';
  const child=spawn(browser,['--headless=new','--remote-debugging-port=0','--disable-background-networking','--disable-extensions','--no-first-run','--user-data-dir='+profile,url],{windowsHide:true,stdio:'ignore'});let cdp
  try{
    let target;for(let k=0;k<100&&!target;k++){await sleep(80);try{const port=fs.readFileSync(path.join(profile,'DevToolsActivePort'),'utf8').split('\n')[0];target=(await(await fetch('http://127.0.0.1:'+port+'/json/list')).json()).find(p=>p.url===url)}catch{}}
    if(!target)throw Error('Reference did not launch');cdp=new CdpClient(target.webSocketDebuggerUrl);await cdp.connect();await cdp.send('Page.enable');
    await cdp.send('Emulation.setDeviceMetricsOverride',{width:Number(process.env.POWERPULSE_REFERENCE_WIDTH||419),height:190,deviceScaleFactor:1.5,mobile:false});
    await cdp.send('Emulation.setEmulatedMedia',{features:[{name:'prefers-color-scheme',value:tone}]})
    await evaluate(cdp,"frames[0].document.fonts.ready.then(()=>true)");await sleep(210)
    const records={}
    for(const name of Object.keys(states)){if(name==='low'){records.meterFrames=await evaluate(cdp,"(()=>new Promise(resolve=>{let frames=[],previous=framesSeen.length;switchState('low');const tick=()=>{let d=window.frames[0].document;const f=d.querySelectorAll('.bar i')[1];if(f){frames.push({t:performance.now(),width:f.getBoundingClientRect().width,style:f.style.width,active:f.getAnimations().length})} if(frames.length<22) requestAnimationFrame(tick);else resolve(frames)};requestAnimationFrame(tick)}))()")}else if(name!=='denied')await evaluate(cdp,"switchState("+JSON.stringify(name)+")");await sleep(450)
      records[name]=await evaluate(cdp,"(()=>{const d=frames[0].document; const pos=e=>{let b=e.getBoundingClientRect();return [b.x,b.y,b.width,b.height]};return{rows:Array.from(d.querySelectorAll('.row'),x=>x.innerText),error:d.querySelector('.error')?.innerText??null,summary:d.querySelector('#summary').innerText,refresh:pos(d.querySelector('#refresh')),list:pos(d.querySelector('.list')),meta:pos(d.querySelector('#meta')),requests:framesSeen.length}})()")
      if(name==='normal'&&records[name].rows.length!==2)throw Error('Native upstream script did not receive sample devices');
      const pic=await cdp.send('Page.captureScreenshot',{format:'png'});fs.writeFileSync(path.join(out,name+'.png'),Buffer.from(pic.data,'base64'));
    }
    fs.writeFileSync(path.join(out,'receipt.json'),JSON.stringify(records,null,2))
  }finally {try{if(cdp)await cdp.send('Browser.close')}catch{}if(!child.killed&&child.exitCode===null)child.kill();await new Promise(r=>server.close(r))}
}
main().catch(e=>{console.error(e);process.exitCode=1})
