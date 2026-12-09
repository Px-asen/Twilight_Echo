'use strict'
// Saved media-query CSS through the original editor, preview widths, and live trial.
const fs = require('node:fs'), path = require('node:path')
const { createRequire } = require('node:module'), { execFileSync } = require('node:child_process')
const [source, base, output] = process.argv.slice(2, 5).map(p => path.resolve(p))
fs.mkdirSync(output, { recursive: false })
for (const name of ['service.cjs', 'tracks.json', 'workshop-service.cjs', 'capture.cjs', 'gpui-workshop-blur-checker.json']) fs.copyFileSync(path.join(base, name), path.join(output, name))
let exercise = fs.readFileSync(path.join(__dirname, 'fixtures/gpui-appearance-toolbar.cjs'), 'utf8')
const start = exercise.indexOf("   }else{\n     await part('inner-panel');")
const end = exercise.indexOf('\n   }\n   assert.equal', start)
if (start < 0 || end < start) throw Error('Original editor fixture markers changed')
const basic = '.feature-card{background-color:#edf5f5!important}@media (max-width:800px){.feature-card{background-color:#ee7187!important}}@media (min-width:1400px){.feature-card{background-color:#5ab5cb!important}}'
const logical = ':root{--responsive-card:#edf5f5;--te-navigation-bg:var(--responsive-card)!important;--te-app-bg:var(--responsive-card)!important}.feature-card{background-color:var(--responsive-card)!important}@media screen and (max-width:800px), screen and (min-width:1400px){:root{--responsive-card:#cf7ac8}}@media (height>=760px) and (orientation:portrait){:root{--responsive-card:#ee7187}}@media not screen and (width<1400px){:root{--responsive-card:#5ab5cb}}'.replaceAll(':root', 'html:root[data-theme="pureWhite"]')
exercise = exercise.slice(0, start) + `   }else{
     const cases=[],rootCases=[];
     const detail=()=>js('(()=>{const f=document.querySelector(".appearance-window-preview iframe"),w=f.contentWindow,d=f.contentDocument,e=d.querySelector(".feature-card"),c=w.getComputedStyle(e),r=e.getBoundingClientRect();return{viewport:[w.innerWidth,w.innerHeight],color:c.backgroundColor,gradient:c.backgroundImage,rect:[r.x,r.y,r.width,r.height],rootCard:w.getComputedStyle(d.documentElement).getPropertyValue("--responsive-card").trim(),rootToken:w.getComputedStyle(d.documentElement).getPropertyValue("--te-app-bg").trim()}})()');
     for(const [group,css] of ${JSON.stringify([['width', basic], ['logic', logical]])}){
       await part('card');await toolbarMore();await input('[aria-label="调整分组"]','高级 CSS');await input('[aria-label="高级 CSS"]',css,'input');await saved(p=>p.css===css);await close();
       for(const width of [640,1180,1600]){
         await toolbarMore();await button('预览选项');await input('[aria-label="预览宽度"]',String(width));await close();await sleep(750);
         const name=group+'-'+width,state=await shot(name),computed=await detail();
         const color=width===640?'rgb(238, 113, 135)':width===1600?'rgb(90, 181, 203)':'rgb(237, 245, 245)';
         assert.equal(computed.color,color);assert.deepEqual(computed.viewport,[width,760]);
         cases.push({name,width,project:state.stored,computed});
       }
     }
     await dock('保存项目');await saved(p=>p.css===${JSON.stringify(logical)});
     await dock('整窗试用');await wait('document.getElementById("workshop-trial")');
     for(const [name,width,height,color] of [['root-portrait',760,760,'#ee7187'],['root-wide',1600,760,'#5ab5cb'],['root-low',1180,700,'#edf5f5'],['root-portrait-back',760,760,'#ee7187']]){
       win.setContentSize(width,height);await sleep(750);await shot(name);
       const computed=await js('(()=>{const r=document.documentElement,c=getComputedStyle(r),menu=document.querySelector(".side-menu");return{viewport:[innerWidth,innerHeight],rootToken:c.getPropertyValue("--te-app-bg").trim(),navigation:c.getPropertyValue("--te-navigation-bg").trim(),menu:menu&&getComputedStyle(menu).backgroundColor}})()');
       assert.deepEqual(computed.viewport,[width,height]);assert.equal(computed.rootToken,color);assert.equal(computed.navigation,color);
       rootCases.push({name,width,height,color,computed});
     }
     await button('退出主题试用 · Esc');await wait('!document.getElementById("workshop-trial")');
     win.setContentSize(1264,727);await sleep(500);
     fs.writeFileSync(file('media-cases.json'),JSON.stringify({cases,rootCases},null,2));checks.mediaPreviewAndRootResize=true;
` + exercise.slice(end)
fs.writeFileSync(path.join(output, 'advanced-exercise.cjs'), exercise)
const req = createRequire(path.join(source, 'package.json'))
const env = { ...process.env, NODE_PATH: path.join(source, 'node_modules'), TWILIGHT_GPUI_DEFAULT_HOME_PROBE: 'library' }
delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs'), '--toolbar-declared'], { cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 180000 })
const result = JSON.parse(fs.readFileSync(path.join(output, 'media-cases.json')))
if (result.cases.length !== 6 || result.rootCases.length !== 4) throw Error('Incomplete original media contract cases')
console.log('Saved 6 original preview and 4 root-window media cases')
