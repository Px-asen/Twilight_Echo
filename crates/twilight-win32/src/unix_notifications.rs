pub use crate::notification_request::ToastNotificationRequest;
use crate::{Win32Result, tray::SystemTrayHost};
use std::process::Command;

pub fn show_toast_with_tray_fallback(req:&ToastNotificationRequest,_tray:Option<&SystemTrayHost>)->Win32Result<()> {
    #[cfg(target_os="linux")]
    let mut command={
        let mut cmd=Command::new("notify-send");
        cmd.args(["--app-name","Twilight Echo"]);
        if req.silent {cmd.arg("--hint=boolean:suppress-sound:true");}
        // Notifications support a subset of markup. Track titles are plain text.
        let body=req.body.replace('&',"&amp;").replace('<',"&lt;").replace('>',"&gt;");
        cmd.args(["--", &req.title,&body]);
        cmd
    };
    #[cfg(target_os="macos")]
    let mut command={
        let mut cmd=Command::new("/usr/bin/osascript");
        cmd.args(["-e", "on run argv", "-e", if req.silent {
            "display notification (item 2 of argv) with title (item 1 of argv)"
        }else{
            "display notification (item 2 of argv) with title (item 1 of argv) sound name \"Glass\""
        }, "-e", "end run", "--", &req.title, &req.body]);
        cmd
    };
    let mut child=command.spawn()?;
    std::thread::spawn(move || {
        if let Ok(status)=child.wait() && !status.success(){tracing::warn!(%status,"desktop notification failed");}
    });
    Ok(())
}
