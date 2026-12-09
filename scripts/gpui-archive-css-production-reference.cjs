'use strict'
const fs = require('node:fs'), path = require('node:path'), { createRequire } = require('node:module'), { execFileSync } = require('node:child_process')
const [source, base, casesFile, output] = process.argv.slice(2, 6).map(p => path.resolve(p))
const longTitles = process.argv[6] === '--long-titles' ? require('./fixtures/gpui-archive-long-titles.json') : null
const req = createRequire(path.join(source, 'package.json'))
fs.mkdirSync(path.dirname(output), { recursive: true }); fs.mkdirSync(output)
for (const name of ['service.cjs', 'tracks.json']) fs.copyFileSync(path.join(base, name), path.join(output, name))
if (longTitles) {
  const tracks = JSON.parse(fs.readFileSync(path.join(base, 'tracks.json'), 'utf8'))
  for (const track of tracks) {
    if (track[0] === longTitles.trackId) track[1] = longTitles.title
    if (track[3] === longTitles.albumName) track[3] = longTitles.album
  }
  fs.writeFileSync(path.join(output, 'tracks.json'), JSON.stringify(tracks))
}
fs.copyFileSync(path.join(__dirname, 'fixtures/gpui-home-shelves-electron.cjs'), path.join(output, 'shelves.cjs'))
const cases = JSON.parse(fs.readFileSync(casesFile, 'utf8'))
for (const item of cases) if (item.project?.css !== item.css) throw Error(`Missing original saved project: ${item.name}`)
// Run the source's own trial compiler and lifecycle, with the exact UI-saved
// projects. This preserves Aurora's reactive selection while applying trial CSS.
const trial = req('esbuild').buildSync({ stdin: { contents: `import {createWorkshopTrial} from ${JSON.stringify(path.join(source, 'src/renderer/src/components/theme-workshop/workshopTrial.ts'))};import {compileWorkshopProject} from ${JSON.stringify(path.join(source, 'src/shared/themeWorkshop.ts'))};const runtime=createWorkshopTrial(document,()=>{});window.archiveTrial={start(project,tone){runtime.start(project,compileWorkshopProject(project),tone)},stop:runtime.stop};`, resolveDir: source }, bundle: true, platform: 'browser', format: 'iife', write: false }).outputFiles[0].text
let host = fs.readFileSync(path.join(__dirname, 'fixtures/gpui-preset-shell-electron.cjs'), 'utf8').replaceAll('\r\n', '\n')
host = host.replace("if (defaultHome === 'shelves')", "if (defaultHome === 'library')")
host = host.replace("win.loadFile(file('bundle/fixture.html'))", 'win.loadFile(' + JSON.stringify(path.join(base, 'bundle/fixture.html')) + ')')
const boot = "ipcMain.handle('oracleshell', async (_, n, ...args) => port(n, args))"
if (!host.includes(boot)) throw Error('Theme library boot moved')
host = host.replace(boot, `await themes.setActive({kind:'builtin',id:'builtin:aurora-reference'},(await themes.load()).revision);${boot}`)
host = host.replace("'(async()=>JSON.parse(JSON.stringify((await (' + t + '))??null)))()'\n        )", "'(async()=>{try{return JSON.parse(JSON.stringify((await ('+t+'))??null))}catch(error){return {__archiveError:String(error),stack:error.stack}}})()'\n        ).then(value=>{if(value?.__archiveError){fs.writeFileSync(file('renderer-failure.json'),JSON.stringify({error:value,script:t,rendererErrors},null,2));throw Error(value.__archiveError)}return value}).catch(error=>{fs.writeFileSync(file('renderer-call-failure.json'),JSON.stringify({error:String(error),script:t,rendererErrors},null,2));throw error})")
if (!host.includes('renderer-call-failure.json')) throw Error('Renderer error boundary entry moved')
function inspect() {
  const desc = e => {
    const r = e.getBoundingClientRect(), s = getComputedStyle(e)
    const lineClamp = Number.parseInt(s.webkitLineClamp, 10) || null
    let wrappedLines = null
    if (lineClamp) {
      const range = document.createRange()
      range.selectNodeContents(e)
      const lineTops = [...new Set([...range.getClientRects()].filter(box => box.width > 0).map(box => box.top))]
      wrappedLines = { visible: lineTops.filter(top => top < r.bottom - .5).length, total: lineTops.length }
    }
    return { tag: e.tagName.toLowerCase(), classes: e.className, id: e.id, text: e.textContent.trim(), rect: [r.x, r.y, r.width, r.height], color: s.color, background: s.backgroundColor, image: s.backgroundImage, radius: s.borderTopLeftRadius, font: s.fontSize, family: s.fontFamily, weight: s.fontWeight, lineHeight: s.lineHeight, lineClamp, wrappedLines, tracking: s.letterSpacing, padding: s.padding, margin: s.margin, gap: s.gap, columns: s.gridTemplateColumns, shadow: s.boxShadow, opacity: s.opacity, transform: s.transform, outline: s.outline, display: s.display, disabled: e.disabled ?? null, selected: e.getAttribute('aria-selected'), hover: e.matches(':hover'), focus: e.matches(':focus-visible') }
  }
  const selectors = ['.archive-home', '.archive-page', '.archive-masthead', '.archive-eyebrow', '.archive-status-dot', '.archive-date', '.archive-masthead h1', '.archive-title-dot', '.archive-greeting', '.archive-shuffle', '.archive-stats', '.archive-stats>button', '.archive-stats strong', '.archive-stats small', '.archive-rotation', '.archive-rotation-head', '.archive-overline', '.archive-tabs', '.archive-tabs button', '.archive-paging', '.archive-page-count', '.archive-paging button', '.archive-activity-panel', '.archive-records', '.archive-record', '.archive-record-cover', '.archive-record-play', '.archive-record-format', '.archive-record strong', '.archive-record small', '.archive-artwork', '.archive-artwork-placeholder', '.archive-artwork-grooves', '.archive-artwork-letter', '.archive-artwork-label', '.archive-rotation-footer', '.archive-discover', '.archive-resume-section', '.archive-section-head', '.archive-resume', '.archive-resume-art', '.archive-vinyl', '.archive-resume-copy', '.archive-resume-copy h3', '.archive-resume-copy p', '.archive-resume-status', '.archive-resume-meta', '.archive-resume-play', '.archive-albums', '.archive-album', '.archive-album strong', '.archive-album small', '.archive-colophon']
  return { viewport: [innerWidth, innerHeight], scrollTop: document.querySelector('.archive-home')?.scrollTop, trial: !!document.getElementById('workshop-trial'), nodes: Object.fromEntries(selectors.map(selector => [selector, [...document.querySelectorAll(selector)].map(desc)])) }
}
const marker = "await js('document.fonts.ready.then(()=>true)')"
if (!host.includes(marker)) throw Error('Original Home entry moved')
host = host.replace(marker, `${marker};
await js(${JSON.stringify(`(()=>{${trial};return true})()`)});await wait('document.querySelector(".archive-home")');
await js('window.shellWire("settings.update",{playerBar:{mode:"standard",modeSource:"user",visibility:"visible"}}).then(window.compactFixture.settings)');
if(await js('document.querySelector(".side-menu")?.classList.contains("open")')){await js('document.querySelector(".menu-btn").click()');await sleep(300)}
const records=[];
const longTitles=${JSON.stringify(longTitles)};
for(const item of ${JSON.stringify(cases)}){
 await js('window.archiveTrial.stop()');await js('window.shellWire("switchTone",'+JSON.stringify(item.tone||'pureWhite')+').then(window.compactFixture.settings)');win.setContentSize(item.width,900);await sleep(300);
 await js('window.archiveTrial.start('+JSON.stringify(item.project)+','+JSON.stringify(item.tone||'pureWhite')+')');await sleep(450);
 await js('(()=>{const h=document.querySelector(".archive-home");if(!h)throw Error("trial lost Archive route");const selector='+JSON.stringify(item.archiveTarget)+';if(selector)h.scrollTop+=document.querySelector(selector).getBoundingClientRect().top-80;else h.scrollTop=0})()');await sleep(350);
 if(item.archiveHover){const p=await js('(()=>{const r=document.querySelector('+JSON.stringify(item.archiveHover)+').getBoundingClientRect();return{x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()');win.webContents.sendInputEvent({type:'mouseMove',...p})}else win.webContents.sendInputEvent({type:'mouseMove',x:10,y:42});await sleep(400);
 assert(!win.isVisible()&&!win.isFocused());const state=await js('('+${JSON.stringify(inspect.toString())}+')()');assert(state.trial);assert.equal(state.viewport[0],item.width);assert(state.nodes['.archive-record'].length>0);
 if(item.archiveHover)assert(state.nodes[item.archiveHover].some(n=>n.hover),'real Archive hover absent');
 if(longTitles&&item.archiveTarget==='.archive-discover'){
   for(const [selector,text] of [['.archive-resume-copy h3',longTitles.title],['.archive-album strong',longTitles.album]]){
     const title=state.nodes[selector].find(node=>node.text===text);
     assert(title?.wrappedLines?.visible===title?.lineClamp&&title?.wrappedLines?.total>title?.lineClamp,selector+': fixture did not exercise the original line clamp: '+JSON.stringify(title));
   }
 }
 fs.writeFileSync(file('production-'+item.name+'.png'),(await win.webContents.capturePage()).toPNG());fs.writeFileSync(file('production-'+item.name+'.json'),JSON.stringify(state,null,2));records.push({name:item.name,state});
}
await js('window.archiveTrial.stop()');await sleep(350);const restored=await js('('+${JSON.stringify(inspect.toString())}+')()');assert(!restored.trial&&restored.nodes['.archive-home'].length===1);
fs.writeFileSync(file('restored.png'),(await win.webContents.capturePage()).toPNG());fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,records,restored,longTitles,method:'Original ArchiveDashboard and original createWorkshopTrial/compileWorkshopProject; UI-saved projects; reactive Aurora selection retained'},null,2));await shelfHost.statistics.shutdown();win.destroy();db.close();app.quit();return;
`)
fs.writeFileSync(path.join(output, 'capture.cjs'), host)
const env = { ...process.env, NODE_PATH: path.join(source, 'node_modules'), TWILIGHT_GPUI_DEFAULT_HOME_PROBE: 'library' }; delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs')], { cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 240000 })
