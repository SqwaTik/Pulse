# PowerShell 7, JDK 17, Go, Rust, Android SDK 37.0, build tools 35 and NDK r27d.
param(
    [string]$Work = "$PSScriptRoot/../target/mobile",
    [string]$Keystore,
    [switch]$PackageOnly
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = Split-Path $PSScriptRoot
$tools = "$env:ANDROID_HOME/build-tools/35.0.0"
$jar = "$env:ANDROID_HOME/platforms/android-37.0/android.jar"
$ndk = "$env:ANDROID_NDK_HOME/toolchains/llvm/prebuilt/windows-x86_64/bin"
New-Item -ItemType Directory -Force $Work | Out-Null
$Work = (Resolve-Path $Work).Path
Push-Location $Work
try {
    if (!$PackageOnly) {
        $env:GOBIN = "$Work\bin"
        $env:Path = "$Work\bin;$ndk;$env:Path"
        $env:CARGO_TARGET_DIR = "$Work/native"
        $env:RUSTFLAGS = "-Clink-arg=-Wl,-z,max-page-size=16384"
        $box = (go mod download -json github.com/sagernet/sing-box@v1.13.12 | ConvertFrom-Json).Dir
        $source = Join-Path $Work "sing-box-1.13.12"
        if (!(Test-Path $source)) { Copy-Item -Recurse $box $source }
        Copy-Item "$PSScriptRoot/native/pulse.go" "$source/experimental/libbox/pulse.go" -Force
        Push-Location $source
        try {
            go install github.com/sagernet/gomobile/cmd/gomobile github.com/sagernet/gomobile/cmd/gobind
            gomobile bind -o "$Work/box.aar" -target 'android/arm64,android/amd64' -androidapi 26 '-javapkg=io.nekohasekai' -libname=box -trimpath '-ldflags=-s -w -checklinkname=0 -extldflags=-Wl,-z,max-page-size=16384 -X github.com/sagernet/sing-box/constant.Version=1.13.12' -tags 'with_gvisor,with_quic,with_utls,with_clash_api,badlinkname,tfogo_checklinkname0' ./experimental/libbox
        } finally { Pop-Location }
        tar -xf box.aar
        foreach ($arch in 'aarch64','x86_64') {
            $prefix = "$arch-linux-android"
            rustup target add $prefix
            $cc = "$ndk/${prefix}26-clang.cmd"
            Set-Item "Env:CC_$($prefix.Replace('-','_'))" $cc
            Set-Item "Env:CARGO_TARGET_$($prefix.Replace('-','_').ToUpper())_LINKER" $cc
            cargo build --locked --release --example pulse-android --manifest-path "$root/Cargo.toml" --target $prefix
        }
    }

    $build = New-Item -ItemType Directory -Path "apk-$([guid]::NewGuid())"
    Set-Location $build.FullName
    New-Item -ItemType Directory res,gen,classes,dex,lib/arm64-v8a,lib/x86_64 | Out-Null
    Copy-Item -Recurse "$PSScriptRoot/res/*" res
    Copy-Item "$root/assets/pulse-512.png" res/drawable-nodpi/pulse.png
    Copy-Item "$Work/jni/arm64-v8a/libbox.so" lib/arm64-v8a
    Copy-Item "$Work/jni/x86_64/libbox.so" lib/x86_64
    Copy-Item "$Work/native/aarch64-linux-android/release/examples/pulse-android" lib/arm64-v8a/libpulse.so
    Copy-Item "$Work/native/x86_64-linux-android/release/examples/pulse-android" lib/x86_64/libpulse.so
    $version = (Select-String -Path "$root/Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
    & "$tools/aapt2.exe" compile --dir res -o resources.zip
    & "$tools/aapt2.exe" link -I $jar --manifest "$PSScriptRoot/AndroidManifest.xml" --version-name $version --version-code 10 --java gen -o raw.apk resources.zip
    $sources = (Get-ChildItem "$PSScriptRoot/src",gen -Recurse -Filter *.java).FullName
    javac -encoding UTF-8 -source 8 -target 8 -bootclasspath "$tools/core-lambda-stubs.jar;$jar" -classpath "$Work/classes.jar" -d classes $sources
    jar cf app.jar -C classes .
    java -cp "$tools/lib/d8.jar" com.android.tools.r8.D8 --min-api 26 --lib $jar --output dex app.jar "$Work/classes.jar"
    Copy-Item dex/classes.dex .
    New-Item -ItemType Directory assets/licenses | Out-Null
    Copy-Item "$PSScriptRoot/COPYING","$PSScriptRoot/SING-BOX-NOTICE","$root/LICENSE" assets/licenses
    jar uf raw.apk classes.dex lib assets
    & "$tools/zipalign.exe" -f -P 16 4 raw.apk aligned.apk
    if ($Keystore) {
        java -jar "$tools/lib/apksigner.jar" sign --ks $Keystore --ks-pass env:PULSE_STORE_PASS --out "$Work/Pulse.apk" aligned.apk
        java -jar "$tools/lib/apksigner.jar" verify --verbose "$Work/Pulse.apk"
    } else {
        Copy-Item aligned.apk "$Work/Pulse-unsigned.apk" -Force
    }
} finally { Pop-Location }
