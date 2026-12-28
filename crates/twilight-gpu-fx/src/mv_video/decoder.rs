use super::{MvDecodedFrame,MvDecodedPixels,MvReadAt,SurfaceRgbaFrame};
use anyhow::{Context,Result,ensure};
use std::{ffi::{c_int,c_void,CStr,c_char},fs::File,io,os::unix::fs::FileExt,sync::Arc};

struct LocalFile(File,u64);
impl MvReadAt for LocalFile {
    fn byte_len(&self)->u64 {self.1}
    fn read_at(&self,offset:u64,out:&mut[u8])->io::Result<usize>{self.0.read_at(out,offset)}
}
struct Source {
    stream:Arc<dyn MvReadAt>,
    failure:Option<io::Error>,
}
// The AVIO callbacks execute synchronously inside open/next/seek, on the decoder thread.
unsafe extern "C" fn read_at(source:*mut c_void,offset:i64,buffer:*mut u8,len:c_int)->c_int{
    let source=unsafe{&mut *source.cast::<Source>()};
    if source.failure.is_some() || len<=0 || offset<0 {return -1;}
    let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{
        let slice=unsafe{std::slice::from_raw_parts_mut(buffer,len as usize)};
        source.stream.read_at(offset as u64,slice)
    }));
    match result {
        Ok(Ok(n)) if n<=len as usize=>return n as c_int,
        Ok(Err(e))=>source.failure=Some(e),
        _=>source.failure=Some(io::Error::other("invalid video read callback")),
    }
    -1
}
unsafe extern "C" {
    fn te_movie_open(movie:*mut *mut c_void,source:*mut c_void,read:unsafe extern "C" fn(*mut c_void,i64,*mut u8,c_int)->c_int,length:i64,hardware:c_int,width:*mut c_int,height:*mut c_int,duration:*mut f64)->c_int;
    fn te_movie_close(movie:*mut c_void);
    fn te_movie_next(movie:*mut c_void,width:*mut c_int,height:*mut c_int,pts:*mut f64,duration:*mut f64)->c_int;
    fn te_movie_seek(movie:*mut c_void,seconds:f64)->c_int;
    fn te_movie_accelerator(movie:*const c_void)->*const c_char;
    fn te_movie_bgra(movie:*mut c_void,dst:*mut u8,len:usize)->c_int;
    fn av_strerror(code:c_int,text:*mut c_char,length:usize)->c_int;
}

pub struct MvVideoDecoder {
    movie:*mut c_void,
    source:Box<Source>,
    pub width:u32,pub height:u32,pub stride:u32,
    pub duration_seconds:f64,pub is_hardware_accelerated:bool,
}
impl Drop for MvVideoDecoder {
    fn drop(&mut self){unsafe{te_movie_close(self.movie)}}
}
impl std::fmt::Debug for MvVideoDecoder {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
        f.debug_struct("MvVideoDecoder").field("width",&self.width).field("height",&self.height).field("duration_seconds",&self.duration_seconds).field("is_hardware_accelerated",&self.is_hardware_accelerated).finish_non_exhaustive()
    }
}
/// `TWILIGHT_VIDEO_DECODER=software` keeps a faulty graphics driver out of playback.
fn hardware_allowed()->bool {
    std::env::var_os("TWILIGHT_VIDEO_DECODER").is_none_or(|mode|mode!="software")
}
impl MvVideoDecoder {
    fn check(&mut self,code:i32)->Result<()> {
        if let Some(e)=self.source.failure.take(){return Err(e).context("reading video source");}
        if code<0 {
            let mut text=[0;128];
            unsafe{av_strerror(code,text.as_mut_ptr(),text.len());}
            anyhow::bail!("FFmpeg: {} ({code})",unsafe{CStr::from_ptr(text.as_ptr())}.to_string_lossy());
        }
        Ok(())
    }
    fn set_dimensions(&mut self,w:i32,h:i32)->Result<()> {
        ensure!((1..=16384).contains(&w) && (1..=16384).contains(&h) && w*h<=8192*4320,"invalid video frame {w}x{h}");
        self.width=w as u32; self.height=h as u32; self.stride=self.width*4;
        Ok(())
    }
    pub fn open(path:&str,device:Option<&()>)->Result<Self>{
        let file=File::open(path)?;
        let length=file.metadata()?.len();
        Self::open_stream(Arc::new(LocalFile(file,length)),device)
    }
    pub fn open_stream(stream:Arc<dyn MvReadAt>,_:Option<&()>)->Result<Self>{
        let len=i64::try_from(stream.byte_len())?;
        ensure!(len>0,"empty video stream");
        let mut d=Self{movie:std::ptr::null_mut(),source:Box::new(Source{stream,failure:None}),width:0,height:0,stride:0,duration_seconds:0.,is_hardware_accelerated:false};
        let (mut w,mut h)=(0,0);
        let code=unsafe{te_movie_open(&mut d.movie,std::ptr::from_mut(&mut *d.source).cast(),read_at,len,c_int::from(hardware_allowed()),&mut w,&mut h,&mut d.duration_seconds)};
        d.check(code).context("opening movie")?;
        d.set_dimensions(w,h)?;
        Ok(d)
    }
    pub fn seek_seconds(&mut self,seconds:f64)->Result<()> {
        ensure!(seconds.is_finite() && seconds>=0.,"invalid seek time");
        let code=unsafe{te_movie_seek(self.movie,seconds)};
        self.check(code).context("seeking movie")
    }
    pub fn decode_next_frame(&mut self)->Result<Option<MvDecodedFrame>>{
        let (mut w,mut h,mut pts_seconds,mut duration_seconds)=(0,0,0.,0.);
        let code=unsafe{te_movie_next(self.movie,&mut w,&mut h,&mut pts_seconds,&mut duration_seconds)};
        self.check(code).context("decoding movie")?;
        if code==0{return Ok(None);}
        self.set_dimensions(w,h)?;
        let accelerator=unsafe{te_movie_accelerator(self.movie)};
        let accelerated=!accelerator.is_null();
        if accelerated!=self.is_hardware_accelerated {
            self.is_hardware_accelerated=accelerated;
            if accelerated {
                let name=unsafe{CStr::from_ptr(accelerator)}.to_string_lossy();
                tracing::info!(%name,width=w,height=h,"decoding video on the GPU");
            } else {
                tracing::warn!("the GPU stopped decoding this video, continuing on the CPU");
            }
        }
        let len=(self.stride*self.height) as usize;
        // libswscale SIMD kernels can write a few extra bytes past the final scanline.
        let mut data=Arc::<[u8]>::new_uninit_slice(len+64);
        let ptr=Arc::get_mut(&mut data).unwrap().as_mut_ptr().cast::<u8>();
        let code=unsafe{te_movie_bgra(self.movie,ptr,len)};
        self.check(code)?;
        // Successful conversion writes all visible pixels; initialize the padding as well.
        let pixels=unsafe{ptr.add(len).write_bytes(0,64);data.assume_init()};
        Ok(Some(MvDecodedFrame{pts_seconds,duration_seconds,pixels:MvDecodedPixels::Rgba(SurfaceRgbaFrame{
            width:self.width,height:self.height,pixels,is_bgra:true,opacity:1.,uv_origin:[0.,0.],uv_size:[1.,1.],
        })}))
    }
}
