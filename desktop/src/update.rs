//! Self-update from GitHub Releases.
//!
//! Every release ships `pulse.exe` and `pulse.exe.sig`. The signature (ed25519, the private key
//! never leaves the maintainer's machine) covers the version and the SHA-256 of the exe, so a
//! compromised download, mirror or repository can't push anything Pulse would run. The same
//! check lets the SYSTEM service update itself without a UAC prompt (see `service.rs`).
//!
//! Applying: the running exe is renamed to `pulse.old.exe` (Windows allows that), the new one
//! takes its place and is started with the window position and connection state; the old
//! process exits. With TUN in the service the tunnel survives the handover.

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const REPO: &str = "SqwaTik/Pulse";

/// Release signing key (public half).
const PUBKEY: &str = "664c1763864253d663d5c9b4f23d27b042065b8674a6125789cfd32b99782c84";

pub type Version = (u32, u32, u32);

pub fn parse(v: &str) -> Option<Version> {
    let mut it = v.trim().trim_start_matches('v').split('.').map(|p| p.parse::<u32>().ok());
    Some((it.next()??, it.next()??, it.next().flatten().unwrap_or(0)))
}

pub fn current() -> Version {
    parse(env!("CARGO_PKG_VERSION")).unwrap_or((0, 0, 0))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let s = s.trim();
    if s.len() != N * 2 {
        return None;
    }
    let mut out = [0u8; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

/// The exact bytes that get signed.
pub fn message(version: &str, exe: &[u8]) -> Vec<u8> {
    format!("pulse-update-v1\n{}\n{}", version.trim(), hex(&Sha256::digest(exe))).into_bytes()
}

/// `sig_file` = "<version>\n<signature hex>". Returns the version when `exe` is a genuine release.
pub fn verify(exe: &[u8], sig_file: &str) -> Option<Version> {
    use ed25519_dalek::{Signature, VerifyingKey};
    let mut lines = sig_file.lines();
    let version = lines.next()?.trim().to_string();
    let sig: [u8; 64] = unhex(lines.next()?)?;
    let key = VerifyingKey::from_bytes(&unhex::<32>(PUBKEY)?).ok()?;
    key.verify_strict(&message(&version, exe), &Signature::from_bytes(&sig)).ok()?;
    parse(&version)
}

/// Signature stored next to the running exe by the last update (absent in dev builds).
pub fn own_sig() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    std::fs::read_to_string(sig_path(&exe)).ok()
}

fn sig_path(exe: &Path) -> PathBuf {
    exe.with_file_name("pulse.exe.sig")
}

/// A verified update waiting to be applied.
#[derive(Clone, Debug)]
pub struct Ready {
    pub version: String,
    pub exe: PathBuf,
    pub sig: String,
}

fn agent(proxy_port: Option<u16>) -> ureq::Agent {
    let mut b = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout(Duration::from_secs(120))
        .user_agent(concat!("Pulse/", env!("CARGO_PKG_VERSION")));
    if let Some(p) = proxy_port.and_then(|p| ureq::Proxy::new(format!("http://127.0.0.1:{p}")).ok()) {
        b = b.proxy(p);
    }
    b.build()
}

fn get(a: &ureq::Agent, url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let r = a.get(url).call().map_err(|e| e.to_string())?;
    let mut buf = vec![];
    std::io::Read::read_to_end(&mut std::io::Read::take(r.into_reader(), limit), &mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

/// A newer release seen on GitHub (nothing downloaded yet).
#[derive(Clone, Debug)]
pub struct Latest {
    pub version: String,
    /// Release notes (changelog), plain text / light markdown.
    pub notes: String,
    exe_url: String,
    sig_url: String,
}

/// Look for a newer release. `Ok(None)` = up to date. Downloads nothing.
/// `proxy_port`: route through the running local proxy (Proxy mode), else direct.
pub fn check(proxy_port: Option<u16>) -> Result<Option<Latest>, String> {
    let a = agent(proxy_port);
    let api = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let rel: serde_json::Value = serde_json::from_slice(&get(&a, &api, 1 << 20)?).map_err(|e| e.to_string())?;
    let tag = rel["tag_name"].as_str().ok_or("no tag")?;
    let Some(v) = parse(tag).filter(|v| *v > current()) else { return Ok(None) };
    let asset = |name: &str| {
        rel["assets"].as_array()?.iter().find(|x| x["name"] == name)?["browser_download_url"].as_str().map(String::from)
    };
    let (Some(exe_url), Some(sig_url)) = (asset("pulse.exe"), asset("pulse.exe.sig")) else {
        return Ok(None); // release without an updater build
    };
    Ok(Some(Latest {
        version: format!("{}.{}.{}", v.0, v.1, v.2),
        notes: rel["body"].as_str().unwrap_or("").replace("\r\n", "\n").trim().to_string(),
        exe_url,
        sig_url,
    }))
}

/// Download + verify `l`. `progress` gets 0..=1000 (per mille) as bytes arrive.
pub fn download(l: &Latest, proxy_port: Option<u16>, progress: &std::sync::atomic::AtomicU32) -> Result<Ready, String> {
    use std::io::Read;
    use std::sync::atomic::Ordering;
    let a = agent(proxy_port);
    let sig = String::from_utf8(get(&a, &l.sig_url, 4096)?).map_err(|e| e.to_string())?;
    let r = a.get(&l.exe_url).call().map_err(|e| e.to_string())?;
    let total: u64 = r.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut rd = r.into_reader().take(128 << 20);
    let mut exe = Vec::with_capacity(total as usize);
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = rd.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        exe.extend_from_slice(&buf[..n]);
        if total > 0 {
            progress.store(((exe.len() as u64 * 1000) / total).min(1000) as u32, Ordering::Relaxed);
        }
    }
    match verify(&exe, &sig) {
        Some(sv) if parse(&l.version) == Some(sv) => {}
        _ => return Err("подпись обновления не совпала — файл не установлен".into()),
    }
    let dir = crate::engine::data_dir().join("update");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("pulse-{}.exe", l.version));
    std::fs::write(&path, &exe).map_err(|e| e.to_string())?;
    progress.store(1000, Ordering::Relaxed);
    Ok(Ready { version: l.version.clone(), exe: path, sig })
}

/// Swap the running exe for `r` and start it with `args`. The caller exits right after.
pub fn apply(r: &Ready, args: &[String]) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    // Re-check what's on disk right before it becomes our exe.
    let bytes = std::fs::read(&r.exe).map_err(|e| e.to_string())?;
    if verify(&bytes, &r.sig).is_none() {
        return Err("файл обновления повреждён".into());
    }
    let old = me.with_file_name("pulse.old.exe");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&me, &old).map_err(|e| e.to_string())?;
    if let Err(e) = std::fs::write(&me, &bytes) {
        let _ = std::fs::rename(&old, &me);
        return Err(e.to_string());
    }
    let _ = std::fs::write(sig_path(&me), &r.sig);
    std::process::Command::new(&me).args(args).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

/// Leftovers of the previous update (the old exe is free once its process has exited).
pub fn cleanup() {
    std::thread::spawn(|| {
        let Ok(me) = std::env::current_exe() else { return };
        for _ in 0..20 {
            let old = me.with_file_name("pulse.old.exe");
            if !old.exists() || std::fs::remove_file(&old).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        let _ = std::fs::remove_dir_all(crate::engine::data_dir().join("update"));
    });
}

/// Maintainer tool: `pulse.exe --sign-release <key file> [<exe> <version>]`.
/// The key file holds the 32-byte seed as hex and stays outside the repository.
/// Without exe/version it prints the public key; with them it writes `<exe>.sig`.
pub fn sign_cli() -> i32 {
    use ed25519_dalek::{Signer, SigningKey};
    let a: Vec<String> = std::env::args().skip(2).collect();
    let Some(seed) = a.first().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| unhex::<32>(&s)) else {
        eprintln!("usage: --sign-release <key file> [<exe> <version>]");
        return 2;
    };
    let key = SigningKey::from_bytes(&seed);
    let (Some(exe), Some(ver)) = (a.get(1), a.get(2)) else {
        println!("{}", hex(key.verifying_key().as_bytes()));
        return 0;
    };
    let Ok(bytes) = std::fs::read(exe) else { return 1 };
    let ver = ver.trim_start_matches('v');
    let sig = format!("{ver}\n{}\n", hex(&key.sign(&message(ver, &bytes)).to_bytes()));
    if std::fs::write(format!("{exe}.sig"), &sig).is_err() {
        return 1;
    }
    println!("signed {exe} as {ver}; verifies with embedded key: {}", verify(&bytes, &sig).is_some());
    0
}
