# Pulse

A fast VPN launcher for Windows, built on the sing-box and Xray cores (Rust + egui).

- Paste a subscription link and connect; the fastest server is picked automatically.
- TUN (whole system), system proxy, or Auto mode.
- TUN runs in a small Windows service (`PulseService`), so the window never needs admin rights.
- Russian sites directly, ad blocking, per-app routing, custom DNS.
- Auto-reconnect when the network drops, and silent signed auto-updates from GitHub Releases.

## Install

Download `pulse.exe` and `pulse-core-windows-x64.zip` from [Releases](https://github.com/SqwaTik/Pulse/releases).
Extract the zip into a `core` folder next to `pulse.exe`, then run it.

## Updates

Every release ships `pulse.exe.sig`, an ed25519 signature over the version and the SHA-256 of the exe.
Pulse installs only releases that verify against the public key compiled into it, so a
tampered download can't be installed. The service updates itself the same way, without a UAC prompt.

## Build

```
cargo build --release -p pulse
```

Put the cores (`sing-box.exe`, `xray.exe`, `wintun.dll`, `libcronet.dll`, `geoip.dat`, `geosite.dat`)
into `core/` next to the built exe.

## License

MIT. sing-box (GPLv3) and Xray (MPL 2.0) are separate programs distributed with their own licenses.
