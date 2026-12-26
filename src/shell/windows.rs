//! Windows integration: registry reads, one running instance, opening links and default-app settings.
use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::core::{HSTRING, PCWSTR};

use super::APP;
use crate::fonts::reg_values;
pub const PROGID: &str = "QuirePDF.Document";

pub fn is_default() -> bool {
    reg_values(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.pdf\UserChoice").iter().any(|(n, v)| n == "ProgId" && v == PROGID)
}
pub fn is_registered() -> bool {
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].iter().any(|r| reg_values(*r, r"Software\RegisteredApplications").iter().any(|(n, _)| n == APP))
}
pub(super) fn launch(target: &str) {
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    unsafe { ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(target), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
}
pub fn open_default_settings() { launch(&format!("ms-settings:defaultapps?registeredAppUser={}", APP.replace(' ', "%20"))); }
pub fn show_in_folder(p: &std::path::Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", p.display())).spawn();
}
pub fn today() -> String { let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }; format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay) }

fn pipe_name() -> String { format!(r"\\.\pipe\quire-pdf-{}", std::env::var("USERNAME").unwrap_or_default()) }
/// Hand files to a running copy. True if one took them.
pub fn hand_off(files: &[String]) -> bool {
    use std::io::Write;
    for _ in 0..20 {
        match std::fs::OpenOptions::new().write(true).open(pipe_name()) {
            Ok(mut f) => {
                unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX); }
                return f.write_all(files.join("\n").as_bytes()).is_ok();
            }
            Err(e) if e.raw_os_error() == Some(231) => std::thread::sleep(std::time::Duration::from_millis(25)), // busy
            Err(_) => return false,
        }
    }
    false
}
pub fn listen(on_files: impl Fn(Vec<String>) + Send + 'static) {
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::Pipes::*;
    std::thread::spawn(move || {
        let name = HSTRING::from(pipe_name());
        loop {
            unsafe {
                let h = CreateNamedPipeW(&name, PIPE_ACCESS_INBOUND, PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 0, 65536, 0, None);
                if h.is_invalid() { return; }
                if ConnectNamedPipe(h, None).is_ok() || GetLastError() == ERROR_PIPE_CONNECTED {
                    let (mut all, mut buf) = (vec![], [0u8; 4096]);
                    loop { let mut n = 0; if ReadFile(h, Some(&mut buf), Some(&mut n), None).is_err() || n == 0 || all.len() > 1 << 20 { break; } all.extend_from_slice(&buf[..n as usize]); }
                    on_files(String::from_utf8_lossy(&all).lines().filter(|l| !l.is_empty()).map(String::from).collect());
                }
                let _ = CloseHandle(h);
            }
        }
    });
}
/// Closing the window already asks about unsaved work, so Windows needs nothing extra.
pub fn set_unsaved(_: bool) {}
pub fn on_quit(_: impl Fn() + Send + 'static) {}
