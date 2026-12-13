//! sing-box / Xray config generation shared by desktop and Android.

use crate::settings::{AppsMode, Settings};
use crate::sub::{Node, Outbound};
use serde_json::{json, Value};

pub const AUTO_TAG: &str = "auto";
/// Most servers the automatic choice rotates between.
const AUTO_MAX: usize = 25;
pub const SELECT_TAG: &str = "proxy";
pub const TEST_URL: &str = "https://www.gstatic.com/generate_204";

/// Rule-set files the app downloads into its data folder (file stem, URL).
pub const RULE_SETS: &[(&str, &str)] = &[
    ("geoip-ru", "https://raw.githubusercontent.com/SagerNet/sing-geoip/rule-set/geoip-ru.srs"),
    ("geosite-ru", "https://raw.githubusercontent.com/SagerNet/sing-geosite/rule-set/geosite-category-ru.srs"),
    ("geosite-ads", "https://raw.githubusercontent.com/SagerNet/sing-geosite/rule-set/geosite-category-ads-all.srs"),
];

/// Human-readable DNS presets: (id, label).
pub const DNS_PRESETS: &[(&str, &str)] = &[
    ("cloudflare", "Cloudflare"),
    ("google", "Google"),
    ("quad9", "Quad9"),
    ("adguard", "AdGuard"),
];

/// Routing / DNS / tunnel options taken from the user's settings.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct NetOpts {
    pub apps_mode: AppsMode,
    pub apps: Vec<String>,
    pub ru_direct: bool,
    pub block_ads: bool,
    pub dns: String,
    pub tun_stack: String,
    pub mtu: u32,
    pub ipv6: bool,
    pub strict_route: bool,
    pub allow_lan: bool,
    pub tcp_fast_open: bool,
    /// Folder with downloaded `.srs` rule sets; missing files are skipped.
    pub rules_dir: Option<String>,
}

impl Default for NetOpts {
    fn default() -> Self {
        NetOpts::from(&Settings::default())
    }
}

impl From<&Settings> for NetOpts {
    fn from(s: &Settings) -> Self {
        NetOpts {
            apps_mode: s.apps_mode,
            apps: s.apps.clone(),
            ru_direct: s.ru_direct,
            block_ads: s.block_ads,
            dns: s.dns.clone(),
            tun_stack: s.tun_stack.clone(),
            mtu: s.mtu,
            ipv6: s.ipv6,
            strict_route: s.strict_route,
            allow_lan: s.allow_lan,
            tcp_fast_open: s.tcp_fast_open,
            rules_dir: None,
        }
    }
}

/// The remote DNS server object (always tunnelled through the proxy).
pub fn dns_server(spec: &str) -> Value {
    let https = |server: &str| json!({ "type": "https", "tag": "remote", "server": server, "detour": SELECT_TAG });
    match spec.trim() {
        "" | "cloudflare" => https("1.1.1.1"),
        "google" => https("8.8.8.8"),
        "quad9" => https("9.9.9.9"),
        "adguard" => https("94.140.14.14"),
        s => {
            let (scheme, rest) = s.split_once("://").unwrap_or(("udp", s));
            let (host, path) = match rest.find('/') {
                Some(i) => (&rest[..i], &rest[i..]),
                None => (rest, "/dns-query"),
            };
            let (host, port) = if host.starts_with('[') {
                match host.split_once("]:") {
                    Some((h, p)) => (h, p.parse::<u16>().ok()),
                    None => (host, None),
                }
            } else {
                match host.rsplit_once(':') {
                    Some((h, p)) if !h.contains(':') => (h, p.parse::<u16>().ok()),
                    _ => (host, None),
                }
            };
            let host = host.trim_matches(|c| c == '[' || c == ']');
            let ty = match scheme {
                "https" => "https",
                "tls" => "tls",
                "quic" => "quic",
                "h3" => "h3",
                "tcp" => "tcp",
                _ => "udp",
            };
            let mut v = json!({ "type": ty, "tag": "remote", "server": host, "detour": SELECT_TAG });
            if matches!(ty, "https" | "h3") && path != "/dns-query" {
                v["path"] = json!(path);
            }
            if let Some(p) = port {
                v["server_port"] = json!(p);
            }
            if host.parse::<std::net::IpAddr>().is_err() {
                // A hostname needs a bootstrap resolver of its own.
                v["domain_resolver"] = json!("local");
            }
            v
        }
    }
}

fn is_udp_proto(ob: &Value) -> bool {
    matches!(ob["type"].as_str(), Some("hysteria" | "hysteria2" | "tuic" | "wireguard"))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Platform {
    /// Windows/Linux/macOS: sing-box creates the TUN itself (wintun on Windows).
    Desktop,
    /// Android: libbox + VpnService provide the TUN fd.
    Android,
}

#[derive(Clone, Debug)]
pub struct BuildOpts {
    pub platform: Platform,
    /// Create a TUN inbound (system-wide VPN).
    pub tun: bool,
    /// Mixed (HTTP+SOCKS) inbound on this port; `set_system_proxy` when `system_proxy`.
    pub mixed_port: Option<u16>,
    pub system_proxy: bool,
    /// Index of the manually selected node; ignored when `auto` is true.
    pub selected: usize,
    pub auto: bool,
    pub bypass_lan: bool,
    /// Clash API (for selecting, delays and traffic stats).
    pub api_port: u16,
    pub api_secret: String,
    /// Base local port where Xray exposes SOCKS for XHTTP nodes (node i → base + i).
    pub xray_base_port: u16,
    /// Extra process names routed directly (e.g. our own xray.exe).
    pub direct_processes: Vec<String>,
    /// Node indices in preferred order (fastest known first). urltest uses the first
    /// outbound until its own test finishes, so this decides what carries the first seconds.
    pub prefer: Vec<usize>,
    pub net: NetOpts,
}

pub fn tag(i: usize) -> String {
    format!("n{i}")
}

/// Nodes usable on the given platform (Android has no Xray → no XHTTP).
pub fn usable(n: &Node, p: Platform) -> bool {
    !(p == Platform::Android && matches!(n.ob, Outbound::Xray(_)))
}

pub fn singbox_config(nodes: &[Node], o: &BuildOpts) -> Value {
    let mut outbounds = vec![];
    let mut tags = vec![];
    for (i, n) in nodes.iter().enumerate() {
        if !usable(n, o.platform) {
            continue;
        }
        let t = tag(i);
        let mut ob = match &n.ob {
            Outbound::SingBox(v) => v.clone(),
            Outbound::Xray(_) => json!({ "type": "socks", "server": "127.0.0.1",
                "server_port": o.xray_base_port + i as u16, "version": "5" }),
        };
        ob["tag"] = json!(t);
        if o.net.tcp_fast_open && matches!(n.ob, Outbound::SingBox(_)) && !is_udp_proto(&ob) {
            ob["tcp_fast_open"] = json!(true);
        }
        outbounds.push(ob);
        tags.push(t);
    }
    // urltest order: preferred (known-fast) first, then native nodes, Xray-bridged last.
    let mut auto_tags: Vec<(usize, usize)> = vec![];
    for (i, n) in nodes.iter().enumerate() {
        if !usable(n, o.platform) {
            continue;
        }
        let rank = match o.prefer.iter().position(|&p| p == i) {
            Some(r) => r,
            None if matches!(n.ob, Outbound::Xray(_)) => usize::MAX,
            None => usize::MAX - 1,
        };
        auto_tags.push((rank, i));
    }
    auto_tags.sort();
    // urltest probes every member each interval: with hundreds of servers that is a burst of
    // handshakes (ping spikes in games). The best known candidates are plenty.
    let auto_tags: Vec<String> = auto_tags.into_iter().take(AUTO_MAX).map(|(_, i)| tag(i)).collect();
    let default = if o.auto || !tags.contains(&tag(o.selected)) {
        AUTO_TAG.to_string()
    } else {
        tag(o.selected)
    };
    let mut sel_list = vec![AUTO_TAG.to_string()];
    sel_list.extend(tags.iter().cloned());
    outbounds.insert(0, json!({ "type": "urltest", "tag": AUTO_TAG, "outbounds": auto_tags,
        "url": TEST_URL, "interval": "1h", "tolerance": 50, "idle_timeout": "1h",
        "interrupt_exist_connections": false }));
    outbounds.insert(0, json!({ "type": "selector", "tag": SELECT_TAG, "outbounds": sel_list,
        "default": default, "interrupt_exist_connections": true }));
    outbounds.push(json!({ "type": "direct", "tag": "direct" }));

    let net = &o.net;
    let desktop = o.platform == Platform::Desktop;
    let mut inbounds = vec![];
    if o.tun {
        let mut addr = vec![json!("172.19.0.1/30")];
        if net.ipv6 {
            addr.push(json!("fdfe:dcba:9876::1/126"));
        }
        let mut tun = json!({
            "type": "tun", "tag": "tun-in", "address": addr,
            "mtu": net.mtu, "auto_route": true, "strict_route": net.strict_route, "stack": net.tun_stack
        });
        if desktop {
            tun["interface_name"] = json!("Pulse");
        } else if !net.apps.is_empty() {
            // Android splits per app at the VpnService level.
            match net.apps_mode {
                AppsMode::Exclude => tun["exclude_package"] = json!(net.apps),
                AppsMode::Only => tun["include_package"] = json!(net.apps),
                AppsMode::All => {}
            }
        }
        inbounds.push(tun);
    }
    if let Some(p) = o.mixed_port {
        let listen = if net.allow_lan { "0.0.0.0" } else { "127.0.0.1" };
        let mut m = json!({ "type": "mixed", "tag": "mixed-in", "listen": listen, "listen_port": p });
        if o.system_proxy {
            m["set_system_proxy"] = json!(true);
        }
        inbounds.push(m);
    }

    // Rule sets that exist on disk; a missing file just disables that part.
    let mut rule_sets = vec![];
    let mut use_set = |name: &str| -> bool {
        let Some(dir) = &net.rules_dir else { return false };
        let p = std::path::Path::new(dir).join(format!("{name}.srs"));
        if !p.exists() {
            return false;
        }
        rule_sets.push(json!({ "tag": name, "type": "local", "format": "binary", "path": p.to_string_lossy() }));
        true
    };
    let ads = net.block_ads && use_set("geosite-ads");
    let ru_site = net.ru_direct && use_set("geosite-ru");
    let ru_ip = net.ru_direct && use_set("geoip-ru");
    const RU: [&str; 3] = ["ru", "su", "xn--p1ai"];

    let mut rules = vec![
        json!({ "action": "sniff" }),
        json!({ "protocol": "dns", "action": "hijack-dns" }),
    ];
    if !net.ipv6 && o.tun {
        // IPv6 is not tunnelled: refuse it at once so apps fall back to IPv4 without waiting.
        rules.push(json!({ "ip_version": 6, "action": "reject" }));
    }
    if ads {
        rules.push(json!({ "rule_set": ["geosite-ads"], "action": "reject" }));
    }
    if o.bypass_lan {
        rules.push(json!({ "ip_is_private": true, "outbound": "direct" }));
    }
    if !o.direct_processes.is_empty() {
        rules.push(json!({ "process_name": o.direct_processes, "outbound": "direct" }));
    }
    // sing-box's process_name is case-sensitive, Windows executable names aren't.
    let patterns: Vec<_> = net.apps.iter().map(|name| {
        let mut pattern = String::from(r"(?i)(?:^|[\\/])");
        for ch in name.chars() {
            if r"\.+*?()|[]{}^$".contains(ch) {
                pattern.push('\\');
            }
            pattern.push(ch);
        }
        pattern.push('$');
        pattern
    }).collect();
    let only_apps = desktop && net.apps_mode == AppsMode::Only;
    if desktop && !net.apps.is_empty() {
        match net.apps_mode {
            AppsMode::Exclude => rules.push(json!({ "process_path_regex": patterns, "outbound": "direct" })),
            AppsMode::Only => rules.push(json!({ "process_path_regex": patterns, "outbound": SELECT_TAG })),
            AppsMode::All => {}
        }
    }
    if net.ru_direct {
        rules.push(json!({ "domain_suffix": RU, "outbound": "direct" }));
        let sets: Vec<&str> = [(ru_site, "geosite-ru"), (ru_ip, "geoip-ru")]
            .into_iter().filter(|x| x.0).map(|x| x.1).collect();
        if !sets.is_empty() {
            rules.push(json!({ "rule_set": sets, "outbound": "direct" }));
        }
    }

    let mut dns_rules = vec![];
    if ads {
        dns_rules.push(json!({ "rule_set": ["geosite-ads"], "action": "reject" }));
    }
    if net.ru_direct {
        dns_rules.push(json!({ "domain_suffix": RU, "action": "route", "server": "local" }));
        if ru_site {
            dns_rules.push(json!({ "rule_set": ["geosite-ru"], "action": "route", "server": "local" }));
        }
    }
    if desktop && net.apps_mode == AppsMode::Exclude && !net.apps.is_empty() {
        dns_rules.push(json!({ "process_path_regex": patterns, "action": "route", "server": "local" }));
    }
    if only_apps && !patterns.is_empty() {
        dns_rules.push(json!({ "process_path_regex": patterns, "action": "route", "server": "remote" }));
    }

    let mut cfg = json!({
        "log": { "level": "warn", "timestamp": true },
        "dns": {
            "servers": [ dns_server(&net.dns), { "type": "local", "tag": "local" } ],
            "rules": dns_rules,
            "final": if only_apps { "local" } else { "remote" },
            "strategy": if net.ipv6 { "prefer_ipv4" } else { "ipv4_only" }
        },
        "inbounds": inbounds,
        "outbounds": outbounds,
        "route": {
            "rules": rules,
            "rule_set": rule_sets,
            "final": if only_apps { "direct" } else { SELECT_TAG },
            "auto_detect_interface": true,
            "default_domain_resolver": "local"
        },
        "experimental": {
            "clash_api": { "external_controller": format!("127.0.0.1:{}", o.api_port), "secret": o.api_secret },
            "cache_file": { "enabled": true }
        }
    });
    if o.platform == Platform::Android {
        // libbox on Android handles interface monitoring through the platform interface.
        cfg["route"]["auto_detect_interface"] = json!(true);
    }
    cfg
}

pub fn xray_config(nodes: &[Node], base_port: u16) -> Value {
    let mut inbounds = vec![];
    let mut outbounds = vec![];
    let mut rules = vec![];
    for (i, n) in nodes.iter().enumerate() {
        if let Outbound::Xray(ob) = &n.ob {
            let t = tag(i);
            inbounds.push(json!({ "tag": format!("in-{t}"), "listen": "127.0.0.1",
                "port": base_port + i as u16, "protocol": "socks", "settings": { "udp": true } }));
            let mut ob = ob.clone();
            ob["tag"] = json!(t);
            outbounds.push(ob);
            rules.push(json!({ "type": "field", "inboundTag": [format!("in-{t}")], "outboundTag": t }));
        }
    }
    json!({
        "log": { "loglevel": "warning" },
        "inbounds": inbounds,
        "outbounds": outbounds,
        "routing": { "rules": rules }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sub::parse_link;

    #[test]
    fn builds() {
        let nodes: Vec<Node> = [
            "hysteria2://pw@1.2.3.4:8443/?sni=a.b&obfs=salamander&obfs-password=x#a",
            "vless://id@h.com:443?security=tls&type=xhttp&path=%2Fp&mode=packet-up&sni=h.com#x",
        ]
        .iter()
        .filter_map(|l| parse_link(l))
        .collect();
        let o = BuildOpts {
            platform: Platform::Android, tun: true, mixed_port: None, system_proxy: false,
            selected: 1, auto: false, bypass_lan: true, api_port: 9090, api_secret: "s".into(),
            xray_base_port: 20800, direct_processes: vec![], prefer: vec![], net: NetOpts::default(),
        };
        let c = singbox_config(&nodes, &o);
        // XHTTP node dropped on Android, so selection falls back to auto.
        assert_eq!(c["outbounds"][0]["default"], AUTO_TAG);
        assert_eq!(c["outbounds"].as_array().unwrap().len(), 4);
        assert_eq!(c["outbounds"][1]["outbounds"][0], "n0");
    }

    #[test]
    fn dns_specs() {
        assert_eq!(dns_server("google")["server"], "8.8.8.8");
        let v = dns_server("https://dns.example.com/q");
        assert_eq!(v["type"], "https");
        assert_eq!(v["server"], "dns.example.com");
        assert_eq!(v["path"], "/q");
        assert_eq!(v["domain_resolver"], "local");
        let v = dns_server("1.0.0.1");
        assert_eq!(v["type"], "udp");
        assert!(v.get("domain_resolver").is_none());
        let v = dns_server("tls://9.9.9.9:853");
        assert_eq!(v["type"], "tls");
        assert_eq!(v["server_port"], 853);
    }

    #[test]
    fn only_apps() {
        let nodes: Vec<Node> = ["hysteria2://pw@1.2.3.4:8443/?sni=a.b#a"].iter().filter_map(|l| parse_link(l)).collect();
        let mut net = NetOpts::default();
        net.apps_mode = AppsMode::Only;
        net.apps = vec!["Discord.exe".into()];
        let o = BuildOpts {
            platform: Platform::Desktop, tun: true, mixed_port: Some(2080), system_proxy: false,
            selected: 0, auto: true, bypass_lan: true, api_port: 9090, api_secret: "s".into(),
            xray_base_port: 20800, direct_processes: vec![], prefer: vec![], net,
        };
        let c = singbox_config(&nodes, &o);
        assert_eq!(c["route"]["final"], "direct");
        let rules = c["route"]["rules"].as_array().unwrap();
        assert!(rules.iter().any(|r| r["process_path_regex"][0] == r"(?i)(?:^|[\\/])Discord\.exe$" && r["outbound"] == SELECT_TAG));
        assert_eq!(c["dns"]["final"], "local");
        let mut o = o;
        for mode in [AppsMode::Exclude, AppsMode::Only, AppsMode::All] {
            o.net.apps_mode = mode;
            for empty in [true, false] {
                o.net.apps = if empty { vec![] } else { vec!["a+(b).exe".into()] };
                let c = singbox_config(&nodes, &o);
                let only = mode == AppsMode::Only;
                assert_eq!(c["route"]["final"], if only { "direct" } else { SELECT_TAG });
                assert_eq!(c["dns"]["final"], if only { "local" } else { "remote" });
                for (section, field, target) in [
                    ("route", "outbound", if only { SELECT_TAG } else { "direct" }),
                    ("dns", "server", if only { "remote" } else { "local" }),
                ] {
                    let matched = c[section]["rules"].as_array().unwrap().iter()
                        .find(|r| r.get("process_path_regex").is_some());
                    assert_eq!(matched.is_some(), !empty && mode != AppsMode::All);
                    if let Some(rule) = matched {
                        assert_eq!(rule[field], target);
                        assert!(rule["process_path_regex"][0].as_str().unwrap().ends_with(r"a\+\(b\)\.exe$"));
                    }
                }
            }
        }
    }
}

/// `PULSE_DUMP=<dir> cargo test dump_full` writes a config with every option on, for `sing-box check`.
#[cfg(test)]
#[test]
fn dump_full() {
    let Ok(dir) = std::env::var("PULSE_DUMP") else { return };
    let nodes: Vec<Node> = [
        "hysteria2://pw@1.2.3.4:8443/?sni=a.b#a",
        "vless://00000000-0000-0000-0000-000000000000@h.com:443?security=tls&type=tcp&sni=h.com#b",
    ]
    .iter()
    .filter_map(|l| crate::sub::parse_link(l))
    .collect();
    for (name, mode, dns) in [("exclude", AppsMode::Exclude, "https://dns.adguard-dns.com/dns-query"), ("only", AppsMode::Only, "tls://9.9.9.9")] {
        let mut net = NetOpts::default();
        net.apps_mode = mode;
        net.apps = vec!["Discord.exe".into()];
        net.ru_direct = true;
        net.block_ads = true;
        net.tcp_fast_open = true;
        net.allow_lan = true;
        net.dns = dns.into();
        net.rules_dir = Some(format!("{dir}/rules"));
        let o = BuildOpts {
            platform: Platform::Desktop, tun: true, mixed_port: Some(2080), system_proxy: false,
            selected: 0, auto: true, bypass_lan: true, api_port: 9090, api_secret: "s".into(),
            xray_base_port: 20800, direct_processes: vec!["xray.exe".into()], prefer: vec![], net,
        };
        std::fs::write(format!("{dir}/{name}.json"), serde_json::to_vec_pretty(&singbox_config(&nodes, &o)).unwrap()).unwrap();
    }
}
