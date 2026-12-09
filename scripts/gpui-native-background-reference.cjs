'use strict'
// Mount the original full shell and apply the original Workshop template compiler.
// Captures remain hidden; only the isolated renderer receives style changes.
const fs = require('node:fs'), path = require('node:path')
const { createRequire } = require('node:module'), { execFileSync } = require('node:child_process')

function main() {
  const [source, base, output] = process.argv.slice(2, 5).map(p => path.resolve(p))
  const req = createRequire(path.join(source, 'package.json'))
  fs.mkdirSync(output, { recursive: false })
  for (const name of ['service.cjs', 'tracks.json']) fs.copyFileSync(path.join(base, name), path.join(output, name))
  const entry = path.join(output, 'compiler.mts'), bundle = path.join(output, 'compiler.cjs')
  fs.writeFileSync(entry, `export {workshopTemplate} from ${JSON.stringify(path.join(source, 'src/shared/themeWorkshopTemplates.ts'))};export {compileWorkshopTheme} from ${JSON.stringify(path.join(source, 'src/shared/themeWorkshop.ts'))}`)
  req('esbuild').buildSync({ entryPoints: [entry], bundle: true, platform: 'node', format: 'cjs', outfile: bundle })
  const { workshopTemplate, compileWorkshopTheme } = require(bundle)
  const { PNG } = require('pngjs'), png = new PNG({ width: 160, height: 80 })
  for (let y = 0; y < 80; y++) for (let x = 0; x < 160; x++) {
    const stripe = Math.floor(x / 40), colors = [[211, 47, 72], [27, 126, 167], [238, 187, 42], [39, 132, 93]]
    const rgb = colors[stripe].map(v => (Math.floor(y / 20) % 2 ? Math.round(v * 0.55) : v))
    png.data.set([...rgb, 255], 4 * (y * 160 + x))
  }
  const image = 'data:image/png;base64,' + PNG.sync.write(png).toString('base64')
  fs.writeFileSync(path.join(output, 'background.png'), PNG.sync.write(png))
  const cases = []
  const add = (name, tone, values, template = 'wallpaper', extra = '') => {
    const project = workshopTemplate('00000000-0000-0000-0000-000000000070', template)
    Object.assign(project.values[tone], values)
    if (process.argv.includes('--content')) {
      // An explicit user CSS override assigns these template parameters to the
      // real content surface; the template's body rule itself stays unchanged.
      const background = project.base.css.match(/body:has\(\.app-shell\) \{([^}]+)\}/)?.[1]
      if (!background) throw Error('Original template background moved')
      project.css = `html:root[data-theme] .main-content {${background}}`
    }
    project.css += extra
    const compiled = compileWorkshopTheme(project)
    cases.push({ name, tone, project, css: compiled.css })
    fs.writeFileSync(path.join(output, name + '.css'), compiled.css)
  }
  add('wallpaper-empty', 'pureWhite', {})
  add('wallpaper-cover-wash55', 'pureWhite', { image: `url("${image}")` })
  add('wallpaper-cover-wash0', 'pureWhite', { image: `url("${image}")`, wash: '0%' })
  add('wallpaper-cover-wash100', 'pureWhite', { image: `url("${image}")`, wash: '100%' })
  add('wallpaper-dark-wash65', 'dark', { image: `url("${image}")` })
  add('wallpaper-contain', 'pureWhite', { image: `url("${image}")`, size: 'contain', wash: '20%' })
  add('wallpaper-width', 'pureWhite', { image: `url("${image}")`, size: '100% auto', wash: '20%' })
  add('wallpaper-height', 'pureWhite', { image: `url("${image}")`, size: 'auto 100%', position: 'left top', wash: '20%' })
  add('minimal-paper', 'pureWhite', { paper: '#e0d2b0' }, 'minimal')
  if (process.argv.includes('--content')) {
    add('gradient-five-stops', 'pureWhite', {}, 'minimal', 'html:root[data-theme] .main-content {background:linear-gradient(90deg,#d32f48 0%,#1b7ea7 20%,#eebb2a 55%,#27845d 70%,#503ca0 100%)!important}')
    add('image-no-repeat', 'pureWhite', { image: `url("${image}")`, size: 'contain', wash: '20%' }, 'wallpaper', 'html:root[data-theme] .main-content {background-repeat:repeat,no-repeat,repeat!important}')
  }
  if (process.argv.includes('--metrics')) cases.splice(0,cases.length,...cases.filter(c=>c.name==='wallpaper-contain'))
  fs.writeFileSync(path.join(output, 'cases.json'), JSON.stringify(cases, null, 2))
  let host = fs.readFileSync(path.join(__dirname, 'fixtures/gpui-preset-shell-electron.cjs'), 'utf8')
  host = host.replace("win.loadFile(file('bundle/fixture.html'))", 'win.loadFile(' + JSON.stringify(path.join(base, 'bundle/fixture.html')) + ')')
  const marker = "await js('document.fonts.ready.then(()=>true)')"
  if (!host.includes(marker)) throw Error('Original host insertion marker moved')
  host = host.replace(marker, `${marker};
    const cases=JSON.parse(fs.readFileSync(file('cases.json'))),records=[];
    for(const item of cases){
      await js('window.shellWire("switchTone",'+JSON.stringify(item.tone)+').then(window.compactFixture.settings)');await sleep(300);
      await js('(()=>{let s=document.getElementById("background-evidence");if(!s){s=document.createElement("style");s.id="background-evidence";document.head.append(s)}s.textContent='+JSON.stringify(item.css)+'})()');
      await sleep(500);assert(!win.isVisible()&&!win.isFocused());
      assert.equal(await js('document.documentElement.dataset.theme'),item.tone,'original tone state');
      const computed=await js('(()=>{const selectors=["html","body",".app-shell",".main-content",".song-list"];return Object.fromEntries(selectors.map(sel=>{const e=document.querySelector(sel);if(!e)return[sel,null];const c=getComputedStyle(e),r=e.getBoundingClientRect();return[sel,{rect:[r.x,r.y,r.width,r.height],backgroundColor:c.backgroundColor,backgroundImage:c.backgroundImage,backgroundSize:c.backgroundSize,backgroundPosition:c.backgroundPosition,backgroundRepeat:c.backgroundRepeat,backgroundAttachment:c.backgroundAttachment}]}))})()');
      fs.writeFileSync(file('electron-'+item.name+'.png'),(await win.webContents.capturePage()).toPNG());
      const bodyRules=await js('(()=>{let result=[{inline:document.body.style.cssText}];const walk=rules=>{for(const rule of rules){if(rule.selectorText&&document.body.matches(rule.selectorText)&&["background","background-color","background-image"].some(p=>rule.style.getPropertyValue(p)))result.push({selector:rule.selectorText,css:rule.style.cssText});if(rule.cssRules)walk(rule.cssRules)}};for(const sheet of document.styleSheets){try{walk(sheet.cssRules)}catch{}}return result})()');
      const backgroundAncestors=await js('(()=>{let e=document.querySelector(".main-content"),result=[];while(e){const c=getComputedStyle(e),r=e.getBoundingClientRect();result.push({tag:e.tagName,classes:e.className,rect:[r.x,r.y,r.width,r.height],transform:c.transform,perspective:c.perspective,filter:c.filter,contain:c.contain,willChange:c.willChange,overflow:c.overflow,backgroundOrigin:c.backgroundOrigin,backgroundClip:c.backgroundClip});e=e.parentElement}return result})()');
      records.push({name:item.name,tone:item.tone,computed,bodyRules,backgroundAncestors});
    }
    fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,originalCompiler:'src/shared/themeWorkshopCompiler.ts',originalTemplate:'src/shared/themeWorkshopTemplates.ts',records},null,2));
    win.destroy();db.close();app.quit();return;
  `)
  fs.writeFileSync(path.join(output, 'capture.cjs'), host)
  const env = { ...process.env, NODE_PATH: path.join(source, 'node_modules'), TWILIGHT_GPUI_DEFAULT_HOME_PROBE: 'library' }
  for (const key of ['ELECTRON_RUN_AS_NODE', 'TWILIGHT_GPUI_MANUAL_SINGLE', 'TWILIGHT_GPUI_MANUAL_MEMBERS', 'TWILIGHT_GPUI_QUEUE_ROWS', 'TWILIGHT_GPUI_TRACK_INFO', 'TWILIGHT_GPUI_KEYBOARD', 'TWILIGHT_GPUI_COMPACT_CONTRACT']) delete env[key]
  execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs')], { cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 90000 })
  const receipt = JSON.parse(fs.readFileSync(path.join(output, 'receipt.json')))
  if (receipt.records.length !== cases.length) throw Error('Incomplete background evidence')
}
main()
