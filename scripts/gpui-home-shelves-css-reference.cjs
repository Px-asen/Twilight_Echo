'use strict'
const fs = require('node:fs'), path = require('node:path')
const { createRequire } = require('node:module'), { execFileSync } = require('node:child_process')
const [source, base, output] = process.argv.slice(2, 5).map(p => path.resolve(p))
const req = createRequire(path.join(source, 'package.json'))
req.resolve('css-tree')
fs.mkdirSync(path.dirname(output), { recursive: true }); fs.mkdirSync(output)
for (const name of ['service.cjs', 'tracks.json', 'workshop-service.cjs', 'gpui-workshop-blur-checker.json']) fs.copyFileSync(path.join(base, name), path.join(output, name))
let host = fs.readFileSync(path.join(base, 'capture.cjs'), 'utf8').replaceAll('\r\n', '\n')
if (!host.startsWith("'use strict'\n")) throw Error('Original shell bootstrap contract moved')
// Electron does not initialize NODE_PATH for an entry point copied to another
// drive. Refresh it before any copied service loads its external dependencies.
host = host.replace("'use strict'", "'use strict'\nprocess.env.NODE_PATH = " + JSON.stringify(path.join(source, 'node_modules')) + "; require('node:module').Module._initPaths()")
fs.writeFileSync(path.join(output, 'capture.cjs'), host)
const cases = JSON.parse(fs.readFileSync(process.argv[5] || path.join(__dirname, 'fixtures/gpui-home-shelves-css-cases.json'), 'utf8'))
// This function runs in the original iframe; snapshots retain all occurrences,
// including today's/future/blank cells and each actual row's inline bar width.
function inspect() {
  const frame = document.querySelector('.appearance-window-preview iframe'), w = frame.contentWindow, d = frame.contentDocument
  const desc = e => {
    const s = w.getComputedStyle(e), r = e.getBoundingClientRect()
    return { tag: e.tagName.toLowerCase(), classes: e.className, text: e.textContent.trim(), rect: [r.x, r.y, r.width, r.height], color: s.color, background: s.backgroundColor, image: s.backgroundImage, border: s.borderTopColor, radius: s.borderTopLeftRadius, font: s.fontSize, weight: s.fontWeight, lineHeight: s.lineHeight, tracking: s.letterSpacing, padding: s.padding, margin: s.margin, gap: s.gap, columns: s.gridTemplateColumns, shadow: s.boxShadow, opacity: s.opacity, transform: s.transform, outline: s.outline, disabled: e.disabled ?? null, hover: e.matches(':hover'), focus: e.matches(':focus-visible') }
  }
  const selectors = ['.content-block', '.block-head', '.block-copy', '.block-copy h3', '.block-more', '.fresh-grid', '.fresh-tile', '.fresh-cover', '.fresh-cover img', '.fresh-format', '.fresh-play', '.fresh-name', '.fresh-artist', '.footprint-grid', '.chart-panel', '.panel-head', '.panel-kicker', '.panel-head small', '.chart-list', '.chart-row', '.chart-rank', '.chart-cover', '.chart-meta', '.chart-title', '.chart-sub', '.chart-bar', '.chart-bar span', '.chart-plays', '.cal-panel', '.cal-nav', '.cal-nav-btn', '.cal-month', '.cal-weekdays', '.cal-weekdays span', '.cal-grid', '.cal-cell', '.cal-foot', '.cal-summary', '.cal-legend', '.cal-legend i', '.gallery-grid', '.gallery-tile', '.gallery-cover', '.gallery-cover img', '.gallery-scrim', '.gallery-count', '.gallery-play', '.gallery-name', '.gallery-artist']
  return { tone: d.documentElement.dataset.theme, viewport: [w.innerWidth, w.innerHeight], scrollTop: d.querySelector('.home').scrollTop, nodes: Object.fromEntries(selectors.map(selector => [selector, [...d.querySelectorAll(selector)].map(desc)])) }
}
let exercise = fs.readFileSync(path.join(__dirname, 'fixtures/gpui-appearance-toolbar.cjs'), 'utf8')
const prepareStart = exercise.indexOf('exports.prepareProject='), prepareEnd = exercise.indexOf('exports.run=', prepareStart)
if (prepareStart < 0 || prepareEnd < 0) throw Error('Original project fixture contract moved')
exercise = exercise.slice(0, prepareStart) + `exports.prepareProject=p=>{p.name='首页下半区CSS';p.base.css='';p.base.structured=undefined;p.base.editor=undefined;p.base.variables={};p.editor=undefined;p.tokens={pureWhite:{},dark:{}};p.values={pureWhite:{},dark:{}};p.css='';return p};\n\n` + exercise.slice(prepareEnd)
const start = exercise.indexOf("   }else{\n     await part('inner-panel');"), end = exercise.indexOf('\n   }\n   assert.equal', start)
if (start < 0 || end < start) throw Error('Original exercise contract moved')
exercise = exercise.slice(0, start) + `   }else{
     const records=[];
     for(const item of ${JSON.stringify(cases)}){
       await part('card');await toolbarMore();await input('[aria-label="调整分组"]','高级 CSS');await input('[aria-label="高级 CSS"]',item.css,'input');await saved(p=>p.css===item.css);await close();
       await toolbarMore();await button('预览选项');await input('[aria-label="预览宽度"]',String(item.width));await input('[aria-label="预览状态"]','normal');await close();await sleep(600);await click('[data-creator-part="overview"]');
       const actualTone=await js('document.querySelector(".appearance-window-preview iframe").contentDocument.documentElement.dataset.theme');
       if(actualTone!==(item.tone||'pureWhite')){await click('[data-dock-action="preview-tone"]');await sleep(650)}
       const selector={recent:'.content-block:has(.fresh-grid)',footprint:'.footprint-grid',calendar:'.cal-panel',gallery:'.content-block:has(.fresh-grid)'}[item.target];
       await js('(()=>{const f=document.querySelector(".appearance-window-preview iframe"),d=f.contentDocument;const e=d.querySelector('+JSON.stringify(selector)+');if(!e)throw Error("missing shelf "+'+JSON.stringify(selector)+');d.querySelector(".home").scrollTop+=e.getBoundingClientRect().top-80;})()');await sleep(450);
       if(item.hover&&item.target!=='gallery'){const p=await js('(()=>{const f=document.querySelector(".appearance-window-preview iframe"),e=f.contentDocument.querySelector('+JSON.stringify(item.hover)+'),r=e.getBoundingClientRect(),b=f.getBoundingClientRect();return{x:Math.round(b.x+(r.x+r.width/2)*b.width/f.clientWidth),y:Math.round(b.y+(r.y+r.height/2)*b.height/f.clientHeight)}})()');win.webContents.sendInputEvent({type:'mouseMove',...p});await sleep(500)}else{win.webContents.sendInputEvent({type:'mouseMove',x:10,y:20});await sleep(160)}
       const computed=await js('('+${JSON.stringify(inspect.toString())}+')()');
       assert.equal(computed.viewport[0],item.width,'actual original iframe width');assert.equal(computed.tone,item.tone||'pureWhite','actual original iframe tone');
       const hoverSelector={recent:'.fresh-tile',footprint:'.chart-row',calendar:'.cal-cell',gallery:'.gallery-tile'}[item.target];
       const previewHoverObserved=!!item.hover&&computed.nodes[hoverSelector].some(n=>n.hover);
       assert(computed.nodes['.fresh-tile'].length>0);assert(computed.nodes['.cal-nav-btn'].some(e=>e.disabled));assert.equal(computed.nodes['.gallery-tile'].length,0,'original previewTracks deliberately omits albumShelf');
       const state=await shot(item.name);records.push({...item,computed,project:state.stored,previewHoverObserved,previewInput:item.hover&&!previewHoverObserved?'editor canvas intercepts pointer; production must exercise actual hover':'observed'});
       fs.writeFileSync(file('home-shelves-css-cases.json'),JSON.stringify(records,null,2));
     }
     checks.homeShelvesCssSource=true;
` + exercise.slice(end)
fs.writeFileSync(path.join(output, 'advanced-exercise.cjs'), exercise)
const env = { ...process.env, NODE_PATH: path.join(source, 'node_modules'), TWILIGHT_GPUI_DEFAULT_HOME_PROBE: 'library' }
delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs'), '--toolbar-declared'], { cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 360000 })
