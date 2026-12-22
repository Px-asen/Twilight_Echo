//! Started by the Linux desktop for each embedded page. Other platforms use their own web view.
#[cfg(target_os = "linux")]
fn main() {
    use std::{ffi::CString, os::unix::ffi::OsStringExt};
    unsafe extern "C" {
        fn twilight_webview_main(argc: i32, argv: *mut *mut std::ffi::c_char) -> i32;
    }
    let args: Vec<CString> = std::env::args_os().map(|a| CString::new(a.into_vec()).unwrap_or_default()).collect();
    let mut argv: Vec<_> = args.iter().map(|a| a.as_ptr().cast_mut()).chain([std::ptr::null_mut()]).collect();
    // SAFETY: A null-terminated argument vector that outlives the call, which does not write to it.
    std::process::exit(unsafe { twilight_webview_main(args.len() as i32, argv.as_mut_ptr()) })
}
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("twilight-webview is only used on Linux");
    std::process::exit(2);
}
