'use strict'
// The five existing whole-page/dialog pairs in .cache/m5b-parity/final-3 cover the
// baseline. These three states compare the real Electron group component with the
// current native wall using the receiver/group state recorded by the loopback probe.
const fs = require('node:fs'),
  path = require('node:path'),
  { createRequire } = require('node:module'),
  { pathToFileURL } = require('node:url'),
  { execFileSync } = require('node:child_process'),
  assert = require('node:assert/strict')
const { stageDefaultTheme, applyDefaultTheme } = require('./gpui-settings-source-theme.cjs')
async function build(ref, native, out, mode) {
  const solo = mode === '--independent'
  const controls = mode === '--group-transport'
  ref = path.resolve(ref)
  native = path.resolve(native)
  out = path.resolve(out)
  assert(!fs.existsSync(out))
  fs.mkdirSync(out, { recursive: true })
  const req = createRequire(path.join(ref, 'package.json')),
    root = path.join(ref, 'src/renderer/src')
  const vite = await import(pathToFileURL(req.resolve('vite'))),
    vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')))).default
  const entry = path.join(out, 'component.mjs')
  fs.writeFileSync(
    entry,
    solo
      ? `import {createApp,h} from 'vue';import Frame from '@renderer/components/zones/ZoneWindowCard.vue';import '@renderer/components/zones/ZonesPage.css';
window.draw=model=>{const card=model.zones.find(z=>z.name==='书房'),[position,duration]=card.transportClock;
const zone={id:card.id,name:card.name,kind:'bridge',error:card.transportError,peer:{configured:true},output:{selected:true,connected:card.connected,peerName:card.peerName,receiver:card.connected?{sampleRate:48000,channels:2,wireFormat:'float32-le',deviceName:card.peerName}:null},track:{id:'native-loopback',title:card.trackTitle,artist:card.trackArtist,format:'WAV',sampleRate:48000,bitDepth:16,duration},queue:{total:1},playback:{state:card.playing?'playing':'paused',position,duration,volume:card.volume,codec:'WAV',sourceSampleRate:48000,sourceBitDepth:16}};
createApp({render:()=>h(Frame,{zone,selected:card.selected,pending:null,position,volume:card.volume})}).mount('#app');};`
      : `import {createApp,h} from 'vue';import Frame from '@renderer/components/zones/ZoneGroupFrame.vue';import '@renderer/components/zones/ZonesPage.css';
 window.draw=model=>{const card=model.syncGroups[0],members=card.members.map(m=>({id:m.zoneId,name:m.name,kind:'bridge',groupId:card.id,groupOwned:true,output:{selected:true,connected:m.connected,peerName:m.outputLabel,receiver:m.connected?{adaptiveSupported:m.adaptiveSupported,deviceName:m.name,sampleRate:48000,channels:2}:null},peer:{configured:true},queue:model.zones.find(z=>z.id===m.zoneId)?.trackTitle?{total:1}:null}));
 const [position,duration]=card.transportClock||[0,4];const group={id:card.id,name:card.name,error:card.error,revision:card.revision,members:card.members.map(m=>({zoneId:m.zoneId,downstreamDelayMs:m.downstreamDelayMs})),track:{id:'native-loopback',title:card.trackTitle,artist:card.trackArtist,format:'WAV',sampleRate:48000,bitDepth:16,duration:4},queue:{total:1},playback:{state:card.playing?'playing':'paused',position,duration,volume:card.volume},coordination:{phase:card.phase==='idle'?'paused':card.phase,error:card.error,estimatedSkewMs:card.skewMs,observationRangeMs:card.rangeMs,members:card.members.map(m=>({id:m.zoneId,dspDelayMs:m.dspDelayMs,downstreamDelayMs:m.downstreamDelayMs}))}};
 createApp({render:()=>h(Frame,{group,members,zones:members,selected:true,pathMemberId:null,pending:null,position,volume:card.volume})}).mount('#app');};`
  )
  await vite.build({
    root: ref,
    configFile: false,
    logLevel: 'error',
    plugins: [vue()],
    resolve: {
      alias: {
        '@renderer': root,
        vue: req.resolve('vue/dist/vue.esm-bundler.js'),
        pinia: req.resolve('pinia')
      }
    },
    define: { 'process.env.NODE_ENV': '"production"' },
    build: {
      outDir: path.join(out, 'bundle'),
      lib: { entry, name: 'ZoneGroupEvidence', formats: ['iife'], fileName: () => 'component.js' }
    }
  })
  const css = fs
    .readdirSync(path.join(out, 'bundle'))
    .filter((n) => n.endsWith('.css'))
    .map((n) => '<link rel="stylesheet" href="bundle/' + n + '">')
    .join('')
  fs.writeFileSync(
    path.join(out, 'index.html'),
    `<!doctype html><html data-theme="dark"><head><meta charset="utf-8">${css}<style>html,body{margin:0;width:100%;height:100%}#app{width:min(${solo ? 340 : 660}px,96vw);margin:24px auto}.zones-page{height:auto!important}</style></head><body><main id="app" class="zones-page"></main><script src="bundle/component.js"></script></body></html>`
  )
  stageDefaultTheme(ref, out)
  const states = solo
    ? ['solo-playing', 'solo-paused', 'solo-offline']
    : controls
      ? ['group-seek', 'group-next', 'group-paused']
      : ['arm-rejected', 'member-offline', 'joined-recovery']
  for (const n of states) {
    fs.copyFileSync(path.join(native, n + '.json'), path.join(out, n + '.json'))
    fs.copyFileSync(path.join(native, 'gpui-' + n + '.png'), path.join(out, 'gpui-' + n + '.png'))
  }
  const runner = path.join(out, 'capture.cjs')
  fs.writeFileSync(
    runner,
    `const {app,BrowserWindow}=require('electron'),fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');app.setPath('userData',path.join(__dirname,'profile'));app.on('window-all-closed',()=>{});app.whenReady().then(async()=>{for(const name of ${JSON.stringify(states)}){let w=new BrowserWindow({show:false,useContentSize:true,width:720,height:900,webPreferences:{offscreen:true,backgroundThrottling:false}});w.webContents.setAudioMuted(true);await w.loadFile(path.join(__dirname,'index.html'));let js=x=>w.webContents.executeJavaScript(x);await js(${JSON.stringify(applyDefaultTheme(out))});const model=JSON.parse(fs.readFileSync(path.join(__dirname,name+'.json'))).zones;await js('draw('+JSON.stringify(model)+')');await new Promise(r=>setTimeout(r,160));if(${solo}){const card=model.zones.find(z=>z.name==='书房');assert.equal(await js('document.querySelector("[data-zone-id]").dataset.zoneId'),card.id);assert.equal(await js('document.querySelector("[data-zone-id]").classList.contains("is-playing")'),card.playing);if(!card.connected)assert(await js('document.querySelector("[data-zone-id]").classList.contains("is-offline")'));}else{let names=await js('[...document.querySelectorAll(".zone-group-member-meta strong")].map(n=>n.textContent)');assert.deepEqual(names,['书房','客厅']);if(model.syncGroups[0].error)assert.equal((await js('document.querySelector(".zone-window-error")?.innerText||""')).trim(),model.syncGroups[0].error);}assert(!w.isVisible()&&!w.isFocused());const rect=await js('(()=>{const b=document.querySelector("${solo ? '[data-zone-id]' : '[data-group-id]'}").getBoundingClientRect();return {x:Math.floor(b.x),y:Math.floor(b.y),width:Math.ceil(b.width),height:Math.ceil(b.height)}})()');assert(rect.height+rect.y<=900,JSON.stringify(rect));fs.writeFileSync(path.join(__dirname,'electron-'+name+'.png'),(await w.webContents.capturePage(rect)).toPNG());w.destroy()}app.quit()}).catch(e=>{console.error(e);app.exit(1)})`
  )
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', runner], {
    cwd: out,
    env,
    stdio: 'inherit',
    windowsHide: true,
    timeout: 50000
  })
  fs.copyFileSync(path.join(native, 'receipt.json'), path.join(out, 'receipt.json'))
  fs.writeFileSync(
    path.join(out, 'review.html'),
    `<!doctype html><html lang="zh-CN"><meta charset="utf-8"><title>声区同步 · 实机状态对照</title><style>body{background:#111419;color:#e1e7ee;font:16px/1.6 system-ui;margin:30px 4%}h1{font-size:34px}figure{margin:0}img{width:100%;vertical-align:top}div{display:grid;grid-template-columns:1fr 1.75fr;gap:16px}figcaption,p{color:#abc0ce}a{color:#a3c8ff}</style><h1>${solo ? '从书房的播放卡控制实际接收端' : '两个输出桥，一组播放'}</h1><p>原版 ${solo ? 'ZoneWindowCard' : 'ZoneGroupFrame'} 与 GPUI 完整桌面窗口。两个独立 TLS 接收端仅监听环回；解码后的 PCM 只写入内存。<a href="receipt.json">查看接收帧及确认次数</a></p>${states
      .map(
        (n, i) =>
          `<section><h2>${(solo ? ['当前选中客厅，只让书房播放', '通过书房的时间轴定位并暂停', '输出桥离线：停止播放，不回退到本机'] : controls ? ['通过时间轴定位：两端确认相同媒体帧', '运行中切到下一首：两端重新定时', '暂停后定位：不启动接收端'] : ['拒绝定时开始：双方取消', '运行中掉线：保留组，停止另一成员', '重新连接：所有成员确认停止'])[i]}</h2><div>${[
            ['electron', solo ? 'Electron · 原版声区卡' : 'Electron · 原版组面板'],
            ['gpui', 'GPUI · 实机窗口']
          ]
            .map(
              ([k, t]) =>
                `<figure><figcaption>${t}</figcaption><a href="${k}-${n}.png"><img src="${k}-${n}.png" alt="${t}"></a></figure>`
            )
            .join('')}</div></section>`
      )
      .join('')}</html>`
  )
}
build(...process.argv.slice(2)).catch((e) => {
  console.error(e)
  process.exitCode = 1
})
