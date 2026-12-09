'use strict'
// Scoped reference renderer: a private profile, a loopback-only debug endpoint,
// and exactly the fixture's local file. No normal desktop window is touched.
const fs=require('node:fs'),path=require('node:path'),{spawn}=require('node:child_process'),{pathToFileURL}=require('node:url')
const sleep=ms=>new Promise(r=>setTimeout(r,ms))
exports.run=async function({html,out,browser,width,height},exercise){
  const profile=fs.mkdtempSync(path.join(out,'browser-')), active=path.join(profile,'DevToolsActivePort');
  const child=spawn(browser,['--headless','--no-first-run','--disable-background-networking','--disable-component-update','--remote-debugging-port=0','--remote-debugging-address=127.0.0.1',`--user-data-dir=${profile}`,`--window-size=${width},${height}`,pathToFileURL(html).href],{windowsHide:true,stdio:'ignore'})
  let ws,seq=0; const pending=new Map(); let exception=''
  try {
    for(let n=0; n<100 && !fs.existsSync(active);n++)await sleep(100)
    const port=Number(fs.readFileSync(active,'utf8').split('\n')[0]), tabs=await (await fetch(`http://127.0.0.1:${port}/json/list`)).json(), tab=tabs.find(t=>t.type==='page' && t.url===pathToFileURL(html).href)
    if(!tab)throw Error('local visual reference was not opened')
    ws = new WebSocket(tab.webSocketDebuggerUrl);await new Promise((r,j)=>{ws.onopen=r;ws.onerror=j})
    ws.onmessage=({data})=>{const m=JSON.parse(data);if(m.method==='Runtime.exceptionThrown')exception=m.params.exceptionDetails?.exception?.description||m.params.exceptionDetails.text;const p=pending.get(m.id);if(!p)return;pending.delete(m.id);if(m.error)p.reject(Error(m.error.message));else p.resolve(m.result)}
    const ask=(method,params={})=>new Promise((resolve,reject)=>{const id=++seq;pending.set(id,{resolve,reject});ws.send(JSON.stringify({id,method,params}))})
    await ask('Runtime.enable');await ask('Emulation.setDeviceMetricsOverride',{width,height,deviceScaleFactor:1,mobile:false})
    const evalPage=async(expression)=>{const v=await ask('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(v.exceptionDetails)throw Error(v.exceptionDetails.exception?.description||v.exceptionDetails.text);return v.result.value}
    const wait=async(expr)=>{for(let i=0;i<160;i++){if(await evalPage(`Boolean(${expr})`))return;await sleep(50)}throw Error(`Timed out: ${expr}\n${exception}\n${await evalPage('document.body.innerText')}`)}
    const win={webContents:{async capturePage(){const {data}=await ask('Page.captureScreenshot',{format:'png'});return {toPNG:()=>Buffer.from(data,'base64')}},async sendInputEvent(e){const t={mouseMove:'mouseMoved',mouseDown:'mousePressed',mouseUp:'mouseReleased'}[e.type];await ask('Input.dispatchMouseEvent',{type:t,x:e.x,y:e.y,button:e.type==='mouseMove'?'none':'left',clickCount:e.type==='mouseMove'?0:1})}}}
    return await exercise({ask,evalPage,wait,sleep,win})
  } finally {if(ws?.readyState===1){ws.send(JSON.stringify({id:++seq,method:'Browser.close'}));ws.close()}else child.kill()}
}
