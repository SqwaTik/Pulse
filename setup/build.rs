//! Embeds the payload: `PULSE_PAYLOAD` = folder with `pulse.exe` and `pulse-core-windows-x64.zip`
//! (normally `dist/`). Without it the installer is built with empty placeholders (for `cargo check`).
use std::{env, fs, path::PathBuf};

fn main() {
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-env-changed=PULSE_PAYLOAD");
    let src = env::var_os("PULSE_PAYLOAD").map(PathBuf::from);
    for f in ["pulse.exe", "pulse-core-windows-x64.zip"] {
        let to = out.join(f);
        match &src {
            Some(d) => {
                println!("cargo:rerun-if-changed={}", d.join(f).display());
                fs::copy(d.join(f), &to).unwrap_or_else(|e| panic!("{f}: {e}"));
            }
            None => fs::write(&to, b"").unwrap(),
        }
    }
    let ico = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../assets/pulse.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") && ico.exists() {
        let mut r = winresource::WindowsResource::new();
        r.set_icon(ico.to_str().unwrap());
        let _ = r.compile();
    }
}
