pub mod config;
pub mod settings;
pub mod sub;

pub use config::{singbox_config, xray_config, BuildOpts, NetOpts, Platform, DNS_PRESETS, RULE_SETS};
pub use settings::{AppsMode, ModePref, Routing, Settings, SortMode, ROUTING_PREFIX};
pub use sub::{fetch, Node, Outbound, SubInfo, Subscription};

/// Stable per-device id sent as `x-hwid` (used by panels for device limits).
pub fn hwid_from(seed: &str) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(format!("pulse:{seed}").as_bytes());
    h.iter().take(16).map(|b| format!("{b:02x}")).collect()
}
