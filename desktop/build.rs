//! Generates `flags.rs`: country code -> embedded flag SVG.
use std::{env, fs, path::PathBuf};

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).parent().unwrap().join("assets");
    let flags = root.join("flags");
    println!("cargo:rerun-if-changed={}", flags.display());
    let mut codes: Vec<String> = fs::read_dir(&flags)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".svg"))
        .map(|n| n.trim_end_matches(".svg").to_string())
        .collect();
    codes.sort();
    let mut s = String::from("pub fn flag_svg(code: &str) -> Option<&'static [u8]> {\n    Some(match code {\n");
    for c in &codes {
        let p = flags.join(format!("{c}.svg"));
        let p = p.to_string_lossy().to_string();
        s += &format!("        {c:?} => include_bytes!({p:?}),\n");
    }
    s += "        _ => return None,\n    })\n}\n";
    fs::write(PathBuf::from(env::var("OUT_DIR").unwrap()).join("flags.rs"), s).unwrap();

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // The UI thread is the process main thread: Windows gives it 1 MB by default, which a
        // deep egui frame (settings page) can overflow — a silent crash with no panic message.
        if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg-bins=/STACK:16777216");
        }
        let ico = root.join("pulse.ico");
        if ico.exists() {
            let mut r = winresource::WindowsResource::new();
            r.set_icon(ico.to_str().unwrap());
            let _ = r.compile();
        }
    }
}
