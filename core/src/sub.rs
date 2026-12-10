//! Subscription download + share-link parsing (vless / hysteria2 / trojan / ss / vmess).

use base64::Engine;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum Outbound {
    /// Native sing-box outbound (without tag).
    SingBox(Value),
    /// Needs Xray-core (e.g. XHTTP transport). Xray outbound JSON (without tag).
    Xray(Value),
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Node {
    pub name: String,
    pub country: String,
    pub proto: String,
    pub host: String,
    pub port: u16,
    pub ob: Outbound,
}

impl Node {
    pub fn key(&self) -> String {
        format!("{}|{}|{}|{}", self.name, self.proto, self.host, self.port)
    }
}

#[derive(Clone, Debug, Default)]
pub struct SubInfo {
    pub title: String,
    pub used: u64,
    pub total: u64,
    pub expire: u64,
    pub announce: String,
    pub info_text: String,
    pub support_url: String,
}

pub struct Subscription {
    pub info: SubInfo,
    pub nodes: Vec<Node>,
}

fn b64_any(s: &str) -> Option<Vec<u8>> {
    use base64::engine::general_purpose::*;
    let clean: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    for eng in [&STANDARD, &STANDARD_NO_PAD, &URL_SAFE, &URL_SAFE_NO_PAD] {
        if let Ok(v) = eng.decode(clean.as_bytes()) {
            return Some(v);
        }
    }
    let trimmed = clean.trim_end_matches('=');
    STANDARD_NO_PAD
        .decode(trimmed)
        .or_else(|_| URL_SAFE_NO_PAD.decode(trimmed))
        .ok()
}

fn header_text(v: &str) -> String {
    if let Some(b) = v.strip_prefix("base64:") {
        b64_any(b)
            .and_then(|x| String::from_utf8(x).ok())
            .unwrap_or_default()
    } else {
        v.to_string()
    }
}

pub fn fetch(url: &str, hwid: &str) -> Result<Subscription, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(20))
        .build();
    // Some panels reject unknown clients; try a couple of well-known User-Agents.
    let mut last_err = String::new();
    for ua in ["v2rayN/7.10", "sing-box/1.14", "Pulse/0.1"] {
        let resp = agent
            .get(url)
            .set("User-Agent", ua)
            .set("x-hwid", hwid)
            .set("x-device-os", "Windows")
            .set("x-ver-os", "11")
            .set("x-device-model", "PC")
            .call();
        match resp {
            Ok(r) => {
                let mut info = SubInfo::default();
                for (k, dst) in [
                    ("profile-title", &mut info.title),
                    ("announce", &mut info.announce),
                    ("sub-info-text", &mut info.info_text),
                    ("support-url", &mut info.support_url),
                ] {
                    if let Some(v) = r.header(k) {
                        *dst = header_text(v);
                    }
                }
                if let Some(ui) = r.header("subscription-userinfo") {
                    let mut m = HashMap::new();
                    for part in ui.split(';') {
                        if let Some((k, v)) = part.trim().split_once('=') {
                            m.insert(k.trim().to_string(), v.trim().parse::<u64>().unwrap_or(0));
                        }
                    }
                    info.used = m.get("upload").copied().unwrap_or(0)
                        + m.get("download").copied().unwrap_or(0);
                    info.total = m.get("total").copied().unwrap_or(0);
                    info.expire = m.get("expire").copied().unwrap_or(0);
                }
                let body = r.into_string().map_err(|e| e.to_string())?;
                let nodes = parse_body(&body);
                if nodes.is_empty() {
                    last_err = "Подписка пустая или формат не поддерживается".into();
                    continue;
                }
                if info.title.is_empty() {
                    info.title = "Подписка".into();
                }
                return Ok(Subscription { info, nodes });
            }
            Err(ureq::Error::Status(code, _)) => {
                last_err = match code {
                    403 | 429 => format!("HTTP {code}: возможно, превышен лимит устройств — сбросьте устройства в боте"),
                    404 => "HTTP 404: подписка не найдена (ключ неверный или удалён)".into(),
                    _ => format!("HTTP {code}"),
                };
            }
            Err(e) => last_err = e.to_string(),
        }
    }
    Err(last_err)
}

pub fn parse_body(body: &str) -> Vec<Node> {
    let text = if body.contains("://") {
        body.to_string()
    } else {
        b64_any(body)
            .and_then(|b| String::from_utf8(b).ok())
            .unwrap_or_default()
    };
    text.lines().filter_map(|l| parse_link(l.trim())).collect()
}

fn pct(s: &str) -> String {
    percent_encoding::percent_decode_str(s)
        .decode_utf8_lossy()
        .to_string()
}

struct Url<'a> {
    user: String,
    host: String,
    port: u16,
    query: HashMap<String, String>,
    name: String,
    _raw: &'a str,
}

fn split_url(link: &str) -> Option<Url<'_>> {
    let (_, rest) = link.split_once("://")?;
    let (rest, frag) = rest.split_once('#').unwrap_or((rest, ""));
    let (rest, query) = rest.split_once('?').unwrap_or((rest, ""));
    let rest = rest.trim_end_matches('/');
    let (user, hostport) = rest.rsplit_once('@').unwrap_or(("", rest));
    let (host, port) = if let Some(h) = hostport.strip_prefix('[') {
        let (h, p) = h.split_once(']')?;
        (h.to_string(), p.trim_start_matches(':'))
    } else {
        let (h, p) = hostport.rsplit_once(':')?;
        (h.to_string(), p)
    };
    // "443,8443-8500" style multi-port → take the first.
    let port: u16 = port
        .split([',', '-'])
        .next()?
        .parse()
        .ok()?;
    let mut q = HashMap::new();
    for kv in query.split('&') {
        if let Some((k, v)) = kv.split_once('=') {
            q.insert(k.to_string(), pct(v));
        }
    }
    Some(Url {
        user: pct(user),
        host,
        port,
        query: q,
        name: pct(frag),
        _raw: link,
    })
}

/// Turns "🇩🇪 🎮 ⚡️ Германия | Hysteria2" into ("Германия | Hysteria2", "DE").
pub fn clean_name(raw: &str) -> (String, String) {
    let chars: Vec<char> = raw.chars().collect();
    let mut cc = String::new();
    for w in chars.windows(2) {
        let ri = |c: char| (0x1F1E6..=0x1F1FF).contains(&(c as u32));
        if ri(w[0]) && ri(w[1]) {
            cc = [w[0], w[1]]
                .iter()
                .map(|&c| char::from_u32(c as u32 - 0x1F1E6 + 'A' as u32).unwrap())
                .collect();
            break;
        }
    }
    let kept: String = chars
        .iter()
        .map(|&c| {
            if c.is_alphanumeric() || " ,.-_#|()/:+&'".contains(c) {
                c
            } else {
                ' '
            }
        })
        .collect();
    let mut name = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    name = name.trim_matches(|c: char| c == '|' || c == ' ').to_string();
    if name.is_empty() {
        name = "Сервер".into();
    }
    (name, cc)
}

fn tls_block(q: &HashMap<String, String>, host: &str, default_alpn: Option<&str>) -> Value {
    let sni = q
        .get("sni")
        .or_else(|| q.get("peer"))
        .filter(|s| !s.is_empty())
        .cloned()
        .or_else(|| q.get("host").filter(|s| !s.is_empty()).cloned())
        .unwrap_or_else(|| host.to_string());
    let mut tls = json!({ "enabled": true, "server_name": sni });
    let insecure = matches!(
        q.get("insecure").or_else(|| q.get("allowInsecure")).map(|s| s.as_str()),
        Some("1") | Some("true")
    );
    if insecure {
        tls["insecure"] = json!(true);
    }
    let alpn = q
        .get("alpn")
        .filter(|s| !s.is_empty())
        .cloned()
        .or(default_alpn.map(String::from));
    if let Some(a) = alpn {
        tls["alpn"] = json!(a.split(',').collect::<Vec<_>>());
    }
    let fp = q.get("fp").filter(|s| !s.is_empty()).cloned();
    let reality = q.get("security").map(|s| s.as_str()) == Some("reality");
    if fp.is_some() || reality {
        tls["utls"] = json!({ "enabled": true, "fingerprint": fp.unwrap_or_else(|| "chrome".into()) });
    }
    if reality {
        tls["reality"] = json!({
            "enabled": true,
            "public_key": q.get("pbk").cloned().unwrap_or_default(),
            "short_id": q.get("sid").cloned().unwrap_or_default(),
        });
    }
    tls
}

fn transport(q: &HashMap<String, String>) -> Option<Value> {
    let get = |k: &str| q.get(k).cloned().unwrap_or_default();
    match q.get("type").map(|s| s.as_str()).unwrap_or("tcp") {
        "ws" => {
            let mut t = json!({ "type": "ws", "path": if get("path").is_empty() { "/".into() } else { get("path") } });
            if !get("host").is_empty() {
                t["headers"] = json!({ "Host": get("host") });
            }
            Some(t)
        }
        "grpc" => Some(json!({ "type": "grpc", "service_name": get("serviceName") })),
        "httpupgrade" => Some(json!({ "type": "httpupgrade", "path": get("path"), "host": get("host") })),
        "http" | "h2" => Some(json!({ "type": "http", "path": get("path"),
            "host": if get("host").is_empty() { json!([]) } else { json!([get("host")]) } })),
        _ => None,
    }
}

fn xray_xhttp_vless(u: &Url) -> Value {
    let q = &u.query;
    let get = |k: &str| q.get(k).cloned().unwrap_or_default();
    let mut xhttp = json!({ "path": get("path"), "host": get("host"), "mode": if get("mode").is_empty() { "auto".into() } else { get("mode") } });
    if let Ok(extra) = serde_json::from_str::<Value>(&get("extra")) {
        xhttp["extra"] = extra;
    }
    let security = if get("security").is_empty() { "none".to_string() } else { get("security") };
    let mut stream = json!({ "network": "xhttp", "security": security, "xhttpSettings": xhttp });
    let sni = if get("sni").is_empty() { u.host.clone() } else { get("sni") };
    let fp = if get("fp").is_empty() { "chrome".into() } else { get("fp") };
    match security.as_str() {
        "tls" => {
            let mut t = json!({ "serverName": sni, "fingerprint": fp });
            if !get("alpn").is_empty() {
                t["alpn"] = json!(get("alpn").split(',').collect::<Vec<_>>());
            }
            stream["tlsSettings"] = t;
        }
        "reality" => {
            stream["realitySettings"] = json!({ "serverName": sni, "fingerprint": fp,
                "publicKey": get("pbk"), "shortId": get("sid"), "spiderX": get("spx") });
        }
        _ => {}
    }
    json!({
        "protocol": "vless",
        "settings": { "vnext": [{ "address": u.host, "port": u.port,
            "users": [{ "id": u.user, "encryption": if get("encryption").is_empty() { "none".into() } else { get("encryption") }, "flow": get("flow") }] }] },
        "streamSettings": stream
    })
}

pub fn parse_link(link: &str) -> Option<Node> {
    let scheme = link.split("://").next()?.to_ascii_lowercase();
    if scheme == "vmess" {
        return parse_vmess(link);
    }
    if scheme == "ss" {
        return parse_ss(link);
    }
    let u = split_url(link)?;
    let q = &u.query;
    let (name, country) = clean_name(&u.name);
    let security = q.get("security").map(|s| s.as_str()).unwrap_or("");
    let (proto, ob) = match scheme.as_str() {
        "vless" => {
            if q.get("type").map(|s| s.as_str()) == Some("xhttp") {
                ("XHTTP".to_string(), Outbound::Xray(xray_xhttp_vless(&u)))
            } else {
                let mut o = json!({ "type": "vless", "server": u.host, "server_port": u.port, "uuid": u.user });
                if let Some(f) = q.get("flow").filter(|f| !f.is_empty()) {
                    o["flow"] = json!(f);
                }
                if security == "tls" || security == "reality" {
                    o["tls"] = tls_block(q, &u.host, None);
                }
                if let Some(t) = transport(q) {
                    o["transport"] = t;
                }
                let label = match (security, q.get("type").map(|s| s.as_str()).unwrap_or("tcp")) {
                    ("reality", _) => "Reality".to_string(),
                    (_, "tcp") => "VLESS".to_string(),
                    (_, t) => format!("VLESS {}", t.to_uppercase()),
                };
                (label, Outbound::SingBox(o))
            }
        }
        "hysteria2" | "hy2" => {
            let mut o = json!({ "type": "hysteria2", "server": u.host, "server_port": u.port,
                "password": u.user, "tls": tls_block(q, &u.host, Some("h3")) });
            if q.get("obfs").map(|s| s.as_str()) == Some("salamander") {
                o["obfs"] = json!({ "type": "salamander", "password": q.get("obfs-password").cloned().unwrap_or_default() });
            }
            ("Hysteria2".to_string(), Outbound::SingBox(o))
        }
        "trojan" => {
            let mut o = json!({ "type": "trojan", "server": u.host, "server_port": u.port,
                "password": u.user, "tls": tls_block(q, &u.host, None) });
            if security == "none" {
                o.as_object_mut()?.remove("tls");
            }
            if let Some(t) = transport(q) {
                o["transport"] = t;
            }
            ("Trojan".to_string(), Outbound::SingBox(o))
        }
        "tuic" => {
            let (uuid, pass) = u.user.split_once(':').unwrap_or((&u.user, ""));
            let o = json!({ "type": "tuic", "server": u.host, "server_port": u.port, "uuid": uuid, "password": pass,
                "congestion_control": q.get("congestion_control").cloned().unwrap_or_else(|| "bbr".into()),
                "tls": tls_block(q, &u.host, Some("h3")) });
            ("TUIC".to_string(), Outbound::SingBox(o))
        }
        _ => return None,
    };
    let name = strip_proto_suffix(&name);
    Some(Node { name, country, proto, host: u.host.clone(), port: u.port, ob })
}

/// "Германия | Hysteria2" → "Германия": the protocol is shown separately.
pub fn strip_proto_suffix(name: &str) -> String {
    const P: [&str; 10] = ["hysteria", "hy2", "reality", "vless", "xhttp", "trojan", "tuic", "vmess", "shadowsocks", "grpc"];
    let mut parts: Vec<&str> = name.split('|').map(str::trim).collect();
    while parts.len() > 1 {
        let last = parts[parts.len() - 1].to_lowercase();
        if P.iter().any(|p| last.contains(p)) {
            parts.pop();
        } else {
            break;
        }
    }
    parts.join(" | ")
}

fn parse_vmess(link: &str) -> Option<Node> {
    let raw = link.split_once("://")?.1;
    let v: Value = serde_json::from_slice(&b64_any(raw)?).ok()?;
    let s = |k: &str| match &v[k] {
        Value::String(x) => x.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    let host = s("add");
    let port: u16 = s("port").parse().ok()?;
    let mut q = HashMap::new();
    q.insert("type".into(), s("net"));
    q.insert("path".into(), s("path"));
    q.insert("host".into(), s("host"));
    q.insert("serviceName".into(), s("path"));
    q.insert("sni".into(), s("sni"));
    q.insert("fp".into(), s("fp"));
    q.insert("alpn".into(), s("alpn"));
    let mut o = json!({ "type": "vmess", "server": host, "server_port": port, "uuid": s("id"),
        "security": if s("scy").is_empty() { "auto".into() } else { s("scy") },
        "alter_id": s("aid").parse::<u32>().unwrap_or(0) });
    if s("tls") == "tls" {
        o["tls"] = tls_block(&q, &host, None);
    }
    if let Some(t) = transport(&q) {
        o["transport"] = t;
    }
    let (name, country) = clean_name(&s("ps"));
    Some(Node { name, country, proto: "VMess".into(), host, port, ob: Outbound::SingBox(o) })
}

fn parse_ss(link: &str) -> Option<Node> {
    let raw = link.split_once("://")?.1;
    let (raw, frag) = raw.split_once('#').unwrap_or((raw, ""));
    let raw = raw.split('?').next()?.trim_end_matches('/');
    let (method, pass, host, port) = if let Some((user, hp)) = raw.rsplit_once('@') {
        let user = String::from_utf8(b64_any(user).unwrap_or_else(|| pct(user).into_bytes())).ok()?;
        let (m, p) = user.split_once(':')?;
        let (h, po) = hp.rsplit_once(':')?;
        (m.to_string(), p.to_string(), h.trim_matches(['[', ']']).to_string(), po.parse().ok()?)
    } else {
        let dec = String::from_utf8(b64_any(raw)?).ok()?;
        let (mp, hp) = dec.rsplit_once('@')?;
        let (m, p) = mp.split_once(':')?;
        let (h, po) = hp.rsplit_once(':')?;
        (m.to_string(), p.to_string(), h.to_string(), po.parse().ok()?)
    };
    let (name, country) = clean_name(&pct(frag));
    let o = json!({ "type": "shadowsocks", "server": host, "server_port": port, "method": method, "password": pass });
    Some(Node { name, country, proto: "SS".into(), host, port, ob: Outbound::SingBox(o) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(clean_name("🇩🇪 🎮 ⚡️ ⭐️ Германия | Hysteria2"), ("Германия | Hysteria2".into(), "DE".into()));
        assert_eq!(clean_name("📄 LTE | Авто ⚡️").0, "LTE | Авто");
    }

    #[test]
    fn hy2() {
        let n = parse_link("hysteria2://pw@1.2.3.4:8443/?insecure=0&sni=a.b&alpn=h3&obfs=salamander&obfs-password=x#%F0%9F%87%A9%F0%9F%87%AA%20DE").unwrap();
        let Outbound::SingBox(o) = n.ob else { panic!() };
        assert_eq!(o["obfs"]["password"], "x");
        assert_eq!(o["server_port"], 8443);
        assert_eq!(n.country, "DE");
    }

    #[test]
    fn reality() {
        let n = parse_link("vless://id@1.2.3.4:443?security=reality&type=tcp&flow=xtls-rprx-vision&sni=x.com&fp=firefox&pbk=KEY&sid=ab#n").unwrap();
        let Outbound::SingBox(o) = n.ob else { panic!() };
        assert_eq!(o["tls"]["reality"]["public_key"], "KEY");
        assert_eq!(o["tls"]["utls"]["fingerprint"], "firefox");
        assert!(o.get("transport").is_none());
    }

    #[test]
    fn xhttp() {
        let n = parse_link("vless://id@h.com:443?security=tls&type=xhttp&path=%2Fp&mode=packet-up&extra=%7B%22a%22%3A1%7D&sni=h.com&fp=firefox#x").unwrap();
        let Outbound::Xray(o) = n.ob else { panic!() };
        assert_eq!(o["streamSettings"]["xhttpSettings"]["extra"]["a"], 1);
    }
}

#[cfg(test)]
mod name_tests {
    use super::strip_proto_suffix;
    #[test]
    fn strips_proto() {
        assert_eq!(strip_proto_suffix("Германия | Hysteria2"), "Германия");
        assert_eq!(strip_proto_suffix("LTE | Авто"), "LTE | Авто");
        assert_eq!(strip_proto_suffix("Финляндия | Reality | XHTTP"), "Финляндия");
    }
}
