'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict'),
  { execFileSync } = require('node:child_process'),
  { pathToFileURL } = require('node:url'),
  { createRequire } = require('node:module')
const { stageDefaultTheme, applyDefaultTheme } = require('./gpui-settings-source-theme.cjs')
async function main() {
  const [refDir, nativeDir, outDir] = process.argv.slice(2),
    ref = path.resolve(refDir),
    out = path.resolve(outDir)
  assert(!fs.existsSync(out))
  fs.mkdirSync(out, { recursive: true })
  const req = createRequire(path.join(ref, 'package.json')),
    root = path.join(ref, 'src/renderer/src')
  const { build } = await import(pathToFileURL(req.resolve('vite')).href),
    vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')).href)).default
  // Reuse the original test's isolated player and output stores; supply the real native
  // settings/engine snapshot instead of its synthetic audio values.
  const behavior = fs.readFileSync(
    path.join(root, 'components/DspWorkbench.behavior.test.ts'),
    'utf8'
  )
  for (const name of ['player', 'output']) {
    const template = behavior
      .split("join(directory, '" + name + ".ts'),")[1]
      ?.match(/^\s*`([\s\S]*?)`/)[1]
    assert(template)
    fs.writeFileSync(path.join(out, name + '.ts'), template)
  }
  const entry = path.join(out, 'reference.mjs')
  fs.writeFileSync(
    entry,
    `import {createApp,h} from 'vue';import {createPinia} from 'pinia';import EqualizerPage from '@renderer/components/EqualizerPage.vue';import {audioProcessing,outputInfo,playbackInfo} from './player';const clone=v=>JSON.parse(JSON.stringify(v));
 window.openEq=s=>{const p=s.settings.audioProcessing;
 audioProcessing.value=Object.freeze(clone(p));outputInfo.value=s.telemetry?.outputInfo||{};playbackInfo.value=s.telemetry||{};
 const status={loaded:true,loading:false,source:"cache",productCount:1,vendorCount:1,profileCount:1,lastError:""};const scenes={scenes:clone(s.settings.dspScenes),activeSceneId:s.settings.dspPinnedSceneId??null,graph:s.settings.dspRackGraph};
 window.api={settings:{get:async()=>clone(s.settings),update:async v=>Object.assign(s.settings,clone(v))},window:{},opra:{},audioEngine:{getPlaybackInfo:async()=>clone(s.telemetry),getDspGraphStatus:async()=>({appliedRevision:1})}};
 window.auditCore={state:{value:{}},status:{value:null},query:async(name)=>name==='audio.dsp'?{revision:1,processing:clone(p),autoPreamp:s.settings.audioEqAutoPreamp,headphoneCompensation:s.settings.headphoneCompensation,scenes,convolver:{}}:name==='audio.dsp.status'?{appliedRevision:1}:name==='opra.status'?status:name==='opra.search'?(s.settings.headphoneCompensation.enabled?[{...clone(s.settings.headphoneCompensation),applicable:true,unsupportedBandTypes:[]}]:[]):name==='audio.vst3'?{items:[],searchPaths:[]}:name==='audio.dsp.assets'?{items:[]}:null,command:async()=>null};
 createApp({render:()=>h(EqualizerPage,{embedded:true,visible:true})}).use(createPinia()).mount('#app');}`
  )
  await build({
    root: ref,
    configFile: false,
    logLevel: 'error',
    plugins: [
      {
        name: 'offscreen-core',
        enforce: 'pre',
        resolveId(i) {
          if (i.endsWith('/coreConnection.ts')) return '\0eq-core'
        },
        load(i) {
          if (i === '\0eq-core') return 'export const useCoreConnection=()=>window.auditCore'
        }
      },
      vue()
    ],
    resolve: {
      alias: {
        '@renderer/stores/usePlayerStore': path.join(out, 'player.ts'),
        '@renderer/stores/useAudioOutputDspStore': path.join(out, 'output.ts'),
        '@renderer': root,
        vue: req.resolve('vue/dist/vue.esm-bundler.js'),
        pinia: req.resolve('pinia')
      }
    },
    define: { 'process.env.NODE_ENV': '"production"' },
    build: {
      outDir: path.join(out, 'bundle'),
      minify: false,
      lib: { entry, name: 'NativeEqReference', formats: ['iife'], fileName: () => 'reference.js' }
    }
  })
  const css = fs
    .readdirSync(path.join(out, 'bundle'))
    .filter((x) => x.endsWith('.css'))
    .map((x) => `<link rel="stylesheet" href="./bundle/${x}"/>`)
    .join('')
  fs.writeFileSync(
    path.join(out, 'index.html'),
    `<!doctype html><html data-theme="dark"><head><meta charset="utf-8"/>${css}<style>html,body,#app{margin:0;height:100%;width:100%;overflow:hidden}</style></head><body><div id="app"></div><script src="./bundle/reference.js"></script></body></html>`
  )
  stageDefaultTheme(ref, out)
  const states = [
    'eq-graphic-presets',
    'eq-parametric-presets',
    'eq-edited-presets',
    ...(fs.existsSync(path.join(nativeDir, 'native-eq-opra-active.json')) ? ['eq-opra-active'] : [])
  ]
  for (const name of states)
    fs.copyFileSync(
      path.join(nativeDir, 'native-' + name + '.json'),
      path.join(out, name + '.json')
    )
  const runner = path.join(out, 'capture.cjs')
  fs.writeFileSync(
    runner,
    `const {app,BrowserWindow}=require('electron'),fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');app.setPath('userData',path.join(__dirname,'isolated'));app.disableHardwareAcceleration();app.on('window-all-closed',()=>{});
 app.whenReady().then(async()=>{for(const name of ${JSON.stringify(states)}){const w=new BrowserWindow({show:false,useContentSize:true,width:1264,height:727,webPreferences:{offscreen:true,backgroundThrottling:false}});w.webContents.setAudioMuted(true);
 w.webContents.on('console-message',(_,l,m)=>{if(l>=3)console.error(m)});await w.loadFile(path.join(__dirname,'index.html'));const js=s=>w.webContents.executeJavaScript(s);await js(${JSON.stringify(applyDefaultTheme(out))});await js('openEq('+fs.readFileSync(path.join(__dirname,name+'.json'),'utf8')+')');await new Promise(r=>setTimeout(r,550));assert.equal(await js('document.querySelector(".eq-page").classList.contains("is-parametric")'),name!=='eq-graphic-presets','source EQ mode mismatch');if(name==='eq-opra-active'){await js('(()=>{const d=document.querySelector("details.workbench-opra");if(!d.open)d.querySelector("summary").click();if(document.querySelector(".opra-drawer-wrapper").classList.contains("collapsed"))document.querySelector(".opra-action-btn").click()})()');await js('(()=>{const a=document.querySelector(".opra-search input");a.value="studio";a.dispatchEvent(new Event("input",{bubbles:true}));a.scrollIntoView({block:"center"});})()');await new Promise(r=>setTimeout(r,450));assert((await js('document.querySelector(".opra-drawer").innerText')).includes('停用补偿'));let found='';for(let i=0;i<25&&!found;i++){found=await js('document.querySelector(".opra-results .result-model")?.textContent.trim()||""');if(!found)await new Promise(r=>setTimeout(r,80))};assert.equal(found,'Studio Reference',await js('document.querySelector(".opra-drawer").innerText'));fs.writeFileSync(path.join(__dirname,'electron-'+name+'.png'),(await w.webContents.capturePage()).toPNG());w.destroy();continue;}const menu='.preset-menu-button';await js('document.querySelector('+JSON.stringify(menu)+').click()');await new Promise(r=>setTimeout(r,220));const content=await js('document.querySelector(".preset-menu")?.innerText||""');assert(content.includes('内置预设')&&content.includes(name==='eq-edited-presets'?'room':'Studio L/R'),content);assert(!w.isVisible()&&!w.isFocused());fs.writeFileSync(path.join(__dirname,'electron-'+name+'.png'),(await w.webContents.capturePage()).toPNG());fs.writeFileSync(path.join(__dirname,'source-'+name+'.txt'),content);w.destroy()}app.quit()}).catch(e=>{console.error(e);app.exit(1)})`
  )
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', runner], {
    cwd: out,
    env,
    windowsHide: true,
    stdio: 'inherit',
    timeout: 75000
  })
  const labels = {
    'eq-graphic-presets': '图形均衡 · 预设菜单',
    'eq-parametric-presets': '参数均衡 · 独立左右声道',
    'eq-edited-presets': '自定义已改名，内置已删除一项',
    'eq-opra-active': '耳机补偿 · 目录中的已激活配置'
  }
  for (const n of states) {
    assert(fs.statSync(path.join(out, 'electron-' + n + '.png')).size > 1024)
    fs.copyFileSync(
      path.join(nativeDir, 'gpui-' + n + '.png'),
      path.join(out, 'gpui-' + n + '.png')
    )
  }
  fs.writeFileSync(
    path.join(out, 'review.html'),
    `<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>EQ 工作台 · 同状态实机对照</title><style>body{margin:40px auto;padding:0 3vw;max-width:2100px;font:16px/1.55 system-ui;background:#121419;color:#e9ecf2}p,figcaption{color:#aeb8c8}section{padding:10px 0 26px;border-top:1px solid #343b47}h1{font-size:36px}h2{font-size:22px}.pair{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:14px}figure{margin:0}img{width:100%;display:block;margin-top:7px}a{color:#abc9ff}@media(max-width:850px){.pair{grid-template-columns:1fr}}</style><h1>EQ 工作台</h1><p>左侧使用 Electron 原版 EqualizerPage 与正式主题；右侧为同一设置状态下的 GPUI 桌面窗口。原版隔离宿主仅挂载 EQ 组件，未复刻导航和窗口标题栏。点击图片查看原始尺寸。</p>${states
      .map(
        (n) =>
          `<section><h2>${labels[n]}</h2><div class="pair">${[
            ['electron', 'Electron · 原版 EQ'],
            ['gpui', 'GPUI · 隐藏原生窗口']
          ]
            .map(
              ([prefix, title]) =>
                `<figure><figcaption>${title}</figcaption><a href="${prefix}-${n}.png"><img src="${prefix}-${n}.png" alt="${title} · ${labels[n]}"></a></figure>`
            )
            .join('')}</div></section>`
      )
      .join('')}</html>`
  )
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
