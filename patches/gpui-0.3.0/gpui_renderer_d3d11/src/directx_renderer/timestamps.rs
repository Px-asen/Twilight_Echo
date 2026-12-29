//! Non-blocking scene timings, only enabled during a visual test capture.
use super::DirectXRendererDevices;
use gpui::profiler::gpu_samples::{self, Samples};
use std::{collections::VecDeque, rc::Weak, time::Duration};
use windows::{
    Win32::{Foundation::S_OK, Graphics::Direct3D11::*},
    core::Interface,
};

#[derive(Default)]
pub(super) struct Timer {
    pending: VecDeque<Frame>,
}

pub(super) struct Frame {
    context: ID3D11DeviceContext,
    clock: ID3D11Query,
    start: ID3D11Query,
    stop: ID3D11Query,
    sink: Weak<Samples>,
}

impl Frame {
    fn new(d: &DirectXRendererDevices, sink: Weak<Samples>) -> Option<Self> {
        let query = |kind| {
            let mut q = None;
            unsafe {
                d.device
                    .CreateQuery(
                        &D3D11_QUERY_DESC {
                            Query: kind,
                            MiscFlags: 0,
                        },
                        Some(&mut q),
                    )
                    .ok()?;
            }
            q
        };
        Some(Self {
            context: d.device_context.clone(),
            clock: query(D3D11_QUERY_TIMESTAMP_DISJOINT)?,
            start: query(D3D11_QUERY_TIMESTAMP)?,
            stop: query(D3D11_QUERY_TIMESTAMP)?,
            sink,
        })
    }

    // windows-rs maps both S_FALSE (pending) and S_OK to Ok(()).
    fn ready(&self) -> bool {
        let ctx = &self.context;
        let mut clock = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
        let (mut start, mut stop) = (0_u64, 0_u64);
        let read = |query: &ID3D11Query, ptr, len| unsafe {
            (ctx.vtable().GetData)(
                ctx.as_raw(),
                query.as_raw(),
                ptr,
                len,
                D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32,
            ) == S_OK
        };
        if !read(
            &self.clock,
            (&raw mut clock).cast(),
            size_of_val(&clock) as u32,
        ) || !read(
            &self.start,
            (&raw mut start).cast(),
            size_of::<u64>() as u32,
        ) || !read(&self.stop, (&raw mut stop).cast(), size_of::<u64>() as u32)
        {
            return false;
        }
        if !clock.Disjoint.as_bool()
            && clock.Frequency > 0
            && stop > start
            && let Some(sink) = self.sink.upgrade()
        {
            sink.borrow_mut().push(Duration::from_secs_f64(
                (stop - start) as f64 / clock.Frequency as f64,
            ));
        }
        true
    }
}

impl Timer {
    pub(super) fn begin(&mut self, d: &DirectXRendererDevices) -> Option<Frame> {
        let sink = gpu_samples::current()?;
        let frame = if self.pending.front().is_some_and(Frame::ready) {
            let mut frame = self.pending.pop_front()?;
            frame.sink = sink;
            frame
        } else if self.pending.len() < 8 {
            Frame::new(d, sink)?
        } else {
            return None;
        };
        unsafe {
            frame.context.Begin(&frame.clock);
            frame.context.End(&frame.start);
        }
        Some(frame)
    }

    pub(super) fn end(&mut self, frame: Frame) {
        unsafe {
            frame.context.End(&frame.stop);
            frame.context.End(&frame.clock);
        }
        self.pending.push_back(frame);
    }
}
