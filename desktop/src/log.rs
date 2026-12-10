//! Plain-text log: `%APPDATA%\Pulse\pulse.log` for the window, `<service>\data\pulse-service.log`
//! for the service. Rotates at 1 MB (one `.1` backup). Never write subscription links or server
//! credentials here — only counts, timings, modes and error texts.

use std::io::Write;
use std::sync::Mutex;

static FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);
const MAX: u64 = 1 << 20;

fn path() -> std::path::PathBuf {
    let name = if crate::service::in_service() { "pulse-service.log" } else { "pulse.log" };
    crate::engine::data_dir().join(name)
}

pub fn file() -> std::path::PathBuf {
    path()
}

pub fn init() {
    let p = path();
    if std::fs::metadata(&p).is_ok_and(|m| m.len() > MAX) {
        let _ = std::fs::rename(&p, p.with_extension("log.1"));
    }
    if let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        *FILE.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }
    std::panic::set_hook(Box::new(|info| {
        write(&format!("PANIC {info}"));
    }));
    // Native crashes (access violation, stack overflow, driver faults) skip the panic hook.
    unsafe { windows_sys::Win32::System::Diagnostics::Debug::SetUnhandledExceptionFilter(Some(on_crash)) };
}

unsafe extern "system" fn on_crash(info: *const windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS) -> i32 {
    let (code, addr) = unsafe {
        let r = (*info).ExceptionRecord;
        if r.is_null() { (0, 0) } else { ((*r).ExceptionCode as u32, (*r).ExceptionAddress as usize) }
    };
    write(&format!("CRASH exception 0x{code:08X} at 0x{addr:X}"));
    0 // EXCEPTION_CONTINUE_SEARCH: let Windows report it as usual
}

fn stamp() -> String {
    // Local time without extra crates: Windows gives it directly.
    let t = unsafe {
        let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        t
    };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    )
}

pub fn write(msg: &str) {
    let line = format!("{} {}\n", stamp(), msg);
    let mut g = FILE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(f) = g.as_mut() {
        let _ = f.write_all(line.as_bytes());
        if f.metadata().is_ok_and(|m| m.len() > MAX) {
            drop(g);
            init();
        }
    }
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::log::write(&format!($($t)*)) };
}

/// Frame-time watchdog for the window: logs slow frames and sustained redraw loops.
#[derive(Default)]
pub struct Frames {
    window_start: Option<std::time::Instant>,
    count: u32,
    total_ms: f32,
    worst_ms: f32,
    slow_logged: u32,
}

impl Frames {
    pub fn record(&mut self, tick_ms: f32, draw_ms: f32, what: &str) {
        let now = std::time::Instant::now();
        let start = *self.window_start.get_or_insert(now);
        let ms = tick_ms + draw_ms;
        self.count += 1;
        self.total_ms += ms;
        self.worst_ms = self.worst_ms.max(ms);
        if ms > 50.0 && self.slow_logged < 20 {
            self.slow_logged += 1;
            write(&format!("slow frame {ms:.0} ms (tick {tick_ms:.0}, draw {draw_ms:.0}) on {what}"));
        }
        let span = now.duration_since(start).as_secs_f32();
        if span >= 10.0 {
            let fps = self.count as f32 / span;
            // Idle UI should draw ~1 fps; anything higher for 10 s means something keeps repainting.
            if fps > 5.0 || self.worst_ms > 50.0 {
                write(&format!(
                    "frames: {fps:.0} fps over {span:.0}s, avg {:.1} ms, worst {:.0} ms on {what}",
                    self.total_ms / self.count.max(1) as f32,
                    self.worst_ms
                ));
            }
            *self = Frames { slow_logged: 0, ..Default::default() };
        }
    }
}
