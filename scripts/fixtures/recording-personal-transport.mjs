import { shallowRef } from 'vue'

// The reference mounts the original Vue components. Only their Core transport is
// replaced, so the offscreen renderer never connects to a real library or output.
const state = shallowRef({epoch:'fixture',ratingsRevision:0,catalogRevision:1,libraryRevision:1,entityMetadataRevision:0,preferencesRevision:0,tagsRevision:0})
const item={id:'rec-nocturne',kind:'recording',title:'Nocturne',artist:'Twilight Quartet',sourceCount:1,inLibrary:true}
const targetKey=JSON.stringify(['entity','recording',item.id])
const history=[]
let steps=null, preference=null, tag=null, assigned=false, version=0
const prefs = () => ({entityId:item.id,kind:'recording',scope:'entity',value:preference&&{state:preference,revision:1,updatedAt:1},token:{preferencesRevision:0,linkRevision:0,targetKey}})
const token = () => ({tagsRevision:version,catalogRevision:1,contentRevision:1,linkRevision:0})
const page = (items,more={}) => ({...more,items,total:items.length,offset:0,token:token()})
const api={
  state,
  async query(name){
    switch(name){
      case 'catalog.query':case 'ratings.targets':return {items:[item],offset:0,total:1,revision:1}
      case 'ratings.detail':return {entityId:item.id,kind:'recording',scope:'entity',value:steps==null?null:{steps,revision:history.length,updatedAt:1},token:{ratingsRevision:history.length,linkRevision:0,targetKey}}
      case 'ratings.history':return {items:history,offset:0,total:history.length}
      case 'preferences.detail':return prefs()
      case 'tags.entity':return page(assigned?[tag]:[],{entityId:item.id})
      case 'tags.list':return page(tag?[tag]:[])
      case 'tags.members':return page(assigned?[item]:[],{tag})
      case 'tags.recordings':return page(assigned?[{recordingId:item.id,title:item.title,artist:item.artist,sourceId:'source-nocturne',provider:'local',sourceCount:1}]:[],{tag})
      default:throw Error(name)
    }
  },
  async command(name,q){
    switch(name){
      case 'ratings.set': steps=q.steps;history.unshift({seq:history.length+1,steps,updatedAt:1,reason:steps==null?'clear':'set'});return
      case 'preferences.set':preference=q.state;return prefs()
      case 'tags.create':tag={id:'night-set',name:q.name,nameRevision:1,membersRevision:0,memberCount:0,updatedAt:1};break
      case 'tags.member.set':assigned=q.present;tag={...tag,memberCount:assigned?1:0,membersRevision:tag.membersRevision+1};break
      case 'tags.rename':tag={...tag,name:q.name,nameRevision:tag.nameRevision+1};break
      case 'tags.delete':tag=null;assigned=false;break
      default:throw Error(name)
    }
    version++;return {token:token(),tag}
  }
}
export const useCoreConnection=()=>api
window.fixtureSteps=()=>steps
window.fixturePersonal=()=>({preference,tag,assigned})
