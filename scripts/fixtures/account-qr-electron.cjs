'use strict'
const {app,BrowserWindow,ipcMain}=require('electron'),path=require('node:path'),fs=require('node:fs'),{pathToFileURL}=require('node:url'),assert=require('node:assert/strict')
const root=__dirname,delay=t=>new Promise(r=>setTimeout(r,t));app.setPath('userData',path.join(root,'profile'));app.disableHardwareAcceleration();app.on('window-all-closed',()=>{});app.commandLine.appendSwitch('mute-audio')
let w,source,provider,commands,qr,scanned,qq,polls=0,ops=[];const js=v=>w.webContents.executeJavaScript(v)
const res=(v,h={})=>new Response(JSON.stringify(v),{headers:{'Content-Type':'application/json',...h}})
global.fetch=async(raw,opts={})=>{
 const u=new URL(raw),route=u.pathname;ops.push(route);
 if(source==='bili'){
  if(route.endsWith('/qrcode/generate')){qr=require('node:crypto').randomUUID();return res({code:0,data:{qrcode_key:qr,url:'https://example.invalid/offline/'+qr}})}
  if(route.endsWith('/qrcode/poll')){const code=u.searchParams.get('qrcode_key')===qr?scanned:86038;polls++;return res({code:0,data:{code}},code===0?{'Set-Cookie':'SESSDATA=offline-bili-qr; HttpOnly; Secure'}:{})}
  if(route.endsWith('/frontend/finger/spi'))return res({code:0,data:{b_3:'offline-bili-device'}})
  if(route.endsWith('/cookie/info'))return res({code:0,data:{refresh:false}})
  if(route.endsWith('/web-interface/nav')){const signed=(new Headers(opts.headers||{}).get('cookie')||'').split(';').some(v=>v.trim()==='SESSDATA=offline-bili-qr');return res({code:0,data:{isLogin:signed,mid:signed?41028:0,uname:signed?'北岸的听众':'',face:''}})}
  if(route.endsWith('/space/myinfo'))return res({code:0,data:{mid:41028,sign:'记录海岸边的声音'}})
 }
 if(source==='qq')return res(qq.api(u,opts));
 throw Error('Resource not included in offline account fixture')
}
async function wait(test,n){for(let i=0;i<160;i++){if(await js(test))return;await delay(100)}throw Error('source stage missing: '+n+' '+JSON.stringify(await js("Array.from(document.images,i=>({host:new URL(i.src,location.href).host,path:/^https?:/.test(i.src)?new URL(i.src).pathname:'local',width:i.naturalWidth}))")))}
async function shot(name){await js('new Promise(ok=>requestAnimationFrame(()=>requestAnimationFrame(ok)))');await delay(600);assert(!w.isVisible()&&!w.isFocused());fs.writeFileSync(path.join(root,source,name+'.png'),(await w.webContents.capturePage(undefined,{stayHidden:true,stayAwake:true})).toPNG())}
async function click(sel){await js(`document.querySelector(${JSON.stringify(sel)}).click()`)}
async function main(){
 qq=await require(process.env.TWILIGHT_QR_MOBILE).open(require('ws'),()=>source,process.env.TWILIGHT_QR_IMAGE);global.WebSocket=qq.WebSocket;
 ipcMain.handle('qr-account',async(_,op,args)=>{if(op==='source')return source;if(op==='providers.list')return {ok:true,value:[{id:source,pluginId:'com.twilightecho.provider.'+(source==='bili'?'bilibili':'qqmusic'),name:provider.name,capabilities:provider.capabilities,supportedMethods:Object.keys(provider).filter(k=>typeof provider[k]==='function'),ui:provider.ui}]};if(op==='providers.call'){try{return {ok:true,value:await provider[args.method](...args.args)}}catch(e){return {ok:false,error:{code:'ACCOUNT_ERROR',message:e.message}}}}throw Error('unhandled source operation')})
 for(const [id,dir,ver]of [['bili','bilibili','0.1.18'],['qq','qqmusic','0.3.2']]){source=id;ops=[];scanned=86101;commands=new Map();const settings=new Map();fs.mkdirSync(path.join(root,id));
 const original=await import(pathToFileURL(path.join(process.env.TWILIGHT_QR_PACKAGES,'com.twilightecho.provider.'+dir,ver,'index.mjs')).href)
 await original.activate({settings:{get:async k=>settings.get(k),set:async(k,v)=>settings.set(k,v),delete:async k=>settings.delete(k)},logger:{info:()=>undefined,warn:()=>undefined,error:()=>undefined},twilight:{providers:{register:async p=>{provider=p}},ui:{register:async()=>undefined,onCommand:(k,v)=>commands.set(k,v)}}});
 w=new BrowserWindow({width:1120,height:780,show:false,focusable:false,frame:false,skipTaskbar:true,webPreferences:{offscreen:true,backgroundThrottling:false,partition:'qr-account-'+id,nodeIntegration:true,contextIsolation:false,sandbox:false}});w.webContents.setAudioMuted(true);w.webContents.setFrameRate(30);const ses=w.webContents.session;ses.protocol.handle('https',r=>r.url==='https://q.qlogo.cn/headimg_dl?dst_uin=41029&spec=140'&&source==='qq'?new Response(fs.readFileSync(process.env.TWILIGHT_QR_AVATAR),{headers:{'content-type':'image/png'}}):new Response(null,{status:403}));ses.webRequest.onBeforeRequest({urls:['http://*/*','wss://*/*','ws://*/*']},(_,done)=>done({cancel:true}));
 await w.loadFile(path.join(root,'bundle/index.html'));await js('window.ready');await wait("!!document.querySelector('.disclaimer-accept')",'user notice');await shot('01-consent');await click('.disclaimer-accept');
 if(id==='qq'){
  await wait("document.body.innerText.includes('免责声明')&&!document.querySelector('.disclaimer-accept')",'not consented');await shot('02-no-disclaimer');assert(!settings.has('auth'));
  const form=await commands.get('qqmusic.settings')({source:'settingsPanel'});assert(form);await commands.get('qqmusic.settings')({disclaimer:'qqmusic-v1'});assert.equal(settings.get('disclaimer').disclaimerVersion,'qqmusic-v1');
  await js('window.reopen()');await wait("!!document.querySelector('.disclaimer-accept')",'notice after settings');await click('.disclaimer-accept');const qrImg="!!document.querySelector('.qr-img,.qr-box img,.qr-code img,img[alt*=二维码]')";
  await wait(qrImg,'MQTT subscribed');await shot('04-qr-issued');await shot('05-waiting');qq.phone('cancel');await wait("!!document.querySelector('.qr-expired-overlay')",'phone canceled');await shot('06-canceled');
  // Wait for original QR generation cooldown before invoking its refresh button.
  await delay(1300);await click('.qr-expired-overlay');await wait(qrImg+"&&!document.querySelector('.qr-expired-overlay')",'new QR');
  qq.phone('disconnect');await wait("document.body.innerText.includes('重试')&&!document.querySelector('.disclaimer-accept')",'disconnect');await shot('07-disconnected');
  await js("Array.from(document.querySelectorAll('button')).find(v=>v.textContent.trim()==='重试').click()");await wait(qrImg,'new subscription');await shot('08-regenerated');
  qq.phone('scanned');await wait("document.body.innerText.includes('已扫码')",'scanned');assert(!settings.has('auth'));await shot('09-scanned');qq.phone('authorized');
  for(let i=0;i<140&&!settings.has('auth');i++)await delay(100);assert(settings.has('auth'));await js('window.reopen()');await wait("document.body.innerText.includes('海风收藏家')&&!!document.querySelector('.btn-ghost-danger')",'QQ profile');await wait("Array.from(document.images).some(i=>i.naturalWidth===120)",'loaded fixture avatar');await shot('11-profile');
  await click('.btn-ghost-danger');await wait("!!document.querySelector('.btn-ghost-danger.confirm')",'confirm');await shot('13-confirm');await click('.btn-ghost-danger.confirm');await wait("!document.body.innerText.includes('海风收藏家')",'logout');await shot('14-logged-out');
  assert(!settings.has('auth')&&!settings.has('native-device'));fs.writeFileSync(path.join(root,id,'receipt.json'),JSON.stringify({source:id,version:ver,subscriptions:qq.subscriptions,profile:'41029',nickname:'海风收藏家',operations:ops,loggedInAfterLogout:(await provider.checkLogin()).loggedIn}));w.destroy();continue;
 }
 await wait("!!document.querySelector('.qr-img,.qr-box img,.qr-code img,img[alt*=二维码]')",'generated QR');await shot('02-qr');
 // The offscreen renderer's real LoginPage timer polls the source package.
 for(let i=0;i<110&&polls===0;i++)await delay(100);assert(polls>0,'original QR poll did not run');await shot('03-waiting');
 scanned=86090;await wait("document.body.innerText.includes('已扫码')",'scanned');await shot('04-scanned');scanned=0;
 for(let i=0;i<110&&!settings.has('auth');i++)await delay(100);assert(settings.has('auth'));await js('window.reopen()');await wait("!!document.querySelector('.btn-ghost-danger')&&document.body.innerText.includes('北岸的听众')",'profile');await shot('05b-profile');
 await click('.btn-ghost-danger');await wait("!!document.querySelector('.btn-ghost-danger.confirm')",'confirmation');await shot('07-confirm');await click('.btn-ghost-danger.confirm');await wait("!document.body.innerText.includes('北岸的听众')",'logout');assert(!settings.has('auth'));await shot('08-logged-out');
 fs.writeFileSync(path.join(root,id,'receipt.json'),JSON.stringify({source,version:ver,profile:41028,polls,loggedInAfterLogout:(await provider.checkLogin()).loggedIn,operations:ops}));w.destroy()
 }}
app.whenReady().then(main).then(async()=>{await qq.close();app.quit()}).catch(e=>{console.error(String(e.message).replace(/https?:\/\/\S+/g,'[endpoint]'));if(w&&!w.isDestroyed())w.destroy();app.exit(1)})
