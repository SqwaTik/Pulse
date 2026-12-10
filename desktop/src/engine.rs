//! Process management for sing-box (+ Xray for XHTTP nodes). Configs come from pulse-core.

use pulse_core::config::{self, tag, BuildOpts, NetOpts, Platform, AUTO_TAG, SELECT_TAG};
use pulse_core::{Node, Outbound};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Resolved connection mode.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Mode {
    Tun,
    Proxy,
}

const XRAY_BASE_PORT: u16 = 20800;

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn core_dir() -> PathBuf {
    exe_dir().join("core")
}

pub fn data_dir() -> PathBuf {
    if crate::service::in_service() {
        // The service keeps its files next to itself in Program Files (admins only).
        let d = exe_dir().join("data");
        let _ = std::fs::create_dir_all(&d);
        return d;
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(exe_dir);
    let d = base.join("Pulse");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn needs_xray(nodes: &[Node]) -> bool {
    nodes.iter().any(|n| matches!(n.ob, Outbound::Xray(_)))
}

/// What to run: `mode == None` is a headless instance used only for latency tests.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Run {
    pub mode: Option<Mode>,
    pub selected: usize,
    pub auto: bool,
    pub bypass_lan: bool,
    /// Node indices, fastest known first (urltest order hint).
    pub prefer: Vec<usize>,
    pub port: u16,
    pub net: NetOpts,
}

/// Running cores. Dropping it kills the processes.
pub struct Engine {
    children: Vec<Child>,
    pub api: Api,
    pub mode: Option<Mode>,
    #[cfg(windows)]
    job: isize,
    /// Set when the cores run inside the Pulse service; closing it stops them.
    remote: Option<crate::service::Remote>,
}

#[derive(Clone)]
pub struct Api {
    pub base: String,
    pub secret: String,
}

impl Api {
    fn req(&self, method: &str, path: &str) -> ureq::Request {
        ureq::request(method, &format!("{}{}", self.base, path))
            .set("Authorization", &format!("Bearer {}", self.secret))
            .timeout(Duration::from_secs(12))
    }

    pub fn alive(&self) -> bool {
        self.req("GET", "/version")
            .timeout(Duration::from_millis(400))
            .call()
            .is_ok()
    }

    /// `None` → automatic (urltest group).
    pub fn select(&self, idx: Option<usize>) -> Result<(), String> {
        let name = idx.map(tag).unwrap_or_else(|| AUTO_TAG.to_string());
        self.req("PUT", &format!("/proxies/{SELECT_TAG}"))
            .send_json(json!({ "name": name }))
            .map_err(|e| e.to_string())?;
        let _ = self.req("DELETE", "/connections").call();
        Ok(())
    }

    /// Node index currently chosen by the auto group.
    pub fn auto_now(&self) -> Option<usize> {
        let v: Value = self.req("GET", &format!("/proxies/{AUTO_TAG}")).call().ok()?.into_json().ok()?;
        v["now"].as_str()?.strip_prefix('n')?.parse().ok()
    }

    /// Real latency through the proxy (ms), None on failure.
    pub fn delay(&self, idx: usize, timeout_ms: u32) -> Option<u32> {
        let r = self
            .req(
                "GET",
                &format!(
                    "/proxies/{}/delay?timeout={timeout_ms}&url=https%3A%2F%2Fwww.gstatic.com%2Fgenerate_204",
                    tag(idx)
                ),
            )
            .timeout(Duration::from_millis(timeout_ms as u64 + 1500))
            .call()
            .ok()?;
        let v: Value = r.into_json().ok()?;
        v["delay"].as_u64().map(|d| d as u32).filter(|d| *d > 0)
    }

    /// Streams traffic counters into the atomics until `stop` is set.
    pub fn traffic(&self, up: Arc<AtomicU64>, down: Arc<AtomicU64>, stop: Arc<AtomicBool>) {
        let api = self.clone();
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let Ok(r) = api.req("GET", "/traffic").timeout(Duration::from_secs(3600)).call() else {
                    std::thread::sleep(Duration::from_millis(500));
                    continue;
                };
                for line in BufReader::new(r.into_reader()).lines() {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    let Ok(line) = line else { break };
                    if let Ok(v) = serde_json::from_str::<Value>(&line) {
                        up.store(v["up"].as_u64().unwrap_or(0), Ordering::Relaxed);
                        down.store(v["down"].as_u64().unwrap_or(0), Ordering::Relaxed);
                    }
                }
            }
        });
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .unwrap_or(9090)
}

fn random_secret() -> String {
    use sha2::{Digest, Sha256};
    let seed = format!("{:?}{}", Instant::now(), std::process::id());
    let h = Sha256::digest(seed.as_bytes());
    h.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

fn spawn(exe: &PathBuf, args: &[&str], log: &PathBuf, low_priority: bool) -> Result<Child, String> {
    let logf = std::fs::File::create(log).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .current_dir(core_dir())
        .stdin(Stdio::null())
        .stdout(logf.try_clone().map_err(|e| e.to_string())?)
        .stderr(logf);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW; the latency-test core also runs BELOW_NORMAL so it never
        // competes with the UI or the real tunnel.
        cmd.creation_flags(0x0800_0000 | if low_priority { 0x4000 } else { 0 });
    }
    cmd.spawn()
        .map_err(|e| format!("не удалось запустить {}: {e}", exe.display()))
}

fn log_tail(p: &PathBuf) -> String {
    let s = std::fs::read_to_string(p).unwrap_or_default();
    let lines: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(3)..].join("\n")
}

impl Engine {
    /// The core runs inside the Pulse service.
    pub fn is_remote(&self) -> bool {
        self.remote.is_some()
    }

    /// `mode == None` → headless instance used only for latency tests.
    pub fn start(nodes: &[Node], run: Run) -> Result<Engine, String> {
        let mode = run.mode;
        let r = Self::start_inner(nodes, run);
        if r.is_err() {
            // Nothing is running: give the rivals back and drop configs with server credentials.
            if mode == Some(Mode::Tun) {
                rivals::resume();
            }
            let suffix = if mode.is_some() { "main" } else { "test" };
            let dd = data_dir();
            let _ = std::fs::remove_file(dd.join(format!("sing-box-{suffix}.json")));
            let _ = std::fs::remove_file(dd.join(format!("xray-{suffix}.json")));
        }
        r
    }

    fn start_inner(nodes: &[Node], run: Run) -> Result<Engine, String> {
        let mode = run.mode;
        if nodes.is_empty() {
            return Err("Нет серверов — обновите подписку".into());
        }
        let sb = core_dir().join("sing-box.exe");
        if !sb.exists() {
            return Err(format!("Не найдено ядро: {}", sb.display()));
        }
        if let Some(m) = mode {
            preflight(m, run.port)?;
        }
        let dd = data_dir();
        let low = mode.is_none();
        let mut net = run.net;
        net.rules_dir = Some(rules_dir().to_string_lossy().into_owned());
        let suffix = if mode.is_some() { "main" } else { "test" };
        let xray_base = if mode.is_some() { XRAY_BASE_PORT } else { XRAY_BASE_PORT + 1000 };
        let opts = BuildOpts {
            platform: Platform::Desktop,
            tun: mode == Some(Mode::Tun),
            mixed_port: mode.map(|_| run.port),
            system_proxy: mode == Some(Mode::Proxy),
            selected: run.selected,
            auto: run.auto,
            bypass_lan: run.bypass_lan,
            api_port: free_port(),
            api_secret: random_secret(),
            xray_base_port: xray_base,
            direct_processes: vec!["xray.exe".into(), "sing-box.exe".into()],
            prefer: run.prefer,
            net,
        };

        let mut eng = Engine {
            children: vec![],
            api: Api { base: format!("http://127.0.0.1:{}", opts.api_port), secret: opts.api_secret.clone() },
            mode,
            #[cfg(windows)]
            job: win::kill_on_close_job(),
            remote: None,
        };

        if needs_xray(nodes) {
            let xr = core_dir().join("xray.exe");
            if xr.exists() {
                let cfg = dd.join(format!("xray-{suffix}.json"));
                std::fs::write(&cfg, serde_json::to_vec_pretty(&config::xray_config(nodes, xray_base)).unwrap())
                    .map_err(|e| e.to_string())?;
                let c = spawn(&xr, &["run", "-c", cfg.to_str().unwrap()], &dd.join(format!("xray-{suffix}.log")), low)?;
                eng.adopt(c);
            }
        }

        let cfg = dd.join(format!("sing-box-{suffix}.json"));
        std::fs::write(&cfg, serde_json::to_vec_pretty(&config::singbox_config(nodes, &opts)).unwrap())
            .map_err(|e| e.to_string())?;
        let log = dd.join(format!("sing-box-{suffix}.log"));
        let c = spawn(
            &sb,
            &["run", "-c", cfg.to_str().unwrap(), "-D", dd.to_str().unwrap(), "--disable-color"],
            &log,
            low,
        )?;
        eng.adopt(c);

        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(15) {
            if let Some(Ok(Some(_))) = eng.children.last_mut().map(|c| c.try_wait()) {
                let full = std::fs::read_to_string(&log).unwrap_or_default();
                return Err(diagnose(&full, run.port).unwrap_or_else(|| {
                    let tail = log_tail(&log);
                    if tail.is_empty() { "Ядро sing-box завершилось без ошибки в логе".into() } else { tail }
                }));
            }
            if eng.api.alive() {
                // The cores have read their configs: don't leave server credentials on disk.
                let _ = std::fs::remove_file(&cfg);
                let _ = std::fs::remove_file(dd.join(format!("xray-{suffix}.json")));
                return Ok(eng);
            }
            std::thread::sleep(Duration::from_millis(80));
        }
        let full = std::fs::read_to_string(&log).unwrap_or_default();
        Err(diagnose(&full, run.port).unwrap_or_else(|| format!("Ядро не ответило за 15 с.\n{}", log_tail(&log))))
    }

    fn adopt(&mut self, c: Child) {
        #[cfg(windows)]
        win::assign(self.job, &c);
        self.children.push(c);
    }

    /// Cores started by the Pulse service; `remote` keeps them alive.
    pub fn from_service(api: Api, remote: crate::service::Remote) -> Engine {
        Engine {
            children: vec![],
            api,
            mode: Some(Mode::Tun),
            #[cfg(windows)]
            job: 0,
            remote: Some(remote),
        }
    }

    pub fn is_running(&mut self) -> bool {
        if let Some(r) = &self.remote {
            return r.alive();
        }
        self.children
            .iter_mut()
            .all(|c| matches!(c.try_wait(), Ok(None)))
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let Some(r) = self.remote.take() {
            r.stop();
        }
        for c in self.children.iter_mut().rev() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if self.mode == Some(Mode::Proxy) {
            reset_system_proxy();
        }
        #[cfg(windows)]
        win::close(self.job);
        if self.mode == Some(Mode::Tun) {
            rivals::resume(); // only does something where the cores ran (service / admin window)
        }
    }
}

pub fn rules_dir() -> PathBuf {
    let d = data_dir().join("rules");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Download missing or week-old rule sets. Returns true when something new arrived.
/// Runs in the background; a failed download just leaves the old file (or none) in place.
pub fn update_rules(want: &[&str]) -> bool {
    let dir = rules_dir();
    let mut changed = false;
    for (name, url) in config::RULE_SETS {
        if !want.contains(name) {
            continue;
        }
        let path = dir.join(format!("{name}.srs"));
        let fresh = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < Duration::from_secs(7 * 24 * 3600));
        if fresh {
            continue;
        }
        let Ok(r) = ureq::get(url).timeout(Duration::from_secs(30)).call() else { continue };
        let mut buf = vec![];
        if std::io::Read::read_to_end(&mut std::io::Read::take(r.into_reader(), 32 << 20), &mut buf).is_err() || buf.len() < 16 {
            continue;
        }
        // Write-then-rename so a running core never sees a half-written file.
        let tmp = dir.join(format!("{name}.tmp"));
        if std::fs::write(&tmp, &buf).is_ok() && std::fs::rename(&tmp, &path).is_ok() {
            changed = true;
        }
    }
    changed
}

/// VPN / proxy clients that grab the TUN, routes or our port and break each other.
const CONFLICTS: &[(&str, &str)] = &[
    ("v2rayn.exe", "v2rayN"),
    ("hiddify.exe", "Hiddify"),
    ("hiddifycli.exe", "Hiddify"),
    ("clash-verge.exe", "Clash Verge"),
    ("verge-mihomo.exe", "Clash Verge"),
    ("mihomo.exe", "Mihomo/Clash"),
    ("clash.exe", "Clash"),
    ("clash-meta.exe", "Clash Meta"),
    ("nekoray.exe", "NekoRay"),
    ("nekobox.exe", "NekoBox"),
    // Happ's window alone is harmless; its tunnel lives in happd (paused by `rivals`).
    ("happd.exe", "Happ (служба)"),
    ("openvpn.exe", "OpenVPN"),
    ("openvpn-gui.exe", "OpenVPN"),
    ("wireguard.exe", "WireGuard"),
    ("amneziavpn.exe", "AmneziaVPN"),
    ("amneziawg.exe", "AmneziaWG"),
    ("outline.exe", "Outline"),
    ("protonvpn.exe", "Proton VPN"),
    ("nordvpn.exe", "NordVPN"),
    ("windscribe.exe", "Windscribe"),
    ("expressvpn.exe", "ExpressVPN"),
    ("karing.exe", "Karing"),
    ("invisible man xray.exe", "Invisible Man"),
];

/// Image name → PID for every running process (Windows `tasklist`).
pub(crate) fn processes() -> Vec<(String, u32)> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let Ok(o) = Command::new("tasklist").args(["/fo", "csv", "/nh"]).creation_flags(0x0800_0000).output() else {
            return vec![];
        };
        String::from_utf8_lossy(&o.stdout)
            .lines()
            .filter_map(|l| {
                let mut f = l.split("\",\"");
                let name = f.next()?.trim_start_matches('"').to_string();
                let pid = f.next()?.parse().ok()?;
                Some((name, pid))
            })
            .collect()
    }
    #[cfg(not(windows))]
    vec![]
}

/// User programs for the per-app picker: unique, sorted, without Windows services.
pub fn running_apps() -> Vec<String> {
    const SKIP: &[&str] = &[
        "system idle process", "system", "registry", "smss.exe", "csrss.exe", "wininit.exe", "services.exe",
        "lsass.exe", "svchost.exe", "fontdrvhost.exe", "winlogon.exe", "dwm.exe", "memory compression",
        "conhost.exe", "sihost.exe", "taskhostw.exe", "ctfmon.exe", "runtimebroker.exe", "dllhost.exe",
        "searchindexer.exe", "searchhost.exe", "startmenuexperiencehost.exe", "shellexperiencehost.exe",
        "textinputhost.exe", "wmiprvse.exe", "spoolsv.exe", "audiodg.exe", "smartscreen.exe", "lsaiso.exe",
        "securityhealthservice.exe", "securityhealthsystray.exe", "msmpeng.exe", "nissrv.exe", "tasklist.exe",
        "applicationframehost.exe", "systemsettings.exe", "useroobebroker.exe", "wudfhost.exe", "dashost.exe",
        "secure system", "vmmem", "vmmemws", "pulse.exe", "sing-box.exe", "xray.exe", "cmd.exe", "powershell.exe",
    ];
    let mut v: Vec<String> = processes()
        .into_iter()
        .map(|(n, _)| n)
        .filter(|n| n.to_lowercase().ends_with(".exe") && !SKIP.contains(&n.to_lowercase().as_str()))
        .collect();
    v.sort_by_key(|n| n.to_lowercase());
    v.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    v
}

/// Names of other running VPN clients (deduplicated).
pub fn other_vpns() -> Vec<&'static str> {
    let procs = processes();
    let mut out: Vec<&str> = vec![];
    for (exe, label) in CONFLICTS {
        if procs.iter().any(|(n, _)| n.eq_ignore_ascii_case(exe)) && !out.contains(label) {
            out.push(label);
        }
    }
    out
}

/// Which program listens on 127.0.0.1:`port` (best effort).
fn port_owner(port: u16) -> Option<String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let o = Command::new("netstat").args(["-ano", "-p", "TCP"]).creation_flags(0x0800_0000).output().ok()?;
        let txt = String::from_utf8_lossy(&o.stdout);
        let pid: u32 = txt.lines().find_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() >= 5 && f[1].ends_with(&format!(":{port}")) && f[3].eq_ignore_ascii_case("LISTENING"))
                .then(|| f[4].parse().ok())
                .flatten()
        })?;
        processes().into_iter().find(|(_, p)| *p == pid).map(|(n, _)| n)
    }
    #[cfg(not(windows))]
    {
        let _ = port;
        None
    }
}

/// Checks before starting the real core, so the user gets a reason instead of a log line.
fn preflight(mode: Mode, port: u16) -> Result<(), String> {
    if std::net::TcpListener::bind(("127.0.0.1", port)).is_err() {
        return Err(match port_owner(port) {
            Some(p) => format!("Порт {port} занят программой {p}. Закройте её или смените порт в настройках."),
            None => format!("Порт {port} занят другой программой. Смените порт в настройках."),
        });
    }
    if mode == Mode::Tun {
        rivals::pause();
        let others = other_vpns();
        if !others.is_empty() {
            return Err(format!(
                "Мешает другой VPN: {}. Выключите его — два TUN-режима одновременно не работают.",
                others.join(", ")
            ));
        }
    }
    Ok(())
}

/// Turns a sing-box log into a clear reason, when it is a known failure.
pub fn diagnose(log: &str, port: u16) -> Option<String> {
    let l = log.to_lowercase();
    let has = |s: &str| l.contains(s);
    if has("access is denied") || has("access denied") || has("отказано в доступе") || has("requires elevation") {
        return Some("Нет прав администратора. Перезапустите Pulse от имени администратора или выберите режим «Прокси».".into());
    }
    if has("address already in use") || has("only one usage of each socket address") || has("bind:") {
        return Some(format!("Порт {port} занят другой программой. Смените порт в настройках."));
    }
    if has("wintun") || (has("tun") && (has("already exists") || has("in use") || has("create adapter"))) {
        let others = other_vpns();
        return Some(if others.is_empty() {
            "Не удалось создать TUN-адаптер: он занят другим VPN. Выключите другие VPN или перезагрузите ПК.".into()
        } else {
            format!("TUN-адаптер занят: {}. Выключите его и подключитесь снова.", others.join(", "))
        });
    }
    if has("rule-set") || has("rule_set") || has(".srs") {
        return Some("Файл правил маршрутизации повреждён. Он скачается заново при следующем запуске.".into());
    }
    if has("decode config") || has("unknown field") || has("json:") {
        return Some("Ядро не приняло конфиг. Проверьте DNS и параметры в настройках.".into());
    }
    None
}

/// sing-box can't restore the system proxy when it is killed, so we do it ourselves.
pub fn reset_system_proxy() {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("reg")
            .args([
                "add",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings",
                "/v", "ProxyEnable", "/t", "REG_DWORD", "/d", "0", "/f",
            ])
            .creation_flags(0x0800_0000)
            .output();
        win::refresh_inet();
    }
}

/// Reset the system proxy if a previous (crashed) run left it pointing at us.
pub fn reset_stale_proxy(port: u16) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let out = Command::new("reg")
            .args(["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings", "/v", "ProxyServer"])
            .creation_flags(0x0800_0000)
            .output();
        if let Ok(o) = out {
            if String::from_utf8_lossy(&o.stdout).contains(&format!("127.0.0.1:{port}")) {
                reset_system_proxy();
            }
        }
    }
}

pub fn hwid() -> String {
    use sha2::{Digest, Sha256};
    let mut src = String::new();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if let Ok(o) = Command::new("reg")
            .args(["query", r"HKLM\SOFTWARE\Microsoft\Cryptography", "/v", "MachineGuid"])
            .creation_flags(0x0800_0000)
            .output()
        {
            src = String::from_utf8_lossy(&o.stdout).to_string();
        }
    }
    if src.is_empty() {
        src = std::env::var("COMPUTERNAME").unwrap_or_default();
    }
    let h = Sha256::digest(format!("pulse:{src}").as_bytes());
    h.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

pub fn is_admin() -> bool {
    #[cfg(windows)]
    {
        unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
    }
    #[cfg(not(windows))]
    {
        true
    }
}

#[cfg(windows)]
mod win {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::*;

    /// Job object that kills all assigned processes when the app exits (even on crash).
    pub fn kill_on_close_job() -> isize {
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return 0;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            job as isize
        }
    }

    pub fn assign(job: isize, c: &std::process::Child) {
        if job != 0 {
            unsafe {
                AssignProcessToJobObject(job as _, c.as_raw_handle() as _);
            }
        }
    }

    pub fn close(job: isize) {
        if job != 0 {
            unsafe {
                CloseHandle(job as _);
            }
        }
    }

    pub fn refresh_inet() {
        use windows_sys::Win32::Networking::WinInet::*;
        unsafe {
            InternetSetOptionW(std::ptr::null(), INTERNET_OPTION_SETTINGS_CHANGED, std::ptr::null(), 0);
            InternetSetOptionW(std::ptr::null(), INTERNET_OPTION_REFRESH, std::ptr::null(), 0);
        }
    }
}

/// Other VPN clients whose always-on services hold their own TUN adapter. While Pulse runs TUN
/// they are stopped, and started again when Pulse disconnects. Needs SYSTEM/admin rights, so it
/// works from the Pulse service or an elevated window; elsewhere it's a no-op.
pub mod rivals {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    const SERVICES: &[&str] = &["HappService"];
    static PAUSED: Mutex<Vec<String>> = Mutex::new(Vec::new());
    /// Bumped by every `pause`: a delayed `resume` from the previous session sees it and backs off,
    /// so a reconnect never races a rival that is just starting up again.
    static GEN: AtomicU64 = AtomicU64::new(0);
    const RESUME_DELAY: Duration = Duration::from_secs(10);

    #[cfg(windows)]
    pub fn pause() {
        use windows_service::service::{ServiceAccess, ServiceState};
        use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
        GEN.fetch_add(1, Ordering::SeqCst);
        let Ok(m) = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT) else { return };
        for &name in SERVICES {
            let Ok(s) = m.open_service(name, ServiceAccess::STOP | ServiceAccess::QUERY_STATUS) else { continue };
            let state = || s.query_status().map(|st| st.current_state).unwrap_or(ServiceState::Stopped);
            let t0 = Instant::now();
            // A service that is starting can't take "stop" yet: wait for it to settle.
            while matches!(state(), ServiceState::StartPending | ServiceState::ContinuePending)
                && t0.elapsed() < Duration::from_secs(8)
            {
                std::thread::sleep(Duration::from_millis(100));
            }
            if state() == ServiceState::Stopped {
                continue;
            }
            if state() != ServiceState::StopPending {
                if let Err(e) = s.stop() {
                    crate::log!("rivals: can't stop {name}: {e}");
                    continue;
                }
            }
            while state() != ServiceState::Stopped && t0.elapsed() < Duration::from_secs(15) {
                std::thread::sleep(Duration::from_millis(100));
            }
            crate::log!("rivals: stopped {name} in {} ms", t0.elapsed().as_millis());
            let mut p = PAUSED.lock().unwrap_or_else(|e| e.into_inner());
            if !p.iter().any(|n| n == name) {
                p.push(name.to_string());
            }
        }
        // happd's own processes need a moment to go away after the service reports Stopped.
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(5) && super::other_vpns().contains(&"Happ (служба)") {
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    /// Give the rivals back a few seconds later, unless a new TUN session took over meanwhile.
    #[cfg(windows)]
    pub fn resume() {
        if PAUSED.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            return;
        }
        let gen = GEN.load(Ordering::SeqCst);
        std::thread::spawn(move || {
            std::thread::sleep(RESUME_DELAY);
            if GEN.load(Ordering::SeqCst) == gen {
                resume_now();
            }
        });
    }

    #[cfg(windows)]
    pub fn resume_now() {
        use windows_service::service::ServiceAccess;
        use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
        let names = std::mem::take(&mut *PAUSED.lock().unwrap_or_else(|e| e.into_inner()));
        if names.is_empty() {
            return;
        }
        let Ok(m) = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT) else { return };
        for name in names {
            match m.open_service(&name, ServiceAccess::START).and_then(|s| s.start::<&str>(&[])) {
                Ok(()) => crate::log!("rivals: started {name} again"),
                Err(e) => crate::log!("rivals: can't start {name}: {e}"),
            }
        }
    }

    #[cfg(not(windows))]
    pub fn pause() {}
    #[cfg(not(windows))]
    pub fn resume() {}
    #[cfg(not(windows))]
    pub fn resume_now() {}
}
