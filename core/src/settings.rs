use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
pub enum ModePref {
    /// TUN when we have admin rights, otherwise system proxy.
    #[default]
    Auto,
    Tun,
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
            ping_threads: 8,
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
        self.ping_threads = self.ping_threads.clamp(1, 32);
        self.apps.retain(|a| !a.trim().is_empty());
        if self.dns.trim().is_empty() {
            self.dns = "cloudflare".into();
        }
    }
}
