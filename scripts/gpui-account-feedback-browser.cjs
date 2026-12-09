'use strict'
// A sandboxed, headless system Chrome renderer is an independent component
// reference on desktops where the packaged Electron renderer cannot start.
const fs = require('node:fs'), path = require('node:path')
const {createRequire} = require('node:module'), {pathToFileURL} = require('node:url')
async function main() {
  const [ref,out,browser] = process.argv.slice(2,5).map(p=>path.resolve(p))
  const req = createRequire(path.join(ref,'package.json')), local = path.join(__dirname,'fixtures'), src = path.join(ref,'src/renderer/src')
  fs.mkdirSync(out,{recursive:true})
  const build = (await import(pathToFileURL(req.resolve('vite')))).build, vue=(await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')))).default
  const fixtureCore='\0account-feedback-core', fixtureNcm='\0account-feedback-ncm'
  const buildResult=await build({configFile:false,logLevel:'error',publicDir:false,root:out,plugins:[{
    name:'local-demo-provider', enforce:'pre', resolveId(id){ if(id==='./coreConnection.ts')return fixtureCore;if(id==='../stores/useNcmStore')return fixtureNcm },
    load(id){if(id===fixtureNcm)return 'export const useNcmStore=()=>({})'; if(id===fixtureCore)return `import { ref } from 'vue';import {activate} from ${JSON.stringify(path.join(local,'gpui-account-feedback-provider.mjs').replaceAll('\\','/'))};
      const providers=[];const ready=activate({twilight:{providers:{register:p=>providers.push(p)}}});
      export const useCoreConnection=()=>({state:ref({phase:'ready',epoch:'account-local',pluginsRevision:0}),async query(n){if(n!=='providers.list')throw Error(n);await ready;return providers.map(({id,name,ui,capabilities,...methods})=>({id,name,ui,capabilities,supportedMethods:Object.keys(methods)}))},async command(n,{providerId,method,args}){if(n!=='providers.call')throw Error(n);return providers.find(p=>p.id===providerId)[method](...args)}})`}
  },vue()],define:{'process.env.NODE_ENV':'"production"'},resolve:{alias:[{find:'@account-shared',replacement:path.join(ref,'src/shared')},{find:'@renderer',replacement:src},{find:'vue',replacement:req.resolve('vue/dist/vue.esm-bundler.js')},{find:'qrcode',replacement:req.resolve('qrcode/lib/browser')},{find:'primeicons/primeicons.css',replacement:req.resolve('primeicons/primeicons.css')}]},build:{write:false,target:'esnext',minify:true,assetsInlineLimit:1600000,lib:{entry:path.join(local,'gpui-account-feedback-page.mjs'),name:'AccountFeedback',fileName:'account',cssFileName:'account',formats:['iife']}}})
  const files=(Array.isArray(buildResult)?buildResult[0]:buildResult).output, js=files.find(x=>x.type==='chunk').code, css=files.filter(x=>x.fileName.endsWith('.css')).map(x=>x.source).join('\n')
  const html=path.join(out,'account.html');fs.writeFileSync(html,`<!doctype html><html lang="zh-CN" data-theme="dark" data-te-motion="full"><meta charset="utf-8"><style>${css}\n/* Same fixed containing block as the measured 1056x728 title-bar shell. */\n#app{position:fixed;min-height:0;inset:44px 4px 4px;transform:translateZ(0);overflow:hidden}</style><div id="app"></div><script>${js.replace(/<\/script/gi,'<\\/script')}</script></html>`)
  await require('./fixtures/gpui-sandboxed-component-browser.cjs').run({html,out,browser,width:1056,height:728},async({ask,evalPage,wait,sleep,win})=>{
    await wait('document.querySelector(".login-page")');await evalPage('document.fonts.ready.then(()=>true)');const contentBox=await evalPage("(()=>{const b=document.querySelector('.login-page').getBoundingClientRect();return [b.x,b.y,b.width,b.height]})()");if(String(contentBox)!=='4,44,1048,680')throw Error('source shell box '+contentBox)
    await require('./fixtures/gpui-account-feedback.cjs').exercise({win,js:evalPage,wait,sleep,file:n=>path.join(out,n),componentOnly:true,offOnly:process.argv.includes('--off-only')})
    fs.writeFileSync(path.join(out,'renderer.json'),JSON.stringify({component:'LoginPage.vue',browser:await ask('Browser.getVersion'),sandbox:true,mode:'focused component',viewport:[1056,728],contentBox},null,2))
  })
}
main().catch(e=>{console.error(e);process.exitCode=1})
