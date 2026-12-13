//! Running programs with their full paths, and their icons as RGBA for egui.

/// A user program for the per-app picker.
#[derive(Clone, Debug)]
pub struct ProcInfo {
    /// Exe file name exactly as Windows reports it (what sing-box matches).
    pub name: String,
    pub path: Option<String>,
}

/// Square icon size we ask Windows for.
pub const ICON_PX: i32 = 48;

/// User programs: unique by name, sorted, without system ones (anything under `C:\Windows`).
pub fn running() -> Vec<ProcInfo> {
    let mut v = imp::list();
    #[cfg(windows)]
    v.extend(imp::registered());
    v.retain(|p| {
        let low = p.name.to_lowercase();
        let sys = p.path.as_deref().map(|x| x.to_lowercase()).is_some_and(|x| {
            let win = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()).to_lowercase();
            x.starts_with(&win)
        });
        low.ends_with(".exe") && !sys && !SKIP.contains(&low.as_str())
    });
    v.sort_by_key(|p| p.name.to_lowercase());
    // Keep the entry that has a path when a name repeats.
    v.dedup_by(|a, b| {
        let same = a.name.eq_ignore_ascii_case(&b.name);
        if same && b.path.is_none() {
            b.path = a.path.take();
        }
        same
    });
    // Real programs first; helpers whose path Windows hides (elevated, sandboxed) go last.
    v.sort_by_key(|p| p.path.is_none());
    v
}

/// Best-effort search for an installed exe (two folders deep under the usual roots, Steam games too).
pub fn find_exe(name: &str) -> Option<String> {
    use std::path::PathBuf;
    #[cfg(windows)]
    if let Some(app) = imp::registered().into_iter().find(|p| p.name.eq_ignore_ascii_case(name)) {
        return app.path;
    }
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let mut roots: Vec<PathBuf> = [env("LOCALAPPDATA").map(|p| p.join("Programs")), env("ProgramFiles"), env("ProgramFiles(x86)"), env("APPDATA"), env("LOCALAPPDATA")]
        .into_iter()
        .flatten()
        .collect();
    if let Some(x86) = env("ProgramFiles(x86)") {
        roots.insert(0, x86.join("Steam").join("steamapps").join("common"));
    }
    let hit = |dir: &std::path::Path| -> Option<PathBuf> {
        std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| {
            p.file_name().and_then(|f| f.to_str()).is_some_and(|f| f.eq_ignore_ascii_case(name)) && p.is_file()
        })
    };
    for root in roots {
        let Ok(rd) = std::fs::read_dir(&root) else { continue };
        for d1 in rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
            if let Some(p) = hit(&d1) {
                return p.to_str().map(str::to_string);
            }
            let Ok(rd2) = std::fs::read_dir(&d1) else { continue };
            for d2 in rd2.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
                if let Some(p) = hit(&d2) {
                    return p.to_str().map(str::to_string);
                }
            }
        }
    }
    None
}

const SKIP: &[&str] = &[
    "pulse.exe", "sing-box.exe", "xray.exe", "msmpeng.exe", "nissrv.exe", "securityhealthservice.exe",
    "memory compression", "registry", "system", "secure system", "vmmem", "vmmemws",
];

/// The program's own icon as straight RGBA, `ICON_PX`² pixels.
pub fn icon_rgba(path: &str) -> Option<Vec<u8>> {
    imp::icon(path)
}

#[cfg(windows)]
mod imp {
    use super::{ProcInfo, ICON_PX};
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, PrivateExtractIconsW, HICON, ICONINFO};

    fn wstr(b: &[u16]) -> String {
        let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        String::from_utf16_lossy(&b[..n])
    }

    /// App Paths includes installed programs even when they have no running process.
    pub fn registered() -> Vec<ProcInfo> {
        use winreg::{enums::*, RegKey};
        let mut apps = Vec::new();
        for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            for view in [KEY_WOW64_32KEY, KEY_WOW64_64KEY] {
                let Ok(key) = RegKey::predef(hive).open_subkey_with_flags(
                    r"Software\Microsoft\Windows\CurrentVersion\App Paths", KEY_READ | view,
                ) else { continue };
                for sub in key.enum_keys().flatten() {
                    let Ok(raw) = key.open_subkey(&sub).and_then(|k| k.get_value::<String, _>("")) else { continue };
                    let path = raw.trim_matches('"');
                    if path.as_bytes().get(1) != Some(&b':') || !std::path::Path::new(path).is_file() {
                        continue;
                    }
                    if let Some(name) = path.rsplit('\\').next() {
                        apps.push(ProcInfo { name: name.into(), path: Some(path.into()) });
                    }
                }
            }
        }
        apps
    }

    fn path_of(pid: u32) -> Option<String> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let mut buf = [0u16; 1024];
            let mut n = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut n) != 0;
            CloseHandle(h);
            ok.then(|| String::from_utf16_lossy(&buf[..n as usize]))
        }
    }

    pub fn list() -> Vec<ProcInfo> {
        let mut out = vec![];
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE || snap.is_null() {
                return out;
            }
            let mut e: PROCESSENTRY32W = std::mem::zeroed();
            e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut ok = Process32FirstW(snap, &mut e) != 0;
            while ok {
                if e.th32ProcessID > 4 {
                    out.push(ProcInfo { name: wstr(&e.szExeFile), path: path_of(e.th32ProcessID) });
                }
                ok = Process32NextW(snap, &mut e) != 0;
            }
            CloseHandle(snap);
        }
        out
    }

    pub fn icon(path: &str) -> Option<Vec<u8>> {
        let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        unsafe {
            let mut hicon: HICON = std::ptr::null_mut();
            let mut id = 0u32;
            let n = PrivateExtractIconsW(wide.as_ptr(), 0, ICON_PX, ICON_PX, &mut hicon, &mut id, 1, 0);
            if n == 0 || n == u32::MAX || hicon.is_null() {
                return None;
            }
            let px = read(hicon);
            DestroyIcon(hicon);
            px
        }
    }

    unsafe fn bits(hbm: *mut c_void, s: i32) -> Option<Vec<u8>> {
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: s,
            biHeight: -s, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut px = vec![0u8; (s * s * 4) as usize];
        let dc = GetDC(std::ptr::null_mut());
        let got = GetDIBits(dc, hbm, 0, s as u32, px.as_mut_ptr() as *mut c_void, &mut bi, DIB_RGB_COLORS);
        ReleaseDC(std::ptr::null_mut(), dc);
        (got == s).then_some(px)
    }

    unsafe fn read(hicon: HICON) -> Option<Vec<u8>> {
        let mut info: ICONINFO = std::mem::zeroed();
        if GetIconInfo(hicon, &mut info) == 0 {
            return None;
        }
        let s = ICON_PX;
        let color = if info.hbmColor.is_null() { None } else { bits(info.hbmColor, s) };
        let mask = if info.hbmMask.is_null() { None } else { bits(info.hbmMask, s) };
        if !info.hbmColor.is_null() {
            DeleteObject(info.hbmColor);
        }
        if !info.hbmMask.is_null() {
            DeleteObject(info.hbmMask);
        }
        let mut px = color?;
        let has_alpha = px.chunks(4).any(|p| p[3] != 0);
        for (i, p) in px.chunks_mut(4).enumerate() {
            p.swap(0, 2); // BGRA → RGBA
            if !has_alpha {
                // Old icons: transparency lives in the AND mask (white = transparent).
                let opaque = mask.as_ref().map_or(true, |m| m[i * 4] == 0);
                p[3] = if opaque { 255 } else { 0 };
            }
        }
        Some(px)
    }
}

#[cfg(not(windows))]
mod imp {
    use super::ProcInfo;
    pub fn list() -> Vec<ProcInfo> {
        vec![]
    }
    pub fn icon(_: &str) -> Option<Vec<u8>> {
        None
    }
}
