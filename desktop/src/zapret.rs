//! Explicit one-shot update of zapret's user IP exclusions. Never change its services or scripts.
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    net::{IpAddr, ToSocketAddrs},
    path::PathBuf,
};

fn additions(old: &str, ips: BTreeSet<IpAddr>) -> Vec<String> {
    let existing: BTreeSet<_> = old
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    ips.into_iter()
        .filter_map(|ip| {
            if ip.is_unspecified() || ip.is_multicast() || ip.is_loopback() {
                return None;
            }
            let cidr = format!("{ip}/{}", if ip.is_ipv4() { 32 } else { 128 });
            (!existing.contains(cidr.as_str()) && !existing.contains(ip.to_string().as_str()))
                .then_some(cidr)
        })
        .collect()
}

pub fn sync() -> Result<usize, Box<dyn std::error::Error>> {
    let root = PathBuf::from(
        std::env::args_os()
            .nth(2)
            .ok_or("Pass the zapret directory")?,
    );
    let path = root.join("lists/ipset-exclude-user.txt");
    if !root.join("bin/winws2.exe").is_file() || path.symlink_metadata()?.is_symlink() {
        return Err("Expected zapret 2 user list".into());
    }
    let old = fs::read_to_string(&path)?;
    let settings = crate::mcp::read_settings()?;
    let mut hosts = BTreeSet::new();
    for (_, sub) in crate::mcp::fetch_all(&settings) {
        for node in sub.map_err(|_| "Subscription unavailable")?.nodes {
            hosts.insert(node.host);
        }
    }
    let mut ips = BTreeSet::new();
    for host in hosts {
        let host = host.trim_matches(['[', ']']);
        if let Ok(ip) = host.parse::<IpAddr>() {
            ips.insert(ip);
        } else if let Ok(addrs) = (host, 443).to_socket_addrs() {
            ips.extend(addrs.map(|a| a.ip()));
        } else {
            eprintln!("Pulse: unresolved server skipped");
        }
    }
    if ips.is_empty() {
        return Err("No resolved servers".into());
    }
    let lines = additions(&old, ips);
    if lines.is_empty() {
        return Ok(0);
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis();
    let mut backup = fs::File::create_new(path.with_extension(format!("txt.{stamp}.bak")))?;
    backup.write_all(old.as_bytes())?;
    backup.sync_all()?;
    let tmp = path.with_extension(format!("txt.{stamp}.tmp"));
    let mut file = fs::File::create_new(&tmp)?;
    file.write_all(old.as_bytes())?;
    if !old.is_empty() && !old.ends_with('\n') {
        file.write_all(b"\r\n")?;
    }
    for line in &lines {
        write!(file, "{line}\r\n")?;
    }
    file.sync_all()?;
    drop(file);
    if fs::read_to_string(&path)? != old {
        fs::remove_file(tmp)?;
        return Err("List changed, retry".into());
    }
    fs::rename(tmp, path)?;
    Ok(lines.len())
}

#[test]
fn exact_addresses_only() {
    let ips = ["1.1.1.1", "8.8.8.8", "127.0.0.1", "2001:db8::1"]
        .map(|s| s.parse().unwrap())
        .into_iter()
        .collect();
    assert_eq!(additions("1.1.1.1/32\r\n8.8.8.8", ips), ["2001:db8::1/128"]);
}
