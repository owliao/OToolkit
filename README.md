# OpenIDEA Android OToolkit

All-in-one Android device debugging & workflow plugin for **OpenIDEA** — bringing Device Center, ADB Wi-Fi, ADB Idea actions, binary-safe screenshots, native Logcat, and Scrcpy screen mirroring directly into your IDE without switching windows.

- **Plugin ID**: `owliao.android-otoolkit`
- **Version**: `0.5.0` (M5 Android Power Tools Release)
- **Target Runtime**: OpenIDEA `^1.16` (`wasm32-wasip2`, zero-blocking UI)

---

## Features (`v0.5.0`)

- **🧭 Android Resource Navigation & Inline Color Picker (`R.*` / `@res` + `colors.xml`, M5)**
  - Fast, generation-cached workspace resource indexing across `res/values*/*.xml`, `res/layout*/*.xml` (`@+id`), and file resources (`drawable`, `mipmap`, `layout`, `menu`, `xml`, `raw`, `anim`, `animator`, `font`, `navigation`).
  - **Go to Definition, Hover, Inlay Hints & Completion** across Kotlin, Java, and XML for `R.<type>.<name>` and `@<type>/<name>`, including multi-locale string tables and cycle-safe `@color/` alias resolution.
  - **Native Gutter Color Swatches & Color Picker** (`LanguageFeatures::colors`): live swatches on `#RGB`/`#ARGB`/`#RRGGBB`/`#AARRGGBB`, Compose `Color(0xAARRGGBB)`, `@color/*`, and `R.color.*` — editable hex literals preserve original format while symbolic references stay safely read-only.
- **📂 Device File Explorer (`android.files`, M5)**
  - Dedicated zero-bundler right-sidebar WebView (`web/files/`) supporting both standard device paths (`/sdcard`, `/sdcard/Download`, `/data/local/tmp`, etc.) and **Debug App Private Sandboxes (`run-as <package>`: `shared_prefs/`, `files/`, `databases/`, `cache/`)**.
  - Pure-Rust Toybox/Busybox `ls -la` parser and Base64 decoder with breadcrumb navigation, quick-jump chips, filter, 1-click Pull & Open in OpenIDEA, Save As, Upload (with guaranteed `/data/local/tmp` relay cleanup), New Folder, and confirmation-gated Delete (hard-blocking protected root paths).
- **📦 Binary APK Analyzer Custom Editor (`android.apk-analyzer`, M5)**
  - Clicking any `*.apk` opens a zero-bundler visual analyzer tab powered by OpenIDEA's chunked `binary = true` `readRange` API (`O(Central Directory)` memory — parses 30–300+ MB APKs in milliseconds without loading the full archive).
  - Shows APK vs uncompressed size breakdown by category (**DEX**, **Native `lib/<abi>` per ABI**, **Resources**, **Assets**, **META-INF**), **v1 / v2 / v3 / v3.1** signature scheme detection (`APK Sig Block 42`), searchable/sortable file explorer, pure-JS binary `AndroidManifest.xml` (`AXML`) decoder (package, version, SDK, debuggable, permissions, components, copyable XML), and a **1-click Install on Device** button.

- **📦 Gradle Version Catalog (`libs.versions.toml`) Intelligence & 1-Click Upgrades (M4)**
  - **Go to Definition & Hover**: Jump from `libs.*`, `libs.plugins.*`, `libs.bundles.*`, and `libs.versions.*` in `build.gradle(.kts)` directly to `gradle/libs.versions.toml` (plus custom `versionCatalogs` in `settings.gradle(.kts)`), and jump inside `*.versions.toml` across `version.ref` and `[bundles]` members.
  - **Smart Gradle DSL & Catalog Completion**: Context-aware snippets inside `dependencies { }` (`implementation($1)$0`, `testImplementation($1)$0`, `ksp($1)$0`, etc.) and `plugins { }` (`alias($1)$0`, `id("$1")$0`), pre-dot and segment-aligned multi-dot catalog completion with automatic closing `)`, plus `version.ref` / `[bundles]` completion inside TOML.
  - **Automatic Update Hints & 1-Click Version Upgrade**: Silently checks Google Maven, Maven Central, and Gradle Plugin Portal on file open/save (optional `events` + `net:*`), surfacing latest stable versions via inline **Inlay Hints**, clickable **`↑ Update to <latest>` CodeLenses**, and **Hover / `Alt+Enter` Quick Fixes** that update `libs.versions.toml` in place (with editor Undo support).
- **🎨 Android `VectorDrawable` Live Preview & Bidirectional SVG Converter (M4)**
  - Split Custom Editor (`web/vector/`, zero-bundler Vanilla HTML/CSS/JS) opens automatically beside `ic_*.xml` / `vd_*.xml` / `vec_*.xml` (and via `Open With` for any `*.xml`), rendering `<vector>`, `<group>` transforms, `<path>`, `<clip-path>`, `trimPath*`, `#AARRGGBB`, and `<gradient>` in real time with zoom/pan, grid, checkerboard/light/dark backgrounds, and tint preview.
  - Bidirectional conversion between SVG and Android `VectorDrawable` XML via toolbar buttons or Project View right-click menu (`vector.svg-to-xml` / `vector.xml-to-svg`), with automatic Android resource name sanitization and temporary-tab fallback when `project.write` is ungranted.

- **🪵 Persistent Professional WebView Logcat (`android.logcat`, M3)**
  - Dedicated bottom tool window (`web/logcat/`, zero-bundler pure Vanilla HTML/CSS/JS) bound to OpenIDEA CSS Design Tokens (dark/light theme adaptive).
  - Defaults to the active device and active project package (`package:mine`), with inline **Start App** button to launch and auto-attach PID when stopped.
  - Color-coded `3px` level gutter bars + `V/D/I/W/E/F` badges + soft `W/E/F` row tint, `RingBuffer(maxLines)` (`android.logcat.maxLines`, default `10,000`) + `100ms` throttled `24px` virtual scroll, and immediate `pty-ack` flow control (`adb logcat -v threadtime -T 200`).
  - Unified structured query (`tag:`, `-tag:`, `level:`, `pid:`, `/regex/`, keywords + `Cc`), Pause auto-scroll, Clear view / Clear device (`adb logcat -c`), `.log` export via native save dialog, and **1-click Kotlin/Java stacktrace jump-to-source** (including `$inner`/Lambda classes).
- **📱 AVD Emulator Discovery & Managed Launch (`emulator.launch`, M3)**
  - Uses optional `process:emulator` capability to discover local AVDs (`emulator -list-avds`) and launch them in keyed OpenIDEA Terminal tabs (prevents duplicate AVD boots; closing tab stops cleanly; graceful degradation if `emulator` is missing or ungranted).
- **🔨 Lightweight Gradle Build & Run (M2)**
  - Static Groovy & Kotlin DSL parsing (`settings.gradle(.kts)`, `build.gradle(.kts)`, multi-dimension `flavorDimensions`, `AndroidManifest.xml`) registers native OpenIDEA **Run Configurations** (`Android: app (debug)`, `Android: app (freeDebug)`, etc.) alongside the 1-click **`Android: Build, Install & Run (Gradle)`** action.
  - Chained `run-exited` / `terminal-exited` deploy pipeline with per-module `pending_deploys` deduplication (re-triggering ignores stale builds; failed builds abort before install).
  - 4-tier APK locator (`custom_apk_path` override → AGP `output-metadata.json` → filtered fallback scan excluding `androidTest`/`-unsigned.apk` → interactive picker).
  - Automatic `adb install -r -t` inside `host::begin_task` (60s budget) with one-click recovery for **`INSTALL_FAILED_UPDATE_INCOMPATIBLE`** (uninstall & reinstall) and **`INSTALL_FAILED_VERSION_DOWNGRADE`** (`-d` or uninstall & reinstall), followed by automatic launch (`am start` + `monkey` fallback).
- **📦 Right-Click `.apk` Installation (M2)**
  - Right-click any `.apk` in the Project View (**`Android: Install APK on Device`**) — or invoke from Command Palette with the native file picker — to install directly onto the active device with full conflict recovery.
- **🪵 Color-Coded Real-Time Logcat (M2)**
  - Managed OpenIDEA Terminal sessions (`adb logcat -v color,threadtime -T 200`) with native ANSI level coloring (`V`/`D` blue/`I` green/`W` yellow/`E·F` red) and zero zombie `adb` processes.
  - Defaults to filtering the active Android package (`pidof -s <pkg>`), with one-click **Start & Attach Logcat** when the app is not yet running, plus **All** (honoring `android.logcat.defaultLevel`), **Errors Only (`*:E`)**, and **Crash Buffer (`-b crash`)** presets.

- **📱 Zero-Blocking Device Center (`android.devices`)**
  - Lists connected **USB**, **Wi-Fi**, and **Emulator** devices with model, Android version, transport badge, and authorization status.
  - Smart 4-branch `resolve_active_device()`: reuses online active device → auto-selects when exactly 1 device is online → prompts picker when `≥ 2` devices are online → surfaces actionable diagnostics (`unauthorized`, Linux `no permissions`, `offline`, or missing `adb`).
  - Persists active device, per-project target overrides, recent Wi-Fi endpoints (LRU 8), and recent Deep Links (LRU 10) across WASM idle restarts.
- **📶 ADB Wi-Fi Wireless Debugging**
  - **USB → TCP/IP 5555**: auto-detects device WLAN IP (`ip route` with `wlan0` fallback), enables `tcpip 5555`, connects wirelessly, and switches active device so you can safely unplug USB.
  - **Android 11+ Pairing (`adb pair`)**: guided pairing IP:Port + 6-digit pairing code + connect flow.
  - One-click reconnect from **Recent Wi-Fi** and Wi-Fi disconnect per device.
- **⚡ ADB Idea Quick Actions**
  - Single-shortcut **`Android: ADB Idea Quick Menu`** (`adb.quick-menu`) and sidebar actions:
    - Start App (`am start` with automatic `monkey` launcher fallback when Activity is missing)
    - Restart App / Force Stop
    - Clear App Data / Clear Data & Restart
    - Uninstall App (treats `Unknown package` as a non-fatal notice)
    - Manage Runtime Permissions (parsed from `AndroidManifest.xml` or manual input → Grant / Revoke)
    - Send Deep Link / Intent URI (strict validation + POSIX single-quote escaping + per-project LRU history)
    - Toggle Layout Bounds (`debug.layout` + immediate `service call activity 1599295570` refresh)
    - Configure Target Package / Activity (select parsed Gradle module/variant or set manual `AppTargetOverride`)
- **📷 Binary-Safe Screenshot, ADB Shell & Native Logcat**
  - **Screenshot**: device temp relay (`screencap -p /data/local/tmp/openidea_cap.png` → `pull` → unconditional `rm -f` cleanup) and automatic preview open.
  - **ADB Shell**: interactive `adb -s <serial> shell` in a managed OpenIDEA Terminal tab.
  - **Logcat**: ANSI-colored OpenIDEA Terminal session (`adb logcat -v color,threadtime -T 200`) defaulting to the active package's PID (with 1-click Start & Attach when stopped), plus `All`, `Errors Only (*:E)`, and `Crash Buffer (-b crash)` presets.
- **🖥 Scrcpy Screen Mirroring (Optional)**
  - Launches `scrcpy` in a per-device OpenIDEA Terminal tab (closing the tab terminates `scrcpy` cleanly) with configurable `maxSize`, `bitRate`, `stayAwake`, `turnScreenOff`, and `alwaysOnTop`.
  - Gracefully degrades with installation guidance when `scrcpy` is not installed or `optional:process:scrcpy` is not granted.

---

## Requirements & Minimal Permissions

Android OToolkit strictly follows the **principle of least privilege** and never requests shell capabilities (`process:sh`, `process:bash`, `process:cmd`, or `process:powershell`).

| Capability | Level | Purpose |
| :--- | :---: | :--- |
| `project.read` | Required | Static scan of `settings.gradle(.kts)`, `build.gradle(.kts)`, and `AndroidManifest.xml` |
| `storage` | Required | Persist active device, per-project target overrides, and Wi-Fi / Deep Link LRU history |
| `process:adb` | Required | Device discovery, Wi-Fi ADB, ADB Idea app actions, shell, screenshot, and Logcat |
| `process:scrcpy` | Optional | Launch Scrcpy screen mirroring in a managed Terminal tab |
| `process:gradle` | Optional | Lightweight Gradle Build & Run (`Android: Build, Install & Run` and top-bar Run Configurations) |
| `process:emulator` | Optional | List local AVDs (`emulator -list-avds`) and launch emulators in managed Terminal tabs |
| `project.write` | Optional | Save screenshots into custom `android.screenshotDir`, save converted SVG/VectorDrawable files, or write Version Catalog updates |
| `editor.read` / `editor.write` | Optional | Read open editor buffers and apply native Undo-able 1-click Version Catalog upgrades |
| `events` | Optional | Observe `file-opened` / `file-saved` events to silently check Version Catalog updates in the background |
| `net:dl.google.com` / `net:repo1.maven.org` / `net:plugins.gradle.org` | Optional | Query remote `maven-metadata.xml` for latest stable Android/Maven/Gradle plugin versions (gracefully skipped if ungranted or offline) |

---

## Commands

| Command ID | Title |
| :--- | :--- |
| `adb.quick-menu` | Android: ADB Idea Quick Menu |
| `devices.refresh` | Android: Refresh Devices |
| `devices.select` | Android: Select Active Device |
| `emulator.launch` | Android: Launch AVD Emulator |
| `wifi.connect-usb` | Android: Connect Device via Wi-Fi (USB to TCP/IP) |
| `wifi.pair` | Android: Pair Device via Wi-Fi (Android 11+) |
| `app.build-and-run` | Android: Build, Install & Run (Gradle) |
| `apk.install` | Android: Install APK on Device |
| `app.start` | Android: ADB Start App |
| `app.restart` | Android: ADB Restart App |
| `app.clear-and-restart` | Android: ADB Clear Data & Restart |
| `app.clear-data` | Android: ADB Clear App Data |
| `app.kill` | Android: ADB Force Stop App |
| `app.uninstall` | Android: ADB Uninstall App |
| `app.permissions` | Android: ADB Manage Runtime Permissions |
| `app.deep-link` | Android: ADB Send Deep Link |
| `app.configure-target` | Android: Configure Target Package / Activity |
| `device.layout-bounds` | Android: Toggle Layout Bounds |
| `device.scrcpy` | Android: Launch Scrcpy |
| `device.logcat` | Android: Open Logcat |
| `device.shell` | Android: Open ADB Shell |
| `device.screenshot` | Android: Take Screenshot |
| `device.files` | Android: Open Device File Explorer |
| `vector.svg-to-xml` | Android: Convert SVG to VectorDrawable XML |
| `vector.xml-to-svg` | Android: Convert VectorDrawable XML to SVG |
| `catalog.check-updates` | Android: Refresh Version Catalog Updates |
| `catalog.apply-update` | Android: Update Version Catalog Dependency |

---

## Settings

Configure globally in OpenIDEA Settings or override per workspace in `.openidea/settings.toml`:

| Setting Key | Type | Default | Description |
| :--- | :--- | :--- | :--- |
| `android.defaultPackageName` | `string` | `""` | Manual `applicationId` override (empty = auto-detect from Gradle/Manifest) |
| `android.defaultLaunchActivity` | `string` | `""` | Manual Launcher Activity override |
| `android.gradleMode` | `string` | `"gradle"` | Gradle invocation mode (`"auto" \| "gradle" \| "gradlew" \| "terminal"`) |
| `android.scrcpy.maxSize` | `integer` | `1080` | Max video dimension (`-m`; `0` = unlimited) |
| `android.scrcpy.bitRate` | `string` | `"8M"` | Video bit rate (`-b`) |
| `android.scrcpy.turnScreenOff` | `boolean` | `false` | Turn device screen off while mirroring (`--turn-screen-off`) |
| `android.scrcpy.alwaysOnTop` | `boolean` | `false` | Keep Scrcpy window always on top (`--always-on-top`) |
| `android.scrcpy.stayAwake` | `boolean` | `true` | Keep device awake while plugged in (`--stay-awake`) |
| `android.screenshotDir` | `string` | `""` | Empty saves to plugin private directory; relative path saves inside project (requires `project.write`) |
| `android.logcat.defaultLevel` | `string` | `"D"` | Default Logcat level (`V`/`D`/`I`/`W`/`E`) |
| `android.logcat.maxLines` | `integer` | `10000` | WebView Logcat ring buffer capacity (M3) |

---

## Platform & Remote Troubleshooting

- **macOS (`no program was confirmed for adb` or `adb` not in GUI `PATH`)**:
  - Add `~/Library/Android/sdk/platform-tools` to `~/.zprofile`, or open **Settings › Plugins › Android OToolkit › Permissions** and click **`Choose executable...`** to select `adb` directly (or run **`Reload Environment`** followed by **`Reset executable`**).
- **Windows**:
  - Ensure `%LOCALAPPDATA%\Android\Sdk\platform-tools\adb.exe` is in `PATH` or bound in plugin permissions. All parsers normalize `\r\n` and `/` paths automatically.
- **Linux (`no permissions`)**:
  - Install `android-udev-rules`, add your user to the `plugdev` group, run `adb kill-server`, and reconnect USB.
- **Remote Development (`openidea-server`)**:
  - `process:adb` runs on the remote host (ideal for remote build servers or `adb -H`). `scrcpy` requires a local GUI display and cannot open a window on headless Linux hosts.

---

## Development, Testing & Packaging

```bash
# 1. Run native unit & MockHost integration tests
cargo test

# 2. Strict lint check
cargo clippy --all-targets -- -D warnings

# 3. Validate OpenIDEA manifest & capabilities (zero warnings)
openidea-plugin check

# 4. Build optimized release WASM bundle
openidea-plugin build

# 5. Sign and package for release (keep publisher.key outside Git!)
openidea-plugin keygen publisher.key
openidea-plugin pack . --key publisher.key --publisher owliao
```

## License

MIT
