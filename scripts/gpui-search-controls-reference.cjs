'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const { createRequire } = require('node:module'),
  { pathToFileURL } = require('node:url')
const { defaultThemeTokens } = require('./gpui-settings-source-theme.cjs')
async function run() {
  const [ref, out, browser] = process.argv.slice(2, 5).map((p) => path.resolve(p))
  fs.mkdirSync(out, { recursive: true })
  const req = createRequire(path.join(ref, 'package.json'))
  const entry = path.join(out, 'entry.mjs'),
    root = path.join(ref, 'src/renderer/src'),
    assets = path.join(ref, 'out/renderer/assets')
  const pageCss = fs.readFileSync(
    path.join(
      assets,
      fs.readdirSync(assets).find((p) => /^StreamingPage-.*\.css$/.test(p))
    ),
    'utf8'
  )
  const attr = pageCss.match(/\.streaming-page\[(data-v-[\da-f]+)\]/)?.[1]
  assert(attr)
  fs.writeFileSync(
    entry,
    [
      "import {createApp,h,ref} from 'vue'",
      'import Palette from ' + JSON.stringify(path.join(root, 'components/CommandPalette.vue')),
      'import Controls from ' +
        JSON.stringify(path.join(root, 'components/streaming-page/StreamingSearchControls.vue')),
      'import ' + JSON.stringify(path.join(root, 'assets/base.css')),
      "import 'primeicons/primeicons.css'",
      "const type=ref('songs'),source=ref('all'); window.state=()=>({type:type.value,source:source.value})",
      "createApp({setup(){return()=>h(Controls,{searchType:type.value,availableSearchTypes:['songs','albums','artists','playlists'],searchSource:source.value,searchSources:[{id:'all',label:'全部音源',icon:'pi-bolt',available:true},{id:'local',label:'本地音乐',icon:'pi-desktop',available:true},{id:'off',label:'未启用',available:false}],'onUpdate:searchType':v=>type.value=v,onSelectSource:v=>source.value=v})}}).mount('#controls')",
      "const playlists=ref([]),visible=ref(false),search={error:ref(null),logicalItems:ref([]),providerHealth:ref({}),hasMore:ref(false),loading:ref(false),clear(){},async search(){}};const runs=[];window.demo={open(){visible.value=true},runs};const actions=Array.from({length:24},(_,i)=>({id:'cmd'+i,title:i===0?'打开声区':'声区命令 '+i,description:'命令',group:'操作',terms:'声区',run:()=>runs.push(i)}));createApp({setup:()=>()=>visible.value?h(Palette,{actions,search,playlists,playTrack(){},openPlaylist(){},onClose:()=>visible.value=false}):null}).mount('#palette')"
    ].join('\n')
  )
  const { build } = await import(pathToFileURL(req.resolve('vite')).href),
    vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')))).default
  const bundle = await build({
    root: out,
    configFile: false,
    publicDir: false,
    logLevel: 'error',
    plugins: [vue()],
    define: { 'process.env.NODE_ENV': '"production"' },
    resolve: {
      alias: [
        { find: '@renderer', replacement: root },
        { find: '@shared', replacement: path.join(ref, 'src/shared') },
        { find: 'vue', replacement: req.resolve('vue/dist/vue.esm-bundler.js') },
        { find: 'primeicons/primeicons.css', replacement: req.resolve('primeicons/primeicons.css') }
      ]
    },
    build: {
      write: false,
      target: 'esnext',
      lib: { entry, formats: ['iife'], name: 'SearchControls' },
      assetsInlineLimit: 2e6
    }
  })
  const files = (Array.isArray(bundle) ? bundle[0] : bundle).output,
    html = path.join(out, 'search.html'),
    tokens = Object.fromEntries(
      ['pureWhite', 'dark'].map((t) => [t, JSON.parse(defaultThemeTokens(ref, t))])
    )
  fs.writeFileSync(
    html,
    '<!doctype html><html lang="zh-CN"><head><meta charset=utf-8><style>' +
      pageCss +
      '\n' +
      files
        .filter((f) => f.fileName.endsWith('.css'))
        .map((f) => f.source)
        .join('\n') +
      '</style></head><body><main class="streaming-page" ' +
      attr +
      ' style="height:100vh;padding:80px 0"><input id="outside" placeholder="搜索"><div id=controls></div></main><div id=palette></div><script>window.tone=t=>{document.documentElement.dataset.theme=t;for(const [k,v] of Object.entries((' +
      JSON.stringify(tokens) +
      ')[t]))document.documentElement.style.setProperty(k,v,"important")};tone("pureWhite")</script><script>' +
      files.find((f) => f.type === 'chunk').code.replace(/<\/script/gi, '<\\/script') +
      '</script></body></html>'
  )
  await require('./fixtures/gpui-sandboxed-component-browser.cjs').run(
    { html, out, browser, width: 1100, height: 720 },
    async ({ ask, evalPage, wait, sleep, win }) => {
      await wait('document.querySelector(".search-tab-pill")')
      await evalPage('document.fonts.ready.then(()=>true)')
      const q = JSON.stringify,
        el = (s) => 'document.querySelector(' + q(s) + ')'
      const mouse = async (s, click = false) => {
        const [x, y] = await evalPage(
          '(()=>{const r=' +
            el(s) +
            '.getBoundingClientRect();return[r.x+r.width/2,r.y+r.height/2]})()'
        )
        await win.webContents.sendInputEvent({ type: 'mouseMove', x, y })
        if (click)
          for (const type of ['mouseDown', 'mouseUp'])
            await win.webContents.sendInputEvent({ type, x, y })
      }
      const key = async (k, c, v, mods = 0) => {
        for (const type of ['keyDown', 'keyUp'])
          await ask('Input.dispatchKeyEvent', {
            type,
            key: k,
            code: c,
            windowsVirtualKeyCode: v,
            modifiers: mods
          })
      }
      if (process.argv.includes('--palette')) {
        const rec = {},
          shot = async (name) => {
            rec[name] = await evalPage(
              "(()=>{const q=s=>document.querySelector(s),v=q('.palette-results');return {open:!!q('.command-palette[open]'),focus:document.activeElement?.id||document.activeElement?.tagName,top:v?.scrollTop,selected:q('.palette-row.selected')?.innerText,runs:demo.runs}})()"
            )
            fs.writeFileSync(
              path.join(out, name + '.png'),
              (await win.webContents.capturePage()).toPNG()
            )
          }
        await mouse('#outside', true)
        await evalPage('demo.open()')
        await wait("document.activeElement.matches('.palette-input input')")
        await shot('palette-open')
        await mouse('.palette-row')
        const [x, y] = await evalPage(
          "(()=>{let r=document.querySelector('.palette-row').getBoundingClientRect();return[r.x+15,r.y+r.height/2]})()"
        )
        await win.webContents.sendInputEvent({ type: 'mouseDown', x, y })
        await shot('palette-down')
        await win.webContents.sendInputEvent({ type: 'mouseMove', x: 20, y: 20 })
        await win.webContents.sendInputEvent({ type: 'mouseUp', x: 20, y: 20 })
        await shot('palette-cancel')
        assert.equal(rec['palette-cancel'].runs.length, 0)
        if (!rec['palette-cancel'].open) {
          await mouse('#outside', true)
          await evalPage('demo.open()')
          await wait("document.activeElement.matches('.palette-input input')")
        }
        for (let i = 0; i < 9; i++) await key('ArrowDown', 'ArrowDown', 40)
        await sleep(80)
        await shot('palette-scroll')
        assert(rec['palette-scroll'].top > 0)
        await key('Tab', 'Tab', 9, 8)
        await wait("document.activeElement.matches('header button')")
        await key('Escape', 'Escape', 27)
        await wait("!document.querySelector('.command-palette[open]')")
        await shot('palette-esc')
        assert.equal(rec['palette-esc'].focus, 'outside')
        await evalPage('demo.open()')
        await wait("document.activeElement.matches('.palette-input input')")
        await mouse('.palette-row', true)
        await wait("!document.querySelector('.command-palette[open]')")
        await shot('palette-executed')
        assert.equal(rec['palette-executed'].runs.length, 1)
        fs.writeFileSync(path.join(out, 'result.json'), JSON.stringify(rec, null, 2))
        return
      }
      const rec = []
      const trigger = '.search-source-trigger',
        tab = '.search-tab-pill:nth-child(2)',
        opt = '.search-source-option:nth-child(2)'
      const snap = async (name, sel = trigger) => {
        const r = await evalPage(
          '(()=>{const e=' +
            el(sel) +
            ',s=getComputedStyle(e),b=e.getBoundingClientRect();return {box:[b.x,b.y,b.width,b.height],bg:s.backgroundColor,fg:s.color,border:s.borderColor,shadow:s.boxShadow,duration:s.transitionDuration,easing:s.transitionTimingFunction,open:!!document.querySelector(".search-source-menu"),focus:document.activeElement.className,...state()}})()'
        )
        rec.push({ name, ...r })
        fs.writeFileSync(
          path.join(out, name + '.png'),
          (await win.webContents.capturePage()).toPNG()
        )
        return r
      }
      for (const tone of ['pureWhite', 'dark']) {
        await evalPage('tone(' + q(tone) + ')')
        await mouse('#outside', true)
        await sleep(225)
        await snap(tone + '-rest')
        await mouse(tab)
        await sleep(245)
        await snap(tone + '-kind-hover', tab)
        await mouse(trigger, true)
        await mouse(opt)
        await sleep(225)
        assert((await snap(tone + '-option', opt)).open)
        await mouse('#outside', true)
        assert(!(await snap(tone + '-outside')).open)
        await mouse(trigger, true)
        await key('Tab', 'Tab', 9)
        await key('Tab', 'Tab', 9)
        assert((await snap(tone + '-tab-local', opt)).focus.includes('search-source-option'))
        await key('Enter', 'Enter', 13)
        assert.equal((await snap(tone + '-local')).source, 'local')
        await mouse(trigger, true)
        await key('Escape', 'Escape', 27)
        assert(!(await snap(tone + '-esc')).open)
        await mouse(trigger, true)
        await mouse('.search-source-option', true)
        await mouse(trigger, true)
        await key('Tab', 'Tab', 9, 8)
        assert(!(await snap(tone + '-tab-out')).open)
      }
      fs.writeFileSync(path.join(out, 'result.json'), JSON.stringify(rec, null, 2))
    }
  )
}
run().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
