# Pulse for Android

Install `Pulse.apk` on an ARM64 or x86-64 phone running Android 8 or later.
The target is Android 17 (API 37). New installations offer notification and VPN
permissions on first open. Both can be deferred. Reopen this screen under
**Настройки → Общие → Разрешения Pulse**. Granting access does not start the VPN.

Tap the subscription card to manage multiple HTTPS subscriptions and server
links. **Обновить** refreshes subscriptions and keeps a cached copy if a source
is unavailable. Android backups are disabled for app data.

## Updates

The app and JobScheduler share a 30-minute update check interval. Android may
defer background jobs. The latest stable GitHub release must contain Pulse.apk
with a SHA-256 digest. For a new build under an existing tag, include a line
such as `Android build: 23` matching versionCode in the release notes.
Build 20 needs a manual upgrade because it only compares version names.

## Routing

Open **Настройки → Маршруты**. **Выбрать приложения** opens a searchable list
with icons from PackageManager. Only enabled applications with Internet access are
shown. Pulse uses the installed package inventory locally for this picker.

- **Все** routes supported traffic from other apps through the VPN.
- **Только** uses Android's package allowlist. Select at least one app.
- **Кроме** uses Android's package denylist.

Reconnect to apply changes. Android enforces the list by UID, so packages sharing
a UID share routing. The client itself uses the underlying network to reach servers.
The VPN carries IPv4. Android blocks IPv6 for apps inside the VPN. The local network
and Russian site options affect routing inside the tunnel. Optional rule sets come
from SagerNet. Android 17 can restrict connections to endpoints on a private LAN.

## Servers and latency

The shared parser handles VLESS, VMess, Trojan, Shadowsocks and Hysteria2.
XHTTP needs Xray and is skipped. **Серверы** groups locations by country and
filters by name, protocol or country code. **Пинг** checks an HTTPS endpoint
through each configured outbound, by default 48 in parallel with a three-second
timeout. The transfer tiles use Android's byte counters for the Pulse UID,
including control traffic.

## Automatic mode

**Авто** measures every server of the profile, not a sample. The eight fastest are
measured twice more without the load of the first pass; the median decides, and a
server that goes silent is dropped. Results are kept for a day, so the next start
connects to the best known server at once. Without saved results Pulse connects
about a second after the first answer and moves if the full check finds a clearly
faster server.

- Pulse compares its traffic counters every three seconds. When data goes out and
  nothing comes back it checks the server at once, without waiting for the regular
  check, and moves to the next one in the ranking.
- After four failed moves all servers are measured again, with pauses growing from
  ten seconds to five minutes.
- The physical network is watched separately from the VPN. While it is down no
  server is blamed; when it returns the connection is checked again.
- With the screen on, the ten best are compared every ten minutes. A working server
  is left only for a gain of at least 40 ms and a quarter of its delay, because a
  move breaks open connections.
- The full check repeats when it is older than six hours and the app is opened
  or the VPN starts.

The decision logic is in [Auto.java](src/Auto.java). Its test needs only a JDK:

```powershell
javac -encoding UTF-8 -d C:\build\auto android/src/Auto.java android/test/AutoTest.java
java -cp C:\build\auto io.sqwatik.pulse.AutoTest
```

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
The icons, flags and background are WebP versions of the desktop assets in
[assets](../assets).

## License

The combined Android app is distributed under [GPL-3.0-or-later](COPYING).
See the [sing-box notice](SING-BOX-NOTICE) and [Pulse license](../LICENSE).
The Android source is in this directory and the shared Rust sources are in
[core](../core). The build uses the dependency versions in the repository's
Cargo.lock and the upstream Go module.
