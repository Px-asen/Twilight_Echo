'use strict'
// Exercise the original Workshop editor through its real saved CSS values.
const fs = require('node:fs'), path = require('node:path')
const { createRequire } = require('node:module'), { execFileSync } = require('node:child_process')
const [source, base, output] = process.argv.slice(2, 5).map(p => path.resolve(p))
fs.mkdirSync(output, { recursive: false })
for (const name of ['service.cjs', 'tracks.json', 'workshop-service.cjs', 'capture.cjs', 'gpui-workshop-blur-checker.json']) fs.copyFileSync(path.join(base, name), path.join(output, name))
let exercise = fs.readFileSync(path.join(__dirname, 'fixtures/gpui-appearance-toolbar.cjs'), 'utf8')
const start = exercise.indexOf("   }else{\n     await part('inner-panel');")
const end = exercise.indexOf('\n   }\n   assert.equal', start)
if (start < 0 || end < start) throw Error('Original editor fixture markers changed')
const cases = [
  ['color-only-none', 'background-color:rgba(248,252,250,.45)', 'none'],
  ['color-only-blur', 'background-color:rgba(248,252,250,.45)', 'blur(12px)'],
  ['explicit-none', 'background-color:rgba(248,252,250,.45);background-image:none', 'none'],
  ['explicit-none-blur', 'background-color:rgba(248,252,250,.45);background-image:none', 'blur(12px)'],
  ['shorthand', 'background:rgba(248,252,250,.45)', 'none'],
  ['shorthand-blur', 'background:rgba(248,252,250,.45)', 'blur(12px)'],
  ['authored-gradient', 'background-color:rgba(248,252,250,.45);background-image:linear-gradient(115deg,transparent,rgba(225,40,80,.18))', 'none'],
  ['baseline-image-geometry', 'background-color:rgba(248,252,250,.45);background-size:50% 100%;background-repeat:no-repeat;background-position:center', 'none']
]
exercise = exercise.slice(0, start) + `   }else{
     await part('inner-panel');await input('[aria-label="当前颜色对象"]','control:paper');
     await input('[data-workshop-direct-color]','#345678','input');await saved(p=>p.values.pureWhite.paper?.includes('52'));
     await click('[data-workshop-direct-import]');await saved(p=>p.assets?.some(a=>a.id==='toolbar-imported'));
     await click('[data-workshop-direct-import]');await saved(p=>p.assets?.some(a=>a.id==='toolbar-blur-checker'));
     const cases=${JSON.stringify(cases)},inputs=[];
     for(const [name,declarations,material] of cases){
       const css='.feature-card{'+declarations.split(';').map(d=>d+'!important').join(';')+'}';
       await part('card');await toolbarMore();await input('[aria-label="调整分组"]','高级 CSS');await input('[aria-label="高级 CSS"]',css,'input');await saved(p=>p.css===css);await close();
       await input('[data-workshop-direct-material]',material);await saved(p=>p.values.pureWhite['card-material']===material);
       await dock('保存项目');const state=await shot(name);assert.equal(state.specimen['.feature-card'].filter,material);
       inputs.push({name,tone:'pureWhite',project:state.stored,computed:state.specimen['.feature-card']});
     }
     fs.writeFileSync(file('cases.json'),JSON.stringify(inputs,null,2));checks.savedBackgroundLonghands=true;
` + exercise.slice(end)
fs.writeFileSync(path.join(output, 'advanced-exercise.cjs'), exercise)
const req = createRequire(path.join(source, 'package.json'))
const env = { ...process.env, NODE_PATH: path.join(source, 'node_modules'), TWILIGHT_GPUI_DEFAULT_HOME_PROBE: 'library' }
delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs'), '--toolbar-declared'], { cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 120000 })
const result = JSON.parse(fs.readFileSync(path.join(output, 'cases.json')))
if (result.length !== cases.length) throw Error('Incomplete original background contract cases')
console.log('Saved ' + result.length + ' original card background cases')
