//! Windows integration: registry reads, one running instance, opening links and default-app settings.
use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;
use windows::core::{HSTRING, PCWSTR, PWSTR};

pub const APP: &str = "Quire PDF";
pub const PROGID: &str = "QuirePDF.Document";

pub fn reg_values(root: HKEY, path: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut k) != ERROR_SUCCESS { return out; }
        for i in 0.. {
            let (mut name, mut data) = ([0u16; 512], [0u16; 1024]);
            let (mut nl, mut dl, mut ty) = (512u32, 2048u32, 0u32);
            let r = RegEnumValueW(k, i, Some(PWSTR(name.as_mut_ptr())), &mut nl, None, Some(&mut ty), Some(data.as_mut_ptr() as *mut u8), Some(&mut dl));
            if r == ERROR_NO_MORE_ITEMS { break; }
            if r != ERROR_SUCCESS || ty != 1 { if i > 20000 { break; } continue; }
            out.push((String::from_utf16_lossy(&name[..nl as usize]), String::from_utf16_lossy(&data[..dl as usize / 2]).trim_end_matches('\0').to_string()));
        }
        let _ = RegCloseKey(k);
    }
    out
}
pub fn is_default() -> bool {
    reg_values(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.pdf\UserChoice").iter().any(|(n, v)| n == "ProgId" && v == PROGID)
}
pub fn is_registered() -> bool {
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].iter().any(|r| reg_values(*r, r"Software\RegisteredApplications").iter().any(|(n, _)| n == APP))
}
fn launch(target: &str) {
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    unsafe { ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(target), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
}
pub fn open_default_settings() { launch(&format!("ms-settings:defaultapps?registeredAppUser={}", APP.replace(' ', "%20"))); }
/// Only web and mail links are followed; a PDF must never be able to start a program.
pub fn safe_link(uri: &str) -> bool { let l = uri.trim().to_ascii_lowercase(); ["https://", "http://", "mailto:"].iter().any(|p| l.starts_with(p)) }
pub fn open_link(uri: &str) -> bool { let ok = safe_link(uri); if ok { launch(uri.trim()); } ok }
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
