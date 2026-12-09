//! Lossless paired-capture utility; accepts only an observed HWND and its expected PID.
#[cfg(target_os = "windows")]
fn main() -> anyhow::Result<()> {
    use windows::Win32::Foundation::{HWND, NO_ERROR, POINT, RECT, SetLastError};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetCursorPos, GetWindowRect, GetWindowThreadProcessId, HWND_TOP,
        SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetCursorPos,
        SetWindowPos, ShowWindow,
    };
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetThreadDpiAwarenessContext(context: isize) -> isize;
        fn GetDpiForWindow(hwnd: HWND) -> u32;
    }
    // The captured dimensions are physical pixels, independent of helper manifests.
    unsafe {
        SetThreadDpiAwarenessContext(-4);
    }
    let args: Vec<_> = std::env::args().collect();
    let keep_pointer = std::env::var_os("TWILIGHT_CAPTURE_KEEP_POINTER").as_deref()
        == Some(std::ffi::OsStr::new("1"));
    let is_pointer_access_denied = |err: &windows::core::Error| -> bool {
        let code = err.code().0 as u32;
        // 0x00000000 (FALSE without LastError), E_ACCESSDENIED (0x80070005),
        // ERROR_ENVVAR_NOT_FOUND (0x800700CB), ERROR_BUSY / desktop denied (0x800700AA)
        matches!(code, 0x00000000 | 0x80070005 | 0x800700CB | 0x800700AA)
    };
    if args.len() == 5 && args[1] == "--color-choice" {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::Controls::Dialogs::{COLOR_BLUE, COLOR_GREEN, COLOR_RED};
        use windows::Win32::UI::WindowsAndMessaging::{
            GetClassNameW, GetDlgItem, IsWindowVisible, PostMessageW, WM_COMMAND,
        };
        let h = HWND(args[2].parse::<isize>()? as _);
        let mut pid = 0;
        let mut class = [0u16; 40];
        unsafe {
            GetWindowThreadProcessId(h, Some(&mut pid));
            let n = GetClassNameW(h, &mut class);
            anyhow::ensure!(
                pid == args[3].parse::<u32>()?
                    && IsWindowVisible(h).as_bool()
                    && String::from_utf16_lossy(&class[..n as usize]) == "#32770",
                "not a visible dialog of the test process"
            );
            for field in [COLOR_RED, COLOR_GREEN, COLOR_BLUE] {
                GetDlgItem(Some(h), field as i32)?;
            }
            let action = if args[4] == "cancel" {
                2
            } else {
                let color = u32::from_str_radix(&args[4], 16)?;
                use windows::Win32::UI::WindowsAndMessaging::{
                    SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_GETTEXT, WM_NEXTDLGCTL, WM_SETTEXT,
                };
                let send = |target, msg, wp, lp| -> anyhow::Result<usize> {
                    let mut result = 0;
                    anyhow::ensure!(
                        SendMessageTimeoutW(
                            target,
                            msg,
                            WPARAM(wp),
                            LPARAM(lp),
                            SMTO_ABORTIFHUNG,
                            1800,
                            Some(&mut result)
                        )
                        .0 != 0,
                        "color dialog did not respond"
                    );
                    Ok(result)
                };
                for (id, shift) in [(COLOR_RED, 16), (COLOR_GREEN, 8), (COLOR_BLUE, 0)] {
                    let edit = GetDlgItem(Some(h), id as i32)?;
                    let v = ((color >> shift) & 255).to_string();
                    let wide = v.encode_utf16().chain([0]).collect::<Vec<_>>();
                    send(h, WM_NEXTDLGCTL, edit.0 as usize, 1)?;
                    send(edit, WM_SETTEXT, 0, wide.as_ptr() as isize)?;
                    send(h, WM_COMMAND, id as usize | (0x300 << 16), edit.0 as isize)?; // EN_CHANGE
                }
                for (id, shift) in [(COLOR_RED, 16), (COLOR_GREEN, 8), (COLOR_BLUE, 0)] {
                    let mut buf = [0u16; 16];
                    let edit = GetDlgItem(Some(h), id as i32)?;
                    let n = send(edit, WM_GETTEXT, buf.len(), buf.as_mut_ptr() as isize)?;
                    let value = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
                    anyhow::ensure!(
                        value == ((color >> shift) & 255).to_string(),
                        "channel {id}: expected {}, saw {value}",
                        (color >> shift) & 255
                    );
                }
                1
            };
            let button = GetDlgItem(Some(h), action)?;
            PostMessageW(
                Some(h),
                WM_COMMAND,
                WPARAM(action as usize),
                LPARAM(button.0 as isize),
            )?;
        }
        return Ok(());
    }
    if args.len() == 4 && args[1] == "--client-leave" {
        use windows::Win32::{
            Foundation::{LPARAM, WPARAM},
            UI::WindowsAndMessaging::{IsWindowVisible, PostMessageW},
        };
        let hwnd = HWND(args[2].parse::<isize>()? as _);
        let mut owner = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut owner));
            anyhow::ensure!(
                owner != 0 && owner == args[3].parse::<u32>()? && IsWindowVisible(hwnd).as_bool(),
                "mouse target PID/visibility mismatch"
            );
            PostMessageW(Some(hwnd), 0x02a3, WPARAM(0), LPARAM(0))?; // WM_MOUSELEAVE
        }
        return Ok(());
    }
    if args.len() == 5 && args[1] == "--client-hotkey" {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_KEYDOWN, WM_KEYUP};
        #[link(name = "user32")]
        unsafe extern "system" {
            fn AttachThreadInput(from: u32, to: u32, attach: i32) -> i32;
            fn GetKeyboardState(state: *mut u8) -> i32;
            fn SetKeyboardState(state: *const u8) -> i32;
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThreadId() -> u32;
        }
        anyhow::ensure!(args[4] == "Ctrl+K", "unsupported client shortcut");
        let hwnd = HWND(args[2].parse::<isize>()? as *mut std::ffi::c_void);
        let mut owner = 0;
        let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner)) };
        anyhow::ensure!(
            owner != 0 && owner == args[3].parse::<u32>()?,
            "input target PID mismatch"
        );
        let caller = unsafe { GetCurrentThreadId() };
        anyhow::ensure!(
            unsafe { AttachThreadInput(caller, thread, 1) } != 0,
            "cannot attach target input queue"
        );
        let mut previous = [0_u8; 256];
        let read = unsafe { GetKeyboardState(previous.as_mut_ptr()) };
        if read == 0 {
            unsafe {
                AttachThreadInput(caller, thread, 0);
            };
            anyhow::bail!("cannot read keyboard state");
        }
        let mut modified = previous;
        modified[0x11] = 0x80;
        modified[0xa2] = 0x80;
        let changed = unsafe { SetKeyboardState(modified.as_ptr()) };
        let sent = if changed != 0 {
            unsafe { PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(0x4b), LPARAM(1)) }
        } else {
            Ok(())
        };
        if sent.is_ok() && changed != 0 {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        unsafe {
            SetKeyboardState(previous.as_ptr());
            if changed != 0 {
                let _ = PostMessageW(
                    Some(hwnd),
                    WM_KEYUP,
                    WPARAM(0x4b),
                    LPARAM(0xc0000001_u32 as isize),
                );
            }
            AttachThreadInput(caller, thread, 0);
        }
        anyhow::ensure!(changed != 0, "cannot apply target keyboard state");
        sent?;
        return Ok(());
    }
    if args.len() == 5 && matches!(args[1].as_str(), "--tray-event" | "--thumbbar") {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowTextW, PostMessageW, WM_APP, WM_COMMAND, WM_LBUTTONDBLCLK, WM_LBUTTONUP,
        };
        let hwnd = HWND(args[2].parse::<isize>()? as *mut std::ffi::c_void);
        let mut owner = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut owner));
        }
        anyhow::ensure!(
            owner != 0 && owner == args[3].parse::<u32>()?,
            "input target PID mismatch"
        );
        if args[1] == "--tray-event" {
            let mut title = [0_u16; 100];
            let n = unsafe { GetWindowTextW(hwnd, &mut title) };
            anyhow::ensure!(
                String::from_utf16_lossy(&title[..n as usize]) == "Twilight Echo Tray",
                "not the application's tray callback window"
            );
            let event = match args[4].as_str() {
                "click" => WM_LBUTTONUP,
                "double-click" => WM_LBUTTONDBLCLK,
                _ => anyhow::bail!("unsupported tray notification"),
            };
            unsafe {
                PostMessageW(Some(hwnd), WM_APP + 10, WPARAM(0), LPARAM(event as isize))?;
            }
        } else {
            let id = match args[4].as_str() {
                "previous" => 0,
                "play-pause" => 1,
                "next" => 2,
                "favorite" => 3,
                _ => anyhow::bail!("unsupported taskbar command"),
            };
            unsafe {
                PostMessageW(
                    Some(hwnd),
                    WM_COMMAND,
                    WPARAM(((windows::Win32::UI::Shell::THBN_CLICKED as usize) << 16) | id),
                    LPARAM(0),
                )?;
            }
        }
        return Ok(());
    }
    if args.len() == 5 && matches!(args[1].as_str(), "--hotkey" | "--window-state") {
        let hwnd = HWND(args[2].parse::<isize>()? as *mut std::ffi::c_void);
        let mut owner = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut owner));
        }
        anyhow::ensure!(
            owner != 0 && owner == args[3].parse::<u32>()?,
            "input target PID mismatch"
        );
        if args[1] == "--window-state" {
            use windows::Win32::UI::WindowsAndMessaging::{SW_MINIMIZE, SW_RESTORE};
            let state = match args[4].as_str() {
                "minimize" => SW_MINIMIZE,
                "restore" => SW_RESTORE,
                _ => anyhow::bail!("unsupported window state"),
            };
            unsafe {
                let _ = ShowWindow(hwnd, state);
            }
        } else {
            use windows::Win32::Foundation::{LPARAM, WPARAM};
            use windows::Win32::UI::Input::KeyboardAndMouse::{
                INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY,
            };
            use windows::Win32::UI::WindowsAndMessaging::{
                EnumWindows, GetClassNameW, PostMessageW, WM_HOTKEY,
            };
            use windows::core::BOOL;
            let mut mods: u32 = 0;
            let mut primary_vk: u16 = 0;
            let keys: Vec<u16> = args[4]
                .split('+')
                .map(|part| match part {
                    "CommandOrControl" | "Ctrl" => {
                        mods |= 0x0002;
                        Ok(0x11)
                    }
                    "Shift" => {
                        mods |= 0x0004;
                        Ok(0x10)
                    }
                    "Alt" => {
                        mods |= 0x0001;
                        Ok(0x12)
                    }
                    "E" => {
                        primary_vk = 0x45;
                        Ok(0x45)
                    }
                    "K" => {
                        primary_vk = 0x4b;
                        Ok(0x4b)
                    }
                    "Backspace" => {
                        primary_vk = 0x08;
                        Ok(0x08)
                    }
                    "MediaPlayPause" => {
                        primary_vk = 0xb3;
                        Ok(0xb3)
                    }
                    _ => Err(anyhow::anyhow!("unsupported hotkey component")),
                })
                .collect::<anyhow::Result<_>>()?;
            let inputs: Vec<_> = keys
                .iter()
                .map(|k| (*k, false))
                .chain(keys.iter().rev().map(|k| (*k, true)))
                .map(|(key, up)| INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(key),
                            dwFlags: if up {
                                KEYEVENTF_KEYUP
                            } else {
                                Default::default()
                            },
                            ..Default::default()
                        },
                    },
                })
                .collect();
            if args[4] == "Ctrl+K" {
                use windows::Win32::UI::WindowsAndMessaging::{
                    GetForegroundWindow, SetForegroundWindow,
                };
                unsafe {
                    let _ = SetForegroundWindow(hwnd);
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
                anyhow::ensure!(
                    unsafe { GetForegroundWindow() } == hwnd,
                    "palette shortcut target not foreground"
                );
            }
            unsafe {
                SetLastError(NO_ERROR);
            }
            let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
            if sent as usize != inputs.len() {
                let err = windows::core::Error::from_thread();
                let access_denied = is_pointer_access_denied(&err)
                    || matches!(err.code().0 as u32, 0x00000005 | 0x80070005);
                if access_denied && primary_vk != 0 {
                    struct HotkeyTargets {
                        pid: u32,
                        items: Vec<HWND>,
                    }
                    unsafe extern "system" fn find_hotkey_window(
                        target: HWND,
                        context: LPARAM,
                    ) -> BOOL {
                        let data = unsafe { &mut *(context.0 as *mut HotkeyTargets) };
                        let mut pid = 0;
                        unsafe {
                            GetWindowThreadProcessId(target, Some(&mut pid));
                        }
                        if pid == data.pid {
                            let mut class = [0u16; 64];
                            let n = unsafe { GetClassNameW(target, &mut class) };
                            if String::from_utf16_lossy(&class[..n as usize])
                                == "TwilightEchoRustHotkeyWindow"
                            {
                                data.items.push(target);
                            }
                        }
                        BOOL(1)
                    }
                    let mut targets = HotkeyTargets {
                        pid: owner,
                        items: Vec::new(),
                    };
                    unsafe {
                        let _ = EnumWindows(
                            Some(find_hotkey_window),
                            LPARAM(&mut targets as *mut HotkeyTargets as isize),
                        );
                    }
                    anyhow::ensure!(
                        !targets.items.is_empty(),
                        "SendInput blocked and no hotkey window found for PID {owner}"
                    );
                    let lparam = LPARAM(((primary_vk as isize) << 16) | (mods as isize));
                    for target in targets.items {
                        unsafe {
                            PostMessageW(Some(target), WM_HOTKEY, WPARAM(0), lparam)?;
                        }
                    }
                } else {
                    anyhow::bail!("SendInput did not deliver the complete shortcut ({err})");
                }
            }
        }
        return Ok(());
    }
    if args.len() == 5 && matches!(args[1].as_str(), "--text" | "--key") {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            PostMessageW, WM_CHAR, WM_KEYDOWN, WM_KEYUP,
        };
        let hwnd = HWND(args[2].parse::<isize>()? as *mut std::ffi::c_void);
        let mut owner = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut owner));
        }
        anyhow::ensure!(
            owner != 0 && owner == args[3].parse::<u32>()?,
            "input target PID mismatch"
        );
        if args[1] == "--text" {
            for unit in args[4].encode_utf16() {
                unsafe {
                    PostMessageW(Some(hwnd), WM_CHAR, WPARAM(unit as usize), LPARAM(1))?;
                }
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
        } else {
            let key = match args[4].as_str() {
                "backspace" => 8,
                "tab" => 9,
                "enter" => 13,
                "escape" => 27,
                "end" => 35,
                "home" => 36,
                "left" => 37,
                "up" => 38,
                "right" => 39,
                "down" => 40,
                "delete" => 46,
                "a" => 65,
                "space" => 32,
                _ => anyhow::bail!("unsupported key"),
            };
            unsafe {
                PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(key), LPARAM(1))?;
                PostMessageW(
                    Some(hwnd),
                    WM_KEYUP,
                    WPARAM(key),
                    LPARAM(0xc0000001_u32 as isize),
                )?;
            }
        }
        return Ok(());
    }
    if args.len() == 4 && args[1] == "--children" {
        use windows::Win32::Foundation::LPARAM;
        use windows::Win32::Foundation::WPARAM;
        use windows::Win32::Graphics::Gdi::ScreenToClient;
        use windows::Win32::UI::WindowsAndMessaging::{
            EnumChildWindows, GetClassNameW, GetDlgCtrlID, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
            WM_GETTEXT,
        };
        use windows::core::BOOL;
        let hwnd = HWND(args[2].parse::<isize>()? as *mut std::ffi::c_void);
        let mut owner = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut owner));
        }
        anyhow::ensure!(
            owner != 0 && owner == args[3].parse::<u32>()?,
            "dialog target PID mismatch"
        );
        struct Children {
            parent: HWND,
            items: Vec<serde_json::Value>,
        }
        unsafe extern "system" fn child(hwnd: HWND, context: LPARAM) -> BOOL {
            let data = unsafe { &mut *(context.0 as *mut Children) };
            let mut text = [0u16; 512];
            let mut length = 0;
            let mut class = [0u16; 64];
            let n = unsafe { GetClassNameW(hwnd, &mut class) };
            unsafe {
                let _ = SendMessageTimeoutW(
                    hwnd,
                    WM_GETTEXT,
                    WPARAM(text.len()),
                    LPARAM(text.as_mut_ptr() as isize),
                    SMTO_ABORTIFHUNG,
                    300,
                    Some(&mut length),
                );
            }
            let mut bounds = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut bounds) }.is_ok() {
                let mut point = POINT {
                    x: (bounds.left + bounds.right) / 2,
                    y: (bounds.top + bounds.bottom) / 2,
                };
                if unsafe { ScreenToClient(data.parent, &mut point) }.as_bool() {
                    data.items.push(serde_json::json!({"class":String::from_utf16_lossy(&class[..n as usize]),"id":unsafe{GetDlgCtrlID(hwnd)},"text":String::from_utf16_lossy(&text[..length.min(text.len())]),"hwnd":(hwnd.0 as isize).to_string(),"x":point.x,"y":point.y}));
                }
            }
            BOOL(1)
        }
        let mut children = Children {
            parent: hwnd,
            items: Vec::new(),
        };
        unsafe {
            let _ = EnumChildWindows(
                Some(hwnd),
                Some(child),
                LPARAM(&mut children as *mut Children as isize),
            );
        }
        println!("{}", serde_json::to_string(&children.items)?);
        return Ok(());
    }
    if args.len() == 4 && args[1] == "--close" {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        let hwnd = HWND(args[2].parse::<isize>()? as *mut std::ffi::c_void);
        let mut owner = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut owner));
        }
        anyhow::ensure!(
            owner != 0 && owner == args[3].parse::<u32>()?,
            "close target PID mismatch"
        );
        unsafe {
            PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))?;
        }
        return Ok(());
    }
    if args.len()==4 && matches!(args[1].as_str(),"--expose-pointer-target"|"--restore-pointer-target"){
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW,GWL_EXSTYLE,WS_EX_TOPMOST,HWND_TOPMOST,HWND_NOTOPMOST};
        let h=HWND(args[2].parse::<isize>()? as _);let mut owner=0;
        unsafe{GetWindowThreadProcessId(h,Some(&mut owner));}
        anyhow::ensure!(owner!=0&&owner==args[3].parse::<u32>()?,"pointer target PID mismatch");
        let previous=unsafe{GetWindowLongPtrW(h,GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0!=0};
        unsafe{SetWindowPos(h,Some(if args[1]=="--expose-pointer-target"{HWND_TOPMOST}else{HWND_NOTOPMOST}),0,0,0,0,SWP_NOMOVE|SWP_NOSIZE|SWP_NOACTIVATE)?;}
        println!("{}",previous);return Ok(());
    }
    if args.len() == 7 && args[1] == "--scroll" {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::Graphics::Gdi::ClientToScreen;
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_MOUSEWHEEL};
        let hwnd = HWND(args[2].parse::<isize>()? as *mut std::ffi::c_void);
        let mut owner = 0;
        let mut bounds = RECT::default();
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut owner));
            GetClientRect(hwnd, &mut bounds)?;
        }
        anyhow::ensure!(
            owner != 0 && owner == args[3].parse::<u32>()?,
            "scroll target PID mismatch"
        );
        let mut point = POINT {
            x: args[4].parse()?,
            y: args[5].parse()?,
        };
        anyhow::ensure!(
            point.x >= 0 && point.y >= 0 && point.x < bounds.right && point.y < bounds.bottom,
            "scroll point is outside client"
        );
        let delta: i16 = args[6].parse()?;
        unsafe {
            ClientToScreen(hwnd, &mut point).ok()?;
            PostMessageW(
                Some(hwnd),
                WM_MOUSEWHEEL,
                WPARAM(((delta as u16 as u32) << 16) as usize),
                LPARAM(((point.y & 0xffff) << 16 | (point.x & 0xffff)) as isize),
            )?;
        }
        return Ok(());
    }
    if args.len() == 6
        && matches!(
            args[1].as_str(),
            "--click" | "--hover" | "--right-click" | "--client-click" | "--client-right-click" | "--client-double-click"
        )
    {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::Graphics::Gdi::ClientToScreen;
        use windows::Win32::UI::WindowsAndMessaging::{
            IsWindowVisible, PostMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
            WM_RBUTTONDOWN, WM_RBUTTONUP,
        };
        let hwnd = HWND(args[2].parse::<isize>()? as *mut std::ffi::c_void);
        let expected: u32 = args[3].parse()?;
        let x: i32 = args[4].parse()?;
        let y: i32 = args[5].parse()?;
        let mut owner = 0;
        let mut bounds = RECT::default();
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut owner));
            GetClientRect(hwnd, &mut bounds)?;
        }
        anyhow::ensure!(owner != 0 && owner == expected, "click target PID mismatch");
        anyhow::ensure!(
            unsafe { IsWindowVisible(hwnd).as_bool() },
            "click target is hidden"
        );
        anyhow::ensure!(
            x >= 0 && y >= 0 && x < bounds.right && y < bounds.bottom,
            "click is outside the client area"
        );
        let position = LPARAM(((y & 0xffff) << 16 | (x & 0xffff)) as isize);
        let mut screen_point = POINT { x, y };
        let mut mouse_repositioned = false;
        unsafe {
            if !args[1].starts_with("--client-") {
                ClientToScreen(hwnd, &mut screen_point).ok()?;
                if !keep_pointer {
                    SetLastError(NO_ERROR);
                    match SetCursorPos(screen_point.x, screen_point.y) {
                        Ok(()) => mouse_repositioned = true,
                        Err(err) if is_pointer_access_denied(&err) => {}
                        Err(err) => {
                            eprintln!("warning: SetCursorPos skipped: {err}");
                        }
                    }
                }
            }
            PostMessageW(Some(hwnd), WM_MOUSEMOVE, WPARAM(0), position)?;
        }
        if args[1] == "--hover" {
            use windows::Win32::UI::WindowsAndMessaging::{WindowFromPoint,GetForegroundWindow,GetAncestor,GA_ROOT};
            let hit=unsafe{GetAncestor(WindowFromPoint(screen_point),GA_ROOT)};
            println!("{}",serde_json::json!({"pointsAtTarget":hit==hwnd,"foreground":unsafe{GetForegroundWindow()}==hwnd,"screen":[screen_point.x,screen_point.y],"pointerMoved":mouse_repositioned}));
            return Ok(());
        }
        // GPUI resolves hover hitboxes during the next frame. Let the move
        // settle before pressing, as a physical pointer does.
        std::thread::sleep(std::time::Duration::from_millis(80));
        if args[1] == "--client-double-click" {
            // Keep the pair in one process so helper startup cannot consume
            // Windows' double-click interval. Target only this owned client.
            for click in 0..2 {
                let mut current_owner = 0;
                unsafe { GetWindowThreadProcessId(hwnd, Some(&mut current_owner)); }
                anyhow::ensure!(current_owner == expected && unsafe { IsWindowVisible(hwnd) }.as_bool(),
                    "double-click target owner or visibility changed");
                unsafe { PostMessageW(Some(hwnd), WM_LBUTTONDOWN, WPARAM(1), position)?; }
                std::thread::sleep(std::time::Duration::from_millis(30));
                unsafe { PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), position)?; }
                if click == 0 { std::thread::sleep(std::time::Duration::from_millis(100)); }
            }
            println!("{}",serde_json::json!({"pid":owner,"hwnd":args[2],"x":x,"y":y,
                "action":"client-double-click-posted","mouseRepositioned":false}));
            return Ok(());
        }
        unsafe {
            let (message, button) = if args[1].ends_with("right-click") {
                (WM_RBUTTONDOWN, 2)
            } else {
                (WM_LBUTTONDOWN, 1)
            };
            PostMessageW(Some(hwnd), message, WPARAM(button), position)?;
        }
        if !args[1].starts_with("--client-") {
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        unsafe {
            PostMessageW(
                Some(hwnd),
                if args[1].ends_with("right-click") {
                    WM_RBUTTONUP
                } else {
                    WM_LBUTTONUP
                },
                WPARAM(0),
                position,
            )?;
        }
        println!(
            "{}",
            serde_json::json!({"pid":owner,"hwnd":args[2],"x":x,"y":y,"action":"client-click-posted","mouseRepositioned":mouse_repositioned})
        );
        return Ok(());
    }
    if args.len() == 8 && matches!(args[1].as_str(), "--client-drag" | "--screen-drag") {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            IsWindowVisible, PostMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
        };
        let hwnd = HWND(args[2].parse::<isize>()? as *mut std::ffi::c_void);
        let expected: u32 = args[3].parse()?;
        let (x1, y1, x2, y2): (i32, i32, i32, i32) = (
            args[4].parse()?,
            args[5].parse()?,
            args[6].parse()?,
            args[7].parse()?,
        );
        let mut owner = 0;
        let mut bounds = RECT::default();
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut owner));
            GetClientRect(hwnd, &mut bounds)?;
        }
        anyhow::ensure!(owner != 0 && owner == expected, "drag target PID mismatch");
        anyhow::ensure!(
            unsafe { IsWindowVisible(hwnd).as_bool() },
            "drag target is hidden"
        );
        for (x, y) in [(x1, y1), (x2, y2)] {
            anyhow::ensure!(
                x >= 0 && y >= 0 && x < bounds.right && y < bounds.bottom,
                "drag point outside client"
            );
        }
        let position = |x: i32, y: i32| LPARAM(((y & 0xffff) << 16 | (x & 0xffff)) as isize);
        if args[1] == "--screen-drag" {
            // Stay inside this HWND. Recompute client coordinates along a fixed desktop-pixel path.
            use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
            let mut from = POINT { x: x1, y: y1 };
            unsafe {
                ClientToScreen(hwnd, &mut from).ok()?;
                PostMessageW(Some(hwnd), WM_MOUSEMOVE, WPARAM(0), position(x1, y1))?;
            }
            std::thread::sleep(std::time::Duration::from_millis(90));
            unsafe {
                PostMessageW(Some(hwnd), WM_LBUTTONDOWN, WPARAM(1), position(x1, y1))?;
            }
            for n in 1..=4 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                let mut pt = POINT {
                    x: from.x + (x2 - x1) * n / 4,
                    y: from.y + (y2 - y1) * n / 4,
                };
                unsafe {
                    ScreenToClient(hwnd, &mut pt).ok()?;
                    PostMessageW(Some(hwnd), WM_MOUSEMOVE, WPARAM(1), position(pt.x, pt.y))?;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(120));
            let mut pt = POINT {
                x: from.x + x2 - x1,
                y: from.y + y2 - y1,
            };
            unsafe {
                ScreenToClient(hwnd, &mut pt).ok()?;
                PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), position(pt.x, pt.y))?;
            }
            return Ok(());
        }
        unsafe {
            PostMessageW(Some(hwnd), WM_MOUSEMOVE, WPARAM(0), position(x1, y1))?;
        }
        std::thread::sleep(std::time::Duration::from_millis(90));
        unsafe {
            PostMessageW(Some(hwnd), WM_LBUTTONDOWN, WPARAM(1), position(x1, y1))?;
        }
        std::thread::sleep(std::time::Duration::from_millis(90));
        for n in 1..=4 {
            unsafe {
                PostMessageW(
                    Some(hwnd),
                    WM_MOUSEMOVE,
                    WPARAM(1),
                    position(x1 + (x2 - x1) * n / 4, y1 + (y2 - y1) * n / 4),
                )?;
            }
            std::thread::sleep(std::time::Duration::from_millis(80));
        }
        unsafe {
            PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), position(x2, y2))?;
        }
        println!(
            "{}",
            serde_json::json!({"pid":owner,"hwnd":args[2],"action":"client-drag-posted","mouseRepositioned":false})
        );
        return Ok(());
    }
    // Direct owner-only capture preserves native menu tracking, z order and cursor position.
    if args.len()==5&&args[1]=="--owned-surface"{let hwnd=HWND(args[2].parse::<isize>()? as _);let mut owner=0;
        unsafe{GetWindowThreadProcessId(hwnd,Some(&mut owner));}anyhow::ensure!(owner!=0&&owner==args[3].parse::<u32>()?,"surface owner changed");
        twilight_app::capture::capture_client_to_png(hwnd,std::path::Path::new(&args[4]))?;return Ok(())
    }
    if args.len() == 3 && args[1] == "--list" {
        use windows::Win32::Foundation::LPARAM;
        use windows::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetWindowTextW, IsWindowVisible,
        };
        use windows::core::BOOL;
        struct Windows {
            pid: u32,
            enumerated: usize,
            items: Vec<serde_json::Value>,
        }
        unsafe extern "system" fn inspect(hwnd: HWND, context: LPARAM) -> BOOL {
            let context = unsafe { &mut *(context.0 as *mut Windows) };
            context.enumerated += 1;
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
            }
            if pid == context.pid {
                let mut name = [0u16; 512];
                let length = unsafe { GetWindowTextW(hwnd, &mut name) };
                let mut rect = RECT::default();
                if unsafe { GetClientRect(hwnd, &mut rect) }.is_ok() {
                    let mut origin = POINT::default();
                    unsafe {
                        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut origin);
                    }
                    context.items.push(serde_json::json!({"pid":pid,"hwnd":(hwnd.0 as isize).to_string(),"x":origin.x,"y":origin.y,
                        "title":String::from_utf16_lossy(&name[..length as usize]),
                        "topmost":unsafe {use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW,GWL_EXSTYLE,WS_EX_TOPMOST};GetWindowLongPtrW(hwnd,GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0!=0},
                        "visible":unsafe {IsWindowVisible(hwnd).as_bool()},"minimized":unsafe {windows::Win32::UI::WindowsAndMessaging::IsIconic(hwnd).as_bool()},
                        "width":rect.right-rect.left,"height":rect.bottom-rect.top,"dpi":unsafe {GetDpiForWindow(hwnd)}}));
                }
            }
            BOOL(1)
        }
        let mut found = Windows {
            pid: args[2].parse()?,
            enumerated: 0,
            items: Vec::new(),
        };
        let list_result = unsafe {
            SetLastError(NO_ERROR);
            EnumWindows(Some(inspect), LPARAM(&mut found as *mut Windows as isize))
        };
        if let Err(err) = list_result {
            let code = err.code().0 as u32;
            // On an empty WinSta0\exebox-* desktop with 0 top-level windows, EnumWindows returns FALSE
            // while leaving LastError at 0x00000000 or an inherited desktop/env error code.
            if !(found.enumerated == 0
                && matches!(code, 0x00000000 | 0x800700CB | 0x80070005 | 0x800700AA))
            {
                return Err(err.into());
            }
        }
        println!("{}", serde_json::to_string_pretty(&found.items)?);
        return Ok(());
    }
    // Input-only desktop runs need the same usable client area, without acquiring pixels.
    let prepare_only=args.len()==6 && args[1]=="--prepare-only";
    let args=if prepare_only{vec![args[0].clone(),args[2].clone(),args[3].clone(),args[4].clone(),args[5].clone(),String::new(),"--prepare".into()]}else{args};
    anyhow::ensure!(
        args.len() == 6 || (args.len() == 7 && args[6] == "--prepare"),
        "Usage: capture_client <hwnd> <expected-pid> <expected-width> <expected-height> <output.png> [--prepare]"
    );
    let hwnd = HWND(args[1].parse::<isize>()? as *mut std::ffi::c_void);
    let expected: u32 = args[2].parse()?;
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    anyhow::ensure!(
        pid != 0 && pid == expected,
        "capture target PID mismatch: expected {expected}, got {pid}"
    );
    let width: i32 = args[3].parse()?;
    let height: i32 = args[4].parse()?;
    anyhow::ensure!(
        width > 0 && height > 0,
        "expected client geometry must be positive"
    );
    let mut bounds = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut bounds)?;
    }
    if args.len() == 7 {
        let mut outer = RECT::default();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        // Chromium recalculates its frameless non-client area after the first
        // move. Re-read actual bounds before correcting the remaining delta.
        for _ in 0..4 {
            unsafe {
                GetWindowRect(hwnd, &mut outer)?;
                GetClientRect(hwnd, &mut bounds)?;
                SetWindowPos(
                    hwnd,
                    None,
                    32,
                    32,
                    width + (outer.right - outer.left) - (bounds.right - bounds.left),
                    height + (outer.bottom - outer.top) - (bounds.bottom - bounds.top),
                    SWP_NOACTIVATE | SWP_NOZORDER,
                )?;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
            unsafe {
                GetClientRect(hwnd, &mut bounds)?;
            }
            if bounds.right - bounds.left == width && bounds.bottom - bounds.top == height {
                break;
            }
        }
    }
    anyhow::ensure!(
        bounds.right - bounds.left == width && bounds.bottom - bounds.top == height,
        "client geometry mismatch: expected {width}x{height}, got {}x{}",
        bounds.right - bounds.left,
        bounds.bottom - bounds.top
    );
    if prepare_only{return Ok(())}
    // Chromium stops compositing occluded windows. Bring this owned target above
    // the other test window and allow it to paint before reading the client.
    let mut pointer_repositioned = false;
    unsafe {
        if !keep_pointer {
            SetLastError(NO_ERROR);
            match SetCursorPos(0, 0) {
                Ok(()) => pointer_repositioned = true,
                Err(err) if is_pointer_access_denied(&err) => {}
                Err(err) => {
                    eprintln!("warning: SetCursorPos(0, 0) skipped: {err}");
                }
            }
        }
        SetWindowPos(
            hwnd,
            Some(HWND_TOP),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )?;
    }
    std::thread::sleep(std::time::Duration::from_millis(250));
    let stats = twilight_app::capture::capture_client_to_png(hwnd, std::path::Path::new(&args[5]))?;
    anyhow::ensure!(
        stats.width == width as u32 && stats.height == height as u32,
        "window geometry changed during capture"
    );
    let mut pointer = POINT::default();
    let pointer_available = match unsafe {
        SetLastError(NO_ERROR);
        GetCursorPos(&mut pointer)
    } {
        Ok(()) => true,
        Err(err) if keep_pointer || is_pointer_access_denied(&err) => false,
        Err(err) => {
            eprintln!("warning: GetCursorPos unavailable: {err}");
            false
        }
    };
    println!(
        "{}",
        serde_json::json!({"pid":pid,"hwnd":args[1],"width":stats.width,"height":stats.height,
            "dpi":unsafe {GetDpiForWindow(hwnd)}, "pointer":{"x":pointer.x,"y":pointer.y},
            "pointerAvailable":pointer_available,"pointerRepositioned":pointer_repositioned,
            "backend":"PrintWindow-client-fullcontent","alphaUpgraded":stats.alpha_upgraded})
    );
    Ok(())
}
#[cfg(not(target_os = "windows"))]
fn main() {
    panic!("Windows capture required");
}
