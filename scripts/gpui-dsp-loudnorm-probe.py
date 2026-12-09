"""Exercise the shipping C ABI on a private generated tone; no audio is sent to the speaker."""
import ctypes as c
import array, json, math, os, pathlib, sys, time, wave
dll=pathlib.Path(sys.argv[1]).resolve(); out=pathlib.Path(sys.argv[2]).resolve();out.mkdir(parents=True,exist_ok=True)
os.add_dll_directory(str(dll.parent));lib=c.CDLL(str(dll))
H=c.c_void_p;I=c.c_int;S=c.c_char_p;N=c.c_size_t
def fn(name,*args):
    func=getattr(lib,'TAE_'+name);func.argtypes=args;func.restype=I;return func
def enc(v):return json.dumps(v,ensure_ascii=False,separators=(',',':')).encode()
h=H()
assert fn('CreateEngine',c.POINTER(H))(c.byref(h))==0
def read(name,args=(),types=()):
    f=fn(name,H,*types,c.c_void_p,N,c.POINTER(N));n=N(0);f(h,*args,None,0,c.byref(n))
    assert n.value,(name,n.value);b=c.create_string_buffer(n.value+1)
    rc=f(h,*args,b,len(b),c.byref(n));assert rc==0,(name,rc,b.value);return json.loads(b.value)
def ok(rc):assert rc==0,(rc,read('GetLastError'))
def meter():return read('GetPlaybackInfo')
try:
    f=out/'isolated-ebu-tone.wav';rate=48000
    with wave.open(str(f),'wb') as w:
        w.setparams((2,2,rate,0,'NONE','not compressed'))
        # Quiet source makes the measured gain very different from both -4 dB fallback and -11 dB Track tag.
        samples=array.array('h',[int(1300*math.sin(2*math.pi*997*t/rate)) for t in range(rate) for _ in range(2)]);w.writeframes(samples.tobytes()*8)
    source=str(f).encode(); m=read('AnalyzeLoudness',(source,b'{}'),(S,S));assert m['available'] and math.isfinite(m['integratedLufs']),m
    item={'id':'ebu-occurrence','source':str(f),'title':'Isolated tone','replayGainTrackDb':-11}
    ok(fn('SetVolume',H,c.c_double)(h,0.0))
    ok(fn('LoadQueue',H,S,I)(h,enc([item]),0))
    ok(fn('Load',H,S,c.c_double)(h,source,0.0))
    dsp={'revision':4,'processing':{'dspEnabled':True,'volumeNormalization':'loudnorm','replayGainFallback':-4},'graph':{'version':3,'enabled':True,'nodes':[{'id':'rg','type':'replayGain','enabled':True,'params':{'mode':'loudnorm','fallbackDb':-4,'targetLufs':-23,'truePeakCeilingDb':-1}}]}}
    ok(fn('ApplyDspState',H,c.c_uint64,S)(h,4,enc(dsp)))
    # Running at zero software volume exercises the actual render thread without emitting the tone.
    ok(fn('Play',H,S,c.c_double)(h,source,0.0))
    def wait(fn):
        until=time.monotonic()+4
        while time.monotonic()<until:
            m=meter()
            if fn(m):return m
            time.sleep(.055)
        raise AssertionError(('gain not acknowledged',m))
    before=wait(lambda p:p.get('loudnormActive') and abs(p.get('replayGainDb',1000)+4)<.08)
    nxt=dict(item,measuredIntegratedLufs=m['integratedLufs'],measuredTruePeakDb=m['truePeakDb']);applied=I(0)
    reb=fn('RebindQueue',H,S,I,S,S,I,c.POINTER(I))
    ok(reb(h,enc([nxt]),0,b'sequential',enc(dict(item,id='stale-occurrence')),0,c.byref(applied)));assert applied.value==0
    ok(reb(h,enc([nxt]),0,b'sequential',enc(item),0,c.byref(applied)));assert applied.value==1
    expected=min(-23-m['integratedLufs'],-1-m['truePeakDb'])
    after=wait(lambda p:abs(p.get('replayGainDb',1000)-expected)<.08)
    assert after['source']==before['source'] and after['queueIndex']==before['queueIndex'] and after['position']>=before['position']
    proof={'dll':str(dll),'integratedLUFS':m['integratedLufs'],'truePeakDb':m['truePeakDb'],'expectedGainDb':expected,'beforeGainDb':before['replayGainDb'],'afterGainDb':after['replayGainDb'],'beforePosition':before['position'],'afterPosition':after['position'],'index':after['queueIndex'],'acceptedCorrectOccurrence':True,'rejectedWrongOccurrence':True,'softwareVolume':after['volume']}
    (out/'measured-rebind.json').write_text(json.dumps(proof,indent=2),encoding='utf-8');print(json.dumps(proof))
finally:
    lib.TAE_DestroyEngine.argtypes=[H];lib.TAE_DestroyEngine.restype=None;lib.TAE_DestroyEngine(h)

