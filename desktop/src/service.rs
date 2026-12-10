//! Pulse service: runs the TUN cores as SYSTEM so the window never needs admin rights.
//!
//! The same `pulse.exe` is copied to `Program Files\Pulse` and registered as `PulseService`
//! (`--service`). The window talks to it over a local named pipe with one JSON line:
//! the parsed servers + settings. The service builds the configs itself and only ever runs
//! the cores from its own admin-only folder — no paths or raw configs are accepted, so the
//! pipe can't be used to run something else as SYSTEM. Closing the pipe (Disconnect, exit,
//! crash of the window) stops the cores.

use crate::engine::{self, Api, Engine, Mode, Run};
use pulse_core::{Node, Outbound};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const NAME: &str = "PulseService";
const DISPLAY: &str = "Pulse VPN";
const PIPE: &str = r"\\.\pipe\PulseService";
/// Biggest request we accept (thousands of servers fit easily).
const MAX_REQ: usize = 32 << 20;

static IN_SERVICE: AtomicBool = AtomicBool::new(false);

pub fn in_service() -> bool {
    IN_SERVICE.load(Ordering::Relaxed)
}

/// Identifies this exact build: window and service must match, otherwise the window
/// reinstalls the service. The install copies the exe, so the hashes are equal.
pub fn build_id() -> String {
    use sha2::{Digest, Sha256};
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        let bytes = std::env::current_exe().and_then(std::fs::read).unwrap_or_default();
        Sha256::digest(&bytes).iter().take(10).map(|b| format!("{b:02x}")).collect()
    })
    .clone()
}

#[derive(Serialize, Deserialize)]
struct Request {
    build: String,
    #[serde(default)]
    nodes: Vec<Node>,
    #[serde(default)]
    run: Option<Run>,
    /// Self-update: path of a signed newer `pulse.exe` (the window's own) + its signature.
    #[serde(default)]
    update_from: String,
    #[serde(default)]
    update_sig: String,
}

#[derive(Serialize, Deserialize)]
struct Reply {
    ok: bool,
    #[serde(default)]
    err: String,
    #[serde(default)]
    api: String,
    #[serde(default)]
    secret: String,
}

/// Where the service lives.
pub fn install_dir() -> PathBuf {
    std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
        .join("Pulse")
}

// ───────────────────────────── state (window side) ─────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    NotInstalled,
    Stopped,
    Running,
}

pub fn state() -> State {
    match query() {
        None => State::NotInstalled,
        Some((true, _)) => State::Running,
        Some((false, _)) => State::Stopped,
    }
}

/// (running, pid) of the installed service.
fn query() -> Option<(bool, Option<u32>)> {
    use windows_service::service::{ServiceAccess, ServiceState};
    use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
    let m = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT).ok()?;
    let s = m.open_service(NAME, ServiceAccess::QUERY_STATUS).ok()?;
    let st = s.query_status().ok()?;
    Some((st.current_state == ServiceState::Running, st.process_id))
}

/// Start an installed but stopped service (interactive users are allowed to).
fn start_service() -> bool {
    use windows_service::service::ServiceAccess;
    use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
    let Ok(m) = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT) else { return false };
    let Ok(s) = m.open_service(NAME, ServiceAccess::START | ServiceAccess::QUERY_STATUS) else { return false };
    let _ = s.start::<&str>(&[]);
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(8) {
        if matches!(query(), Some((true, _))) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// Run `pulse.exe <arg>` elevated (one UAC prompt) and wait for it. `Err` = text for the user.
fn elevated(arg: &str) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    let w = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (verb, file, params) = (w("runas".as_ref()), w(exe.as_os_str()), w(arg.as_ref()));
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = params.as_ptr();
        info.nShow = 0;
        if ShellExecuteExW(&mut info) == 0 || info.hProcess.is_null() {
            return Err("Установка службы отменена — без неё TUN требует запуска от администратора".into());
        }
        ELEVATED.store(true, Ordering::Relaxed);
        WaitForSingleObject(info.hProcess, INFINITE);
        ELEVATED.store(false, Ordering::Relaxed);
        let mut code = 1u32;
        GetExitCodeProcess(info.hProcess, &mut code);
        windows_sys::Win32::Foundation::CloseHandle(info.hProcess);
        match code {
            0 => Ok(()),
            2 => Err("Не удалось скопировать файлы в Program Files — закройте другие окна Pulse и повторите".into()),
            3 => Err("Windows не дала зарегистрировать службу".into()),
            4 => Err("Служба установлена, но не запустилась".into()),
            c => Err(format!("Установка службы не удалась (код {c})")),
        }
    }
}

/// Start another `pulse.exe <args>` elevated without waiting. false = UAC cancelled.
pub fn run_elevated(args: &str) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SHELLEXECUTEINFOW};
    let w = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let Ok(exe) = std::env::current_exe() else { return false };
    let (verb, file, params) = (w("runas".as_ref()), w(exe.as_os_str()), w(args.as_ref()));
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = params.as_ptr();
        info.nShow = 1; // SW_SHOWNORMAL
        ShellExecuteExW(&mut info) != 0
    }
}

static ELEVATED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The UAC prompt was confirmed and the elevated installer is working.
pub fn confirmed() -> bool {
    ELEVATED.load(Ordering::Relaxed)
}

pub fn install() -> Result<(), String> {
    elevated("--install-service")
}

pub fn uninstall() -> Result<(), String> {
    elevated("--uninstall-service")
}

// ───────────────────────────── client (window side) ─────────────────────────────

/// Open connection to the service; the cores live exactly as long as it does.
pub struct Remote {
    pipe: std::fs::File,
}

impl Remote {
    /// Still connected and the service still runs our cores.
    pub fn alive(&self) -> bool {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::Pipes::PeekNamedPipe;
        let mut avail = 0u32;
        unsafe {
            PeekNamedPipe(
                self.pipe.as_raw_handle() as _,
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut avail,
                std::ptr::null_mut(),
            ) != 0
        }
    }

    pub fn stop(mut self) {
        let _ = self.pipe.write_all(b"stop\n");
        let _ = self.pipe.flush();
        // Wait (briefly) until the service has really stopped the cores, so a following
        // start doesn't race with it for the TUN adapter.
        let mut b = [0u8; 1];
        let _ = self.pipe.read(&mut b);
    }
}

fn read_line(f: &mut std::fs::File, limit: usize) -> std::io::Result<String> {
    let mut out = Vec::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
        if out.last() == Some(&b'\n') {
            break;
        }
        if out.len() > limit {
            return Err(std::io::Error::other("too long"));
        }
    }
    while out.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
        out.pop();
    }
    String::from_utf8(out).map_err(std::io::Error::other)
}

/// Process id on the server end of the pipe.
fn server_pid(f: &std::fs::File) -> Option<u32> {
    use std::os::windows::io::AsRawHandle;
    let mut pid = 0u32;
    let ok = unsafe { windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId(f.as_raw_handle() as _, &mut pid) };
    (ok != 0).then_some(pid)
}

fn connect_pipe() -> Result<std::fs::File, String> {
    let t0 = Instant::now();
    loop {
        match std::fs::OpenOptions::new().read(true).write(true).open(PIPE) {
            Ok(f) => return Ok(f),
            // ERROR_PIPE_BUSY: another window holds the service, or it's between clients.
            Err(e) if e.raw_os_error() == Some(231) && t0.elapsed() < Duration::from_secs(4) => {}
            Err(e) if e.raw_os_error() == Some(2) && t0.elapsed() < Duration::from_secs(4) => {}
            Err(e) if e.raw_os_error() == Some(231) => {
                return Err("Служба Pulse занята другим окном Pulse — закройте его".into())
            }
            Err(e) => return Err(format!("Служба Pulse не отвечает: {e}")),
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// Start the TUN cores in the service. Installs/updates it first if needed (one UAC prompt).
pub fn start_remote(nodes: &[Node], run: Run) -> Result<Engine, String> {
    let req = Request { build: build_id(), nodes: nodes.to_vec(), run: Some(run), update_from: String::new(), update_sig: String::new() };
    let line = serde_json::to_string(&req).map_err(|e| e.to_string())?;
    let mut reinstalled = false;
    let mut self_updated = false;
    loop {
        match state() {
            State::NotInstalled => {
                install()?;
                reinstalled = true;
            }
            State::Stopped => {
                if !start_service() {
                    if reinstalled {
                        return Err("Служба Pulse не запускается".into());
                    }
                    install()?;
                    reinstalled = true;
                }
            }
            State::Running => {}
        }
        let mut pipe = connect_pipe()?;
        // Make sure we talk to the real service, not a program that squatted the pipe name.
        let svc_pid = query().and_then(|(_, p)| p);
        if svc_pid.is_none() || server_pid(&pipe) != svc_pid {
            return Err("Канал службы Pulse занят посторонней программой".into());
        }
        pipe.write_all(line.as_bytes()).and_then(|_| pipe.write_all(b"\n")).map_err(|e| e.to_string())?;
        let reply: Reply = read_line(&mut pipe, 1 << 20)
            .ok()
            .and_then(|l| serde_json::from_str(&l).ok())
            .ok_or("Служба Pulse закрыла соединение")?;
        if reply.ok {
            return Ok(Engine::from_service(Api { base: reply.api, secret: reply.secret }, Remote { pipe }));
        }
        if reply.err == "build" && !self_updated && !reinstalled {
            // The window was updated: let the service update itself from our signed exe
            // (no UAC). Dev builds and old services fall back to a reinstall.
            self_updated = true;
            if let (Some(sig), Ok(me)) = (crate::update::own_sig(), std::env::current_exe()) {
                let up = Request {
                    build: String::new(),
                    nodes: vec![],
                    run: None,
                    update_from: me.to_string_lossy().into_owned(),
                    update_sig: sig,
                };
                let l = serde_json::to_string(&up).map_err(|e| e.to_string())?;
                drop(pipe); // one request per connection
                let mut pipe = connect_pipe()?;
                if server_pid(&pipe) != query().and_then(|(_, p)| p) {
                    return Err("Канал службы Pulse занят посторонней программой".into());
                }
                let _ = pipe.write_all(format!("{l}\n").as_bytes());
                let r: Option<Reply> = read_line(&mut pipe, 1 << 20).ok().and_then(|l| serde_json::from_str(&l).ok());
                drop(pipe);
                if r.is_some_and(|r| r.ok) {
                    // The service exits; wait for it and start the new one.
                    let t0 = Instant::now();
                    while matches!(query(), Some((true, _))) && t0.elapsed() < Duration::from_secs(5) {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    continue;
                }
            }
            install()?;
            reinstalled = true;
            continue;
        }
        return Err(reply.err);
    }
}

// ───────────────────────────── service side ─────────────────────────────

windows_service::define_windows_service!(ffi_service_main, service_main);

/// Entry for `pulse.exe --service` (started by the service manager).
pub fn run_service() {
    IN_SERVICE.store(true, Ordering::Relaxed);
    let _ = windows_service::service_dispatcher::start(NAME, ffi_service_main);
}

fn service_main(_args: Vec<std::ffi::OsString>) {
    use windows_service::service::*;
    use windows_service::service_control_handler::{self, ServiceControlHandlerResult};

    let handler = move |ev| match ev {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            if let Some(h) = STATUS.get() {
                let _ = service_control_handler::ServiceStatusHandle::set_service_status(h, status(ServiceState::Stopped));
            }
            // Cores are in our kill-on-close job: they die with the process.
            crate::engine::rivals::resume_now();
            std::process::exit(0);
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    };
    let Ok(h) = service_control_handler::register(NAME, handler) else { return };
    let _ = h.set_service_status(status(ServiceState::Running));
    let _ = STATUS.set(h);
    crate::log::init();
    log!("—— service {} start", env!("CARGO_PKG_VERSION"));
    crate::update::cleanup();
    serve();
}

static STATUS: std::sync::OnceLock<windows_service::service_control_handler::ServiceStatusHandle> =
    std::sync::OnceLock::new();

/// Replace our own exe with a signed newer release, then stop (the window starts us again).
fn self_update(f: &mut std::fs::File, from: &str, sig: &str) {
    log!("self-update requested");
    let bytes = match std::fs::read(from) {
        Ok(b) if b.len() < (128 << 20) => b,
        _ => return fail(f, "update: нет файла"),
    };
    match crate::update::verify(&bytes, sig) {
        Some(v) if v >= crate::update::current() => {}
        _ => return fail(f, "update: подпись не подошла"),
    }
    let Ok(me) = std::env::current_exe() else { return fail(f, "update") };
    let old = me.with_file_name("pulse.old.exe");
    let _ = std::fs::remove_file(&old);
    if std::fs::rename(&me, &old).is_err() {
        return fail(f, "update: rename");
    }
    if std::fs::write(&me, &bytes).is_err() {
        let _ = std::fs::rename(&old, &me);
        return fail(f, "update: write");
    }
    let _ = std::fs::write(me.with_file_name("pulse.exe.sig"), sig);
    reply(f, &Reply { ok: true, err: String::new(), api: String::new(), secret: String::new() });
    let _ = f.flush();
    if let Some(h) = STATUS.get() {
        let _ = h.set_service_status(status(windows_service::service::ServiceState::Stopped));
    }
    std::process::exit(0);
}

fn status(state: windows_service::service::ServiceState) -> windows_service::service::ServiceStatus {
    use windows_service::service::*;
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: if state == ServiceState::Running {
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
        } else {
            ServiceControlAccept::empty()
        },
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: Duration::default(),
        process_id: None,
    }
}

/// One client at a time: accept, run its cores until it leaves, repeat.
fn serve() {
    loop {
        match accept() {
            Ok(mut f) => {
                let _ = handle_client(&mut f);
                use std::os::windows::io::AsRawHandle;
                unsafe {
                    windows_sys::Win32::Storage::FileSystem::FlushFileBuffers(f.as_raw_handle() as _);
                    windows_sys::Win32::System::Pipes::DisconnectNamedPipe(f.as_raw_handle() as _);
                }
            }
            Err(_) => std::thread::sleep(Duration::from_secs(1)),
        }
    }
}

/// Create the pipe (local SYSTEM/admins full, interactive users read/write) and wait for a client.
fn accept() -> std::io::Result<std::fs::File> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::Foundation::{GetLastError, LocalFree, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
    use windows_sys::Win32::System::Pipes::*;

    let w = |s: &str| std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let sddl = w("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)");
    let name = w(PIPE);
    unsafe {
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut sd, std::ptr::null_mut()) == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        let h = CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            64 * 1024,
            1 << 20,
            0,
            &sa,
        );
        LocalFree(sd as _);
        if h == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error());
        }
        let f = std::fs::File::from_raw_handle(h as _);
        if ConnectNamedPipe(h, std::ptr::null_mut()) == 0 && GetLastError() != ERROR_PIPE_CONNECTED {
            return Err(std::io::Error::last_os_error());
        }
        Ok(f)
    }
}

fn reply(f: &mut std::fs::File, r: &Reply) {
    let mut s = serde_json::to_string(r).unwrap_or_default();
    s.push('\n');
    let _ = f.write_all(s.as_bytes());
}

fn fail(f: &mut std::fs::File, err: impl Into<String>) {
    reply(f, &Reply { ok: false, err: err.into(), api: String::new(), secret: String::new() });
}

/// Server outbounds come from the window, so they must not point the SYSTEM-run core at
/// local files (certificates, keys, logs): those fields are rejected outright.
fn safe_value(v: &Value) -> bool {
    match v {
        Value::Object(m) => m.iter().all(|(k, v)| {
            let k = k.to_ascii_lowercase();
            !(k.ends_with("_path") || k.ends_with("path_") || k.contains("file") || k == "log") && safe_value(v)
        }),
        Value::Array(a) => a.iter().all(safe_value),
        _ => true,
    }
}

fn validate(nodes: &[Node], run: &Run) -> Result<(), &'static str> {
    const TYPES: &[&str] = &[
        "vless", "vmess", "trojan", "shadowsocks", "hysteria2", "hysteria", "tuic", "socks", "http", "anytls",
    ];
    if run.mode != Some(Mode::Tun) {
        return Err("Служба запускает только режим TUN");
    }
    for n in nodes {
        let ok = match &n.ob {
            Outbound::SingBox(v) => v["type"].as_str().is_some_and(|t| TYPES.contains(&t)) && safe_value(v),
            Outbound::Xray(v) => safe_value(v),
        };
        if !ok {
            return Err("Служба отклонила сервер с недопустимыми параметрами");
        }
    }
    if run.net.apps.iter().any(|a| a.contains(['\\', '/'])) {
        return Err("Служба принимает только имена программ, без путей");
    }
    Ok(())
}

fn handle_client(f: &mut std::fs::File) -> std::io::Result<()> {
    let line = read_line(f, MAX_REQ)?;
    let req: Request = match serde_json::from_str(&line) {
        Ok(r) => r,
        Err(_) => {
            fail(f, "build"); // an older/newer window speaking another format
            return Ok(());
        }
    };
    if !req.update_from.is_empty() {
        self_update(f, &req.update_from, &req.update_sig);
        return Ok(());
    }
    if req.build != build_id() {
        fail(f, "build");
        return Ok(());
    }
    let Some(run) = req.run else {
        fail(f, "build");
        return Ok(());
    };
    if let Err(e) = validate(&req.nodes, &run) {
        fail(f, e);
        return Ok(());
    }
    let want = crate::wanted_rules_net(&run.net);
    engine::update_rules(&want);
    let t0 = Instant::now();
    let mut eng = match Engine::start(&req.nodes, run) {
        Ok(e) => {
            log!("tun started: {} servers in {} ms", req.nodes.len(), t0.elapsed().as_millis());
            e
        }
        Err(e) => {
            log!("tun start failed: {e}");
            fail(f, e);
            return Ok(());
        }
    };
    // The cores have read their configs; don't keep server credentials on disk.
    let dd = engine::data_dir();
    let _ = std::fs::remove_file(dd.join("sing-box-main.json"));
    let _ = std::fs::remove_file(dd.join("xray-main.json"));
    reply(f, &Reply { ok: true, err: String::new(), api: eng.api.base.clone(), secret: eng.api.secret.clone() });

    // Keep the cores while the window is connected; stop on "stop", disconnect or core death.
    use std::os::windows::io::AsRawHandle;
    loop {
        let mut avail = 0u32;
        let ok = unsafe {
            windows_sys::Win32::System::Pipes::PeekNamedPipe(
                f.as_raw_handle() as _,
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut avail,
                std::ptr::null_mut(),
            ) != 0
        };
        if !ok || avail > 0 || !eng.is_running() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    log!("tun stopped (core alive: {})", eng.is_running());
    drop(eng);
    let _ = f.write_all(b"\n"); // "stopped" for a window waiting in Remote::stop
    Ok(())
}

// ───────────────────────────── install (elevated) ─────────────────────────────

/// Same size and modification time → already there (`fs::copy` keeps the mtime).
fn unchanged(src: &std::path::Path, dst: &std::path::Path) -> bool {
    match (std::fs::metadata(src), std::fs::metadata(dst)) {
        (Ok(a), Ok(b)) => a.len() == b.len() && a.modified().ok() == b.modified().ok(),
        _ => false,
    }
}

/// Copy only what changed (re-writing an 80 MB core makes Defender rescan it), in parallel.
fn copy_dir(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    let mut jobs = vec![];
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let to = dst.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_dir(&e.path(), &to)?;
        } else if !unchanged(&e.path(), &to) {
            let from = e.path();
            jobs.push(std::thread::spawn(move || std::fs::copy(from, to).map(|_| ())));
        }
    }
    for j in jobs {
        j.join().map_err(|_| std::io::Error::other("copy panicked"))??;
    }
    Ok(())
}

/// Install-time log with step timings (no secrets) — `%TEMP%\pulse-install.log`.
struct Steps(Instant, String);

impl Steps {
    fn mark(&mut self, what: &str) {
        self.1 += &format!("{:>6} ms  {what}\n", self.0.elapsed().as_millis());
    }
}

impl Drop for Steps {
    fn drop(&mut self) {
        let _ = std::fs::write(std::env::temp_dir().join("pulse-install.log"), &self.1);
    }
}

fn stop_existing() {
    use windows_service::service::{ServiceAccess, ServiceState};
    use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
    let Ok(m) = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT) else { return };
    let Ok(s) = m.open_service(NAME, ServiceAccess::STOP | ServiceAccess::QUERY_STATUS) else { return };
    let _ = s.stop();
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(10) {
        match s.query_status() {
            Ok(st) if st.current_state != ServiceState::Stopped => std::thread::sleep(Duration::from_millis(50)),
            _ => break,
        }
    }
}

fn sc(args: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("sc.exe")
        .args(args)
        .creation_flags(0x0800_0000)
        .output()
        .is_ok_and(|o| o.status.success())
}

/// `pulse.exe --install-service` (elevated). Exit code: 0 ok, 2 copy, 3 register, 4 start.
pub fn do_install() -> i32 {
    use windows_service::service::*;
    use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};

    let mut st = Steps(Instant::now(), String::new());
    stop_existing();
    st.mark("old service stopped");
    let dir = install_dir();
    let exe = dir.join("pulse.exe");
    let src_dir = engine::exe_dir();
    if !same_dir(&src_dir, &dir) {
        // The old service process may need a moment to let go of its files.
        let t0 = Instant::now();
        let copied = loop {
            let r = std::fs::create_dir_all(&dir)
                .and_then(|_| {
                    let me = std::env::current_exe()?;
                    if unchanged(&me, &exe) { Ok(()) } else { std::fs::copy(me, &exe).map(|_| ()) }
                })
                .and_then(|_| copy_dir(&engine::core_dir(), &dir.join("core")));
            if r.is_ok() || t0.elapsed() > Duration::from_secs(10) {
                break r.is_ok();
            }
            std::thread::sleep(Duration::from_millis(300));
        };
        if !copied {
            return 2;
        }
    }
    st.mark("files copied");
    // Service data (rule sets, logs): SYSTEM and admins only. Seed it with the rule sets the
    // window already downloaded, so the first TUN start doesn't wait for the network.
    let data = dir.join("data");
    let _ = std::fs::create_dir_all(data.join("rules"));
    if let Ok(rd) = std::fs::read_dir(engine::rules_dir()) {
        for e in rd.flatten() {
            let to = data.join("rules").join(e.file_name());
            if e.path().extension().is_some_and(|x| x == "srs") && !unchanged(&e.path(), &to) {
                let _ = std::fs::copy(e.path(), to);
            }
        }
    }
    let acl = {
        let data = data.clone();
        std::thread::spawn(move || {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("icacls.exe")
                .arg(&data)
                .args(["/inheritance:r", "/grant:r", "*S-1-5-18:(OI)(CI)F", "*S-1-5-32-544:(OI)(CI)F"])
                .creation_flags(0x0800_0000)
                .output();
        })
    };

    let Ok(m) = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE)
    else {
        return 3;
    };
    let info = ServiceInfo {
        name: NAME.into(),
        display_name: DISPLAY.into(),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: exe.clone(),
        launch_arguments: vec!["--service".into()],
        dependencies: vec![],
        account_name: None,
        account_password: None,
    };
    let access = ServiceAccess::CHANGE_CONFIG | ServiceAccess::START | ServiceAccess::QUERY_STATUS;
    let svc = match m.open_service(NAME, access) {
        Ok(s) => s.change_config(&info).map(|_| s),
        Err(_) => m.create_service(&info, access),
    };
    let Ok(svc) = svc else { return 3 };
    st.mark("service registered");
    let _ = svc.set_description("Запускает туннель Pulse (TUN) без прав администратора у окна программы");
    // Interactive users may query/start/stop it (so the window can restart it); only admins
    // can change or delete it. Both `sc` calls run side by side.
    let sd = std::thread::spawn(|| {
        sc(&[
            "sdset",
            NAME,
            "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCLCSWRPWPLOCRRC;;;IU)(A;;CCLCSWLOCRRC;;;SU)",
        ])
    });
    let fa = std::thread::spawn(|| sc(&["failure", NAME, "reset=", "86400", "actions=", "restart/2000/restart/5000/restart/10000"]));
    let _ = (sd.join(), fa.join(), acl.join());
    st.mark("permissions set");
    let _ = svc.start::<&str>(&[]);
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(10) {
        if svc.query_status().is_ok_and(|s| s.current_state == ServiceState::Running) {
            st.mark("service running");
            return 0;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    st.mark("service did not start");
    4
}

/// `pulse.exe --uninstall-service` (elevated).
pub fn do_uninstall() -> i32 {
    use windows_service::service::ServiceAccess;
    use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
    stop_existing();
    if let Ok(m) = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT) {
        if let Ok(s) = m.open_service(NAME, ServiceAccess::DELETE) {
            let _ = s.delete();
        }
    }
    let dir = install_dir();
    if !same_dir(&engine::exe_dir(), &dir) {
        // The stopped process may hold its files a moment longer.
        let t0 = Instant::now();
        while std::fs::remove_dir_all(&dir).is_err() && dir.exists() && t0.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    0
}

fn same_dir(a: &std::path::Path, b: &std::path::Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

