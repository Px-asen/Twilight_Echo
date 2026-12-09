'use strict'
// Real Workshop edits establish named/anonymous content-box conditions.
const fs = require('node:fs'), path = require('node:path')
const { createRequire } = require('node:module'), { execFileSync } = require('node:child_process')
const [source, base, output] = process.argv.slice(2, 5).map(p => path.resolve(p))
fs.mkdirSync(path.dirname(output), { recursive: true }); fs.mkdirSync(output)
for (const name of ['service.cjs', 'tracks.json', 'workshop-service.cjs', 'capture.cjs', 'gpui-workshop-blur-checker.json']) fs.copyFileSync(path.join(base, name), path.join(output, name))
const basic = '.feature-card{background-color:#edf5f5!important}@container dashboard (max-width:800px){.feature-card{background-color:#ee7187!important}}@container dashboard (min-width:1180px){.feature-card{background-color:#5ab5cb!important}}@container dashboard (min-width:1200px){.feature-card{background-color:#ff0000!important}}@container missing (min-width:0px){.feature-card{background-color:#ff0000!important}}@media(min-width:1400px){@container dashboard (max-width:1300px){.feature-card{border-color:#9560d0!important}}}'
const cases = [
  ...[640, 1180, 1600].map(width => ({ name: 'content-' + width, width, css: basic, card: width === 640 ? 'rgb(238, 113, 135)' : width === 1600 ? 'rgb(90, 181, 203)' : 'rgb(237, 245, 245)' })),
  { name: 'nearest-and-self', width: 1180, css: '.feature-card{container:card / inline-size;width:600px!important;background-color:#edf5f5!important}.hero-title{color:#112233!important;background-color:transparent!important}@container (max-width:650px){.feature-card{background-color:red!important}.hero-title{color:#ee7187!important}}@container dashboard (min-width:800px){.hero-title{background-color:#5ab5cb!important}}@container missing (min-width:0px){.hero-title{color:red!important}}', card: 'rgb(237, 245, 245)', title: 'rgb(238, 113, 135)', titleBackground: 'rgb(90, 181, 203)' },
  { name: 'font-14', width: 1180, css: '.home-inner{font-size:14px!important}.feature-card{background-color:#edf5f5!important}@container dashboard (max-width:60em){.feature-card{background-color:#ee7187!important}}', card: 'rgb(237, 245, 245)' },
  { name: 'font-20', width: 1180, css: '.home-inner{font-size:20px!important}.feature-card{background-color:#edf5f5!important}@container dashboard (max-width:60em){.feature-card{background-color:#ee7187!important}}', card: 'rgb(238, 113, 135)' },
  { name: 'root-rem', width: 1180, css: 'html:root{font-size:10px!important}.feature-card{background-color:#edf5f5!important}@container dashboard (min-width:100rem){.feature-card{background-color:#5ab5cb!important}}', card: 'rgb(90, 181, 203)' },
  { name: 'inline-axis-no-height', width: 1180, css: '.feature-card{background-color:#edf5f5!important}@container dashboard (min-height:1px){.feature-card{background-color:red!important}}@container dashboard (min-inline-size:1000px){.feature-card{border-color:#9560d0!important}}', card: 'rgb(237, 245, 245)' },
  { name: 'size-height', width: 1180, css: '.home-inner{container-type:size!important;height:600px!important;padding:40px!important; border:10px solid transparent!important}.feature-card{background-color:#edf5f5!important}@container dashboard (min-height:500px) and (max-height:500px){.feature-card{background-color:#ee7187!important}}@container dashboard (min-height:501px){.feature-card{background-color:red!important}}', card: 'rgb(238, 113, 135)' },
  { name: 'nested-containers', width: 1180, css: '.feature-card{container:card / inline-size;width:600px!important}.hero-title{color:#112233!important}@container dashboard (min-width:1000px){@container card (max-width:650px){.hero-title{color:#ee7187!important}}}', title: 'rgb(238, 113, 135)' },
  { name: 'style-custom', width: 1180, css: '.home-inner{--container-state:expanded}.feature-card{background-color:#edf5f5!important}@container dashboard style(--container-state:expanded){.feature-card{background-color:#5ab5cb!important}}', card: 'rgb(90, 181, 203)' }
]
// Fail before opening Electron if an authoring fixture is rejected by the same
// original diagnostic service that gates live trial and installation.
const { diagnoseWorkshopProject } = require(path.join(base, 'workshop-service.cjs'))
const seed = JSON.parse(fs.readFileSync(path.join(base, 'media-cases.json'))).cases[0].project
for (const item of cases) {
  const report = diagnoseWorkshopProject({ ...seed, css: item.css })
  if (report.errors) throw Error(item.name + ': ' + JSON.stringify(report.diagnostics))
}
let exercise = fs.readFileSync(path.join(__dirname, 'fixtures/gpui-appearance-toolbar.cjs'), 'utf8')
const start = exercise.indexOf("   }else{\n     await part('inner-panel');"), end = exercise.indexOf('\n   }\n   assert.equal', start)
if (start < 0 || end < start) throw Error('Reference fixture markers changed')
exercise = exercise.slice(0, start) + `   }else{
     const cases=${JSON.stringify(cases)},records=[];
     for(const item of cases){
       await part('card');await toolbarMore();await input('[aria-label="调整分组"]','高级 CSS');await input('[aria-label="高级 CSS"]',item.css,'input');await saved(p=>p.css===item.css);await close();
       await toolbarMore();await button('预览选项');await input('[aria-label="预览宽度"]',String(item.width));await close();await sleep(800);
       const state=await shot(item.name);
       const computed=await js('(()=>{const f=document.querySelector(".appearance-window-preview iframe"),w=f.contentWindow,d=f.contentDocument;const desc=e=>{if(!e)return null;const c=w.getComputedStyle(e),r=e.getBoundingClientRect();return{classes:e.className,color:c.color,background:c.backgroundColor,border:c.borderTopColor,rect:[r.x,r.y,r.width,r.height],padding:[c.paddingTop,c.paddingRight,c.paddingBottom,c.paddingLeft],borderWidths:[c.borderTopWidth,c.borderRightWidth,c.borderBottomWidth,c.borderLeftWidth],name:c.containerName,type:c.containerType,font:c.fontSize,writingMode:c.writingMode,custom:c.getPropertyValue("--container-state").trim()}};return{viewport:[w.innerWidth,w.innerHeight],rootFont:w.getComputedStyle(d.documentElement).fontSize,container:desc(d.querySelector(".home-inner")),card:desc(d.querySelector(".feature-card")),title:desc(d.querySelector(".hero-title")),trialDisabled:[...document.querySelectorAll(".appearance-creation-actions button")].find(e=>e.textContent.trim()==="整窗试用")?.disabled}})()');
       records.push({...item,computed,project:state.stored});fs.writeFileSync(file('container-cases.json'),JSON.stringify(records,null,2));
       if(item.card)assert.equal(computed.card.background,item.card,item.name);if(item.title)assert.equal(computed.title.color,item.title,item.name);if(item.titleBackground)assert.equal(computed.title.background,item.titleBackground,item.name);
       assert.equal(computed.trialDisabled,false,item.name+' original entry rejected CSS');
     }
     await dock('整窗试用');await wait('document.getElementById("workshop-trial")');await button('退出主题试用 · Esc');await wait('!document.getElementById("workshop-trial")');checks.containerContracts=true;
` + exercise.slice(end)
fs.writeFileSync(path.join(output, 'advanced-exercise.cjs'), exercise)
const req = createRequire(path.join(source, 'package.json')), env = { ...process.env, NODE_PATH: path.join(source, 'node_modules'), TWILIGHT_GPUI_DEFAULT_HOME_PROBE: 'library' }
delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs'), '--toolbar-declared'], { cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 210000 })
console.log('Original container cases: ' + cases.length)
