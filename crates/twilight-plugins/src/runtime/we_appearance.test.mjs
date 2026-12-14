import { test } from 'node:test'
import assert from 'node:assert/strict'
import { registerWallpaperAppearance } from './we_appearance.mjs'

test('reopening, filtering and applying do not reuse the previous Steam account', async () => {
  const commands = new Map()
  let active = 'first'
  let cached = []
  registerWallpaperAppearance({
    register: (key, fn) => commands.set(key, fn),
    state: () => ({}),
    items: (refresh) => {
      if (refresh) cached = [{ id: active, title: active, type: 'video' }]
      return cached
    },
    filter: (items) => items,
    props: () => ({ props: [] })
  })
  const selected = (key) => commands.get('we.appearance.' + key)().fields.find((f) => f.key === 'wallpaper').value
  assert.equal(selected('open'), 'first')
  active = 'second'
  assert.equal(selected('open'), 'second')
  active = 'third'
  assert.equal(selected('filtering'), 'third')
  active = 'first'
  await assert.rejects(commands.get('we.appearance.apply')({ wallpaper: 'third' }), /壁纸不存在/)
})

test('wallpaper properties retain types, conditions, defaults and per-project overrides', async () => {
  const commands = new Map()
  const state = {selected:'web',userProps:{},quality:'original',fit:'cover',scrim:'20'}
  const defs=[
    {name:'section',ptype:'group',text:'颜色与运动'},
    {name:'enabled',ptype:'bool',text:'启用',value:true},
    {name:'mode',ptype:'combo',text:'模式',value:1,options:[{label:'数字',value:1},{label:'字符串',value:'1'},{label:'布尔',value:false}]},
    {name:'speed',ptype:'slider',text:'速度',value:0.5,min:0,max:1,step:0.05,condition:'enabled.value === true'},
    {name:'tint',ptype:'color',text:'色彩',value:'0.12 0.35 0.8'},
    {name:'file',ptype:'file',text:'图片',value:'',files:['assets/good.png']},
    {name:'hint',ptype:'text',text:'完整静态说明'},
  ]
  let published=0,persisted=0
  registerWallpaperAppearance({register:(k,v)=>commands.set(k,v),state:()=>state,items:()=>[{id:'web',type:'web',title:'网页'},{id:'application',type:'application',title:'预览'}],filter:a=>a,
    props:item=>({props:item?.id==='web'?defs.map(p=>({...p,value:state.userProps.web?.[p.name]??p.value})):[]}),
    publish:()=>published++,persist:async()=>persisted++,control:()=>{},update:()=>{},apply:async i=>{state.selected=i.id},save:async()=>({message:'ok'})})
  const run=(k,v={})=>commands.get('we.appearance.'+k)(v)
  const fields=f=>f.fields??f.form.fields
  assert.equal(fields(await run('open')).find(p=>p.key==='wep.2').value,'1')
  await run('properties',{'wep.4':'#1f59cc'})
  assert.equal(state.userProps.web?.tint,undefined)
  await run('coverage',{miniCover:'false',playbackBg:'true'})
  assert.equal(state.miniCover,false)
  assert.equal(state.playbackBg,true)
  await run('properties',{'wep.2':'"1"','wep.3':'0.75','wep.4':'#00ff00','wep.5':'../../private.png'})
  assert.equal(state.userProps.web.mode,'1')
  assert.equal(state.userProps.web.speed,0.75)
  assert.equal(state.userProps.web.tint,'0 1 0')
  assert.equal(state.userProps.web.file,undefined)
  const off=await run('properties',{'wep.1':'false'})
  assert(!fields(off).some(p=>p.key==='wep.3'))
  assert.equal(state.userProps.web.speed,0.75)
  await run('resetProperties')
  assert.equal(state.userProps.web,undefined)
  assert(fields(await run('open')).some(p=>p.key==='wep.3'))
  await run('apply',{wallpaper:'application'})
  assert.equal(state.selected,'application')
  assert(!fields(await run('open')).some(p=>p.key.startsWith('wep.')))
  assert.equal(published,4)
  assert.equal(persisted,5)
})
