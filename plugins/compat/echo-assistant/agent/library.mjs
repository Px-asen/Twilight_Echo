// Adapt the GPUI host's actual library rows, not a fabricated page count or revision.
// Hosts returning the original structured page keep their own pagination and filters.
const PAGE = 200
const orderKey = { recentlyAdded:'addedAt', lastPlayed:'lastPlayedAt', insertion:'rowidSeq' }
const writable = new Set(['title','artist','album','albumArtist','genre','composer','year'])
function row(r) {
  return { ...r, format: r.format ?? r.codec, bitDepth: r.bitDepth ?? r.bitsPerSample,
    cover: r.cover ?? (r.coverRef || r.coverSource || null) }
}
function rows(value) {
  if (!Array.isArray(value)) throw new Error('宿主没有返回可读取的曲库分页')
  return value.map(row)
}
export function adaptLibrary(library) {
  const nativePage=async query => {
    const value=await library.queryTracks(query)
    if (!Array.isArray(value)) return value
    return { tracks:rows(value), offset:query.offset||0, total:null, arrayPage:true }
  }
  return {
    ...library,
    scanPage:nativePage,
    async queryTracks(query) {
      const first=await nativePage({...query,offset:0,limit:PAGE})
      // A conforming host can resolve its own bounded query, including database collation.
      if (!first.arrayPage) return query.offset===0 && query.limit===PAGE ? first : library.queryTracks(query)
      const all=[...first.tracks]
      let count=first.tracks.length
      while(count===PAGE){
        const page=await nativePage({...query,offset:all.length,limit:PAGE})
        all.push(...page.tracks);count=page.tracks.length
      }
      const clean=s=>String(s??'').trim().toLowerCase()
      const filtered=all.filter(t=>(!query.artist||clean(t.artist)===clean(query.artist))&&(!query.genre||clean(t.genre)===clean(query.genre)))
      const key=orderKey[query.sort] || query.sort || 'title'
      const direction=query.direction==='desc'?-1:1
      filtered.sort((a,b)=>{
        const x=a[key]??'', y=b[key]??''
        return direction*(typeof x==='number'&&typeof y==='number'?x-y:String(x).localeCompare(String(y)))
      })
      return { tracks:filtered.slice(query.offset,query.offset+query.limit), total:filtered.length,offset:query.offset }
    },
    async getTracksByIds(ids) {
      const result=await library.getTracksByIds(ids)
      return Array.isArray(result)?{tracks:rows(result)}:result
    },
    async patchTracks(patches) {
      // The GPUI write bridge supports these metadata fields. Never report
      // success for a field silently ignored by a narrower writer.
      const unknown=patches.flatMap(p=>Object.keys(p.patch||{})).find(k=>!writable.has(k))
      if(unknown)throw new Error('GPUI 当前不能写入此元数据字段：'+unknown)
      const value=await library.patchTracks(patches)
      const result=Array.isArray(value)?{tracks:rows(value)}:value
      if(result?.tracks?.length!==patches.length)throw new Error('宿主未确认全部曲目的修改，请重新读取曲库')
      return result
    }
  }
}
