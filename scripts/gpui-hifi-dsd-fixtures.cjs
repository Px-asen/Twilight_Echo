'use strict';
// Self-authored delta-sigma clips. Both channels have the same tone; each half is independently identifiable.
const fs=require('node:fs'), path=require('node:path');
const dir=path.resolve(process.argv[2]);fs.mkdirSync(dir,{recursive:true});
const rate=2822400, secs=10, n=rate*secs/8;
function mono(a,b,lsb) {
 const out=Buffer.alloc(n);let error=0,phase=0;
 for(let j=0;j<n;j++){let byte=0,step=(j<n/2?a:b)*2*Math.PI/rate;
   for(let k=0;k<8;k++){error+=.32*Math.sin(phase);phase+=step;if(phase>=2*Math.PI)phase-=2*Math.PI;
     if(error>=0){byte|=1<<(lsb?k:7-k);error-=1;}else error+=1;}out[j]=byte;}
 return out;
}
function u(n,bytes,le=false){const b=Buffer.alloc(bytes);if(bytes===8)b[le?'writeBigUInt64LE':'writeBigUInt64BE'](BigInt(n));else b[le?'writeUIntLE':'writeUIntBE'](n,0,bytes);return b}
const t=s=>Buffer.from(s,'ascii'),cat=(...xs)=>Buffer.concat(xs);
const dsf=mono(330,550,true), block=4096, pad=Math.ceil(n/block)*block*2, data=Buffer.alloc(pad,0x69);
for(let i=0;i<n;i+=block)for(let c=0;c<2;c++)dsf.copy(data,2*i+c*block,i,Math.min(n,i+block));
fs.writeFileSync(path.join(dir,'Lake.dsf'),cat(t('DSD '),u(28,8,true),u(92+pad,8,true),u(0,8,true),t('fmt '),u(52,8,true),
 ...[1,0,2,2,rate,1].map(x=>u(x,4,true)),u(rate*secs,8,true),u(block,4,true),u(0,4,true),t('data'),u(12+pad,8,true),data));
const dff=mono(440,660,false), raw=Buffer.alloc(2*n);for(let i=0;i<n;i++)raw[i*2]=raw[i*2+1]=dff[i];
const chunk=(id,d)=>cat(t(id),u(d.length,8),d,d.length&1?Buffer.alloc(1):Buffer.alloc(0));
fs.writeFileSync(path.join(dir,'Reeds.dff'),chunk('FRM8',cat(t('DSD '),chunk('FVER',u(0x01050000,4)),chunk('PROP',cat(t('SND '),chunk('FS  ',u(rate,4)),chunk('CHNL',cat(u(2,2),t('SLFTSRGT'))),chunk('CMPR',cat(t('DSD '),Buffer.alloc(2))))),chunk('DSD ',raw))));
