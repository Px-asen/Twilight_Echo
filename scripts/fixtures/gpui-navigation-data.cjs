'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
const owner='com.example.navigation-pins',first='plugin:'+owner+':field',second='plugin:'+owner+':crate'
exports.settings={version:1,order:[first,second,'local-home'],hidden:['analytics','radio','network']}
exports.extensions=[{pluginId:owner,ui:[
 {pluginId:owner,id:'field',kind:'sidebarPage',title:'声场笔记',description:'记录试听位置与版本',icon:'ph ph-headphones',command:'field.read'},
 {pluginId:owner,id:'crate',kind:'localSidebarItem',title:'唱片匣',description:'整理本机收藏',icon:'pi pi-bookmark',command:'crate.read'}
],themes:[]}]
exports.exercise=async({win,js,wait,sleep,file})=>{
 win.setContentSize(1040,720)
 const mouse=async sel=>{const [x,y]=await js('(()=>{const e=document.querySelector('+JSON.stringify(sel)+');e.scrollIntoView({block:"nearest"});const b=e.getBoundingClientRect();return [Math.round(b.x+b.width/2),Math.round(b.y+b.height/2)]})()');for(const t of ['mouseMove','mouseDown','mouseUp'])win.webContents.sendInputEvent({type:t,x,y,...(t==='mouseMove'?{}:{button:'left',clickCount:1})});await sleep(120)}
 const shot=async id=>{await wait('Math.abs(new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".side-menu")).transform).m41)<0.05');await sleep(180);await win.webContents.capturePage();await sleep(100);fs.writeFileSync(file(id+'.png'),(await win.webContents.capturePage()).toPNG())}
 const edit='.side-menu [aria-label="编辑页面"]', dialog='.navigation-pages-dialog', field='[aria-label="显示声场笔记"]'
 await wait('document.querySelector('+JSON.stringify('[data-page-id="'+first+'"]')+')')
 if(!await js('document.querySelector(".side-menu")?.classList.contains("open")')){await mouse('.title-bar .menu-btn')}
 await shot('00-installed')
 await mouse(edit);await wait('document.querySelector(".navigation-pages-dialog[open]")')
 const geometry=await js(`(()=>{const row=document.querySelector('.navigation-page-row'),r=e=>{const s=getComputedStyle(e),b=e.getBoundingClientRect();return {bounds:[b.x,b.y,b.width,b.height],font:s.fontSize,fill:s.color,gap:s.gap,margin:s.margin,padding:s.padding}};return Object.fromEntries([['row',row],['handle',row.querySelector('.drag-handle')],['checkbox',row.querySelector('input')],['destination',row.querySelector('.page-destination')],['icon',row.querySelector('.page-destination i')],['title',row.querySelector('strong')],['description',row.querySelector('small')],['header',document.querySelector('.navigation-pages-dialog p')]].map(([k,e])=>[k,r(e)]));})()`)
 fs.writeFileSync(file('editor-layout.json'),JSON.stringify(geometry,null,2))
 if(process.env.TWILIGHT_GPUI_NAVIGATION_GEOMETRY) return
 const rows=await js('Array.from(document.querySelectorAll(".page-destination"),e=>({title:e.querySelector("strong").innerText,description:e.querySelector("small").innerText,custom:e.querySelector("i")?.className}))')
 assert.equal(rows[0].title,'声场笔记');assert.equal(rows[1].title,'唱片匣');assert.equal(rows.filter(r=>r.description.includes('尚未启用')||r.description.includes('需要启用网易云')).length,4)
 fs.writeFileSync(file('navigation-data.json'),JSON.stringify(rows,null,2));await shot('01-editor')
 await mouse('[aria-label="下移声场笔记"]');await mouse(field);await mouse(dialog+' button.primary');await wait('!document.querySelector(".navigation-pages-dialog")');await shot('02-saved-hidden')
 assert.equal(await js('Boolean(document.querySelector('+JSON.stringify('[data-page-id="'+first+'"]')+'))'),false)
 await mouse(edit);await wait('document.querySelector(".navigation-pages-dialog[open]")')
 assert.equal(await js('document.querySelector(".page-destination strong").innerText'),'唱片匣')
 await shot('04-editor-restored');await mouse(field);await mouse(dialog+' button.primary');await wait('!document.querySelector(".navigation-pages-dialog")');await shot('05-shown')
}

if (process.env.TWILIGHT_GPUI_COMMAND_PAGE) Object.assign(exports,require("./plugin-command-page.cjs"))
