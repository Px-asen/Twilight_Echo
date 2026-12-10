'use strict'
// A mock mobile and media endpoint for the original JS package, serving MQTT only on 127.0.0.1.
const http=require('node:http'),{randomUUID}=require('node:crypto'),fs=require('node:fs'),assert=require('node:assert/strict')
exports.open=async function(originalWebSocket,scope,image){
 const server=http.createServer();const WebSocket=originalWebSocket,WebSocketServer=WebSocket.Server;const endpoint='wss://mu.y.qq.com/ws/handshake';const wss=new WebSocketServer({server,path:'/ws/handshake',handleProtocols:p=>Array.from(p).includes('mqtt')?'mqtt':false})
 let id='',socket=null,phase=0,subscriptions=0;const data=JSON.parse(fs.readFileSync(require('node:path').join(require('node:path').dirname(image),'private-library.json'),'utf8'));
 wss.on('connection',s=>{let started=false;const current=id;s.on('message',raw=>{const b=Buffer.from(raw);const topic='management.qrcode_login/'+current;
 if(b[0]===16&&b.includes(Buffer.from('MQTT'))&&b.includes(Buffer.from(current))){started=true;s.send(Buffer.from([32,3,0,0,0]));return}
 if(started&&b[0]===130&&b.includes(Buffer.from(topic))&&b.includes(Buffer.from('unicast'))){socket=s;phase=1;subscriptions++;s.send(Buffer.from([144,4,0,1,0,0]));return}
 if(b[0]===192){s.send(Buffer.from([208,0]));return};s.close()})});
 await new Promise(done=>server.listen(0,'127.0.0.1',done));const local='ws://127.0.0.1:'+server.address().port+'/ws/handshake'
 const encode=v=>{const out=[];do{const a=v%128;v=Math.floor(v/128);out.push(v?a|128:a)}while(v);return Buffer.from(out)}
 const png=fs.readFileSync(image).toString('base64')
 return {WebSocket:class {constructor(url,protocol){assert.equal(scope(),'qq');assert.equal(url,endpoint);assert.equal(protocol,'mqtt');return new WebSocket(local,'mqtt')}},
 api(url,options){if(url.hostname==='api.tencentmusic.com'&&url.pathname==='/tme/trpc/proxy')return {data:{q16:'offline-device-only',q36:'offline-device-only-36'}}
 assert.equal(url.hostname,'u.y.qq.com');assert.equal(url.pathname,'/cgi-bin/musicu.fcg');const v=JSON.parse(options.body),op=v.req_0;let payload;
 switch(op.method){case 'GetSession':payload={session:{uid:'offline-registration',sid:'offline-session'}};break;
 case 'CreateQRCode':id='offline-'+randomUUID();phase=0;socket?.close();socket=null;payload={qrcodeID:id,qrcode:png,expiresIn:150};break;
 case 'Login':assert.equal(phase,3);assert.equal(op.param.qrCodeID,id);assert.equal(op.param.token,'offline-mobile-approval');assert.equal(Number(op.param.musicid),41029);phase=4;payload={musicid:'41029',musickey:'offline-qq-completed',loginType:6};break;
 case 'GetPlaylistByUin':assert.equal(v.comm.authst,'offline-qq-completed');assert.equal(String(op.param.uin),'41029');payload={v_playlist:data.playlists};break;
 case 'CgiGetDiss':{assert.equal(v.comm.authst,'offline-qq-completed');const list=op.param.dirid===201?'201':String(op.param.disstid);payload={songlist:data.members[list].map(mid=>data.tracks[mid])};break;}
 case 'UrlGetVkey':{assert.equal(v.comm.authst,'offline-qq-completed');const mid=op.param.songmid[0];assert(data.tracks[mid]);payload={sip:['https://dl.stream.qqmusic.qq.com/'],midurlinfo:[{songmid:mid,purl:'private/'+mid+'.wav'}]};break;}
 case 'GetLoginUserInfo':assert(phase>=4);assert.equal(v.comm.authst,'offline-qq-completed');phase=5;payload={userInfo:{nick:'海风收藏家'}};break;
 default:throw Error('unsupported fixture account operation')
 }return {code:0,req_0:{code:0,data:payload}}},
 phone(e){assert(socket?.readyState===WebSocket.OPEN);if(e==='disconnect'){socket.close();return}const expected=e==='authorized'?2:1;assert.equal(phase,expected);phase=e==='authorized'?3:e==='scanned'?2:6;const topic=Buffer.from('management.qrcode_login/'+id),len=Buffer.alloc(2);len.writeUInt16BE(topic.length);const body=Buffer.concat([len,topic,Buffer.from([0]),Buffer.from(JSON.stringify(e==='authorized'?{type:e,uin:'41029',qqmusic_key:'offline-mobile-approval'}:{type:e}))]);socket.send(Buffer.concat([Buffer.from([48]),encode(body.length),body]));},
 get subscriptions(){return subscriptions},async close(){for(const c of wss.clients)c.terminate();await new Promise(ok=>wss.close(ok));await new Promise(ok=>server.close(ok))}}
}
