'use strict'
const fs = require('node:fs'), path = require('node:path'), { createRequire } = require('node:module'), { execFileSync } = require('node:child_process')
const [source, base, casesFile, output] = process.argv.slice(2, 6).map(p => path.resolve(p))
fs.mkdirSync(path.dirname(output), { recursive: true }); fs.mkdirSync(output)
for (const name of ['service.cjs', 'tracks.json']) fs.copyFileSync(path.join(base, name), path.join(output, name))
fs.copyFileSync(path.join(__dirname, 'fixtures/gpui-home-shelves-electron.cjs'), path.join(output, 'shelves.cjs'))
const cases = JSON.parse(fs.readFileSync(casesFile, 'utf8'))
let host = fs.readFileSync(path.join(__dirname, 'fixtures/gpui-preset-shell-electron.cjs'), 'utf8')
host = host.replace("if (defaultHome === 'shelves')", "if (defaultHome === 'library')")
host = host.replace("win.loadFile(file('bundle/fixture.html'))", 'win.loadFile(' + JSON.stringify(path.join(base, 'bundle/fixture.html')) + ')')
const marker = "await js('document.fonts.ready.then(()=>true)')"
if (!host.includes(marker)) throw Error('Original Home fixture entry moved')
function inspect() {
  const desc = e => { const r = e.getBoundingClientRect(), s = getComputedStyle(e); return { tag: e.tagName.toLowerCase(), classes: e.className, text: e.textContent.trim(), rect: [r.x, r.y, r.width, r.height], color: s.color, background: s.backgroundColor, image: s.backgroundImage, border: s.borderTopColor, radius: s.borderTopLeftRadius, font: s.fontSize, weight: s.fontWeight, lineHeight: s.lineHeight, tracking: s.letterSpacing, padding: s.padding, margin: s.margin, gap: s.gap, columns: s.gridTemplateColumns, shadow: s.boxShadow, opacity: s.opacity, transform: s.transform, outline: s.outline, disabled: e.disabled ?? null, hover: e.matches(':hover'), focus: e.matches(':focus-visible') } }
  const selectors = ['.content-block', '.block-head', '.block-copy', '.block-copy h3', '.block-more', '.fresh-grid', '.fresh-tile', '.fresh-cover', '.fresh-cover img', '.fresh-format', '.fresh-play', '.fresh-name', '.fresh-artist', '.footprint-grid', '.chart-panel', '.panel-head', '.panel-kicker', '.panel-head small', '.chart-list', '.chart-row', '.chart-rank', '.chart-cover', '.chart-meta', '.chart-title', '.chart-sub', '.chart-bar', '.chart-bar span', '.chart-plays', '.cal-panel', '.cal-nav', '.cal-nav-btn', '.cal-month', '.cal-weekdays', '.cal-weekdays span', '.cal-grid', '.cal-cell', '.cal-foot', '.cal-summary', '.cal-legend', '.cal-legend i', '.gallery-grid', '.gallery-tile', '.gallery-cover', '.gallery-cover img', '.gallery-scrim', '.gallery-count', '.gallery-play', '.gallery-name', '.gallery-artist']
  return { viewport: [innerWidth, innerHeight], scrollTop: document.querySelector('.home').scrollTop, nodes: Object.fromEntries(selectors.map(selector => [selector, [...document.querySelectorAll(selector)].map(desc)])) }
}
host = host.replace(marker, `${marker};
const records=[];
await js('window.shellWire("settings.update",{playerBar:{mode:"standard",modeSource:"user",visibility:"visible"}}).then(window.compactFixture.settings)');
if(await js('document.querySelector(".side-menu")?.classList.contains("open")')){await js('document.querySelector(".menu-btn").click()');await sleep(300)}
for(const item of ${JSON.stringify(cases)}){
 await js('window.shellWire("switchTone",'+JSON.stringify(item.tone||'pureWhite')+').then(window.compactFixture.settings)');
 win.setContentSize(item.width,900);
 await js('(()=>{let s=document.getElementById("home-shelves-author");if(!s){s=document.createElement("style");s.id="home-shelves-author";document.head.append(s)}s.textContent='+JSON.stringify(item.css)+'})()');await sleep(500);
 const selector={recent:'.content-block:has(.fresh-grid)',footprint:'.footprint-grid',calendar:'.cal-panel',gallery:'.gallery-grid'}[item.target];
 await js('(()=>{const e=document.querySelector('+JSON.stringify(selector)+');if(!e)throw Error("missing production shelf");document.querySelector(".home").scrollTop+=e.getBoundingClientRect().top-80;})()');await sleep(400);
 if(item.hover){const p=await js('(()=>{const r=document.querySelector('+JSON.stringify(item.hover)+').getBoundingClientRect();return{x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()');win.webContents.sendInputEvent({type:'mouseMove',...p})}else{win.webContents.sendInputEvent({type:'mouseMove',x:10,y:42})}await sleep(450);
 assert(!win.isVisible()&&!win.isFocused());const state=await js('('+${JSON.stringify(inspect.toString())}+')()');
 assert(state.nodes['.gallery-tile'].length>0,'database dashboard albumShelf absent');
 fs.writeFileSync(file('production-'+item.name+'.png'),(await win.webContents.capturePage()).toPNG());fs.writeFileSync(file('production-'+item.name+'.json'),JSON.stringify(state,null,2));records.push({name:item.name,state});
}
await js('document.getElementById("home-shelves-author").remove()');
fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,records,restored:true,method:'Original database LocalDashboard; exact authored CSS from saved Workshop projects'},null,2));await shelfHost.statistics.shutdown();win.destroy();db.close();app.quit();return;
`)
fs.writeFileSync(path.join(output, 'capture.cjs'), host)
const req = createRequire(path.join(source, 'package.json')), env = { ...process.env, NODE_PATH: path.join(source, 'node_modules'), TWILIGHT_GPUI_DEFAULT_HOME_PROBE: 'library' }
delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs')], { cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 240000 })
