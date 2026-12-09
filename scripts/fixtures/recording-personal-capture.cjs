const {app,BrowserWindow}=require('electron'),fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
app.setPath('userData',fs.mkdtempSync(path.join(__dirname,'electron-profile-')))
app.disableHardwareAcceleration();app.commandLine.appendSwitch('force-device-scale-factor','1')
app.whenReady().then(async()=>{
  const w=new BrowserWindow({show:false,focusable:false,skipTaskbar:true,frame:false,width:1264,height:727,useContentSize:true,webPreferences:{offscreen:true,backgroundThrottling:false}})
  w.webContents.setAudioMuted(true)
  const js=s=>w.webContents.executeJavaScript(s), wait=()=>new Promise(r=>setTimeout(r,220))
  const snap=async(name,data)=>{
    assert(!w.isVisible()&&!w.isFocused())
    fs.writeFileSync(path.join(__dirname,'electron-'+name+'.json'),JSON.stringify({hidden:true,...data}))
    fs.writeFileSync(path.join(__dirname,'electron-'+name+'.png'),(await w.webContents.capturePage()).toPNG())
  }
  await w.loadURL(require('node:url').pathToFileURL(path.join(__dirname,'index.html')).href)
  await wait()
  const click=async q=>{await js('document.querySelector('+JSON.stringify(q)+').click()');await wait()}
  await click('.tab-pill:nth-child(2)')
  for(const [name,selector,saved,draft] of [['initial',null,null,null],['draft','.step-pill:nth-child(7)',null,3.5],['saved','.rating-actions .primary-btn',7,null],['half-star','.star-unit:nth-child(2) .star-hit.left',3,null],['clear','.rating-actions button:nth-child(2)',null,null]]){
    if(selector)await click(selector)
    assert.equal(await js('fixtureSteps()'),saved)
    const draftText=await js('document.querySelector(".rating-draft")?.textContent??null')
    assert.equal(Boolean(draftText),draft!==null)
    await snap(name,{saved,draft:draftText,display:await js('document.querySelector(".saved-rating").textContent')})
  }
  if(process.argv.includes('--personal-evidence')){
    const button=async text=>{
      await js('(()=>{const b=[...document.querySelectorAll("dialog button")].find(x=>x.textContent.trim()==='+JSON.stringify(text)+' && x.offsetHeight>0);if(!b)throw Error('+JSON.stringify('Missing '+text)+');b.scrollIntoView({block:"nearest"});b.click()})()');await wait()
    }
    const input=async (selector,val)=>{await js('(()=>{const i=document.querySelector('+JSON.stringify(selector)+');i.value='+JSON.stringify(val)+';i.dispatchEvent(new Event("input",{bubbles:true}));i.form.requestSubmit()})()');await wait()}
    for(const [name,text] of [['preference-initial','重新读取偏好'],['favorite','喜欢'],['ban','禁播'],['unban','取消禁播'],['manager','管理标签'],['create',null],['assigned','加入当前条目'],['detail','night'],['renamed','重命名'],['removed','移出'],['confirm-delete','删除'],['deleted','确认删除标签']]){
      if(text)await button(text)
      if(name==='create')await input('.tag-manager form input','night')
      if(name==='renamed')await input('.tag-list form input','studio')
      const data=await js('fixturePersonal()')
      const ok={favorite:data.preference==='favorite',ban:data.preference==='ban',unban:data.preference==='none',create:data.tag?.name==='night',assigned:data.assigned,detail:data.assigned,renamed:data.tag?.name==='studio',removed:!data.assigned,deleted:!data.tag}[name]
      if(ok!==undefined)assert.ok(ok,name)
      await snap(name,data)
    }
  }
  w.destroy();app.quit()
}).catch(e=>{console.error(e);app.exit(1)})
