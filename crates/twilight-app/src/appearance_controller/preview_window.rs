//! Client-area sizing for an invisible rendering window; never activates or reorders it.
use windows::Win32::{
    Foundation::{HWND, RECT},
    UI::{
        HiDpi::{GetWindowDpiAwarenessContext, SetThreadDpiAwarenessContext},
        WindowsAndMessaging::{
            GetClientRect, GetForegroundWindow, GetWindowRect, IsWindowVisible, SWP_NOACTIVATE,
            SWP_NOMOVE, SWP_NOZORDER, SetWindowPos,
        },
    },
};

pub(super) fn resize_hidden_client(raw: usize, width: i32, height: i32) -> anyhow::Result<()> {
    let window = HWND(raw as *mut _);
    unsafe {
        anyhow::ensure!(!IsWindowVisible(window).as_bool(), "预览渲染窗口意外可见");
        anyhow::ensure!(GetForegroundWindow() != window, "预览渲染窗口意外取得焦点");
        let previous = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(window));
        let resized = (|| -> anyhow::Result<()> {
            let (mut client, mut outer) = (RECT::default(), RECT::default());
            GetClientRect(window, &mut client)?;
            GetWindowRect(window, &mut outer)?;
            SetWindowPos(
                window,
                None,
                0,
                0,
                width + (outer.right - outer.left) - (client.right - client.left),
                height + (outer.bottom - outer.top) - (client.bottom - client.top),
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER,
            )?;
            Ok(())
        })();
        SetThreadDpiAwarenessContext(previous);
        resized
    }
}
