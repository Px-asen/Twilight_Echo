//! Explicitly confirmed system recovery. Tests inspect the command and inject a runner.
use base64::Engine as _;
use std::{path::PathBuf,process::{Command,Stdio},time::{Duration,Instant}};
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ServiceRecoveryError {Cancelled,Timeout,Failed}

// Identical stop/start order and finally recovery to the Electron service adapter.
pub const SERVICES_SCRIPT:&str=r#"
$ErrorActionPreference = 'Stop'
$failed = $false
$audio = Get-Service -Name 'Audiosrv'
$endpoints = Get-Service -Name 'AudioEndpointBuilder'
$deadline = [TimeSpan]::FromSeconds(15)
try {
  foreach ($service in @($audio, $endpoints)) {
    $service.Refresh()
    if ($service.Status -ne 'Stopped') { $service.Stop() }
    $service.WaitForStatus('Stopped', $deadline)
  }
} catch { $failed = $true } finally {
  foreach ($service in @($endpoints, $audio)) {
    try {
      $service.Refresh()
      if ($service.Status -eq 'StopPending') { $service.WaitForStatus('Stopped', $deadline) }
      $service.Refresh()
      if ($service.Status -ne 'Running' -and $service.Status -ne 'StartPending') { $service.Start() }
      $service.WaitForStatus('Running', $deadline)
    } catch { $failed = $true }
  }
}
if ($failed) { exit 1 }
exit 0
"#;
fn encoded(text:&str)->String {base64::engine::general_purpose::STANDARD.encode(text.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>())}
pub fn elevation_command()->(PathBuf,Vec<String>) {
    let script=format!(r#"$ErrorActionPreference = 'Stop'
try {{
  $job = Start-Process -FilePath (Join-Path $PSHOME 'powershell.exe') -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ArgumentList '-NoProfile -NonInteractive -EncodedCommand {}'
  exit $job.ExitCode
}} catch {{
  if ($_.Exception.NativeErrorCode -eq 1223 -or $_.Exception.InnerException.NativeErrorCode -eq 1223) {{ exit 2 }}
  exit 1
}}"#,encoded(SERVICES_SCRIPT));
    let root=std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(||"C:/Windows".into());
    (root.join("System32/WindowsPowerShell/v1.0/powershell.exe"),vec!["-NoProfile".into(),"-NonInteractive".into(),"-EncodedCommand".into(),encoded(&script)])
}
pub fn restart_services()->Result<(),ServiceRecoveryError> {
    let (program,args)=elevation_command();
    let mut command=Command::new(program);command.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]{use std::os::windows::process::CommandExt;command.creation_flags(0x08000000);}
    let mut child=command.spawn().map_err(|_|ServiceRecoveryError::Failed)?;
    let deadline=Instant::now()+Duration::from_secs(180);
    loop {
        if let Some(status)=child.try_wait().map_err(|_|ServiceRecoveryError::Failed)? {
            return match status.code(){Some(0)=>Ok(()),Some(2)=>Err(ServiceRecoveryError::Cancelled),_=>Err(ServiceRecoveryError::Failed)};
        }
        if Instant::now()>=deadline {
            // The elevated child owns its finally restart. Never kill it mid-recovery.
            let _=child.kill();let _=child.wait();return Err(ServiceRecoveryError::Timeout);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
#[cfg(test)]mod tests {
    use super::*;
    #[test]fn service_command_is_fixed_hidden_and_restores_named_services_in_finally(){
        let (path,args)=elevation_command();assert!(path.ends_with("powershell.exe"));assert_eq!(&args[..3],["-NoProfile","-NonInteractive","-EncodedCommand"]);
        let bytes=base64::engine::general_purpose::STANDARD.decode(&args[3]).unwrap();let script=String::from_utf16(&bytes.chunks_exact(2).map(|b|u16::from_le_bytes([b[0],b[1]])).collect::<Vec<_>>()).unwrap();
        assert!(script.contains("-Verb RunAs -WindowStyle Hidden -Wait -PassThru"));assert!(script.contains("exit $job.ExitCode"));
        assert!(SERVICES_SCRIPT.contains("finally"));assert!(SERVICES_SCRIPT.contains("@($endpoints, $audio)"));assert!(!SERVICES_SCRIPT.contains("-Force"));
    }
}
