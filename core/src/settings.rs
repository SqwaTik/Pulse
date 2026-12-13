use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
pub enum ModePref {
    /// TUN when we have admin rights, otherwise system proxy.
    #[default]
    Auto,
    /// Old name of `Service` (kept so existing settings still load).
    Tun,
    /// TUN through the Pulse service (runs as SYSTEM), the window needs no admin rights.
    Service,
    /// System HTTP/SOCKS proxy only.
    Proxy,
}

/// Which apps go through the VPN.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
pub enum AppsMode {
    /// Everything goes through the VPN.
    #[default]
    All,
    /// Listed apps bypass the VPN.
    Exclude,
    /// Only listed apps use the VPN.
    Only,
}

/// Server list order.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default, Hash)]
pub enum SortMode {
    /// As the provider lists them (LTE whitelist bypass first).
    #[default]
    Subscription,
    Ping,
    Name,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub sub_url: String,
    pub mode: ModePref,
    /// Pick the fastest server automatically (sing-box urltest).
    pub auto_server: bool,
    pub connect_on_start: bool,
    pub update_on_start: bool,
    /// Install new Pulse releases by itself (signed, from GitHub).
    pub auto_update: bool,
    pub bypass_lan: bool,
    /// `Node::key()` of the manually selected server.
    pub selected: String,
    pub sort: SortMode,

    // ---- routing ----
    pub apps_mode: AppsMode,
    /// Process names (desktop, e.g. `Discord.exe`) or package names (Android).
    pub apps: Vec<String>,
    /// Where each picked program lives (for its icon), keyed by lower-case exe name.
    pub app_paths: std::collections::BTreeMap<String, String>,
    /// Russian sites (.ru/.рф + geoip/geosite RU) go directly.
    pub ru_direct: bool,
    /// Block ads/trackers by domain lists.
    pub block_ads: bool,

    // ---- DNS ----
    /// Preset id (`cloudflare`, `google`, `quad9`, `adguard`) or a custom
    /// `https://…`, `tls://…` or plain IP resolver.
    pub dns: String,

    // ---- connection ----
    /// TUN stack: `mixed`, `system` or `gvisor`.
    pub tun_stack: String,
    pub mtu: u32,
    pub ipv6: bool,
    /// strict_route: nothing can bypass the tunnel while connected (leak protection).
    pub strict_route: bool,
    /// Let other devices in the LAN use the local proxy port.
    pub allow_lan: bool,
    pub proxy_port: u16,
    pub tcp_fast_open: bool,

    // ---- latency test ----
    pub ping_timeout_ms: u32,
    pub ping_threads: u32,
    pub ping_configured: bool,

    // ---- more subscriptions / favorites ----
    /// Extra subscription links after `sub_url` (same secrecy: never logged).
    pub extra_subs: Vec<String>,
    /// `Node::key()` of starred servers.
    pub favorites: Vec<String>,
    /// Subscriptions whose server list is folded in the sidebar (by position, 0 = `sub_url`).
    pub folded_subs: Vec<usize>,
}

/// Routing part of the settings, shared as a `pulse://routing/<base64>` link or plain JSON.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Routing {
    pub apps_mode: AppsMode,
    pub apps: Vec<String>,
    pub ru_direct: bool,
    pub block_ads: bool,
    pub bypass_lan: bool,
    pub dns: String,
}

impl Default for Routing {
    fn default() -> Self {
        let s = Settings::default();
        Routing { apps_mode: s.apps_mode, apps: s.apps, ru_direct: s.ru_direct, block_ads: s.block_ads, bypass_lan: s.bypass_lan, dns: s.dns }
    }
}

pub const ROUTING_PREFIX: &str = "pulse://routing/";

impl Routing {
    pub fn of(s: &Settings) -> Self {
        Routing {
            apps_mode: s.apps_mode,
            apps: s.apps.clone(),
            ru_direct: s.ru_direct,
            block_ads: s.block_ads,
            bypass_lan: s.bypass_lan,
            dns: s.dns.clone(),
        }
    }

    pub fn apply(self, s: &mut Settings) {
        s.apps_mode = self.apps_mode;
        s.apps = self.apps;
        s.ru_direct = self.ru_direct;
        s.block_ads = self.block_ads;
        s.bypass_lan = self.bypass_lan;
        s.dns = self.dns;
        s.sanitize();
    }

    pub fn export(&self) -> String {
        use base64::Engine;
        let json = serde_json::to_vec(self).unwrap_or_default();
        format!("{ROUTING_PREFIX}{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json))
    }

    /// Accepts our link, its base64 part, or the JSON itself.
    pub fn import(s: &str) -> Result<Self, String> {
        use base64::Engine;
        let t = s.trim();
        let t = t.strip_prefix(ROUTING_PREFIX).unwrap_or(t);
        let bytes = if t.starts_with('{') {
            t.as_bytes().to_vec()
        } else {
            let e = base64::engine::general_purpose::URL_SAFE_NO_PAD;
            e.decode(t.trim_end_matches('='))
                .or_else(|_| base64::engine::general_purpose::STANDARD.decode(t))
                .map_err(|_| "Это не маршруты Pulse".to_string())?
        };
        serde_json::from_slice(&bytes).map_err(|_| "Это не маршруты Pulse".to_string())
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            sub_url: String::new(),
            mode: ModePref::Auto,
            auto_server: true,
            connect_on_start: false,
            update_on_start: true,
            auto_update: true,
            bypass_lan: true,
            selected: String::new(),
            sort: SortMode::Subscription,
            apps_mode: AppsMode::All,
            apps: vec![],
            app_paths: Default::default(),
            ru_direct: false,
            block_ads: false,
            dns: "cloudflare".into(),
            tun_stack: "mixed".into(),
            mtu: 9000,
            ipv6: false,
            strict_route: true,
            allow_lan: false,
            proxy_port: 2080,
            tcp_fast_open: false,
            ping_timeout_ms: 3000,
            ping_threads: 96,
            ping_configured: false,
            extra_subs: vec![],
            favorites: vec![],
            folded_subs: vec![],
        }
    }
}

impl Settings {
    /// Clamp values that came from a hand-edited or old settings file.
    pub fn sanitize(&mut self) {
        if !matches!(self.tun_stack.as_str(), "mixed" | "system" | "gvisor") {
            self.tun_stack = "mixed".into();
        }
        self.mtu = self.mtu.clamp(1280, 9000);
        if self.proxy_port < 1024 {
            self.proxy_port = 2080;
        }
        self.ping_timeout_ms = self.ping_timeout_ms.clamp(1000, 10000);
        self.ping_threads = self.ping_threads.clamp(1, 96);
        self.apps.retain(|a| !a.trim().is_empty());
        self.extra_subs.retain(|u| !u.trim().is_empty() && u.trim() != self.sub_url);
        self.extra_subs.dedup();
        if self.dns.trim().is_empty() {
            self.dns = "cloudflare".into();
        }
    }
}
