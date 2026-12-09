'use strict'
const fs = require('node:fs'), path = require('node:path')
const { createRequire } = require('node:module'), { execFileSync } = require('node:child_process')
const [source, base, output] = process.argv.slice(2, 5).map(value => path.resolve(value))
fs.mkdirSync(path.dirname(output), { recursive: true }); fs.mkdirSync(output)
for (const name of ['service.cjs', 'tracks.json', 'workshop-service.cjs', 'capture.cjs', 'compiler.cjs', 'album-services.cjs', 'base-project.json', 'album-exercise.cjs', 'gpui-workshop-blur-checker.json']) fs.copyFileSync(path.join(base, name), path.join(output, name))
const cases = JSON.parse(fs.readFileSync(process.argv[5] || path.join(__dirname, 'fixtures/gpui-streaming-css-cases.json'), 'utf8'))
for (const item of cases) {
  if (![640, 760, 1180, 1600].includes(item.width)) throw new Error(`Workshop has no preview width ${item.width}: ${item.name}`)
}
function inspect() {
  const frame = document.querySelector('.appearance-window-preview iframe'), w = frame.contentWindow, d = frame.contentDocument
  const describe = element => {
    const style = w.getComputedStyle(element), box = element.getBoundingClientRect()
    return { tag: element.tagName.toLowerCase(), classes: element.className, text: element.textContent.trim(), rect: [box.x, box.y, box.width, box.height], color: style.color, background: style.backgroundColor, image: style.backgroundImage, border: style.borderTopColor, borderWidth: style.borderTopWidth, radius: style.borderTopLeftRadius, font: style.fontSize, weight: style.fontWeight, family: style.fontFamily, lineHeight: style.lineHeight, tracking: style.letterSpacing, padding: style.padding, margin: style.margin, gap: style.gap, columns: style.gridTemplateColumns, shadow: style.boxShadow, opacity: style.opacity, transform: style.transform, outline: style.outline, display: style.display, disabled: element.disabled ?? null, inert: !!element.closest('[inert]') }
  }
  const selectors = ['.streaming-page', '.streaming-content', '.music-home', '.music-content', '.music-hero', '.music-hero-copy', '.music-eyebrow', '.music-hero h2', '.music-hero-description', '.music-hero-actions', '.music-primary', '.music-hero-open', '.music-hero-foot', '.music-artwork', '.music-orbit', '.music-record', '.music-record i', '.music-track-section', '.music-section-head', '.music-section-head h2', '.music-section-head h2 span', '.music-track-grid', '.music-track', '.music-track-number', '.music-track-cover', '.music-track-cover img', '.music-track-meta', '.music-track-meta strong', '.music-track-meta>span', '.music-track-duration', '.music-playlists', '.music-feature-empty', '.detail-stage', '.stage-hero', '.stage-cover-frame', '.stage-cover', '.stage-cover-ring', '.stage-copy', '.stage-kicker', '.stage-kicker-text', '.stage-kicker-meta', '.stage-title', '.stage-meta-row', '.stage-chip', '.stage-actions', '.stage-btn-primary', '.stage-btn-ghost', '.track-tools', '.track-search', '.track-search input', '.track-count', '.track-tool-actions', '.track-tool-actions button', '.track-tool-actions select', '.stage-empty', '.stage-list', '.stage-list-head', '.stage-rows', '.stage-row', '.row-play-btn', '.row-index-num', '.col-title', '.row-cover', '.row-title', '.row-artist', '.row-like', '.col-album', '.col-time']
  return { tone: d.documentElement.dataset.theme, viewport: [w.innerWidth, w.innerHeight], surface: d.querySelector('.appearance-preview-scene')?.dataset.workshopSurface, state: d.querySelector('.appearance-preview-scene')?.dataset.workshopState, nodes: Object.fromEntries(selectors.map(selector => [selector, [...d.querySelectorAll(selector)].map(describe)])) }
}
let exercise = fs.readFileSync(path.join(__dirname, 'fixtures/gpui-appearance-toolbar.cjs'), 'utf8')
const prepareStart = exercise.indexOf('exports.prepareProject='), prepareEnd = exercise.indexOf('exports.run=', prepareStart)
if (prepareStart < 0 || prepareEnd < 0) throw Error('Workshop fixture preparation contract moved')
exercise = exercise.slice(0, prepareStart) + `exports.create=(...args)=>require('./album-exercise.cjs').create(...args);\nexports.prepareProject=p=>{p.name='流媒体组件CSS';p.base.css='';p.base.structured=undefined;p.base.editor=undefined;p.base.variables={};p.editor=undefined;p.tokens={pureWhite:{},dark:{}};p.values={pureWhite:{},dark:{}};p.css='';return p};\n\n` + exercise.slice(prepareEnd)
const start = exercise.indexOf("   }else{\n     await part('inner-panel');"), end = exercise.indexOf('\n   }\n   assert.equal', start)
if (start < 0 || end < start) throw Error('Workshop fixture exercise contract moved')
exercise = exercise.slice(0, start) + `   }else{
     const records=[];
     for(const item of ${JSON.stringify(cases)}){
       await part('inner-panel');await toolbarMore();await input('[aria-label="调整分组"]','高级 CSS');await input('[aria-label="高级 CSS"]',item.css,'input');await saved(p=>p.css===item.css);await close();
       await toolbarMore();await button('预览选项');await input('[aria-label="页面"]',item.surface);await input('[aria-label="预览宽度"]',String(item.width));await input('[aria-label="预览状态"]',item.state);await close();await sleep(700);await click('[data-creator-part="overview"]');
       const actualTone=await js('document.querySelector(".appearance-window-preview iframe").contentDocument.documentElement.dataset.theme');
       if(actualTone!==(item.tone||'pureWhite')){await click('[data-dock-action="preview-tone"]');await sleep(650)}
       win.webContents.sendInputEvent({type:'mouseMove',x:10,y:20});await sleep(180);
       const computed=await js('('+${JSON.stringify(inspect.toString())}+')()');
       assert.equal(computed.viewport[0],item.width);assert.equal(computed.tone,item.tone||'pureWhite');assert.equal(computed.surface,item.surface);assert.equal(computed.state,item.state);
       const rows=computed.nodes[item.surface==='streaming'?'.music-track':'.stage-row'];
       assert.equal(rows.length===0,item.state==='empty');assert(rows.every(row=>row.inert),'original Workshop stream content must stay inert');
       const capture=await shot(item.name);records.push({...item,computed,project:capture.stored});
       fs.writeFileSync(file('streaming-css-cases.json'),JSON.stringify(records,null,2));
     }
     checks.streamingCssSource=true;
` + exercise.slice(end)
fs.writeFileSync(path.join(output, 'advanced-exercise.cjs'), exercise)
const req = createRequire(path.join(source, 'package.json')), env = { ...process.env, NODE_PATH: path.join(source, 'node_modules'), TWILIGHT_GPUI_DEFAULT_HOME_PROBE: 'library' }
delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs'), '--toolbar-declared'], { cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 480000 })
