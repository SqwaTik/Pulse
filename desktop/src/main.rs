#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[macro_use]
mod log;
mod engine;
mod service;
mod ui;
mod update;
mod mcp;
mod zapret;
mod uninstall;
mod appicons;

use engine::{Engine, Mode, Run};
use pulse_core::{ModePref, NetOpts, Node, Settings, SubInfo, Subscription};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

include!(concat!(env!("OUT_DIR"), "/flags.rs"));

/// Subscription is refreshed silently this often (and on every start).
const REFRESH_EVERY: Duration = Duration::from_secs(60);

pub enum Msg {
    /// All subscriptions fetched, in settings order (`sub_url` first).
    Subs(Vec<Result<Subscription, String>>),
    Connected(Result<Engine, String>, Mode),
    Ping(u64, usize, String, Option<u32>),
    PingDone(u64),
    AutoNow(Option<usize>),
    /// The manually chosen server (by key) failed two checks in a row through the running core.
    Dead(String),
    HealthOk,
    /// Auto mode: the server the core is using stopped answering (network dropped / changed).
    Lost,
    /// Service install/remove finished.
    Service(Result<(), String>),
    /// Background update check finished.
    Update(Result<Option<update::Latest>, String>),
    /// The update the user asked for finished downloading (or failed).
    UpdateDownloaded(Result<update::Ready, String>),
}

/// Full latency check of all servers: at start and then this often (it's hundreds of probes).
const PING_EVERY: Duration = Duration::from_secs(60 * 60);

/// How often GitHub is asked for a new release.
const UPDATE_EVERY: Duration = Duration::from_secs(30 * 60);

/// How often the manually chosen server is re-checked while connected.
const HEALTH_EVERY: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Main,
    Settings,
}

#[derive(Clone, PartialEq)]
pub enum Status {
    Off,
    Connecting,
    On { since: Instant, mode: Mode },
    Error(String),
}

/// Where the self-update is. Nothing downloads until the user asks for it.
pub enum Upd {
    None,
    Available(update::Latest),
    Downloading(update::Latest, Arc<std::sync::atomic::AtomicU32>),
    Ready(update::Latest, update::Ready),
    Failed(update::Latest, String),
}

impl Upd {
    pub fn latest(&self) -> Option<&update::Latest> {
        match self {
            Upd::None => None,
            Upd::Available(l) | Upd::Downloading(l, _) | Upd::Ready(l, _) | Upd::Failed(l, _) => Some(l),
        }
    }
}

pub struct App {
    pub frames: log::Frames,
    pub connect_started: Option<Instant>,
    /// When the last full ping run finished.
    pub pinged_at: Option<Instant>,
    pub settings: Settings,
    pub screen: Screen,
    pub info: Option<SubInfo>,
    pub nodes: Vec<Node>,
    /// Subscription index (0 = `sub_url`, k = `extra_subs[k-1]`) of every node.
    pub src: Vec<usize>,
    /// Header info and last error of every subscription.
    pub sub_infos: Vec<Option<SubInfo>>,
    pub sub_errors: Vec<Option<String>>,
    /// Last settings save made from the settings screen ("Изменения применены").
    pub saved_at: std::cell::Cell<Option<Instant>>,
    /// mtime of settings.json as we last wrote/read it; a different one = edited outside (AI/CLI).
    settings_mtime: std::cell::Cell<Option<std::time::SystemTime>>,
    last_settings_check: Instant,
    /// Text field for adding one more subscription.
    pub add_sub_input: String,
    pub sub_error: Option<String>,
    pub fetching: bool,
    pub last_fetch: Option<Instant>,
    pub pings: HashMap<String, Option<u32>>,
    /// `pings` indexed by node position (no string formatting per frame).
    pub ping_idx: Vec<Option<Option<u32>>>,
    /// Bumped whenever nodes or pings change; the UI caches derived lists on it.
    pub rev: u64,
    /// Serialises core shutdown (in the background) with the next start.
    core_lock: Arc<std::sync::Mutex<()>>,
    pub pinging: bool,
    /// Bumped on every ping run; stale results from a cancelled run are ignored.
    ping_gen: u64,
    ping_cancel: Arc<AtomicBool>,
    pub ping_progress: (usize, usize),
    /// Expanded country groups in the server list.
    pub expanded: HashSet<String>,
    pub focus_search: bool,
    /// Display order of node indices (sorted by ping once a ping run finishes).
    pub order: Vec<usize>,
    pub engine: Option<Engine>,
    pub status: Status,
    pub auto_now: Option<usize>,
    pub last_auto_poll: Instant,
    pub search: String,
    pub url_input: String,
    pub up: Arc<AtomicU64>,
    pub down: Arc<AtomicU64>,
    traffic_stop: Arc<AtomicBool>,
    pub hwid: String,
    pub is_admin: bool,
    /// Pulse service (runs TUN for us without admin rights).
    pub service: service::State,
    /// Install/remove of the service in progress.
    pub service_busy: bool,
    /// Connect as soon as the subscription is loaded.
    connect_after_load: bool,
    /// `net_key` of the settings the running core was started with.
    pub applied_net: String,
    /// Running programs for the per-app picker (filled in the background).
    pub processes: Arc<std::sync::Mutex<Vec<appicons::ProcInfo>>>,
    /// Exe icons as RGBA by lower-case name; `None` = the exe has none.
    pub icon_px: Arc<std::sync::Mutex<HashMap<String, Option<Vec<u8>>>>>,
    pub icon_tex: HashMap<String, Option<egui::TextureHandle>>,
    icon_wait: HashSet<String>,
    /// The picker has loaded the process list once this visit.
    pub app_input: String,
    pub dns_input: String,
    pub dns_custom: bool,
    pub port_input: String,
    /// Short message shown under the connect button (e.g. "server died, switched").
    pub notice: Option<(String, Instant)>,
    pub last_update_check: Option<Instant>,
    pub update_busy: bool,
    /// Downloaded and verified; installed when the user clicks "Обновить".
    pub upd: Upd,
    /// The update popup (changelog / progress / error) is open.
    pub upd_open: bool,
    /// Result of the last update check, shown in settings ("актуальная версия", error…).
    pub upd_msg: Option<String>,
    /// "+ Добавить подписку" field in the server list.
    pub add_open: bool,
    pub add_buf: String,
    /// Trash clicked once on subscription k; a second click within a few seconds deletes it.
    pub del_confirm: Option<(usize, Instant)>,
    last_health: Instant,
    /// Recent automatic reconnects (to give up after a few instead of looping).
    reconnects: Vec<Instant>,
    checking: bool,
    /// Changed network settings waiting to be applied (key, when they last changed).
    pending_net: Option<(String, Instant)>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    pub ctx: egui::Context,
}

fn settings_path() -> std::path::PathBuf {
    engine::data_dir().join("settings.json")
}

fn settings_mtime() -> Option<std::time::SystemTime> {
    std::fs::metadata(settings_path()).and_then(|m| m.modified()).ok()
}

/// Rule sets the current settings need.
pub fn wanted_rules(s: &Settings) -> Vec<&'static str> {
    wanted_rules_net(&NetOpts::from(s))
}

pub fn wanted_rules_net(s: &NetOpts) -> Vec<&'static str> {
    let mut v = vec![];
    if s.ru_direct {
        v.extend(["geosite-ru", "geoip-ru"]);
    }
    if s.block_ads {
        v.push("geosite-ads");
    }
    v
}

/// Fingerprint of everything that needs a core restart to take effect.
pub fn net_key(s: &Settings) -> String {
    format!("{:?}|{}", NetOpts::from(s), s.proxy_port)
}

/// Accepts `https://host/path`, `tls://host[:port]`, `quic://…`, `h3://…`, `tcp://…`, `udp://…` or a bare IP.
pub fn valid_dns(s: &str) -> bool {
    let s = s.trim();
    if s.is_empty() || s.contains(char::is_whitespace) {
        return false;
    }
    match s.split_once("://") {
        Some((scheme, rest)) => {
            matches!(scheme, "https" | "tls" | "quic" | "h3" | "tcp" | "udp")
                && !rest.is_empty()
                && !rest.starts_with('/')
        }
        None => s.parse::<std::net::IpAddr>().is_ok(),
    }
}

fn load_settings() -> Settings {
    std::fs::read(settings_path())
        .ok()
        .and_then(|b| serde_json::from_slice::<Settings>(&b).ok())
        .map(|mut s| {
            // Older versions saved the default of 8 even if the user never changed it.
            if s.ping_threads == 8 && !s.ping_configured {
                s.ping_threads = Settings::default().ping_threads;
            }
            s.sanitize();
            s
        })
        .unwrap_or_default()
}

pub fn clipboard_text() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

pub fn looks_like_sub(s: &str) -> bool {
    let s = s.trim();
    (s.starts_with("https://") || s.starts_with("http://")) && !s.contains(char::is_whitespace)
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, autoconnect: bool, updated: Option<String>) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        if let Some(gl) = cc.gl.as_ref() {
            use eframe::glow::HasContext;
            let (v, r, ver) = unsafe {
                (gl.get_parameter_string(eframe::glow::VENDOR), gl.get_parameter_string(eframe::glow::RENDERER), gl.get_parameter_string(eframe::glow::VERSION))
            };
            log!("gpu: {v} | {r} | {ver}");
        }
        log!("scale {:.2}", cc.egui_ctx.pixels_per_point());
        // Diagnostics: PULSE_SCREEN=settings:<tab> opens that settings tab right away.
        let open_tab = std::env::var("PULSE_SCREEN").ok().and_then(|v| v.strip_prefix("settings:").and_then(|t| t.parse::<usize>().ok()));
        ui::setup_style(&cc.egui_ctx);
        let settings = load_settings();
        let (tx, rx) = channel();
        let mut url_input = settings.sub_url.clone();
        if url_input.is_empty() {
            if let Some(c) = clipboard_text().filter(|c| looks_like_sub(c)) {
                url_input = c.trim().to_string();
            }
        }
        // A crash could have left the system proxy pointing at us.
        engine::reset_stale_proxy(settings.proxy_port);
        let mut app = App {
            frames: log::Frames::default(),
            connect_started: None,
            pinged_at: None,
            connect_after_load: autoconnect || settings.connect_on_start,
            settings,
            screen: Screen::Main,
            info: None,
            nodes: vec![],
            src: vec![],
            sub_infos: vec![],
            sub_errors: vec![],
            saved_at: std::cell::Cell::new(None),
            settings_mtime: std::cell::Cell::new(settings_mtime()),
            last_settings_check: Instant::now(),
            add_sub_input: String::new(),
            sub_error: None,
            fetching: false,
            last_fetch: None,
            pings: HashMap::new(),
            ping_idx: vec![],
            rev: 0,
            core_lock: Arc::new(std::sync::Mutex::new(())),
            pinging: false,
            ping_gen: 0,
            ping_cancel: Arc::new(AtomicBool::new(false)),
            ping_progress: (0, 0),
            expanded: HashSet::new(),
            focus_search: false,
            order: vec![],
            engine: None,
            status: Status::Off,
            auto_now: None,
            last_auto_poll: Instant::now(),
            search: String::new(),
            url_input,
            up: Arc::new(AtomicU64::new(0)),
            down: Arc::new(AtomicU64::new(0)),
            traffic_stop: Arc::new(AtomicBool::new(false)),
            applied_net: String::new(),
            processes: Arc::new(std::sync::Mutex::new(vec![])),
            icon_px: Arc::new(std::sync::Mutex::new(HashMap::new())),
            icon_tex: HashMap::new(),
            icon_wait: HashSet::new(),
            app_input: String::new(),
            dns_input: String::new(),
            dns_custom: false,
            port_input: String::new(),
            notice: updated.map(|v| (format!("Pulse обновлён до v{v}"), Instant::now())),
            last_update_check: None,
            update_busy: false,
            upd: Upd::None,
            upd_open: false,
            upd_msg: None,
            add_open: false,
            add_buf: String::new(),
            del_confirm: None,
            last_health: Instant::now(),
            reconnects: Vec::new(),
            checking: false,
            pending_net: None,
            hwid: engine::hwid(),
            is_admin: engine::is_admin(),
            service: service::state(),
            service_busy: false,
            tx,
            rx,
            ctx: cc.egui_ctx.clone(),
        };
        if !app.settings.sub_url.is_empty() {
            app.refresh();
        }
        if let Some(t) = open_tab {
            app.screen = Screen::Settings;
            ui::set_settings_tab(&cc.egui_ctx, t);
        }
        // Diagnostics: PULSE_SCREEN=list shows the list controls (folded, add field, delete prompt).
        if std::env::var("PULSE_SCREEN").is_ok_and(|v| v == "list") {
            app.add_open = true;
            app.settings.folded_subs = vec![0];
            app.del_confirm = Some((0, Instant::now() + Duration::from_secs(600)));
        }
        app.prefetch_rules();
        app
    }

    pub fn save(&self) {
        if let Ok(b) = serde_json::to_vec_pretty(&self.settings) {
            let _ = std::fs::write(settings_path(), b);
        }
        self.settings_mtime.set(settings_mtime());
        if self.screen == Screen::Settings {
            self.saved_at.set(Some(Instant::now()));
            self.ctx.request_repaint_after(Duration::from_millis(1000));
        }
    }

    /// settings.json changed on disk (AI agent via `pulse --mcp`, or by hand): take it over.
    fn watch_settings(&mut self) {
        if self.last_settings_check.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last_settings_check = Instant::now();
        let m = settings_mtime();
        if m.is_none() || m == self.settings_mtime.get() {
            return;
        }
        self.settings_mtime.set(m);
        let Ok(new) = mcp::read_settings() else { return };
        let selection_changed = new.selected != self.settings.selected || new.auto_server != self.settings.auto_server;
        let subs_changed = new.sub_url != self.settings.sub_url || new.extra_subs != self.settings.extra_subs;
        log!("settings.json changed outside the app — reloaded");
        self.settings = new;
        self.notice = Some(("Настройки изменены извне — применяем".into(), Instant::now()));
        if subs_changed && self.settings.sub_url.is_empty() {
            self.remove_subscription();
        } else if subs_changed {
            self.url_input = self.settings.sub_url.clone();
            self.fetching = false;
            self.refresh();
        } else if selection_changed && self.engine.is_some() {
            if self.settings.auto_server {
                self.choose(None);
            } else if let Some(idx) = self.selected_index() {
                self.choose(Some(idx));
            }
        }
    }

    /// All subscription links, `sub_url` first.
    pub fn sub_urls(&self) -> Vec<String> {
        std::iter::once(self.settings.sub_url.clone()).chain(self.settings.extra_subs.iter().cloned()).filter(|u| !u.is_empty()).collect()
    }

    /// Display name of subscription `k` (provider title; the link itself is never shown).
    pub fn sub_name(&self, k: usize) -> String {
        self.sub_infos
            .get(k)
            .and_then(|i| i.as_ref())
            .map(|i| i.title.trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| format!("Подписка {}", k + 1))
    }

    pub fn add_subscription(&mut self, url: String) -> Result<(), String> {
        let url = url.trim().to_string();
        if !looks_like_sub(&url) {
            return Err("Нужна ссылка https://…".into());
        }
        if self.sub_urls().contains(&url) {
            return Err("Эта подписка уже добавлена".into());
        }
        log!("subscription added (#{})", self.settings.extra_subs.len() + 2);
        self.settings.extra_subs.push(url);
        self.save();
        self.fetching = false;
        self.refresh();
        Ok(())
    }

    /// A link pasted with Ctrl+V or the "+" row: the first one becomes the main subscription.
    pub fn paste_sub(&mut self, text: &str) -> bool {
        let url = text.trim().to_string();
        if !looks_like_sub(&url) {
            self.notice = Some(("В буфере нет ссылки на подписку".into(), Instant::now()));
            return false;
        }
        if self.settings.sub_url.is_empty() {
            self.set_subscription(url);
            self.notice = Some(("Подписка добавлена".into(), Instant::now()));
            return true;
        }
        match self.add_subscription(url) {
            Ok(()) => {
                self.notice = Some(("Подписка добавлена, загружаем серверы…".into(), Instant::now()));
                true
            }
            Err(e) => {
                self.notice = Some((e, Instant::now()));
                false
            }
        }
    }

    /// Remove subscription `k`; the next one becomes the main one when the first goes.
    pub fn remove_subscription_at(&mut self, k: usize) {
        if k == 0 && self.settings.extra_subs.is_empty() {
            return self.remove_subscription();
        }
        log!("subscription #{} removed", k + 1);
        if k == 0 {
            self.settings.sub_url = self.settings.extra_subs.remove(0);
            self.url_input = self.settings.sub_url.clone();
        } else if k - 1 < self.settings.extra_subs.len() {
            self.settings.extra_subs.remove(k - 1);
        }
        self.settings.folded_subs.clear();
        // Drop that subscription's servers now; the rest shift down one index.
        let keep: Vec<usize> = (0..self.nodes.len()).filter(|&i| self.src.get(i) != Some(&k)).collect();
        self.nodes = keep.iter().map(|&i| self.nodes[i].clone()).collect();
        self.src = keep.iter().map(|&i| { let s = self.src[i]; if s > k { s - 1 } else { s } }).collect();
        if k < self.sub_infos.len() { self.sub_infos.remove(k); }
        if k < self.sub_errors.len() { self.sub_errors.remove(k); }
        self.info = self.sub_infos.first().cloned().flatten();
        self.order = (0..self.nodes.len()).collect();
        self.reindex();
        self.save();
        if self.engine.is_some() {
            self.connect();
        }
        self.fetching = false;
        self.refresh();
    }

    pub fn toggle_favorite(&mut self, i: usize) {
        let Some(key) = self.nodes.get(i).map(|n| n.key()) else { return };
        if let Some(p) = self.settings.favorites.iter().position(|k| *k == key) {
            self.settings.favorites.remove(p);
        } else {
            self.settings.favorites.push(key);
        }
        self.rev += 1;
        self.save();
    }

    /// Fetch the subscription in the background.
    pub fn refresh(&mut self) {
        if self.fetching || self.settings.sub_url.is_empty() {
            return;
        }
        self.fetching = true;
        self.last_fetch = Some(Instant::now());
        let (urls, hwid, tx, ctx) = (self.sub_urls(), self.hwid.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let t0 = Instant::now();
            // All links at once; results keep the settings order.
            let rs: Vec<Result<Subscription, String>> = std::thread::scope(|sc| {
                let hs: Vec<_> = urls.iter().map(|u| sc.spawn(|| pulse_core::fetch(u, &hwid))).collect();
                hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err("сбой загрузки".into()))).collect()
            });
            for (k, r) in rs.iter().enumerate() {
                match r {
                    Ok(s) => log!("subscription #{}: {} servers in {} ms", k + 1, s.nodes.len(), t0.elapsed().as_millis()),
                    Err(e) => log!("subscription #{} failed after {} ms: {e}", k + 1, t0.elapsed().as_millis()),
                }
            }
            let _ = tx.send(Msg::Subs(rs));
            ctx.request_repaint();
        });
    }

    pub fn set_subscription(&mut self, url: String) {
        self.settings.sub_url = url.trim().to_string();
        self.settings.extra_subs.retain(|u| *u != self.settings.sub_url);
        self.save();
        self.nodes.clear();
        self.src.clear();
        self.sub_infos.clear();
        self.sub_errors.clear();
        self.info = None;
        self.pings.clear();
        self.order.clear();
        self.reindex();
        self.sub_error = None;
        self.fetching = false;
        self.refresh();
    }

    /// Forget the subscription key: back to the "add a subscription" screen.
    pub fn remove_subscription(&mut self) {
        log!("subscription removed");
        self.disconnect();
        self.status = Status::Off;
        self.settings.sub_url.clear();
        self.settings.extra_subs.clear();
        self.settings.folded_subs.clear();
        self.settings.selected.clear();
        self.src.clear();
        self.sub_infos.clear();
        self.sub_errors.clear();
        self.url_input.clear();
        self.save();
        self.nodes.clear();
        self.info = None;
        self.pings.clear();
        self.order.clear();
        self.reindex();
        self.sub_error = None;
        self.fetching = false;
        self.last_fetch = None;
        self.screen = Screen::Main;
    }

    /// Rebuild `ping_idx` from `pings` after nodes or many pings changed.
    pub fn reindex(&mut self) {
        self.ping_idx = self.nodes.iter().map(|n| self.pings.get(&n.key()).copied()).collect();
        self.rev += 1;
    }

    pub fn selected_index(&self) -> Option<usize> {
        self.nodes.iter().position(|n| n.key() == self.settings.selected)
    }

    /// Node currently carrying traffic (or that will, once connected).
    pub fn current_index(&self) -> Option<usize> {
        if self.settings.auto_server {
            self.auto_now.or_else(|| self.best_pinged())
        } else {
            self.selected_index()
        }
    }

    fn best_pinged(&self) -> Option<usize> {
        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| self.pings.get(&n.key()).copied().flatten().map(|p| (i, p)))
            .min_by_key(|(_, p)| *p)
            .map(|(i, _)| i)
    }

    pub fn resolve_mode(&self) -> Mode {
        if self.settings.mode == ModePref::Auto && self.settings.apps_mode != pulse_core::AppsMode::All
            && !self.settings.apps.is_empty() {
            return Mode::Tun;
        }
        match self.settings.mode {
            ModePref::Tun | ModePref::Service => Mode::Tun,
            ModePref::Proxy => Mode::Proxy,
            ModePref::Auto => {
                if self.is_admin || self.service == service::State::Running {
                    Mode::Tun
                } else {
                    Mode::Proxy
                }
            }
        }
    }

    pub fn connect(&mut self) {
        if matches!(self.status, Status::Connecting) {
            return;
        }
        if self.nodes.is_empty() {
            self.connect_after_load = true;
            self.refresh();
            return;
        }
        let mode = self.resolve_mode();
        if self.settings.apps_mode == pulse_core::AppsMode::Only && self.settings.apps.is_empty() {
            self.disconnect();
            self.status = Status::Error("Выберите хотя бы одно приложение в маршрутах".into());
            return;
        }
        self.connect_started = Some(Instant::now());
        log!("connect: {mode:?}, {} servers, auto={}", self.nodes.len(), self.settings.auto_server);
        // Without admin rights TUN runs in the Pulse service (installed on first use, one UAC prompt).
        // TUN goes through the Pulse service unless the window itself already runs as admin.
        let via_service = match self.settings.mode {
            ModePref::Service => true,
            ModePref::Proxy => false,
            ModePref::Tun | ModePref::Auto => mode == Mode::Tun && !self.is_admin,
        };
        let old = self.take_engine();
        self.status = Status::Connecting;
        self.applied_net = net_key(&self.settings);
        let nodes = self.nodes.clone();
        let lock = self.core_lock.clone();
        let run = Run {
            mode: Some(mode),
            selected: self.selected_index().unwrap_or(0),
            auto: self.settings.auto_server || self.selected_index().is_none(),
            bypass_lan: self.settings.bypass_lan,
            prefer: self.by_ping(),
            port: self.settings.proxy_port,
            net: NetOpts::from(&self.settings),
        };
        let want = wanted_rules(&self.settings);
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _g = lock.lock();
            drop(old);
            // Fresh files only download once a week; the first time this waits a few seconds.
            let r = if via_service {
                service::start_remote(&nodes, run)
            } else {
                engine::update_rules(&want);
                Engine::start(&nodes, run)
            };
            let _ = tx.send(Msg::Connected(r, mode));
            ctx.request_repaint();
        });
    }

    /// Install (`true`) or remove the Pulse service in the background (UAC prompt).
    pub fn set_service(&mut self, install: bool) {
        if self.service_busy {
            return;
        }
        if !install && self.engine.as_ref().is_some_and(|e| e.mode == Some(Mode::Tun)) && !self.is_admin {
            self.disconnect();
        }
        self.service_busy = true;
        let (tx, ctx, lock) = (self.tx.clone(), self.ctx.clone(), self.core_lock.clone());
        std::thread::spawn(move || {
            let _g = lock.lock();
            let r = if install { service::install() } else { service::uninstall() };
            let _ = tx.send(Msg::Service(r));
            ctx.request_repaint();
        });
    }

    /// Stop the core without blocking the UI (killing it and restoring the proxy takes time).
    pub fn disconnect(&mut self) {
        if self.engine.is_some() {
            log!("disconnect");
        }
        if let Some(e) = self.take_engine() {
            let lock = self.core_lock.clone();
            std::thread::spawn(move || {
                let _g = lock.lock();
                drop(e);
            });
        }
        if !matches!(self.status, Status::Error(_)) {
            self.status = Status::Off;
        }
    }

    /// Detach the running core (caller decides where it is dropped).
    fn take_engine(&mut self) -> Option<Engine> {
        if self.engine.is_some() && self.pinging {
            // That run was going through the core we're about to stop.
            self.ping_cancel.store(true, Ordering::Relaxed);
            self.ping_gen += 1;
            self.pinging = false;
        }
        self.traffic_stop.store(true, Ordering::Relaxed);
        self.auto_now = None;
        self.up.store(0, Ordering::Relaxed);
        self.down.store(0, Ordering::Relaxed);
        self.engine.take()
    }

    /// Connect as soon as the (re)loaded subscription arrives.
    pub fn connect_soon(&mut self) {
        self.connect_after_load = true;
    }

    /// Start downloading the rule sets the current settings need.
    pub fn prefetch_rules(&self) {
        let want = wanted_rules(&self.settings);
        if !want.is_empty() {
            std::thread::spawn(move || engine::update_rules(&want));
        }
    }

    /// Add a program by exe name or full path. Names typed by hand take the exact
    /// spelling of a running process when one matches, since that is what the core compares.
    pub fn add_app(&mut self, name: String, path: Option<String>) {
        let raw = name.trim().trim_matches('"').to_string();
        let (mut name, mut path) = match raw.rsplit_once(['\\', '/']) {
            Some((_, file)) if path.is_none() => (file.to_string(), Some(raw.clone())),
            _ => (raw, path),
        };
        if !name.to_lowercase().ends_with(".exe") && !name.is_empty() {
            name.push_str(".exe");
        }
        if name.is_empty() || self.settings.apps.iter().any(|a| a.eq_ignore_ascii_case(&name)) {
            return;
        }
        if let Some(p) = self.processes.lock().ok().and_then(|l| l.iter().find(|p| p.name.eq_ignore_ascii_case(&name)).cloned()) {
            name = p.name;
            path = path.or(p.path);
        }
        if let Some(p) = path {
            self.settings.app_paths.insert(name.to_lowercase(), p);
        }
        self.settings.apps.push(name);
        self.save();
    }

    pub fn remove_app(&mut self, i: usize) {
        let name = self.settings.apps.remove(i);
        self.settings.app_paths.remove(&name.to_lowercase());
        self.save();
    }

    /// Icon texture for a program, loaded in the background on first use.
    pub fn app_icon(&mut self, ctx: &egui::Context, name: &str, path: Option<&str>) -> Option<egui::TextureId> {
        let key = format!("{}|{}", name.to_lowercase(), path.unwrap_or_default());
        if let Some(t) = self.icon_tex.get(&key) {
            return t.as_ref().map(|t| t.id());
        }
        let ready = self.icon_px.lock().ok().and_then(|m| m.get(&key).cloned());
        match ready {
            Some(px) => {
                let s = appicons::ICON_PX as usize;
                let tex = px.map(|px| {
                    let img = egui::ColorImage::from_rgba_unmultiplied([s, s], &px);
                    ctx.load_texture(format!("appicon-{key}"), img, egui::TextureOptions::LINEAR)
                });
                let id = tex.as_ref().map(|t| t.id());
                self.icon_tex.insert(key, tex);
                id
            }
            None => {
                let (path, file) = (path.map(str::to_string), name.to_string());
                if self.icon_wait.insert(key.clone()) {
                    let (store, ctx) = (self.icon_px.clone(), ctx.clone());
                    std::thread::spawn(move || {
                        // Not running and never seen: look in the usual install folders.
                        let px = path.as_deref().and_then(appicons::icon_rgba)
                            .or_else(|| appicons::find_exe(&file).and_then(|p| appicons::icon_rgba(&p)));
                        if let Ok(mut m) = store.lock() {
                            m.insert(key, px);
                        }
                        ctx.request_repaint();
                    });
                }
                None
            }
        }
    }

    /// Refresh the running-programs list for the per-app picker.
    pub fn load_processes(&self) {
        let (list, ctx) = (self.processes.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let v = appicons::running();
            if let Ok(mut l) = list.lock() {
                *l = v;
            }
            ctx.request_repaint();
        });
    }

    pub fn open_settings(&mut self) {
        self.url_input = self.settings.sub_url.clone();
        self.screen = Screen::Settings;
    }

    pub fn toggle(&mut self) {
        match self.status {
            Status::On { .. } | Status::Connecting => {
                self.disconnect();
                self.status = Status::Off;
            }
            _ => self.connect(),
        }
    }

    /// `None` → automatic best server.
    pub fn choose(&mut self, idx: Option<usize>) {
        match idx {
            Some(i) => {
                self.settings.auto_server = false;
                self.settings.selected = self.nodes[i].key();
            }
            None => self.settings.auto_server = true,
        }
        self.save();
        if let Some(e) = &self.engine {
            let api = e.api.clone();
            std::thread::spawn(move || {
                let _ = api.select(idx);
            });
            if idx.is_none() {
                self.poll_auto();
            }
        } else if !matches!(self.status, Status::Connecting) {
            self.connect();
        }
    }

    /// Node indices with a known ping, fastest first.
    pub fn by_ping(&self) -> Vec<usize> {
        let mut v: Vec<(u32, usize)> = self
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| self.pings.get(&n.key()).copied().flatten().map(|p| (p, i)))
            .collect();
        v.sort();
        v.into_iter().map(|(_, i)| i).collect()
    }

    /// Measure real latency of every server (through the running core, or a short-lived
    /// headless one). Calling it again cancels the current run and starts over.
    pub fn ping_all(&mut self) {
        if self.nodes.is_empty() {
            return;
        }
        self.ping_cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.ping_cancel = cancel.clone();
        self.ping_gen += 1;
        let gen = self.ping_gen;
        self.pinging = true;
        self.ping_progress = (0, self.nodes.len());
        // Probe the current / previously-fast servers first so the useful numbers land first.
        let mut queue = self.by_ping();
        if let Some(c) = self.current_index() {
            queue.retain(|&i| i != c);
            queue.insert(0, c);
        }
        let seen: HashSet<usize> = queue.iter().copied().collect();
        queue.extend((0..self.nodes.len()).filter(|i| !seen.contains(i)));
        let keys: Vec<String> = self.nodes.iter().map(|n| n.key()).collect();
        let nodes = self.nodes.clone();
        let api = self.engine.as_ref().map(|e| e.api.clone());
        let net = NetOpts::from(&self.settings);
        let timeout = self.settings.ping_timeout_ms;
        let threads = (self.settings.ping_threads as usize).clamp(1, 96).min(queue.len());
        log!("ping: {} servers, {} threads, {}", self.nodes.len(), threads, if api.is_some() { "via tunnel" } else { "test core" });
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let mut _headless = None;
            let api = match api {
                Some(a) => a,
                None => {
                    let run = Run { mode: None, selected: 0, auto: true, bypass_lan: true, prefer: vec![], port: 0, net };
                    match Engine::start(&nodes, run) {
                        Ok(e) => {
                            let a = e.api.clone();
                            _headless = Some(e);
                            a
                        }
                        Err(e) => {
                            log!("ping: test core failed: {}", e.lines().next().unwrap_or(""));
                            let _ = tx.send(Msg::PingDone(gen));
                            ctx.request_repaint();
                            return;
                        }
                    }
                }
            };
            engine::measure(&queue, threads, &cancel, |i| {
                let delay = api.delay(i, timeout);
                if cancel.load(Ordering::Relaxed) { return; }
                let _ = tx.send(Msg::Ping(gen, i, keys[i].clone(), delay));
                ctx.request_repaint_after(Duration::from_millis(120));
            });
            let _ = tx.send(Msg::PingDone(gen));
            ctx.request_repaint();
            // `_headless` dropped here → the test core is killed right away.
        });
    }

    /// Verify the manually chosen server really carries traffic. Two failed checks in a row
    /// (through the running core) → `Msg::Dead`, and we fall back to the fastest server.
    fn check_current(&mut self) {
        self.last_health = Instant::now();
        if self.checking {
            return;
        }
        let auto = self.settings.auto_server;
        let idx = if auto { self.auto_now } else { self.selected_index() };
        let (Some(e), Some(i)) = (&self.engine, idx) else { return };
        if i >= self.nodes.len() {
            return;
        }
        self.checking = true;
        let (api, key, tx, ctx) = (e.api.clone(), self.nodes[i].key(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let ok = api.delay(i, 4000).is_some() || {
                std::thread::sleep(Duration::from_secs(1));
                api.delay(i, 6000).is_some()
            };
            let _ = tx.send(match (ok, auto) {
                (true, _) => Msg::HealthOk,
                (false, true) => Msg::Lost,
                (false, false) => Msg::Dead(key),
            });
            ctx.request_repaint();
        });
    }

    fn poll_auto(&mut self) {
        self.last_auto_poll = Instant::now();
        if let Some(e) = &self.engine {
            let (api, tx, ctx) = (e.api.clone(), self.tx.clone(), self.ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(Msg::AutoNow(api.auto_now()));
                ctx.request_repaint();
            });
        }
    }

    pub fn sort_by_ping(&mut self) {
        let mut idx: Vec<usize> = (0..self.nodes.len()).collect();
        idx.sort_by_key(|&i| {
            self.pings
                .get(&self.nodes[i].key())
                .copied()
                .flatten()
                .map(|p| (0, p, i))
                .unwrap_or((1, 0, i))
        });
        self.order = idx;
    }

    fn handle(&mut self, m: Msg) {
        match m {
            Msg::Subs(rs) => {
                self.fetching = false;
                // Merge: a failed link keeps the servers it had last time.
                let mut nodes = vec![];
                let mut src = vec![];
                let (mut infos, mut errs) = (vec![], vec![]);
                for (k, r) in rs.into_iter().enumerate() {
                    match r {
                        Ok(s) => {
                            src.extend(std::iter::repeat_n(k, s.nodes.len()));
                            nodes.extend(s.nodes);
                            infos.push(Some(s.info));
                            errs.push(None);
                        }
                        Err(e) => {
                            for (i, n) in self.nodes.iter().enumerate() {
                                if self.src.get(i) == Some(&k) {
                                    nodes.push(n.clone());
                                    src.push(k);
                                }
                            }
                            infos.push(self.sub_infos.get(k).cloned().flatten());
                            errs.push(Some(e));
                        }
                    }
                }
                self.sub_error = errs.first().cloned().flatten();
                self.sub_errors = errs;
                self.sub_infos = infos;
                if nodes.is_empty() {
                    self.connect_after_load = false;
                    return;
                }
                let s = Subscription { info: self.sub_infos.first().cloned().flatten().unwrap_or_default(), nodes };
                // Some panels shuffle the list on every request: same servers in another order is
                // not a change (otherwise the core would restart every minute, dropping connections).
                let mut a: Vec<String> = s.nodes.iter().map(|n| n.key()).collect();
                let mut b: Vec<String> = self.nodes.iter().map(|n| n.key()).collect();
                a.sort_unstable();
                b.sort_unstable();
                let changed = a != b;
                self.info = self.sub_infos.first().cloned().flatten();
                if changed || src.len() != self.src.len() {
                    self.src = src;
                    self.nodes = s.nodes;
                    self.order = (0..self.nodes.len()).collect();
                    self.reindex();
                    if !self.pings.is_empty() {
                        self.sort_by_ping();
                    }
                    // Hot-reload the running core with the new server list.
                    if let Status::On { .. } = self.status {
                        log!("server list changed ({} -> {}) — restarting core", b.len(), a.len());
                        self.connect();
                    }
                }
                if self.connect_after_load && !self.nodes.is_empty() {
                    self.connect_after_load = false;
                    self.connect();
                }
                if self.pings.is_empty() && !self.nodes.is_empty() && self.engine.is_none()
                    && !matches!(self.status, Status::Connecting)
                {
                    self.ping_all();
                }
            }
            Msg::Connected(Ok(e), mode) => {
                log!("connected {mode:?} in {} ms", self.connect_started.map_or(0, |t| t.elapsed().as_millis()));
                self.service = service::state();
                if !matches!(self.status, Status::Connecting) {
                    return; // cancelled meanwhile; dropping `e` stops it
                }
                self.traffic_stop = Arc::new(AtomicBool::new(false));
                e.api.traffic(self.up.clone(), self.down.clone(), self.traffic_stop.clone());
                self.engine = Some(e);
                self.status = Status::On { since: Instant::now(), mode };
                self.notice = None;
                self.poll_auto();
                self.check_current();
                // The tunnel is up: GitHub is reachable now, look for an update right away.
                if self.settings.auto_update && !self.update_busy && matches!(self.upd, Upd::None) && self.last_update_check.is_none_or(|t| t.elapsed() > Duration::from_secs(120)) {
                    self.check_update();
                }
                // Only if this session never pinged yet; afterwards once an hour (see `tick`).
                if !self.pinging && self.pinged_at.is_none() {
                    self.ping_all();
                }
            }
            Msg::Connected(Err(err), mode) => {
                log!("connect {mode:?} failed after {} ms: {err}", self.connect_started.map_or(0, |t| t.elapsed().as_millis()));
                self.service = service::state();
                if matches!(self.status, Status::Connecting) {
                    self.status = Status::Error(err);
                }
            }
            Msg::Ping(g, i, k, d) => {
                if g == self.ping_gen {
                    if self.nodes.get(i).is_some_and(|n| n.key() == k) {
                        self.ping_idx[i] = Some(d);
                        self.rev += 1;
                        self.pings.insert(k, d);
                    } else {
                        self.pings.insert(k, d);
                        self.reindex();
                    }
                    self.ping_progress.0 += 1;
                }
            }
            Msg::PingDone(g) => {
                if g == self.ping_gen {
                    self.pinging = false;
                    self.pinged_at = Some(Instant::now());
                    log!("ping done: {}/{} answered", self.pings.values().filter(|d| d.is_some()).count(), self.nodes.len());
                    self.sort_by_ping();
                    if self.engine.is_some() {
                        self.poll_auto();
                    }
                }
            }
            Msg::AutoNow(n) => self.auto_now = n,
            Msg::HealthOk => self.checking = false,
            Msg::Lost => {
                log!("health: current server stopped answering");
                self.checking = false;
                if self.engine.is_some() && self.try_reconnect() {
                    self.notice = Some(("Связь пропала — переподключаемся".into(), Instant::now()));
                }
            }
            Msg::Update(r) => {
                self.update_busy = false;
                match r {
                    Ok(Some(l)) => {
                        log!("update: v{} available", l.version);
                        // Don't interrupt a download / a ready update of the same version.
                        let same = self.upd.latest().is_some_and(|c| c.version == l.version);
                        if !same || matches!(self.upd, Upd::Available(_)) {
                            self.upd = Upd::Available(l);
                        }
                    }
                    Ok(None) => {
                        log!("update: up to date");
                        self.upd_msg = Some(format!("Установлена последняя версия {}", env!("CARGO_PKG_VERSION")));
                    }
                    // GitHub may be unreachable before the VPN is up: retry in a minute, not in 30.
                    Err(e) => {
                        log!("update check failed: {e}");
                        self.upd_msg = Some("Не удалось проверить — GitHub недоступен, повторим через минуту".into());
                        self.last_update_check = Some(Instant::now() - UPDATE_EVERY + Duration::from_secs(60));
                    }
                }
            }
            Msg::UpdateDownloaded(r) => {
                let Some(l) = self.upd.latest().cloned() else { return };
                match r {
                    Ok(ready) => {
                        log!("update: v{} downloaded", ready.version);
                        self.upd = Upd::Ready(l, ready);
                    }
                    Err(e) => {
                        log!("update download failed: {e}");
                        self.upd = Upd::Failed(l, e);
                        self.upd_open = true;
                    }
                }
            }
            Msg::Service(r) => {
                log!("service install/remove: {:?}", r);
                self.service_busy = false;
                self.service = service::state();
                if let Err(e) = r {
                    self.notice = Some((e, Instant::now()));
                }
            }
            Msg::Dead(key) => {
                log!("health: selected server dead");
                self.checking = false;
                let still = !self.settings.auto_server && self.settings.selected == key && self.engine.is_some();
                if still {
                    let name = self.nodes.iter().find(|n| n.key() == key).map(|n| n.name.clone()).unwrap_or_default();
                    self.pings.insert(key, None);
                    self.reindex();
                    self.choose(None);
                    self.notice = Some((format!("«{name}» не отвечает — переключились на самый быстрый сервер"), Instant::now()));
                }
            }
        }
    }

    fn tick(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            self.handle(m);
        }
        self.watch_settings();
        if let Some(t) = self.last_fetch {
            if t.elapsed() >= REFRESH_EVERY {
                self.refresh();
            }
        }
        if self.settings.auto_update && !self.update_busy && matches!(self.upd, Upd::None | Upd::Available(_)) && self.last_update_check.is_none_or(|t| t.elapsed() >= UPDATE_EVERY) {
            self.check_update();
        }
        if !self.pinging && !self.nodes.is_empty() && !matches!(self.status, Status::Connecting)
            && self.pinged_at.is_some_and(|t| t.elapsed() >= PING_EVERY)
        {
            self.ping_all();
        }
        if self.engine.is_some() && self.last_auto_poll.elapsed() > Duration::from_secs(5) {
            self.poll_auto();
        }
        // Settings apply by themselves: once they stop changing for a moment, restart the core.
        if let (Some(_), Status::On { .. }) = (&self.engine, &self.status) {
            let k = net_key(&self.settings);
            if k == self.applied_net {
                self.pending_net = None;
            } else {
                match &self.pending_net {
                    Some((pk, t)) if *pk == k => {
                        if t.elapsed() > Duration::from_millis(1500) {
                            self.pending_net = None;
                            self.connect();
                        } else {
                            self.ctx.request_repaint_after(Duration::from_millis(300));
                        }
                    }
                    _ => {
                        self.pending_net = Some((k, Instant::now()));
                        self.ctx.request_repaint_after(Duration::from_millis(300));
                    }
                }
            }
        }
        if self.engine.is_some() && self.last_health.elapsed() > HEALTH_EVERY {
            self.check_current();
        }
        if self.notice.as_ref().is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(12)) {
            self.notice = None;
        }
        if let Some(e) = &mut self.engine {
            if !e.is_running() {
                log!("core stopped unexpectedly");
                // Core crashed or the service restarted: bring the tunnel back by itself.
                if self.try_reconnect() {
                    self.notice = Some(("Соединение оборвалось — переподключились".into(), Instant::now()));
                } else {
                    self.disconnect();
                    self.status = Status::Error("Ядро несколько раз остановилось — проверьте сеть и подключитесь снова".into());
                }
            }
        }
    }

    pub fn check_update(&mut self) {
        self.update_busy = true;
        self.last_update_check = Some(Instant::now());
        // In Proxy mode go through our own proxy (GitHub may be blocked); TUN routes by itself.
        let port = matches!(self.status, Status::On { mode: Mode::Proxy, .. }).then_some(self.settings.proxy_port);
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Update(update::check(port)));
            ctx.request_repaint();
        });
    }

    /// "Скачать" in the update popup.
    pub fn download_update(&mut self) {
        let Some(l) = self.upd.latest().cloned() else { return };
        log!("update: downloading v{}", l.version);
        let progress = Arc::new(std::sync::atomic::AtomicU32::new(0));
        self.upd = Upd::Downloading(l.clone(), progress.clone());
        let port = matches!(self.status, Status::On { mode: Mode::Proxy, .. }).then_some(self.settings.proxy_port);
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = update::download(&l, port, &progress);
            let _ = tx.send(Msg::UpdateDownloaded(r));
            ctx.request_repaint();
        });
    }

    /// "Перезапустить" clicked: swap to the downloaded version, same window place, connection restored.
    pub fn apply_update(&mut self) {
        let Upd::Ready(l, ready) = std::mem::replace(&mut self.upd, Upd::None) else { return };
        self.upd = Upd::Ready(l, ready.clone());
        log!("update: applying v{}", ready.version);
        let mut args = vec!["--updated".to_string(), ready.version.clone()];
        if let Some(r) = self.ctx.input(|i| i.viewport().outer_rect) {
            args.push("--pos".into());
            args.push(format!("{},{},{},{}", r.min.x, r.min.y, r.width(), r.height()));
        }
        if matches!(self.status, Status::On { .. } | Status::Connecting) {
            args.push("--autoconnect".into());
        }
        // Free the proxy port / service pipe before the new process wants them.
        drop(self.take_engine());
        match update::apply(&ready, &args) {
            Ok(()) => {
                log!("update: handed over to v{}, exiting", ready.version);
                std::process::exit(0)
            }
            Err(e) => {
                if let Some(l) = self.upd.latest().cloned() {
                    self.upd = Upd::Failed(l, format!("Не удалось установить: {e}"));
                    self.upd_open = true;
                }
                if args.iter().any(|a| a == "--autoconnect") {
                    self.connect();
                }
            }
        }
    }

    /// Reconnect without user action, at most 3 times in 2 minutes. false = budget spent.
    fn try_reconnect(&mut self) -> bool {
        self.reconnects.retain(|t| t.elapsed() < Duration::from_secs(120));
        if self.reconnects.len() >= 3 {
            log!("reconnect budget spent");
            return false;
        }
        log!("auto-reconnect #{}", self.reconnects.len() + 1);
        self.reconnects.push(Instant::now());
        self.connect();
        true
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let t0 = Instant::now();
        self.tick();
        let t1 = Instant::now();
        if ui.input(|i| i.viewport().close_requested()) {
            log!("window closed");
            // Synchronous on exit: the system proxy must be restored before we go.
            drop(self.take_engine());
        }
        ui::draw(self, ui);
        let what = match (&self.screen, &self.status) {
            (Screen::Settings, _) => "settings",
            (_, Status::On { .. }) => "main/on",
            (_, Status::Connecting) => "main/connecting",
            _ => "main",
        };
        self.frames.record((t1 - t0).as_secs_f32() * 1000.0, t1.elapsed().as_secs_f32() * 1000.0, what);
        // Idle = no frames. Only the live timer/speed need a steady tick; animations and
        // background messages request their own repaints.
        let ctx = ui.ctx();
        match self.status {
            Status::On { .. } => ctx.request_repaint_after(Duration::from_secs(1)),
            Status::Connecting => ctx.request_repaint_after(FRAME),
            _ => {
                if let Some(t) = self.last_fetch {
                    ctx.request_repaint_after(REFRESH_EVERY.saturating_sub(t.elapsed()).max(Duration::from_millis(200)));
                }
            }
        }
    }
}

/// Cap for continuous redraws (spinners, connecting): ~60 FPS even if the driver ignores vsync.
pub const FRAME: Duration = Duration::from_millis(16);

fn main() -> eframe::Result {
    let arg = std::env::args().nth(1).unwrap_or_default();
    match arg.as_str() {
        "--service" => {
            service::run_service();
            return Ok(());
        }
        "--install-service" => std::process::exit(service::do_install()),
        "--uninstall-service" => std::process::exit(service::do_uninstall()),
        "--sign-release" => std::process::exit(update::sign_cli()),
        "--uninstall" => {
            log::init();
            std::process::exit(uninstall::run())
        }
        "--zapret-exclude" => {
            match zapret::sync() {
                Ok(n) => println!("Pulse: added {n} server IPs"),
                Err(err) => { eprintln!("Pulse: {err}"); std::process::exit(1); }
            }
            return Ok(());
        }
        "--mcp" => {
            mcp::run();
            return Ok(());
        }
        _ => {}
    }
    log::init();
    log!("—— Pulse {} start, args {:?}", env!("CARGO_PKG_VERSION"), std::env::args().skip(1).filter(|a| !a.contains("://")).collect::<Vec<_>>());
    let args: Vec<String> = std::env::args().collect();
    let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let autoconnect = args.iter().any(|a| a == "--autoconnect");
    let updated = after("--updated");
    update::cleanup();
    let pos: Option<Vec<f32>> = after("--pos").map(|p| p.split(',').filter_map(|x| x.parse().ok()).collect());
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../assets/pulse.png")).ok();
    let mut vp = egui::ViewportBuilder::default()
        .with_title("Pulse")
        .with_inner_size([980.0, 640.0])
        .with_min_inner_size([380.0, 540.0])
        .with_decorations(false);
    if let Some(i) = icon {
        vp = vp.with_icon(Arc::new(i));
    }
    let mut centered = true;
    if let Some([x, y, w, h]) = pos.as_deref() {
        vp = vp.with_position([*x, *y]).with_inner_size([*w, *h]);
        centered = false;
    }
    let opts = eframe::NativeOptions { viewport: vp, centered, ..Default::default() };
    let r = eframe::run_native("Pulse", opts, Box::new(move |cc| Ok(Box::new(App::new(cc, autoconnect, updated)))));
    match &r {
        Ok(()) => log!("exit"),
        Err(e) => log!("window failed: {e}"),
    }
    r
}

pub use eframe::egui;
