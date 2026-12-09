'use strict'
// Prepare the shared MIT catalog and run the hidden native acceptance entry.
// The coordinator owns launching this process and draining its GPU work.
const fs = require('node:fs'), path = require('node:path')
const { execFileSync } = require('node:child_process')
const [binary, output, source] = process.argv.slice(2, 5).map(value => path.resolve(value))
const partsMode = process.argv[5] === 'parts'
const motion = process.argv[5] === 'motion'
const keyframes = process.argv[5] === 'keyframes'
const visual = keyframes || motion || process.argv[5] === 'visual'
const switcherMode = ['switcher-single', 'switcher-multiple'].includes(process.argv[5])
  ? process.argv[5]
  : null
const references = keyframes ? [] : visual ? [source] : (partsMode ? [] : process.argv.slice(switcherMode ? 6 : 5)).map(value => path.resolve(value))
if (!fs.existsSync(binary)) throw Error('Native acceptance executable is missing')
if (fs.existsSync(output)) throw Error('Use a fresh native evidence directory')
const fixtures = path.join(path.dirname(output), path.basename(output) + '-fixtures')
fs.mkdirSync(fixtures)
const plugin = path.join(fixtures, 'com.example.meridian')
fs.mkdirSync(plugin)
fs.copyFileSync(path.join(__dirname, 'fixtures/discovery-provider/plugin.json'), path.join(plugin, 'plugin.json'))
const { jacket } = require('./fixtures/streaming-artwork.cjs')
const covers = [0, 1, 2].map(index => 'data:image/png;base64,' + jacket(index).toString('base64'))
let catalog = fs.readFileSync(path.join(__dirname, 'fixtures/discovery-provider/index.mjs'), 'utf8')
const line = "const jacket = (n) => (jacketRoot ? jacketRoot + '/cover/' + (n % 3) + '.png' : null)"
if (!catalog.includes(line)) throw Error('Shared discovery catalog artwork contract moved')
catalog = catalog.replace(line, `const jacket = (n) => ${JSON.stringify(covers)}[n % 3]`)
fs.writeFileSync(path.join(plugin, 'catalog.mjs'), catalog)
fs.writeFileSync(path.join(plugin, 'index.mjs'), `
import { activate as activateCatalog } from './catalog.mjs'
export async function activate(ctx) {
  const parts = ${JSON.stringify(partsMode)}, mapPart = ${require('./fixtures/streaming-parts-data.cjs').toString()}
  let mode = 'normal'
  const pending = [], calls = []
  const home = new Set(['fetchRecommendSongs','fetchPersonalFm','fetchPrivateContent','fetchRecommendPlaylists'])
  const detail = new Set(['fetchPlaylistTracks','fetchPlaylistTracksPage'])
  await activateCatalog({...ctx, twilight:{...ctx.twilight, providers:{register:async provider => {
    if (${JSON.stringify(keyframes)}) {const presentation=provider.ui.streamingHome; (${require('./fixtures/streaming-keyframes-provider.cjs').toString()})(provider);if(${JSON.stringify(process.env.TWILIGHT_GPUI_STATION_ART==='presentation')})provider.ui.streamingHome=presentation}
    if (${JSON.stringify(keyframes && process.env.TWILIGHT_GPUI_FLOW_SPARSE==='1')}) provider.ui.streamingSections=provider.ui.streamingSections.slice(0,1)
    if (parts) { provider.id = 'bili'; provider.name = 'Bilibili 分P参考' }
    for (const key of Object.keys(provider)) {
      if (typeof provider[key] !== 'function') continue
      const original = provider[key]
      provider[key] = async (...args) => {
        if (key === 'fetchPlaylistCategories' && args[0]?.fixtureMode) {
          mode = args[0].fixtureMode
          if (mode === 'normal') for (const resolve of pending.splice(0)) resolve()
          return {mode,calls}
        }
        if ((mode === 'loading' && home.has(key)) || (mode === 'detail-loading' && detail.has(key)) || (mode==='library-loading' && key==='fetchUserLibrary')) await new Promise(resolve => pending.push(resolve))
        if (mode === 'error' && home.has(key)) throw Error('参考音源暂时离线')
        let result = await original(...args)
        if (${JSON.stringify(process.env.TWILIGHT_GPUI_STATION_EMPTY==='1')} && ['fetchPersonalFm','fetchPrivateContent'].includes(key) && Array.isArray(result))result=result.map(t=>({...t,cover:null,coverSmall:null,coverSource:null,coverSmallSource:null}));
        if (parts && detail.has(key)) result = Array.isArray(result) ? result.slice(0,22).map(mapPart) : {...result,tracks:result.tracks.slice(0,Math.max(0,22-Number(args[1]||0))).map(mapPart),total:22,hasMore:false,nextOffset:22}
        if (mode === 'empty' && home.has(key)) result = []
        calls.push({method:key,args,count:Array.isArray(result)?result.length:result?.tracks?.length??result?.items?.length??null})
        return result
      }
    }
    if (${JSON.stringify(Boolean(process.env.TWILIGHT_GPUI_FLOW_ARTIST))}) {
      provider.capabilities=[...new Set([...provider.capabilities,'search'])];
      const songs=provider.fetchRecommendSongs;provider.fetchRecommendSongs=async(...args)=>(await songs(...args)).map((t,i)=>i? t : {...t,artists:[{name:'Meridian Ensemble'},{name:'Helena Tide',id:'credit-42'}]});
      if (${JSON.stringify(process.env.TWILIGHT_GPUI_FLOW_SLOW_METADATA==='1')}) provider.fetchArtistIntro=async()=>{await new Promise(resolve=>setTimeout(resolve,850));return '来自沿岸电台的离线艺人简介。'};
      provider.searchArtists=async name=>({items:[{id:'first-name-match',name},{id:'credit-42',name}],total:2,hasMore:false});
      provider.fetchArtistTopSongs=async artistId=>(await songs()).slice(3,6).map(t=>({...t,artist:artistId==='credit-42'?'Helena Tide':'Meridian Ensemble'}));
    }
    const primary = await ctx.twilight.providers.register(provider)
    if (${JSON.stringify(switcherMode === 'switcher-multiple')}) {
      await ctx.twilight.providers.register({
        ...provider, id: 'meridian-alt', name: 'Harbor Radio',
        ui: { ...provider.ui, icon: 'pi pi-volume-up', color: '#a06053',
          streamingSections: provider.ui.streamingSections.map(section =>
            section.id === 'daily' ? { ...section, title: '港湾日选' } : section)
        }
      })
    }
    return primary
  }}}})
}
`)
const input = {
  parts: partsMode,
  switcher: switcherMode,
  visual,
  source,
  cases: switcherMode || visual ? [] : JSON.parse(fs.readFileSync(path.join(source, partsMode ? 'streaming-live-cases.json' : 'streaming-css-cases.json'), 'utf8')),
  liveCases: Object.fromEntries(references.flatMap(reference => {
    const receiptPath = path.join(reference, 'receipt.json')
    const receipt = fs.existsSync(receiptPath) ? JSON.parse(fs.readFileSync(receiptPath, 'utf8')) : null
    if (visual && !receipt?.completed) throw Error('Neutral Electron reference did not complete: ' + reference)
    const failure = receipt?.completed ? null : JSON.parse(fs.readFileSync(path.join(reference, 'failure.json'), 'utf8'))
    // The source supplementary run captured its states before the known tail
    // failure. Pair those measured states without claiming that run completed.
    if (failure && !failure.error?.includes('some(e=>e.textContent.includes("205"))')) {
      throw Error('Unexpected failure in Electron reference: ' + reference)
    }
    return JSON.parse(fs.readFileSync(path.join(reference, 'streaming-live-cases.json'), 'utf8'))
      .map(record => {
        if ((receipt?.completed && !receipt.records.includes(record.name)) || !fs.existsSync(path.join(reference, record.name + '.png'))) {
          throw Error('Electron reference snapshot is missing: ' + record.name)
        }
        return [record.name, { ...record.computed, screenshot: path.join(reference, record.name + '.png'), referenceRunCompleted: !!receipt?.completed }]
      })
  })),
  catalog: 'scripts/fixtures/discovery-provider; only artwork transport and explicit test response modes are adapted',
  originalTailDefect: 'Original useProgressiveList passes five arguments to a six-argument window helper. Native 205/211 tail is an independent correctness check.'
}
const inputFile = path.join(fixtures, 'cases.json')
fs.writeFileSync(inputFile, JSON.stringify(input))
const env = { ...process.env, TWILIGHT_GPUI_STREAMING_CSS_CASES: inputFile, TWILIGHT_GPUI_STREAMING_FIXTURE_DIR: fixtures }
if(keyframes) env.TWILIGHT_GPUI_STREAMING_KEYFRAMES='1'
if (motion) env.TWILIGHT_GPUI_STREAMING_MOTION = '1'
if (partsMode) env.TWILIGHT_GPUI_STREAMING_PARTS = '1'
else delete env.TWILIGHT_GPUI_STREAMING_PARTS
for (const key of Object.keys(env)) if (key.startsWith('TWILIGHT_GPUI_TITLEBAR_') || key.startsWith('TWILIGHT_GPUI_ALBUM_')) delete env[key]
execFileSync(binary, [output], { env, windowsHide: true, stdio: 'inherit', timeout: 900000 })
