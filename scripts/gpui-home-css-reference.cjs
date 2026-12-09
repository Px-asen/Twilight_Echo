'use strict'
const fs = require('node:fs'), path = require('node:path')
const { createRequire } = require('node:module'), { execFileSync } = require('node:child_process')
const [source, base, output] = process.argv.slice(2, 5).map(p => path.resolve(p))
fs.mkdirSync(path.dirname(output), { recursive: true }); fs.mkdirSync(output)
for (const name of ['service.cjs', 'tracks.json', 'workshop-service.cjs', 'capture.cjs', 'gpui-workshop-blur-checker.json']) fs.copyFileSync(path.join(base, name), path.join(output, name))
const cases = process.argv[5] ? JSON.parse(fs.readFileSync(path.resolve(process.argv[5]),'utf8')) : [
  { name: 'baseline', width: 1180, css: '' },
  { name: 'normal-loses', width: 1180, css: '.hero-title{color:#c32062;font-size:21px}.feature-card{background-color:#edb6c5;border-radius:8px}' },
  { name: 'ancestor-and-tag', width: 1180, css: '.home.dashboard-wrapper h2.hero-title{color:#28564e!important;background-color:#d9ebe4!important}.home h1.hero-title{color:#e60000!important}.home .hero-artist{color:#864467!important}' },
  { name: 'variables', width: 1180, css: '.home{--home-ink:#28564e!important;--home-muted:#864467!important;--home-card:#e4eee8!important;--home-line:#87a996!important;--home-radius-lg:12px!important;--home-accent:#ad5a90!important}' },
  { name: 'local-variable', width: 1180, css: '.home{--home-ink:#28564e!important}.hero-copy{--home-ink:#78466c!important}.hero-track-info{background-color:#e8dfed!important}.hero-meta .hero-album{color:#a06632!important}.hero-audio-meta{color:#476591!important;border-color:#91aac8!important}' },
  { name: 'type-and-spacing', width: 1180, css: '.home h2.hero-title{font-size:30px!important;line-height:1.4!important;letter-spacing:1px!important}.hero-eyebrow{color:#876531!important}.hero-copy .hero-artist{font-size:16px!important}.hero-meta{margin-top:12px!important}' },
  { name: 'narrow-ancestry', width: 640, css: '.home .hero-inner{background-color:#edf5f5!important}.home .hero-copy h2{color:#28564e!important}.masthead-title{color:#864467!important}' },
  { name: 'restored', width: 1180, css: '' }
]
let exercise = fs.readFileSync(path.join(__dirname, 'fixtures/gpui-appearance-toolbar.cjs'), 'utf8')
const prepareStart = exercise.indexOf('exports.prepareProject='), prepareEnd = exercise.indexOf('exports.run=', prepareStart)
if (prepareStart < 0 || prepareEnd < 0) throw Error('Original project fixture contract moved')
exercise = exercise.slice(0, prepareStart) + `exports.prepareProject=p=>{p.name='首页CSS入口';p.base.css='';p.base.structured=undefined;p.base.editor=undefined;p.base.variables={};p.editor=undefined;p.tokens={pureWhite:{},dark:{}};p.values={pureWhite:{},dark:{}};p.css='';return p};\n\n` + exercise.slice(prepareEnd)
const start = exercise.indexOf("   }else{\n     await part('inner-panel');"), end = exercise.indexOf('\n   }\n   assert.equal', start)
if (start < 0 || end < start) throw Error('Original exercise contract moved')
exercise = exercise.slice(0, start) + `   }else{
     const cases=${JSON.stringify(cases)},records=[];
     for(const item of cases){
       await part('card');await toolbarMore();await input('[aria-label="调整分组"]','高级 CSS');await input('[aria-label="高级 CSS"]',item.css,'input');await saved(p=>p.css===item.css);await close();
       await toolbarMore();await button('预览选项');await input('[aria-label="预览宽度"]',String(item.width));await input('[aria-label="预览状态"]',item.state||'normal');await close();await sleep(650);await click('[data-creator-part="overview"]');
       const state=await shot(item.name);
       const computed=await js('('+${JSON.stringify((() => {
         const f = document.querySelector('.appearance-window-preview iframe'), w = f.contentWindow, d = f.contentDocument
         const desc = e => { if (!e) return null; const c = w.getComputedStyle(e), r = e.getBoundingClientRect(); return {tag:e.tagName.toLowerCase(),classes:e.className,rect:[r.x,r.y,r.width,r.height],color:c.color,background:c.backgroundColor,image:c.backgroundImage,border:c.borderTopColor,radius:c.borderTopLeftRadius,font:c.fontSize,fontWeight:c.fontWeight,lineHeight:c.lineHeight,tracking:c.letterSpacing,padding:c.padding,margin:c.margin,ink:c.getPropertyValue('--home-ink').trim()} }
         return {viewport:[w.innerWidth,w.innerHeight],nodes:Object.fromEntries(['home','home-inner','masthead','masthead-copy','masthead-kicker','masthead-title','feature-card','hero-inner','hero-copy','hero-eyebrow','hero-track-info','hero-title','hero-artist','hero-meta','hero-album','hero-audio-meta','hero-actions','transport-play','transport-play-label','hero-secondary','empty-stage','empty-badge','empty-title','empty-cta','empty-cta-content','empty-chips'].map(name=>[name,desc(d.querySelector('.'+name))]))}
       }).toString())}+')()');
       assert.equal(computed.nodes[item.state==='empty'?'empty-title':'hero-title'].tag,'h2');assert(computed.nodes.home.classes.includes('dashboard-wrapper'));
       records.push({...item,computed,project:state.stored});fs.writeFileSync(file('home-css-cases.json'),JSON.stringify(records,null,2));
     }
     checks.homeCssSource=true;
` + exercise.slice(end)
fs.writeFileSync(path.join(output, 'advanced-exercise.cjs'), exercise)
const req = createRequire(path.join(source, 'package.json')), env = { ...process.env, NODE_PATH: path.join(source, 'node_modules'), TWILIGHT_GPUI_DEFAULT_HOME_PROBE: 'library' }
delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs'), '--toolbar-declared'], { cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 210000 })
