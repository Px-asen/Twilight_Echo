// GPUI compatibility entry. Upstream config, formatting and panel: sh1rotr1 (MIT).
import {buildConfigFields, migrateConfig, readConfigFormValues} from './lib/config.mjs'
import {buildSummary, hasLowBattery, isLowBattery, visibleDevices} from './lib/format.mjs'

const OVERVIEW='powerpulse.overview', TOAST='powerpulse.toast'
const denied='尚未允许读取设备电量。请在「设置 → 插件 → PowerPulse」中开启只读访问。'

export async function activate(context) {
  const stored = await context.settings.get('config')
  let cfg={...migrateConfig(stored),readBattery:stored?.readBattery===true}
  let latest=null, lastAttempt=0, inFlight=null, generation=0
  async function overview(force=false) {
    if(!cfg.readBattery) return form([],null,denied)
    if(!force && latest && Date.now()-lastAttempt<cfg.intervalSec*1000) return latest
    if(inFlight) return inFlight
    const g=generation
    const request=(async()=>{
      let result
      try {
        const read=globalThis.__twilight_read_powerpulse
        if(typeof read!=='function')throw new Error('此版本没有获得只读设备电量接口。')
        const snap=JSON.parse(await read())
        if(snap.error)throw new Error(snap.error)
        result=form(snap.devices,snap.updatedAt,null)
      }catch(e){result=form([],null,String(e?.message||e))}
      if(g!==generation)return overview(false) // Consent or filters changed while Windows was reading.
      latest=result;lastAttempt=Date.now()
      return result
    })()
    inFlight=request
    try{return await request}finally{if(inFlight===request)inFlight=null}
  }
  function form(rows,at,error) {
    const snap={devices:rows,updatedAt:at,error}
    const devices=visibleDevices(snap,cfg).map(d=>({...d,low:isLowBattery(d,cfg.lowThreshold)}))
    const label=error||buildSummary(snap,cfg)
    return {kind:'settings-form',submitCommand:OVERVIEW,notice:label,fields:[{
      key:'readBattery',label:'允许只读设备电量',description:'仅返回电池名称、电量和充电状态，不读取文件或执行脚本。',type:'toggle',value:cfg.readBattery
    },...buildConfigFields(cfg)],devices,error,config:{...cfg,updatedAt:at}}
  }
  context.twilight.ui.onCommand(OVERVIEW,async(payload)=>{
    if(payload && ['readBattery','intervalSec','showSystem','lowThreshold'].some(k=>Object.prototype.hasOwnProperty.call(payload,k))) {
      const next={...readConfigFormValues(payload,cfg),readBattery:payload.readBattery===undefined?cfg.readBattery:payload.readBattery===true||payload.readBattery==='true'}
      await context.settings.set('config',next)
      generation++;inFlight=null;latest=null;cfg=next
      return {form:await overview()}
    }
    return overview(!!payload?.refresh)
  })
  context.twilight.ui.onCommand(TOAST,async()=>{
    const result=await overview()
    await context.twilight.ui.notify({kind:result.error||hasLowBattery(result,result.config)?'warning':'info',message:result.notice,durationMs:4500})
    return result.notice
  })
  context.twilight.experience.onRequest(async req=>{
    if(req?.command!==OVERVIEW)throw new Error('不支持的设备电量请求')
    return overview(!!req?.args?.[0]?.refresh)
  })
  for(const item of [
    {id:'powerpulse-titlebar',kind:'titleBarButton',title:'设备电量',description:'打开设备电量面板'},
    {id:'powerpulse-settings',kind:'settingsPanel',title:'PowerPulse 设备电量',description:'本机和蓝牙电池。仅使用 Windows 已上报的数据。',icon:'ph ph-battery-full',command:OVERVIEW,autoLoad:true},
    {id:'powerpulse-bar',kind:'playerBarButton',title:'设备电量',description:'显示当前电量摘要',icon:'ph ph-battery-full',command:TOAST}
  ]) await context.twilight.ui.register(item)
}
