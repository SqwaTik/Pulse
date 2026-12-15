//! Android launches this packaged helper with private pipes for the subscription and config.
use pulse_core::{
    config::usable, singbox_config, sub::parse_body, BuildOpts, NetOpts, Platform, Settings,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct Request {
    body: String,
    #[serde(default)]
    extra: Vec<String>,
    #[serde(default)]
    prefer: Vec<String>,
    settings: Settings,
    rules_dir: String,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut req: Request = serde_json::from_reader(std::io::stdin().lock())?;
    req.settings.sanitize();
    let mut nodes = parse_body(&req.body);
    for body in req.extra {
        nodes.extend(parse_body(&body));
    }
    let mut keys = std::collections::HashSet::new();
    nodes.retain(|n| keys.insert(n.key()));
    let total = nodes.len();
    nodes.retain(|n| usable(n, Platform::Android));
    if nodes.is_empty() {
        return Err("No compatible nodes".into());
    }
    let mut net = NetOpts::from(&req.settings);
    net.mtu = net.mtu.min(1500);
    net.tun_stack = "gvisor".into();
    net.rules_dir = Some(req.rules_dir);
    let selected = nodes.iter().position(|n| n.key() == req.settings.selected);
    let opts = BuildOpts {
        platform: Platform::Android,
        tun: true,
        mixed_port: None,
        system_proxy: false,
        selected: selected.unwrap_or(0),
        auto: selected.is_none(),
        bypass_lan: req.settings.bypass_lan,
        api_port: 0,
        api_secret: String::new(),
        xray_base_port: 0,
        direct_processes: vec![],
        prefer: req.prefer.iter().take(25).filter_map(|key| nodes.iter().position(|n| n.key() == *key)).collect(),
        net,
    };
    let mut config = singbox_config(&nodes, &opts);
    config.as_object_mut().unwrap().remove("experimental");
    if let Some(groups) = config["outbounds"].as_array_mut() {
        for group in groups.iter_mut().filter(|g| g["type"] == "urltest") {
            group["interval"] = json!("3m");
        }
    }
    let list: Vec<_> = nodes.iter().map(|n| json!({
        "name": n.name, "country": n.country, "proto": n.proto, "key": n.key(), "host": n.host, "port": n.port
    })).collect();
    serde_json::to_writer(
        std::io::stdout().lock(),
        &json!({
            "nodes": list, "config": config, "skipped": total - nodes.len()
        }),
    )?;
    Ok(())
}
