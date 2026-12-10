//! `pulse --uninstall` (from "Installed apps"): service, autostart, shortcuts, the uninstall
//! entry and the program folder. Settings in %APPDATA%\Pulse stay unless the user agrees.

use std::os::windows::process::CommandExt;
use std::process::Command;

const NO_WINDOW: u32 = 0x0800_0000;

fn ask(text: &str, buttons: u32) -> i32 {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW;
    let w = |s: &str| std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    unsafe { MessageBoxW(std::ptr::null_mut(), w(text).as_ptr(), w("Удаление Pulse").as_ptr(), buttons) }
}

fn reg(args: &[&str]) {
    let _ = Command::new("reg").args(args).creation_flags(NO_WINDOW).output();
}

pub fn run() -> i32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IDYES, MB_ICONQUESTION, MB_YESNO};
    if ask("Удалить Pulse с этого компьютера?", MB_YESNO | MB_ICONQUESTION) != IDYES {
        return 1;
    }
    log!("uninstall");
    // Other Pulse windows hold the exe open.
    let me = std::process::id().to_string();
    let _ = Command::new("taskkill")
        .args(["/f", "/im", "pulse.exe", "/fi", &format!("PID ne {me}")])
        .creation_flags(NO_WINDOW)
        .output();
    if !matches!(crate::service::state(), crate::service::State::NotInstalled) {
        if let Err(e) = crate::service::uninstall() {
            ask(&format!("Служба Pulse не удалена: {e}"), 0x30);
        }
    }
    reg(&["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "Pulse", "/f"]);
    reg(&["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Pulse", "/f"]);
    let _ = Command::new("powershell")
        .args(["-NoProfile", "-Command", "foreach($f in 'Desktop','Programs'){Remove-Item -LiteralPath (Join-Path ([Environment]::GetFolderPath($f)) 'Pulse.lnk') -ErrorAction SilentlyContinue}"])
        .creation_flags(NO_WINDOW)
        .output();
    if ask("Удалить и настройки (подписки, маршруты, избранное)?", MB_YESNO | MB_ICONQUESTION) == IDYES {
        let _ = std::fs::remove_dir_all(crate::engine::data_dir());
    }
    // The running exe can't delete itself: a detached cmd removes our files once we exit.
    // Only pulse.exe and core\ — the folder itself goes only if nothing else is left in it.
    let dir = crate::engine::exe_dir();
    if let Ok(exe) = std::env::current_exe() {
        let d = dir.display();
        let _ = Command::new("cmd")
            .arg("/c")
            .raw_arg(format!(
                "ping -n 3 127.0.0.1 >nul & del /f /q \"{}\" & rmdir /s /q \"{d}\\core\" & rmdir \"{d}\"",
                exe.display()
            ))
            .creation_flags(NO_WINDOW | 0x0000_0008) // DETACHED_PROCESS
            .spawn();
    }
    ask("Pulse удалён.", 0x40);
    0
}
