'use strict'
// Keep the original zero-window playback supervisor, real original Core, SOAP backend and
// simulated silent audio process. Change only the fixture's media, gestures and loopback binds.
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),Module=require('node:module');
const [root,dir]=process.argv.slice(2).map(p=>path.resolve(p)),file=path.join(root,'scripts/core-cast-headless.test.cjs');fs.mkdirSync(dir,{recursive:true});
let src=fs.readFileSync(file,'utf8').replaceAll('\r\n','\n');
const change=(a,b)=>{assert(src.includes(a),'missing fixture anchor: '+String(a).slice(0,45));src=src.replace(a,b)};
change("actions.push(action)","actions.push(action); if(action==='SetAVTransportURI'){position=0;state='STOPPED'}");
const guard="const net=require('node:net'),listen=net.Server.prototype.listen;net.Server.prototype.listen=function(...a){if(typeof a[0]==='object' && a[0] && 'port'in a[0])a[0]={...a[0],host:'127.0.0.1'};else if(typeof a[0]==='number'){if(typeof a[1]==='string')a[1]='127.0.0.1';else a.splice(1,0,'127.0.0.1')}return listen.apply(this,a)};";
change('banner: { js: `module.paths.unshift(', 'banner: { js: `'+guard+'module.paths.unshift(');
change("tracks: [{ id: 'one', title: 'One', source: 'local', filePath: file, duration: 60 }]", "tracks: ['one','two','three'].map(id=>({id,title:id,source:'local',filePath:join(profile,id+'.wav'),duration:60}))");
change("writeFileSync(file, 'silent-media-fixture')", "for(const id of ['one','two','three'])writeFileSync(join(profile,id+'.wav'),'silent-media-fixture')");
src=src.replaceAll('assert.equal(source, file)','assert.equal(require("node:path").dirname(source),profile)').replaceAll('assert.equal(path, file)','assert.equal(require("node:path").dirname(path),profile)');
change("ids: ['one'], sort: 'playlist'","ids:['one','two','three'],sort:'playlist'");
change("const actions = []", "let denyPause=false;const actions = []");
change("if (req.url === '/finish')", "if(req.url==='/early-stop'){state='STOPPED';position=6;res.end();return}if(req.url==='/failpause'){denyPause=true;res.end();return}if (req.url === '/finish')");
change("if (action === 'Pause') state", "if(action==='Pause'&&denyPause){denyPause=false;res.writeHead(500);res.end('Pause not acknowledged');return}if (action === 'Pause') state");
const start=src.indexOf("  await request('command', 'playback.seek'"),end=src.indexOf("  app.quit()",start);
assert(start>0&&end>start);src=src.slice(0,start)+`
  const marks=[];const sample=async name=>{const x=await request('query','state.snapshot');marks.push({name,state:x.playback.state,pos:x.playback.position,backend:x.playback.outputBackend,occurrence:x.queue.occurrenceId,index:x.queue.index,phase:x.cast.phase});return x};
  await sample('load');await request('command','playback.seek',{position:30});await sample('seek');
  await request('command','playback.pause');await sample('pause');await request('command','playback.play');await sample('resume');
  await request('command','playback.next');await sample('next');await request('command','playback.previous');await sample('previous');
  await request('command','playback.seek',{position:59});await fetch(process.argv[3]+'/finish');const before=marks.at(-1).occurrence;
  const until=Date.now()+5500;while(Date.now()<until){const x=await request('query','state.snapshot');if(x.queue.occurrenceId!==before)break;await new Promise(r=>setTimeout(r,100))}await sample('natural');
  await fetch(process.argv[3]+'/early-stop');const earlyLimit=Date.now()+4500;while(Date.now()<earlyLimit){let v=await request('query','state.snapshot');if(v.playback.state==='stopped')break;await new Promise(r=>setTimeout(r,100))}
  await sample('early');await request('command','playback.play');
  await request('command','playback.seek',{position:12});const current=await sample('beforeEnd');await request('command','cast.end',{revision:current.cast.revision});const back=await sample('end');
  await request('command','cast.start',{revision:back.cast.revision,deviceId:'loopback-only',queue:{id:back.queue.id,revision:back.queue.revision,occurrenceId:back.queue.occurrenceId}});
  await fetch(process.argv[3]+'/failpause');await assert.rejects(request('command','playback.pause'));const fault=await sample('pauseFailed');
  await request('command','cast.end',{revision:fault.cast.revision});await sample('endAfterFault');
  await request('command','playback.mode',{mode:'sequential'});const tail=await sample('preTerminal');await request('command','cast.start',{revision:tail.cast.revision,deviceId:'loopback-only',queue:{id:tail.queue.id,revision:tail.queue.revision,occurrenceId:tail.queue.occurrenceId}});
  await request('command','playback.next');await request('command','playback.seek',{position:59});await fetch(process.argv[3]+'/finish');
  const limit=Date.now()+5000;while(Date.now()<limit){let v=await request('query','state.snapshot');if(v.cast.phase==='selected')break;await new Promise(r=>setTimeout(r,100))}
  const terminal=await sample('terminal');await request('command','cast.end',{revision:terminal.cast.revision});
  const calls=readFileSync(join(__dirname,'audio-calls.jsonl'),'utf8').trim().split('\\n').map(JSON.parse);
  assert.equal(calls.filter(x=>x.method==='Play').length,0);await supervisor.shutdown();
  writeFileSync(join(__dirname,'result.json'),JSON.stringify({windowCount:BrowserWindow.getAllWindows().length,nativePlays:0,marks}));
`+src.slice(end);
const a=src.indexOf('      assert.deepEqual(JSON.parse(await readFile(join(directory,');const b=src.indexOf('    } finally {',a);assert(a>0&&b>a);
src=src.slice(0,a)+`      const resultData=JSON.parse(await readFile(join(directory,'result.json'),'utf8'));fsSafeWrite(resultData,actions);\n`+src.slice(b);
src="const fsSafeWrite=(data,actions)=>require('node:fs').writeFileSync("+JSON.stringify(path.join(dir,'original.json'))+",JSON.stringify({...data,actions},null,2));\n"+src;
const m=new Module(file,module);m.filename=file;m.paths=Module._nodeModulePaths(path.dirname(file));m._compile(src,file);
