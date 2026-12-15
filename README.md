# Pulse

Pulse is a VPN client for Windows and [Android](android/README.md). Windows uses Rust, egui, sing-box and Xray. Android shares the Rust subscription parser and runs sing-box through VpnService.

- Paste a subscription link and connect; the fastest server is picked automatically.
- TUN (whole system), system proxy, or Auto mode.
- TUN runs in a small Windows service (`PulseService`), so the window never needs admin rights.
- Russian sites directly, ad blocking, per-app routing, custom DNS.
- Auto-reconnect when the network drops, and silent signed auto-updates from GitHub Releases.

## Android

Download `Pulse.apk` from [Releases](https://github.com/SqwaTik/Pulse/releases). Supports Android 8–17 on ARM64 and x86-64. The Android build skips XHTTP nodes.

## Windows installation

Download `PulseSetup.exe` from [Releases](https://github.com/SqwaTik/Pulse/releases) and run it. It installs
Pulse with the cores for the current user, and can also install the Pulse service, shortcuts and autostart.
Uninstall from "Installed apps".

Manual install: download `pulse.exe` and `pulse-core-windows-x64.zip`, extract the zip into a `core`
folder next to `pulse.exe`, then run it.

## AI agents (MCP)

`pulse.exe --mcp` is an MCP server for Claude Code, Codex and others: logs, settings, server list,
config checks. Subscription links and server keys are never exposed. See [docs/AI.md](docs/AI.md).

## Updates

Every release ships `pulse.exe.sig`, an ed25519 signature over the version and the SHA-256 of the exe.
Pulse installs only releases that verify against the public key compiled into it, so a
tampered download can't be installed. The service updates itself the same way, without a UAC prompt.

## Build

```
cargo build --release -p pulse
```

Installer: put `pulse.exe` and `pulse-core-windows-x64.zip` into `dist/`, then
`PULSE_PAYLOAD=dist cargo build --release -p pulse-setup`.

Put the cores (`sing-box.exe`, `xray.exe`, `wintun.dll`, `libcronet.dll`, `geoip.dat`, `geosite.dat`)
into `core/` next to the built exe.

## License

Windows and the shared Rust sources use MIT. On Windows, sing-box (GPLv3) and Xray (MPL 2.0) are separate programs distributed with their own licenses. The Android application links libbox and is distributed under [GPL-3.0-or-later](android/COPYING).

## Совместимость с zapret 2 на Windows

Если на одном ПК используются Pulse и zapret 2 с профилем, который читает `lists/ipset-exclude-user.txt`, можно исключить из обработки zapret адреса серверов VPN. В PowerShell укажите каталог zapret.

```powershell
pulse.exe --zapret-exclude "C:\Tools\zapret"
```

Команда загружает текущие подписки, разрешает имена серверов через системный DNS и добавляет точные IP в пользовательский список. При изменении создаётся резервная копия рядом с ним. Адреса будут видны в этом файле. Исключения действуют для всего трафика к этим IP, включая другие сайты на общем IP. Устаревшие записи автоматически не удаляются. После смены серверов повторите команду. Если zapret уже запущен, перезапустите его для перечитывания списка.
