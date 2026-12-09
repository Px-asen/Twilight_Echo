'use strict'
// Isolated Electron renderer: original v5 picker / video bridge, exact signed 2.1.0 API handlers,
// synthetic local MP4. Its HTTP origin is an in-process test protocol, not a listening port.
const fs = require('node:fs')
const path = require('node:path')
const { createHash } = require('node:crypto')
const { createRequire } = require('node:module')
const { execFileSync } = require('node:child_process')
const assert = require('node:assert/strict')
const [source, pkg, movie, out] = process.argv.slice(2).map((p) => path.resolve(p))
assert(fs.statSync(movie).size < 4e6)
const raw = fs.readFileSync(path.join(pkg, 'index.mjs'))
assert.equal(
  createHash('sha256').update(raw).digest('hex'),
  'fe050d088733f42287fcf61524480fa5ebfe0355017f0f94545dcd0a39db37e7'
)
const entry = raw.toString('utf8')
const part = (a, b) => {
  const start = entry.indexOf(a),
    end = entry.indexOf(b, start)
  assert(start >= 0 && end > start)
  return entry.slice(start, end)
}
fs.mkdirSync(out, { recursive: false })
fs.copyFileSync(path.join(source, 'resources/we-background.js'), path.join(out, 'bridge.js'))
const req = createRequire(path.join(source, 'package.json'))
const id = createHash('sha1')
  .update(fs.realpathSync(path.dirname(movie)).toLowerCase())
  .digest('hex')
  .slice(0, 16)
fs.writeFileSync(
  path.join(out, 'api.cjs'),
  `
const fs=require('node:fs'),path=require('node:path'),movie=${JSON.stringify(movie)},store=path.join(__dirname,'wallpaper-state.json')
const item={id:${JSON.stringify(id)},title:'色彩练习',type:'video',preview:'',dir:path.dirname(movie),file:'clip.mp4',projectPath:path.join(path.dirname(movie),'project.json'),hasProps:false}
const SERVER_HOST='127.0.0.1',SERVER_PORT=3100
${part('const DEFAULT_STATE', 'let context')}
let state=fs.existsSync(store)?JSON.parse(fs.readFileSync(store,'utf8')):{...DEFAULT_STATE}
const findWallpaper=id=>id===item.id?item:null,scanWallpapers=()=>[item],projectFile=()=>movie,propsFor=()=>({props:[],hasProject:true}),exists=p=>p===movie
const persist=async()=>fs.writeFileSync(store,JSON.stringify(state,null,2))
${part('async function applyWallpaper', '/* ------------------------------- 应用设置')}
${part('function bridgeState()', '  const media = /^')}
 res.writeHead(404);res.end('unavailable')
}
exports.respond=async (url,method,payload)=>new Promise((resolve,reject)=>{
 const headers={};let status=200
 const req={url,method,on:(type,cb)=>{if(type==='data')cb(payload);if(type==='end')Promise.resolve(cb()).catch(reject)}}
 handleRequest(req,{setHeader:(k,v)=>{headers[k]=v},writeHead:(code,extra)=>{status=code;Object.assign(headers,extra||{})},end:b=>resolve(new Response(status===204?null:b,{status,headers}))})
})
`
)
fs.writeFileSync(
  path.join(out, 'capture.cjs'),
  `
const {app,BrowserWindow,session}=require('electron'),fs=require('node:fs'),path=require('node:path')
const {respond}=require('./api.cjs'),phase=process.argv.at(-1),base='http://127.0.0.1:3100',film=fs.readFileSync(${JSON.stringify(movie)})
app.setPath('userData',path.join(__dirname,'profile'));app.disableHardwareAcceleration();app.commandLine.appendSwitch('force-device-scale-factor','1');app.commandLine.appendSwitch('autoplay-policy','no-user-gesture-required')
const sleep=t=>new Promise(r=>setTimeout(r,t))
app.whenReady().then(async()=>{
 const sess=session.defaultSession;sess.protocol.handle('http',async req=>{
 const url=new URL(req.url);if(url.origin!==base)return new Response(null,{status:403})
 if(url.pathname==='/fixture')return new Response('<!doctype html><html lang="zh-CN" data-theme="dark"><meta charset="utf-8"><style>html,body{margin:0;background:#191a1d;color:#eee;font:14px/1.5 system-ui,Microsoft YaHei,sans-serif}#app{position:relative;z-index:1;max-width:860px;margin:28px auto}#te-we-picker{background:#1d1e21!important}select,option{color-scheme:dark}</style><div id="app"><section class="settings-section"><h3>背景与材质</h3></section></div><script src="/bridge.js"></script></html>',{headers:{'content-type':'text/html; charset=utf-8'}})
 if(url.pathname==='/bridge.js')return new Response(fs.readFileSync(path.join(__dirname,'bridge.js')),{headers:{'content-type':'text/javascript'}})
 if(url.pathname===${JSON.stringify('/media/' + id)}){const r=/^bytes=(\\d+)-(\\d*)$/.exec(req.headers.get('range')||'');const a=r?Number(r[1]):0,b=r&&r[2]?Math.min(Number(r[2]),film.length-1):film.length-1;
 const h={'content-type':'video/mp4','content-length':String(b-a+1),'accept-ranges':'bytes'};if(r)h['content-range']='bytes '+a+'-'+b+'/'+film.length;return new Response(film.subarray(a,b+1),{status:r?206:200,headers:h})}
 if(url.pathname.startsWith('/api/bridge'))return new Response(null,{status:204})
 if(!/^\\/api\\/(state|wallpapers|apply|layout|control|props)(?:\\/|$)/.test(url.pathname))return new Response(null,{status:404})
 return respond(url.pathname+url.search,req.method,await req.text())
 })
 const w=new BrowserWindow({show:false,focusable:false,skipTaskbar:true,frame:false,width:1200,height:690,useContentSize:true,webPreferences:{offscreen:true,sandbox:true,contextIsolation:true,backgroundThrottling:false}})
 w.webContents.setAudioMuted(true);const js=s=>w.webContents.executeJavaScript(s)
 const until=async(expr)=>{const t=Date.now()+15000;while(Date.now()<t){try{if(await js(expr))return}catch{}await sleep(100)}throw Error('Reference timed out: '+expr)}
 const capture=async(name,stage=false)=>{if(stage){await js('document.querySelector("#app").style.visibility="hidden"');await sleep(150)}if(w.isVisible()||w.isFocused())throw Error('reference became visible');const image=await w.webContents.capturePage(undefined,{stayHidden:true});fs.writeFileSync(path.join(__dirname,phase+'-'+name+'.png'),image.toPNG());if(stage)await js('document.querySelector("#app").style.visibility="visible"')}
 await w.loadURL(base+'/fixture');await until('document.querySelector("#te-we-picker-select")?.options.length===1')
 const inspect=()=>js('Object.fromEntries(["fit","scrim","quality"].map(k=>[k,document.querySelector("#te-we-picker-"+k).value]))')
 const apply=async(fit,scrim,quality)=>{await js('for(const [k,v] of Object.entries('+JSON.stringify({fit,scrim,quality})+'))document.querySelector("#te-we-picker-"+k).value=v;document.querySelector("#te-we-picker-apply").click()');await until('document.querySelector("#te-we-bg video")?.readyState>=2 && getComputedStyle(document.querySelector("#te-we-bg > :first-child")).objectFit==='+JSON.stringify(fit));await sleep(400)}
 if(phase==='set'){await capture('appearance-default');await apply('cover','20','original');await capture('cover',true);await apply('fill','20','original');await capture('fill',true);await apply('contain','50','720');await js('var z=document.querySelector("#te-we-zoom");z.value="75";z.dispatchEvent(new Event("input",{bubbles:true}))');await until('document.querySelector("#te-we-zoom-val").textContent==="75%"');await sleep(500)}
 await until('document.querySelector("#te-we-bg video")?.readyState>=2 && document.querySelector("#te-we-bg canvas")?.height===720');await sleep(480);
 const fields=await inspect();fields.zoom=await js('document.querySelector("#te-we-zoom").value');if(fields.zoom!=='75'||fields.fit!=='contain'||fields.scrim!=='50'||fields.quality!=='720')throw Error('Wrong persisted values '+JSON.stringify(fields))
 await capture('appearance-contain');await capture('contain',true);
 const media=await js('({rasterHeight:document.querySelector("#te-we-bg canvas").height,muted:document.querySelector("#te-we-bg video").muted,fit:getComputedStyle(document.querySelector("#te-we-bg > :first-child")).objectFit})')
 fs.writeFileSync(path.join(__dirname,phase+'-evidence.json'),JSON.stringify({fields,media},null,2));w.destroy();app.quit()
}).catch(e=>{console.error(e);app.exit(1)})
`
)
for (const phase of ['set', 'reopen'])
  execFileSync(req('electron'), ['--no-sandbox', path.join(out, 'capture.cjs'), phase], {
    windowsHide: true,
    timeout: 60000,
    stdio: 'inherit'
  })
