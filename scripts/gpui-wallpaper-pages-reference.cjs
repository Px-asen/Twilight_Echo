'use strict'
// Runs the original injected picker and original WebWallGL in a hidden, isolated Electron renderer.
const fs=require('node:fs'),path=require('node:path'),{createRequire}=require('node:module'),{execFileSync}=require('node:child_process')
if(!process.versions.electron){
  const [source,pkg,fixtures,out]=process.argv.slice(2).map(p=>path.resolve(p))
  fs.mkdirSync(out,{recursive:false})
  const req=createRequire(path.join(source,'package.json'))
  execFileSync(req('electron'),['--no-sandbox',__filename,source,pkg,fixtures,out],{windowsHide:true,timeout:100000,stdio:'inherit'})
}else{
  const {app,BrowserWindow,session}=require('electron')
  const [source,pkg,fixtures,out]=process.argv.slice(-4)
  const base='http://127.0.0.1:3100',sleep=t=>new Promise(r=>setTimeout(r,t))
  app.setPath('userData',path.join(out,'profile'));app.commandLine.appendSwitch('force-device-scale-factor','1');app.commandLine.appendSwitch('autoplay-policy','no-user-gesture-required')
  app.whenReady().then(async()=>{
    const parser=await import('data:text/javascript;base64,'+fs.readFileSync(path.join(pkg,'lib/we-props.js')).toString('base64'))
    const items=['web','scene','application'].map(id=>{const project=JSON.parse(fs.readFileSync(path.join(fixtures,id,'project.json'),'utf8'));return{id,type:project.type,title:project.title,project,workshopid:''}})
    let active='',paused=false,interactive=false,overrides={},rev=0
    const props=id=>({ok:true,id,props:parser.parseUserPropDefs(items.find(i=>i.id===id)?.project,overrides[id],{listFiles:['assets/preview.png']}),overrides:overrides[id]||{}})
    const state=()=>({active:!!active,id:active,type:active==='scene'?'web':active,scene:active==='scene',paused,interactive,miniCover:true,playbackBg:true,fit:'cover',scrim:20,zoom:100,offsetX:0,offsetY:0,offsetZ:0,quality:'original',url:active==='scene'?'/scene-live/index.html?type=scene&src=scene&mediaBase=%2Fscene-files&fit=cover&sceneFps=60&muted=true&renderDpr=1':active==='web'?'/web/web/index.html':'',preview:active==='application'?'/preview/application':'',rev})
    const json=v=>new Response(JSON.stringify(v),{headers:{'Content-Type':'application/json'}})
    const mime=p=>({html:'text/html',js:'text/javascript',css:'text/css',json:'application/json',png:'image/png',pkg:'application/octet-stream'}[p.split('.').at(-1)]||'application/octet-stream')
    session.defaultSession.protocol.handle('http',async req=>{
      const u=new URL(req.url);if(u.origin!==base)return new Response(null,{status:403})
      const p=decodeURIComponent(u.pathname)
      if(p==='/fixture')return new Response('<!doctype html><html lang="zh-CN" data-theme="dark"><meta charset="utf-8"><style>html,body{margin:0;background:#191a1d;color:#eee;font:14px/1.5 system-ui,Microsoft YaHei,sans-serif}#app{position:relative;z-index:1;max-width:860px;margin:28px auto}#te-we-picker{background:#1d1e21!important}select,option{color-scheme:dark}</style><div id="app"><section class="settings-section"><h3>背景与材质</h3></section></div><script src="/bridge.js"></script></html>',{headers:{'Content-Type':'text/html'}})
      if(p==='/bridge.js')return new Response(fs.readFileSync(path.join(source,'resources/we-background.js')),{headers:{'Content-Type':'text/javascript'}})
      if(p==='/api/state')return json(state())
      if(p==='/api/wallpapers')return json({ok:true,items:items.map(({project:_project,...i})=>i),selected:active})
      if(p.startsWith('/api/props/')&&req.method==='GET')return json(props(p.split('/').at(-1)))
      if(['/api/apply','/api/control','/api/props','/api/props/reset'].includes(p)){
        const body=JSON.parse(await req.text()||'{}')
        if(p==='/api/apply'){active=body.id;paused=false;interactive=false}
        if(p==='/api/control'){if(body.action==='pause')paused=true;if(body.action==='resume')paused=false;if(body.action==='interact')interactive=!interactive;if(body.action==='stop')active=''}
        if(p==='/api/props'){overrides[active]||={};overrides[active][body.name]=body.value}
        if(p==='/api/props/reset')delete overrides[active]
        rev++;return json(p.includes('props')?{...props(active),state:state()}:{ok:true,state:state()})
      }
      let file=null
      if(p.startsWith('/scene-live/'))file=path.join(pkg,'lib/webwallgl',p.slice('/scene-live/'.length))
      if(p.startsWith('/scene-files/scene/'))file=path.join(fixtures,'scene',p.slice('/scene-files/scene/'.length))
      if(p.startsWith('/web/web/'))file=path.join(fixtures,'web',p.slice('/web/web/'.length))
      if(p==='/preview/application')file=path.join(fixtures,'application','preview.png')
      if(file&&fs.existsSync(file)&&fs.statSync(file).isFile()){
        let bytes=fs.readFileSync(file)
        if(p==='/web/web/index.html')bytes=Buffer.from(bytes.toString()+`<script>addEventListener('load',()=>{fetch('/api/props/web').then(r=>r.json()).then(d=>{const w={};for(const p of d.props)if(p.value!=null)w[p.name]={value:p.value};window.wallpaperPropertyListener.applyUserProperties(w)})});addEventListener('message',e=>{if(e.data?.type==='te-prop')window.wallpaperPropertyListener.applyUserProperties({[e.data.name]:{value:e.data.value}})})</script>`)
        return new Response(req.method==='HEAD'?null:bytes,{headers:{'Content-Type':mime(file)}})
      }
      return new Response(null,{status:p.startsWith('/api/bridge')||p==='/diag'?204:404})
    })
    const w=new BrowserWindow({show:false,focusable:false,skipTaskbar:true,frame:false,width:1200,height:850,useContentSize:true,webPreferences:{offscreen:true,sandbox:true,contextIsolation:true,backgroundThrottling:false}})
    w.webContents.setAudioMuted(true);const js=s=>w.webContents.executeJavaScript(s)
    w.webContents.on('console-message',(_,m)=>{if(m.level==='error')console.error(m.message)})
    const until=async expr=>{const end=Date.now()+20000;while(Date.now()<end){if(await js(expr).catch(()=>false))return;await sleep(150)}throw Error('Reference timed out: '+expr)}
    const shot=async(name,stage=false)=>{if(stage)await js('document.getElementById("app").style.visibility="hidden"');await sleep(200);if(w.isVisible()||w.isFocused())throw Error('unexpected visible reference');fs.writeFileSync(path.join(out,`electron-${name}.png`),(await w.webContents.capturePage(undefined,{stayHidden:true})).toPNG());if(stage)await js('document.getElementById("app").style.visibility="visible"')}
    await w.loadURL(base+'/fixture');await until('document.getElementById("te-we-picker-select")?.options.length===3')
    const select=async id=>{await js(`document.getElementById('te-we-picker-select').value=${JSON.stringify(id)};document.getElementById('te-we-picker-apply').click()`);await sleep(700)}
    await select('web');await until('document.querySelector("#te-we-bg iframe")?.contentDocument?.body?.dataset.frames>3');await shot('web',true);await shot('web-properties')
    await js('document.querySelector("#te-we-bg iframe").contentDocument.getElementById("change").click()');await shot('web-clicked',true)
    for(const [width,height]of [[440,184],[360,88]]){
      const mini=new BrowserWindow({show:false,focusable:false,skipTaskbar:true,frame:false,width,height,useContentSize:true,webPreferences:{offscreen:true,sandbox:true,contextIsolation:true,backgroundThrottling:false}});mini.webContents.setAudioMuted(true);await mini.loadURL(base+'/web/web/index.html');await sleep(400);const state=await mini.webContents.executeJavaScript('({viewport:[innerWidth,innerHeight],layout:document.body.dataset.layout})');if(state.viewport[0]!==width||state.viewport[1]!==height||state.layout!=='mini')throw Error('mini viewport '+JSON.stringify(state));fs.writeFileSync(path.join(out,`electron-mini-${width}x${height}.png`),(await mini.webContents.capturePage(undefined,{stayHidden:true})).toPNG());mini.destroy();
    }
    await select('scene');await until('!!document.querySelector("#te-we-bg iframe")?.contentWindow?.__wpStats');await sleep(2000)
    const observed=await js('(()=>{const w=document.querySelector("#te-we-bg iframe").contentWindow;return {state:w.__wp.getState(),stats:w.__wpStats.frame(),fallback:!!w.document.querySelector(".we-fallback"),canvas:w.document.querySelector("canvas")?.width}})()')
    console.log("scene observation",JSON.stringify(observed));
    if(observed.fallback||!observed.canvas)throw Error('scene fell back: '+JSON.stringify(observed))
    await shot('scene',true);await shot('scene-properties');fs.writeFileSync(path.join(out,'scene-state.json'),JSON.stringify(observed,null,2))
    await select('application');await until('document.querySelector("#te-we-bg img")?.naturalWidth===320');await shot('application',true)
    w.destroy();app.quit()
  }).catch(e=>{console.error(e);app.exit(1)})
}
