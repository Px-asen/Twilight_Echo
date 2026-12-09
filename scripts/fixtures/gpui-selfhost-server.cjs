'use strict'
// In-process protocol doubles. They bind only to an ephemeral loopback port.
// Receipts contain endpoint names and item/page numbers, never URLs, headers or credentials.
const http = require('node:http')
const { randomBytes, createHash } = require('node:crypto')
function wave(seed) {
  const rate=48000,frames=rate*2,b=Buffer.alloc(44+frames*4)
  b.write('RIFF');b.writeUInt32LE(b.length-8,4);b.write('WAVEfmt ',8);b.writeUInt32LE(16,16);b.writeUInt16LE(1,20);b.writeUInt16LE(2,22);b.writeUInt32LE(rate,24);b.writeUInt32LE(rate*4,28);b.writeUInt16LE(4,32);b.writeUInt16LE(16,34);b.write('data',36);b.writeUInt32LE(frames*4,40)
  for(let f=0;f<frames;f++){const v=Math.round(9000*Math.sin(2*Math.PI*(180+seed%233)*f/rate));b.writeInt16LE(v,44+f*4);b.writeInt16LE(-v,46+f*4)}
  return b
}
// Small deterministic RGB artwork; image bytes are local, credential-free fixture content.
function coverPng(){
  const {deflateSync,crc32}=require('node:zlib'),w=32,h=32;
  const chunk=(name,data)=>{const bits=Buffer.concat([Buffer.from(name),data]),len=Buffer.alloc(4),crc=Buffer.alloc(4);len.writeUInt32BE(data.length);crc.writeUInt32BE(crc32(bits));return Buffer.concat([len,bits,crc])};
  const ih=Buffer.alloc(13);ih.writeUInt32BE(w);ih.writeUInt32BE(h,4);ih[8]=8;ih[9]=2;
  const pixels=Buffer.alloc(h*(1+w*3));for(let y=0;y<h;y++)for(let x=0;x<w;x++){const i=y*(1+w*3)+1+x*3;pixels[i]=32+x*3;pixels[i+1]=78+y*4;pixels[i+2]=122+(x+y)%90;}
  return Buffer.concat([Buffer.from([137,80,78,71,13,10,26,10]),chunk('IHDR',ih),chunk('IDAT',deflateSync(pixels)),chunk('IEND',Buffer.alloc(0))]);
}
const rows=Array.from({length:107},(_,i)=>({id:'r'+String(i+1).padStart(3,'0'),title:i===104||i===105?'灯塔夜航':`海岸录音 ${String(i+1).padStart(3,'0')}`,artist:i===105?'林澄':'栗青',album:'沿岸拾音',albumId:'coast',albumArtist:'林澄',duration:2,contentType:'audio/wav',suffix:'wav',track:i+1,bitRate:1536,samplingRate:48000,bitDepth:16,size:384044}))
const list={id:'night',name:'沿海夜行',songCount:rows.length,owner:'Library QA'}
const album={id:'coast',name:'沿岸拾音',artist:'林澄',songCount:rows.length}
const jf=t=>({Id:t.id,Type:'Audio',Name:t.title,Artists:[t.artist],ArtistItems:[{Id:t.artist,Name:t.artist}],Album:t.album,AlbumId:t.albumId,AlbumPrimaryImageTag:'fixture',RunTimeTicks:20000000})
exports.start=async()=>{
  const password=randomBytes(24).toString('hex'),token=randomBytes(24).toString('hex'),username='Library QA',log=[]
  let deny=false,redirect='',sinkHits=0;
  const sink=http.createServer((_,res)=>{sinkHits++;res.writeHead(410);res.end()});
  await new Promise(ok=>sink.listen(0,'127.0.0.1',ok));
  const redirectTo='http://127.0.0.1:'+sink.address().port+'/closed';

  const srv=http.createServer(async(req,res)=>{
    const url=new URL(req.url,'http://fixture.invalid'),isJ=url.pathname.startsWith('/jelly/'),route=isJ?url.pathname.slice(7):url.pathname.replace(/^\/nav\/rest\//,'').replace(/\.view$/,'')
    const q=url.searchParams,send=(code,data)=>{res.writeHead(code,{'Content-Type':'application/json'});res.end(JSON.stringify(data))}
    const nav=(data,status='ok')=>send(200,{'subsonic-response':{status,version:'1.16.1',...data}})
    const entry={source:isJ?'jellyfin':'navidrome',route:route.replace(/^Audio\/[^/]+\/universal$/,'stream').replace(/^Users\/[^/]+$/,'user').replace(/^Items\/[^/]+\/Images\/Primary$/,'cover'),method:req.method};log.push(entry)
    try{
      if(isJ&&route==='Users/AuthenticateByName'){let body='';for await (const c of req) body+=c;const p=JSON.parse(body);entry.valid=p.Username===username&&p.Pw===password&&!deny
        if(!entry.valid)return send(401,{error:'Bad credentials'});return send(200,{User:{Id:'fixture-user',Name:username},AccessToken:token})}
      const ok=isJ?(String(req.headers.authorization||'').includes('Token="'+token+'"')||q.get('api_key')===token):(q.get('u')===username&&q.get('t')===createHash('md5').update(password+(q.get('s')||'')).digest('hex'))
      entry.valid=ok&&!deny
      if(!entry.valid)return isJ?send(401,{error:'Login required'}):nav({error:{code:40,message:'Authentication failed'}},'failed')
      const stream=(isJ&&/^Audio\/r\d+\/universal$/.test(route))||(!isJ&&route==='stream');
      if((redirect==='media'&&stream)||(redirect==='api'&&!stream)){
        entry.refusedRedirect=true;res.writeHead(302,{Location:redirectTo});res.end();return
      }
      if(isJ&&route==='Users/fixture-user')return send(200,{Id:'fixture-user',Name:username})
      if(!isJ&&route==='getUser')return nav({user:{username}})
      if(isJ&&(route==='Items'||route==='Playlists/night/Items')){const offset=Number(q.get('StartIndex')||0),limit=Number(q.get('Limit')||100),needle=q.get('SearchTerm');let items=q.get('IncludeItemTypes')==='Playlist'?[{Id:'night',Type:'Playlist',Name:list.name,ChildCount:rows.length}]:rows.filter(t=>!needle||t.title.includes(needle)).map(jf);Object.assign(entry,{offset,limit,kind:q.get('IncludeItemTypes')||'Audio'});return send(200,{Items:items.slice(offset,offset+limit),TotalRecordCount:items.length})}
      if(!isJ&&route==='search3'){const offset=Number(q.get('songOffset')||0),limit=Number(q.get('songCount')||0);Object.assign(entry,{offset,limit});return nav({searchResult3:{song:rows.filter(t=>t.title.includes(q.get('query')||'')).slice(offset,offset+limit),album:q.get('albumCount')!=='0'?[album]:[]}})}
      if(!isJ&&route==='getPlaylists')return nav({playlists:{playlist:[list]}})
      if(!isJ&&route==='getPlaylist')return nav({playlist:{...list,entry:rows}})
      if(!isJ&&route==='getAlbum')return nav({album:{...album,song:rows}})
      if(!isJ&&route==='getRandomSongs')return nav({randomSongs:{song:rows.slice(0,12)}})
      if(!isJ&&route==='getLyricsBySongId')return nav({lyricsList:{structuredLyrics:[]}})
      if(!isJ&&route==='getLyrics')return nav({lyrics:{value:'远处的灯塔'}})
      if((!isJ&&route==='getCoverArt')||(isJ&&/^Items\/[^/]+\/Images\/Primary$/.test(route))){res.writeHead(200,{'Content-Type':'image/png'});res.end(coverPng());return}
      if((isJ&&/^Audio\/r\d+\/universal$/.test(route))||(!isJ&&route==='stream')){
        const id=isJ?route.split('/')[1]:q.get('id'),n=Number(id?.slice(1));if(!rows.some(t=>t.id===id))return send(404,{error:'Unknown track'})
        const b=wave(n),r=/^bytes=(\d+)-(\d*)$/.exec(req.headers.range||'');const lo=r?+r[1]:0,hi=r?.[2]?Math.min(+r[2],b.length-1):b.length-1
        Object.assign(entry,{id,start:lo,end:hi});if(lo>hi){res.writeHead(416);res.end();return}
        res.writeHead(r?206:200,{'Content-Type':'audio/wav','Accept-Ranges':'bytes','Content-Length':hi-lo+1,...(r?{'Content-Range':`bytes ${lo}-${hi}/${b.length}`}:{})});res.end(req.method==='HEAD'?undefined:b.subarray(lo,hi+1));return
      }
      send(404,{error:'Unsupported fixture endpoint'})
    }catch{send(500,{error:'Invalid fixture request'})}
  })
  await new Promise(ok=>srv.listen(0,'127.0.0.1',ok))
  const origin='http://127.0.0.1:'+srv.address().port
  return {server:{jellyfin:origin+'/jelly',navidrome:origin+'/nav'},username,password,token,log,deny(v){deny=v},redirect(v){redirect=v},get sinkHits(){return sinkHits},async close(){for(const listener of [srv,sink]){listener.closeAllConnections();await new Promise(ok=>listener.close(ok))}}}
}
