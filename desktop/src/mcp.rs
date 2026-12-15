//! `pulse --mcp`: a Model Context Protocol server on stdin/stdout, so Claude Code, Codex and other
//! agents can read logs, change settings and check configs. See docs/AI.md.
//!
//! Secrets never leave through here: subscription links are hidden, server addresses and keys
//! in configs are masked, URLs in logs are cut.

use crate::engine;
use pulse_core::{Routing, Settings};
use serde_json::{json, Map, Value};
use std::io::{BufRead, Write};

const INSTRUCTIONS: &str = "Pulse — VPN-клиент (sing-box + Xray) для Windows. Через эти инструменты можно смотреть \
состояние и логи, менять настройки (окно Pulse подхватит их за ~2 секунды и само переподключится), \
смотреть список серверов и проверять конфиг ядра. Ссылки подписок и ключи серверов скрыты намеренно — не пытайся их получить.";

pub fn run() {
    crate::log::init();
    log!("mcp: started");
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<Value>(&line) else {
            send(&mut out, json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "parse error"}}));
            continue;
        };
        let id = req.get("id").cloned();
        let method = req["method"].as_str().unwrap_or("");
        let params = req.get("params").cloned().unwrap_or(json!({}));
        let result = match method {
            "initialize" => Ok(json!({
                "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "pulse", "version": env!("CARGO_PKG_VERSION") },
                "instructions": INSTRUCTIONS,
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools() })),
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                log!("mcp: {name}");
                let (text, err) = match call(name, &args) {
                    Ok(t) => (t, false),
                    Err(e) => (e, true),
                };
                Ok(json!({ "content": [{ "type": "text", "text": text }], "isError": err }))
            }
            m if m.starts_with("notifications/") => continue,
            _ => Err(json!({"code": -32601, "message": format!("unknown method {method}")})),
        };
        let Some(id) = id else { continue };
        let msg = match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": e}),
        };
        send(&mut out, msg);
    }
    log!("mcp: stdin closed");
}

fn send(out: &mut std::io::Stdout, v: Value) {
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

fn tool(name: &str, desc: &str, props: Value, required: &[&str]) -> Value {
    json!({ "name": name, "description": desc,
        "inputSchema": { "type": "object", "properties": props, "required": required } })
}

fn tools() -> Vec<Value> {
    vec![
        tool("status", "Версия, режим, служба Pulse, число подписок/серверов, последние ошибки из лога.", json!({}), &[]),
        tool(
            "logs",
            "Хвост лога. source: app (окно), service (служба, нужен доступ), core (sing-box). URL вырезаны.",
            json!({ "source": { "type": "string", "enum": ["app", "service", "core"] },
                    "lines": { "type": "integer", "minimum": 1, "maximum": 2000 },
                    "grep": { "type": "string", "description": "оставить строки, содержащие текст" } }),
            &[],
        ),
        tool("get_settings", "Все настройки (settings.json). Ссылки подписок скрыты.", json!({}), &[]),
        tool(
            "set_settings",
            "Изменить настройки: changes = объект с полями из get_settings. Окно применит их само. \
             Поля подписок (sub_url, extra_subs) менять нельзя.",
            json!({ "changes": { "type": "object" } }),
            &["changes"],
        ),
        tool(
            "list_servers",
            "Серверы из подписок: индекс, подписка, имя, страна, протокол, LTE (обход белых списков), избранное. Без адресов.",
            json!({ "filter": { "type": "string", "description": "подстрока имени/страны/протокола" } }),
            &[],
        ),
        tool(
            "check_config",
            "Собрать конфиг sing-box из текущих настроек и проверить его ядром (sing-box check). \
             show=true вернёт сам конфиг с замаскированными адресами и ключами.",
            json!({ "mode": { "type": "string", "enum": ["tun", "proxy"] }, "show": { "type": "boolean" } }),
            &[],
        ),
        tool("edit_app","Изменить список процессов маршрута",json!({"process":{"type":"string"},"enabled":{"type":"boolean"}}), &["process", "enabled"]),
        tool("favorite","Изменить избранное по id сервера",json!({"id":{"type":"string"},"enabled":{"type":"boolean"}}), &["id", "enabled"]),
        tool("select_server","Выбрать id сервера или auto",json!({"id":{"type":"string"}}), &["id"]),
        tool("list_subscriptions","Список id подписок",json!({}), &[]),
        tool("add_subscription","Добавить подписку HTTPS",json!({"url":{"type":"string"}}), &["url"]),
        tool("remove_subscription","Удалить подписку",json!({"id":{"type":"string"}}), &["id"]),
        tool("export_routing", "Маршруты (приложения, RU напрямую, реклама, LAN, DNS) ссылкой pulse://routing/…", json!({}), &[]),
        tool(
            "import_routing",
            "Применить маршруты из ссылки pulse://routing/… или JSON.",
            json!({ "link": { "type": "string" } }),
            &["link"],
        ),
    ]
}

fn call(name: &str, a: &Value) -> Result<String, String> {
    match name {
        "edit_app" | "favorite" | "select_server" | "list_subscriptions" | "add_subscription" | "remove_subscription" => edit(name,a),
        "status" => status(),
        "logs" => logs(a["source"].as_str().unwrap_or("app"), a["lines"].as_u64().unwrap_or(200) as usize, a["grep"].as_str()),
        "get_settings" => Ok(pretty(&public_settings(&read_settings()?))),
        "set_settings" => set_settings(&a["changes"]),
        "list_servers" => list_servers(a["filter"].as_str()),
        "check_config" => check_config(a["mode"].as_str() == Some("tun"), a["show"].as_bool().unwrap_or(false)),
        "export_routing" => Ok(Routing::of(&read_settings()?).export()),
        "import_routing" => {
            let r = Routing::import(a["link"].as_str().unwrap_or(""))?;
            let mut s = read_settings()?;
            r.apply(&mut s);
            write_settings(&s)?;
            Ok("Маршруты применены".into())
        }
        _ => Err(format!("нет инструмента {name}")),
    }
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

fn public_settings(s: &Settings) -> Value {
    let mut v = serde_json::to_value(s).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.remove("app_paths");
        o.insert("selected".into(), json!(if s.selected.is_empty() {String::new()} else {opaque(&s.selected)}));
        o.insert("favorites".into(), json!(s.favorites.iter().map(|k| opaque(k)).collect::<Vec<_>>()));
        let n = s.extra_subs.len() + usize::from(!s.sub_url.is_empty());
        o.insert("sub_url".into(), json!(if s.sub_url.is_empty() { "" } else { "<скрыто>" }));
        o.insert("extra_subs".into(), json!(format!("<скрыто: {} шт.>", s.extra_subs.len())));
        o.insert("subscriptions".into(), json!(n));
    }
    v
}

fn opaque(key: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(key.as_bytes()))[..24].to_owned()
}

pub(crate) fn read_settings() -> Result<Settings, String> {
    match std::fs::read(crate::settings_path()) {
        Ok(b) => serde_json::from_slice(&b).map_err(|_| "Повреждён settings.json".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(e) => Err(e.to_string()),
    }
}

fn edit(name: &str, a: &Value) -> Result<String, String> {
    let mut s = read_settings()?;
    let before = serde_json::to_value(&s).unwrap();
    let id = a["id"].as_str().unwrap_or("");
    let enabled = || a["enabled"].as_bool().ok_or("Нужен enabled");
    let mut urls: Vec<_> = std::iter::once(&s.sub_url).chain(&s.extra_subs).filter(|u| !u.is_empty()).cloned().collect();
    match name {
        "list_subscriptions" => return Ok(pretty(&json!(urls.iter().map(|u| opaque(u)).collect::<Vec<_>>()))),
        "add_subscription" | "remove_subscription" => {
            if name == "add_subscription" {
                let url = a["url"].as_str().unwrap_or("").trim();
                if !url.starts_with("https://") || url.len()>8192 || !crate::looks_like_sub(url) || url[8..].starts_with('/') || url.len()==8 || url.contains(char::is_control) {return Err("Нужна HTTPS ссылка".into())}
                if !urls.iter().any(|u| u==url) {urls.push(url.to_owned());}
            } else {
                let i = urls.iter().position(|u| opaque(u)==id).ok_or("Нет подписки")?;
                urls.remove(i);
            }
            let mut it = urls.into_iter();
            s.sub_url = it.next().unwrap_or_default();
            s.extra_subs = it.collect();
            s.folded_subs.clear();
            if s.sub_url.is_empty() {s.selected.clear(); s.auto_server=true;}
        }
        "edit_app" => {
            let item = a["process"].as_str().unwrap_or("").trim();
            if !item.to_lowercase().ends_with(".exe") || item.len() <= 4 || item.len()>255 || item.contains(['/', '\\', ':', '*','?']) || item.contains(char::is_control) {return Err("Нужно имя процесса .exe".into())}
            s.apps.retain(|v| !v.eq_ignore_ascii_case(item));
            if enabled()? {s.apps.push(item.to_owned());}
        }
        "select_server" if id=="auto" => {s.selected.clear(); s.auto_server=true;}
        "select_server" | "favorite" => {
            let key = if name=="favorite" && !enabled()? {
                s.favorites.iter().find(|k| opaque(k)==id).cloned()
            } else {
                fetch_all(&s).into_iter().filter_map(|(_,r)| r.ok()).flat_map(|sub| sub.nodes).map(|n| n.key()).find(|k| opaque(k)==id)
            }.ok_or("Нет сервера")?;
            if name=="favorite" {
                s.favorites.retain(|v| v!=&key);
                if enabled()? {s.favorites.push(key);}
            } else {s.selected=key; s.auto_server=false;}
        }
        _ => return Err("Неизвестная команда".into()),
    }
    if before != serde_json::to_value(read_settings()?).unwrap() {return Err("Настройки изменились, повторите".into())}
    s.sanitize();
    write_settings(&s)?;
    log!("mcp: {}", name);
    Ok("Сохранено".into())
}

fn write_settings(s: &Settings) -> Result<(), String> {
    let b = serde_json::to_vec_pretty(s).map_err(|e| e.to_string())?;
    let path = crate::settings_path();
    let tmp = path.with_extension(format!("{}.tmp",std::process::id()));
    std::fs::write(&tmp, b).and_then(|_| std::fs::rename(&tmp,path)).map_err(|e| {let _ = std::fs::remove_file(tmp); e.to_string()})
}

fn set_settings(changes: &Value) -> Result<String, String> {
    let ch = changes.as_object().ok_or("changes должен быть объектом")?;
    let s = read_settings()?;
    let mut v = serde_json::to_value(&s).map_err(|e| e.to_string())?;
    let obj: &mut Map<String, Value> = v.as_object_mut().ok_or("bad settings")?;
    let mut done = vec![];
    for (k, val) in ch {
        if matches!(k.as_str(), "sub_url" | "extra_subs" | "subscriptions" | "selected" | "favorites" | "app_paths") {
            return Err(format!("{k}: используйте отдельную команду или окно Pulse"));
        }
        if !obj.contains_key(k) {
            return Err(format!("нет настройки {k}"));
        }
        obj.insert(k.clone(), val.clone());
        done.push(k.clone());
    }
    let mut new: Settings = serde_json::from_value(v).map_err(|e| format!("неверное значение: {e}"))?;
    new.sanitize();
    write_settings(&new)?;
    log!("mcp: settings changed: {}", done.join(", "));
    Ok(format!("Изменено: {}. Окно Pulse применит за ~2 с.", done.join(", ")))
}

/// Cut anything URL-like (subscription links can show up in error texts).
fn scrub(s: &str) -> String {
    s.split_inclusive(char::is_whitespace)
        .map(|w| if w.contains("://") { "<url> " } else { w })
        .collect()
}

fn logs(source: &str, n: usize, grep: Option<&str>) -> Result<String, String> {
    let dd = engine::data_dir();
    let path = match source {
        "service" => engine::core_dir().parent().map(|p| p.join("data").join("pulse-service.log")).unwrap_or_default(),
        "core" => dd.join("sing-box-main.log"),
        _ => crate::log::file(),
    };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let lines: Vec<&str> = text.lines().filter(|l| grep.is_none_or(|g| l.contains(g))).collect();
    let tail = &lines[lines.len().saturating_sub(n.clamp(1, 2000))..];
    Ok(scrub(&tail.join("\n")))
}

fn status() -> Result<String, String> {
    let s = read_settings()?;
    let running = engine::processes().iter().filter(|(p, _)| p.eq_ignore_ascii_case("pulse.exe")).count();
    let errors: Vec<String> = logs("app", 400, None)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.contains("failed") || l.contains("error") || l.contains("Ошибка") || l.contains("Мешает"))
        .map(str::to_string)
        .collect();
    let recent = &errors[errors.len().saturating_sub(8)..];
    Ok(pretty(&json!({
        "version": env!("CARGO_PKG_VERSION"),
        "window_running": running > 1, // this process is one of them
        "service": format!("{:?}", crate::service::state()),
        "admin": engine::is_admin(),
        "mode": format!("{:?}", s.mode),
        "auto_server": s.auto_server,
        "subscriptions": s.extra_subs.len() + usize::from(!s.sub_url.is_empty()),
        "data_dir": engine::data_dir(),
        "recent_errors": recent,
    })))
}

pub(crate) fn fetch_all(s: &Settings) -> Vec<(usize, Result<pulse_core::Subscription, String>)> {
    let hwid = engine::hwid();
    let urls: Vec<String> = std::iter::once(s.sub_url.clone()).chain(s.extra_subs.iter().cloned()).filter(|u| !u.is_empty()).collect();
    std::thread::scope(|sc| {
        let hs: Vec<_> = urls.iter().map(|u| sc.spawn(|| pulse_core::fetch(u, &hwid))).collect();
        hs.into_iter().enumerate().map(|(k, h)| (k, h.join().unwrap_or_else(|_| Err("сбой".into())))).collect()
    })
}

fn list_servers(filter: Option<&str>) -> Result<String, String> {
    let s = read_settings()?;
    if s.sub_url.is_empty() {
        return Err("Подписка не добавлена".into());
    }
    let q = filter.unwrap_or("").to_lowercase();
    let mut out = vec![];
    let mut i = 0;
    for (k, r) in fetch_all(&s) {
        match r {
            Ok(sub) => {
                let title = if sub.info.title.is_empty() { format!("Подписка {}", k + 1) } else { sub.info.title.clone() };
                for n in sub.nodes {
                    let hay = format!("{} {} {}", n.name, n.country, n.proto).to_lowercase();
                    if q.is_empty() || hay.contains(&q) {
                        out.push(json!({ "id": opaque(&n.key()), "index": i, "subscription": title, "name": n.name, "country": n.country,
                            "proto": n.proto, "lte": crate::ui::is_lte(&n.name), "favorite": s.favorites.contains(&n.key()) }));
                    }
                    i += 1;
                }
            }
            Err(e) => out.push(json!({ "subscription": k + 1, "error": scrub(&e) })),
        }
    }
    Ok(pretty(&json!(out)))
}

/// Mask addresses and credentials anywhere in a core config.
fn mask(v: &mut Value) {
    const SECRET: [&str; 18] = [
        "server", "uuid", "password", "private_key", "public_key", "short_id", "pre_shared_key",
        "auth_str", "address", "id", "username", "obfs_password", "server_name","path","host","headers","token","auth",
    ];
    match v {
        Value::Object(o) => {
            for (k, x) in o.iter_mut() {
                if SECRET.contains(&k.as_str()) {
                    *x = json!("***");
                } else {
                    mask(x);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(mask),
        _ => {}
    }
}

fn check_config(tun: bool, show: bool) -> Result<String, String> {
    let s = read_settings()?;
    let nodes: Vec<pulse_core::Node> = fetch_all(&s).into_iter().filter_map(|(_, r)| r.ok()).flat_map(|x| x.nodes).collect();
    if nodes.is_empty() {
        return Err("Нет серверов (подписка не загрузилась)".into());
    }
    let mut net = pulse_core::NetOpts::from(&s);
    net.rules_dir = Some(engine::rules_dir().to_string_lossy().into_owned());
    let opts = pulse_core::BuildOpts {
        platform: pulse_core::Platform::Desktop,
        tun,
        mixed_port: Some(s.proxy_port),
        system_proxy: !tun,
        selected: nodes.iter().position(|n| n.key() == s.selected).unwrap_or(0),
        auto: s.auto_server,
        bypass_lan: s.bypass_lan,
        api_port: 9090,
        api_secret: "check".into(),
        xray_base_port: 20800,
        direct_processes: vec!["xray.exe".into(), "sing-box.exe".into()],
        prefer: vec![],
        net,
    };
    let mut cfg = pulse_core::singbox_config(&nodes, &opts);
    let sb = engine::core_dir().join("sing-box.exe");
    let verdict = if sb.exists() {
        let path = std::env::temp_dir().join(format!("pulse-check-{}.json", std::process::id()));
        std::fs::write(&path, serde_json::to_vec(&cfg).unwrap_or_default()).map_err(|e| e.to_string())?;
        let mut cmd = std::process::Command::new(&sb);
        cmd.args(["check", "-c"]).arg(&path).arg("-D").arg(engine::data_dir());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let o = cmd.output();
        let _ = std::fs::remove_file(&path); // holds server credentials
        match o {
            Ok(o) if o.status.success() => "sing-box check: OK".to_string(),
            Ok(o) => format!("sing-box check: ошибка\n{}", scrub(&String::from_utf8_lossy(&o.stderr))),
            Err(e) => format!("не удалось запустить sing-box: {e}"),
        }
    } else {
        format!("ядро не найдено ({}), проверка пропущена", sb.display())
    };
    let ob = cfg["outbounds"].as_array().map_or(0, |a| a.len());
    let rules = cfg["route"]["rules"].as_array().map_or(0, |a| a.len());
    let mut out = format!("{verdict}\nрежим: {}, outbounds: {ob}, правил маршрутизации: {rules}", if tun { "TUN" } else { "прокси" });
    if show {
        mask(&mut cfg);
        out += "\n\n";
        out += &pretty(&cfg);
    }
    Ok(out)
}
