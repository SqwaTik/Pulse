# Pulse for Android

Install `Pulse.apk` on an ARM64 or x86-64 phone running Android 8 or later.
The target is Android 17 (API 37). New installations offer notification and VPN
permissions on first open. Both can be deferred. Reopen this screen under
**Настройки → Разрешения Pulse**. Granting access does not start the VPN.

Tap the subscription card to manage multiple HTTPS subscriptions and server
links. **Обновить** refreshes subscriptions and keeps a cached copy if a source
is unavailable. Android backups are disabled for app data.

## Updates

The app and JobScheduler share a 30-minute update check interval. Android may
defer background jobs. The latest stable GitHub release must contain Pulse.apk
with a SHA-256 digest. For a new build under an existing tag, include a line
such as `Android build: 21` matching versionCode in the release notes.
Build 20 needs a manual upgrade because it only compares version names.

## Routing

Open the sliders in the top right. **Выбрать приложения** opens a searchable list
with icons from PackageManager. Only enabled applications with Internet access are
shown. Pulse uses the installed package inventory locally for this picker.

- **Все через VPN** routes supported traffic from other apps through the VPN.
- **Только выбранные** uses Android's package allowlist. Select at least one app.
- **Кроме выбранных** uses Android's package denylist.

Reconnect to apply changes. Android enforces the list by UID, so packages sharing
a UID share routing. The client itself uses the underlying network to reach servers.
The VPN carries IPv4. Android blocks IPv6 for apps inside the VPN. The local network
and Russian site options affect routing inside the tunnel. Optional rule sets come
from SagerNet. Android 17 can restrict connections to endpoints on a private LAN.

## Servers and latency

The shared parser handles VLESS, VMess, Trojan, Shadowsocks and Hysteria2.
XHTTP needs Xray and is skipped. **Серверы** groups locations by country and
filters by name, protocol or country code. **Пинг** checks an HTTPS endpoint
through each configured outbound, up to 48 in parallel with a three-second timeout.
The automatic group tests up to 25 candidates independently. The transfer tiles use
Android's byte counters for the Pulse UID, including control traffic.

## Build on Windows

Install PowerShell 7.4+, JDK 17, Go 1.26, Rust with rustup, Android SDK Platform
37.0, Build Tools 35.0.0 and NDK r27d. Set `ANDROID_HOME` and `ANDROID_NDK_HOME`.
Use a short work path on Windows.

```powershell
pwsh -File android/build.ps1 -Work C:\build\pulse
```

This produces `Pulse-unsigned.apk`. To sign, supply an absolute `-Keystore` path
and set `PULSE_STORE_PASS` in the environment. The key and store must use the
same password. Signed output is `Pulse.apk`. Use `-PackageOnly` for Java and
resource changes with native builds already present in the work folder.

The script downloads [sing-box v1.13.12](https://github.com/SagerNet/sing-box/tree/v1.13.12),
copies it into the build directory and adds [pulse.go](native/pulse.go) to
`experimental/libbox`. The bridge runs independent latency checks with no TUN
or local API listener. The Rust [helper](../core/examples/pulse-android.rs) runs
from the APK native library directory, exchanging data over private pipes.
The artwork uses the desktop assets in [assets](../assets) rendered at 3×.

## License

The combined Android app is distributed under [GPL-3.0-or-later](COPYING).
See the [sing-box notice](SING-BOX-NOTICE) and [Pulse license](../LICENSE).
The Android source is in this directory and the shared Rust sources are in
[core](../core). The build uses the dependency versions in the repository's
Cargo.lock and the upstream Go module.
