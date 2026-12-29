//! Account for CPU work even when the frame journal is empty. Sample only
//! at phase boundaries on GPUI's foreground executor, never on a timer.
use serde_json::{Value, json};
use std::{
    os::windows::io::{AsRawHandle, BorrowedHandle},
    time::Instant,
};
use windows::Win32::{
    Foundation::{FILETIME, HANDLE},
    System::Threading::{
        GetCurrentProcess, GetCurrentThread, GetCurrentThreadId, GetProcessTimes, GetThreadTimes,
    },
};

pub(super) struct Sample<'a> {
    start: Instant,
    thread: u32,
    process_ticks: u64,
    ui_ticks: u64,
    driver: Option<(BorrowedHandle<'a>, u64)>,
}

impl<'a> Sample<'a> {
    pub(super) fn start(driver: Option<BorrowedHandle<'a>>) -> anyhow::Result<Self> {
        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
        unsafe {
            GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user)?;
            let process_ticks = ticks(kernel) + ticks(user);
            GetThreadTimes(GetCurrentThread(), &mut created, &mut exited, &mut kernel, &mut user)?;
            let ui_ticks = ticks(kernel) + ticks(user);
            let driver = if let Some(handle) = driver {
                GetThreadTimes(
                    HANDLE(handle.as_raw_handle()),
                    &mut created, &mut exited, &mut kernel, &mut user,
                )?;
                Some((handle, ticks(kernel) + ticks(user)))
            } else {
                None
            };
            Ok(Self {
                start: Instant::now(),
                thread: GetCurrentThreadId(),
                process_ticks,
                ui_ticks,
                driver,
            })
        }
    }

    pub(super) fn finish(self) -> anyhow::Result<Value> {
        let end = Self::start(self.driver.map(|(handle, _)| handle))?;
        anyhow::ensure!(end.thread == self.thread, "CPU sample changed foreground threads");
        // FILETIME counts 100 ns units. The OS accounting granularity can
        // be much coarser, so keep raw elapsed times even for idle phases.
        let mut report = json!({
            "elapsedMs": (end.start - self.start).as_secs_f64() * 1000.,
            "processMs": (end.process_ticks - self.process_ticks) as f64 / 10_000.,
            "uiThreadMs": (end.ui_ticks - self.ui_ticks) as f64 / 10_000.,
        });
        if let (Some((_, before)), Some((_, after))) = (self.driver, end.driver) {
            report["bridgeDriverMs"] = json!((after - before) as f64 / 10_000.);
        }
        Ok(report)
    }
}
