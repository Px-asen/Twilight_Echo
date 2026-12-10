'use strict'
// Visual reference only: original renderer and stores, isolated read-only host data.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const directory = process.env.TWILIGHT_GPUI_RHINE_REFERENCE_PACKAGE
const manifest = JSON.parse(fs.readFileSync(path.join(directory,'plugin.json'),'utf8'))
const plugin = {...manifest, status:'enabled',enabled:true,requestedEnabled:true,builtIn:false,
  error:null,isDsp:false,source:'scan',installedAt:null,updatedAt:null,
  paths:{root:path.dirname(directory),versionRoot:directory,manifestPath:path.join(directory,'plugin.json'),dataDir:'',logPath:''}}
const zone={revision:0,zoneId:'local',selectedOutputId:'local',outputs:[{id:'local',name:'本机',available:true}],
  supported:true,hosting:false,receiving:false,connected:false,selected:false,peerName:null,error:null,receiver:null}
const graphStatus={revision:0,requestedRevision:0,appliedRevision:0,applyState:'idle',applyError:'',activeSceneId:null,totalLatencyFrames:0,totalTailFrames:0,nodes:[]}
exports.ports = new Map([['fonts.listInstalled',()=>[]],['settings.getCacheSize',()=>0],['settings.getShortcutStatuses',()=>[]],
  ['discord.getStatus',()=>({enabled:false,connected:false,lastError:null})]])
exports.queries = new Map([
  ['plugins.list',()=>[plugin]],['plugins.index.list',()=>[]],
  ['plugins.index.status',()=>null],
  ['audio.dsp.assets',()=>({revision:0,total:0,items:[]})],
  ['audio.vst3',()=>({revision:0,total:0,items:[],enabled:false,searchPaths:[],helpers:[]})],
  ['opra.status',()=>({loaded:false,loading:false,vendorCount:0,productCount:0,profileCount:0,lastError:null})],
  ['opra.search',()=>[]],
  ['audio.recovery',()=>({kind:null,phase:'idle',error:null,engineAvailable:true,windowsServicesAvailable:false})],
  ['audio.profiles',({s,settings})=>({revision:0,profiles:{...settings.audioDeviceProfiles,profiles:[],
    current:{version:1,id:'local',name:'本机',stableDeviceId:'local',backend:'bridge-pcm',exclusiveMode:false,
      outputConfig:settings.audioOutputConfig,volumeCeiling:1,outputStage:settings.dspRackGraph?.outputStage,
      dspSceneId:null,autoApply:false,processing:s.normalizeDeviceProfileProcessing(settings.audioProcessing)},
    devices:[],scenes:[],unavailable:{},phase:'idle',error:''}})],
  ['automix.capabilities',()=>({status:'missing',cpu:false,gpu:false,packs:[]})],
  ['automix.install.status',()=>({phase:'idle',completedBytes:0,totalBytes:0})],
  ['zones.state',()=>zone],
  ['zones.list',({playback,queue,tracks})=>({revision:0,zones:[{id:'local',name:'本机',revision:0,playback,queue,track:tracks[0],output:zone,error:null}],error:null})],
  ['groups.list',()=>({revision:0,groups:[],error:null})],
  ['audio.signalPath',({s,playback})=>s.buildSignalPath(playback,graphStatus,zone)],
  ['listeningSync.status',()=>({enabled:false,available:false,pending:0,lastSubmitted:null,error:null})],
  ['remote.status',()=>({enabled:false,running:false,port:null,pin:null,urls:[],paired:false,clientCount:0,lastError:null})],
  ['analysis.cache.size',()=>0],
  ['scan.watchers',()=>({enabled:false,folders:[]})],
])
exports.exercise = async ({win,js,wait,sleep,file,unknown,rendererErrors}) => {
  const panels = [['settings','.settings-preview-page'],['equalizer','.eq-page'],['dsp','.dsp-rack-content'],['plugins','.plugin-page']]
  const states = []
  for (const [width,height] of [[1440,960],[760,820]]) {
    win.setContentSize(width,height)
    await wait('innerWidth === '+width+' && innerHeight === '+height)
    for (const tone of ['day','night']) {
      await js('openReferenceConsole('+JSON.stringify(tone)+')')
      for (const [index,[panel,selector]] of panels.entries()) {
        await js('document.querySelectorAll(".rhine-console .console-navigation button")['+index+'].click()')
        await wait('document.querySelector(".console-content '+selector+'")')
        if (panel === 'settings') {
          await js('document.querySelector("[data-settings-category=general]").click()')
        } else if (panel === 'plugins') {
          await wait('document.querySelector(".console-content .plugin-page").innerText.includes('+JSON.stringify(manifest.name)+')')
        }
        await sleep(240)
        const state = await js(`(()=>{const c=document.querySelector('.rhine-console'),p=c.querySelector('.console-content'),r=e=>{const b=e.getBoundingClientRect();return [b.x,b.y,b.width,b.height]},q=s=>c.querySelector(s);
          return {viewport:[innerWidth,innerHeight],tone:c.dataset.tone,heading:r(q('.console-heading')),nav:r(q('.console-navigation')),content:r(p),page:r(p.firstElementChild),controls:[...q('.console-navigation').children].map(b=>[b.innerText,b.getAttribute('aria-pressed')]),text:p.innerText,background:getComputedStyle(p.firstElementChild).backgroundColor,
          parts:Object.fromEntries(['.settings-preview-nav','.eq-sidebar','.eq-content','.eq-toolbar-modern','.eq-header','.opra-drawer-wrapper','.draft-toolbar','.draft-status','.draft-scene','.draft-actions','.rack-fields','.plugin-window','.plugin-sidebar','.plugin-main','.plugin-card','.plugin-list'].flatMap(s=>{let e=q(s);if(!e)return [];let a=getComputedStyle(e);return [[s,{bounds:r(e),color:a.color,background:a.backgroundColor,padding:a.padding,font:a.font,gap:a.gap}]]})),
          settingsRail:q('.settings-preview-nav')?r(q('.settings-preview-nav')):null}})()`)
        assert.equal(state.tone,tone); assert.equal(state.controls[index][1],'true')
        assert(!win.isVisible() && !win.isFocused())
        const name=width+'-'+panel+'-'+tone
        fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage(undefined,{stayHidden:true})).toPNG())
        states.push({name,...state})
      }
      await js('document.querySelector(".console-heading button").click()')
      await wait('!document.querySelector(".rhine-console")')
    }
  }
  fs.writeFileSync(file('console-panels.json'),JSON.stringify({scope:'Original ExperienceConsole and four original pages in the shipping renderer below y=30. Isolated read-only host responses; the ExperienceView caption has its own reference.',states,unknown:[...new Set(unknown)],rendererErrors},null,2))
  assert.deepEqual(unknown,[],'terminal made an unhandled host request')
}
