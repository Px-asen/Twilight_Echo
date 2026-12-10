//! Read-only Media Foundation input. The decoder gets bytes from a granted reader,
//! never a provider's CDN URL, credentials, or socket. Independent COM stream
//! clones share the byte source but not a seek position.
use parking_lot::Mutex;
use std::{ffi::c_void, io, sync::Arc};
use windows::{
    Win32::{
        Foundation::{
            E_NOTIMPL, S_FALSE, S_OK, STG_E_ACCESSDENIED, STG_E_INVALIDFUNCTION,
            STG_E_INVALIDPOINTER, STG_E_READFAULT,
        },
        Media::MediaFoundation::{IMFByteStream, MFCreateMFByteStreamOnStream},
        System::Com::{
            ISequentialStream_Impl, IStream, IStream_Impl, LOCKTYPE, STATFLAG, STATSTG, STGC,
            STGM_READ, STGTY_STREAM, STREAM_SEEK, STREAM_SEEK_CUR, STREAM_SEEK_END,
            STREAM_SEEK_SET,
        },
    },
    core::{HRESULT, Ref, Result, implement},
};

/// Random access to one already-authorized movie. May block on a bounded network read.
/// Implementations must return no more than the requested bytes, and zero only at EOF.
pub trait MvReadAt: Send + Sync + 'static {
    fn byte_len(&self) -> u64;
    fn read_at(&self, offset: u64, output: &mut [u8]) -> io::Result<usize>;
}

#[implement(IStream)]
struct Input {
    source: Arc<dyn MvReadAt>,
    cursor: Mutex<u64>,
}
impl ISequentialStream_Impl for Input_Impl {
    fn Read(&self, pv: *mut c_void, cb: u32, read: *mut u32) -> HRESULT {
        if !read.is_null() {
            unsafe {
                *read = 0;
            }
        }
        if cb == 0 {
            return S_OK;
        }
        if pv.is_null() {
            return STG_E_INVALIDPOINTER;
        }
        let mut pos = self.cursor.lock();
        let wanted = self
            .source
            .byte_len()
            .saturating_sub(*pos)
            .min(u64::from(cb)) as usize;
        if wanted == 0 {
            return S_FALSE;
        }
        // Initialize the COM caller's initially-unwritten buffer before constructing a Rust slice.
        let out = unsafe {
            std::ptr::write_bytes(pv.cast::<u8>(), 0, wanted);
            std::slice::from_raw_parts_mut(pv.cast::<u8>(), wanted)
        };
        let mut n = 0;
        while n < wanted {
            match self.source.read_at(*pos, &mut out[n..]) {
                Ok(v) if v > 0 && v <= wanted - n => {
                    *pos += v as u64;
                    n += v;
                    if !read.is_null() {
                        unsafe {
                            *read = n as u32;
                        }
                    }
                }
                _ => return STG_E_READFAULT,
            }
        }
        if n == cb as usize { S_OK } else { S_FALSE }
    }
    fn Write(&self, _: *const c_void, _: u32, written: *mut u32) -> HRESULT {
        if !written.is_null() {
            unsafe {
                *written = 0;
            }
        }
        STG_E_ACCESSDENIED
    }
}
impl IStream_Impl for Input_Impl {
    fn Seek(&self, amount: i64, origin: STREAM_SEEK, new_pos: *mut u64) -> Result<()> {
        let mut pos = self.cursor.lock();
        let base = match origin {
            STREAM_SEEK_SET => 0,
            STREAM_SEEK_CUR => *pos,
            STREAM_SEEK_END => self.source.byte_len(),
            _ => return Err(STG_E_INVALIDFUNCTION.into()),
        };
        *pos = base
            .checked_add_signed(amount)
            .ok_or(STG_E_INVALIDFUNCTION)?;
        if !new_pos.is_null() {
            unsafe {
                *new_pos = *pos;
            }
        }
        Ok(())
    }
    fn SetSize(&self, _: u64) -> Result<()> {
        Err(STG_E_ACCESSDENIED.into())
    }
    fn CopyTo(&self, _: Ref<IStream>, _: u64, _: *mut u64, _: *mut u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Commit(&self, _: &STGC) -> Result<()> {
        Ok(())
    }
    fn Revert(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }
    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }
    fn Stat(&self, out: *mut STATSTG, _: &STATFLAG) -> Result<()> {
        if out.is_null() {
            return Err(STG_E_INVALIDPOINTER.into());
        }
        unsafe {
            out.write(STATSTG {
                r#type: STGTY_STREAM.0 as u32,
                cbSize: self.source.byte_len(),
                grfMode: STGM_READ,
                ..Default::default()
            });
        }
        Ok(())
    }
    fn Clone(&self) -> Result<IStream> {
        Ok(Input {
            source: self.source.clone(),
            cursor: Mutex::new(*self.cursor.lock()),
        }
        .into())
    }
}

pub(crate) fn mf_stream(source: Arc<dyn MvReadAt>) -> Result<IMFByteStream> {
    let input: IStream = Input {
        source,
        cursor: Mutex::new(0),
    }
    .into();
    unsafe { MFCreateMFByteStreamOnStream(&input) }
}
