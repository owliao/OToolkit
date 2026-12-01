# OpenIDEA Android OToolkit

**English** | [简体中文](./README.zh-CN.md)

> [!NOTE]
> **Status: Active Development (WIP) · Built with AI**  
> This project is still under active development and is built with AI assistance. Features, UI layouts, and settings may evolve rapidly — feedback and issues are welcome.

All-in-one Android development, device debugging, and power-tools plugin for **OpenIDEA** — bringing a modern card-based Device Dashboard, real-time Status Bar & Toolbar device switcher, ADB Wi-Fi, ADB Idea actions, WebView Logcat, Device File Explorer (with `run-as` App Sandbox), Binary APK Analyzer, Android `R.*`/`@res` navigation & inline Color Picker, Gradle Version Catalog upgrades, VectorDrawable live preview, AVD Emulator launcher, and Scrcpy mirroring directly into your IDE.

- **Plugin ID**: `owliao.android-otoolkit`
- **Version**: `0.5.1`
- **Author**: `owliao <owliao@outlook.com>`
- **Target Runtime**: OpenIDEA `^1.16` (`wasm32-wasip2`, zero-blocking UI, zero-bundler WebViews)

---

## Screenshots

<table>
  <tr>
    <td align="center" valign="top" width="50%">
      <strong>Device Dashboard Sidebar</strong><br/>
      <sub>Multi-device cards, active switcher, Build &amp; Run CTA &amp; ADB Idea grids</sub><br/><br/>
      <img src="./docs/screenshots/devices-dashboard.png" alt="Android OToolkit Device Dashboard" width="320" />
    </td>
    <td align="center" valign="top" width="50%">
      <strong>Device File Explorer (with <code>run-as</code> Sandbox)</strong><br/>
      <sub>Standard <code>/sdcard</code> paths &amp; debug app private sandbox browsing</sub><br/><br/>
      <img src="./docs/screenshots/device-file-explorer.png" alt="Device File Explorer" width="320" />
    </td>
  </tr>
</table>

### Binary APK Analyzer (`*.apk`)
![Binary APK Analyzer](./docs/screenshots/apk-analyzer.png)

### Persistent WebView Logcat (`package:mine` + Clickable Stacktraces)
![Android WebView Logcat](./docs/screenshots/webview-logcat.png)

### VectorDrawable Live Preview & SVG Converter
![VectorDrawable Live Preview](./docs/screenshots/vector-preview.png)

---

## Highlights & Features

### 1. Modern Device Dashboard, Status Bar Switcher & Custom Icons
- **Card-Based Sidebar Dashboard (`android.devices`)**: Theme-adaptive (Dark & Light) WebView control panel with monochrome vector SVG icons, automatic device detection on open, active-device card highlighting, symmetric **3×2 quick tool tiles** (`Scrcpy`, `Logcat`, `All Logs`, `Files`, `Shell`, `Shot`), Target App identity card, full-width **`Build, Install & Run`** CTA, structured ADB Idea lifecycle/tool grids, and collapsible Recent Wi-Fi / Deep Link shortcuts.
- **Live Status Bar Device Indicator & Dropdown Menu**: Always-visible bottom status bar indicator (e.g. `📱 Pixel 8 · USB`, `📱 Pixel 9 · Wi-Fi`, `📱 No Android Device`) that auto-detects devices on project open and opens a native dropdown menu for **1-click device switching**, refresh, Wi-Fi connect/pair, AVD launch, Build & Run, Logcat, and Device Files.
- **Top Toolbar Quick Device Switcher (`mainToolbar`)**: Native smartphone icon beside the Run bar for instant Quick Pick device switching (with fallback actions to launch an AVD or connect via Wi-Fi when unplugged).
- **Custom Theme-Aware SVG Icon Set**: Dedicated Android OToolkit badge (`icon.svg` / `icon-dark.svg`) plus auto-tinting monochrome SVG icons for `Android OToolkit`, `Android Logcat`, `Device Files`, and the top toolbar switcher.

### 2. Android Resource Navigation & Inline Color Picker (`R.*` / `@res` + `colors.xml`)
- Generation-cached workspace resource index covering `res/values*/*.xml`, `res/layout*/*.xml` (`@+id`), and file resources (`drawable`, `mipmap`, `layout`, `menu`, `xml`, `raw`, `anim`, `animator`, `font`, `navigation`).
- **Go to Definition, Hover, Inlay Hints & Completion** across Kotlin, Java, and XML for `R.<type>.<name>` and `@<type>/<name>`, including multi-locale string previews and cycle-safe `@color/` alias resolution.
- **Native Gutter Color Swatches & Color Picker** (`LanguageFeatures::colors`): live swatches on `#RGB`/`#ARGB`/`#RRGGBB`/`#AARRGGBB`, Compose `Color(0xAARRGGBB)`, `@color/*`, and `R.color.*` — editable hex literals preserve their original format while symbolic references remain safely read-only.

### 3. Device File Explorer (`android.files`)
- Zero-bundler right-sidebar WebView (`web/files/`) supporting both standard device storage (`/sdcard`, `/sdcard/Download`, `/data/local/tmp`, etc.) and **Debug App Private Sandboxes (`run-as <package>`: `shared_prefs/`, `files/`, `databases/`, `cache/`)**.
- Pure-Rust Toybox/Busybox `ls -la` parser and Base64 decoder with breadcrumb navigation, quick-jump chips, search filter, 1-click Pull & Open in OpenIDEA, Save As, Upload (with guaranteed `/data/local/tmp` relay cleanup), New Folder, and confirmation-gated Delete (hard-blocking protected system roots).

### 4. Binary APK Analyzer Custom Editor (`android.apk-analyzer`)
- Clicking any `*.apk` opens a zero-bundler analyzer tab powered by OpenIDEA's chunked `binary = true` `readRange` API (`O(Central Directory)` memory — inspects 30–300+ MB APKs in milliseconds without reading the full archive).
- Displays APK vs uncompressed size breakdown (**DEX**, **Native `lib/<abi>` per ABI**, **Resources**, **Assets**, **META-INF**), **v1 / v2 / v3 / v3.1** signature scheme detection (`APK Sig Block 42`), searchable/sortable file tree, pure-JS binary `AndroidManifest.xml` (`AXML`) decoder (package, version, SDK, debuggable, permissions, components, copyable XML), and **1-click Install on Device**.

### 5. Gradle Version Catalog (`libs.versions.toml`) & 1-Click Upgrades
- **Go to Definition & Hover**: Jump from `libs.*`, `libs.plugins.*`, `libs.bundles.*`, and `libs.versions.*` in `build.gradle(.kts)` to `gradle/libs.versions.toml` (and custom `versionCatalogs` in `settings.gradle(.kts)`), plus internal `version.ref` and `[bundles]` navigation inside TOML.
- **Smart Completion**: Context-aware Gradle DSL snippets inside `dependencies { }` and `plugins { }`, segment-aligned multi-dot catalog completion, and `version.ref` / `[bundles]` completion in TOML.
- **Silent Update Checks & 1-Click Upgrades**: Background checks against Google Maven, Maven Central, and Gradle Plugin Portal on file open/save (optional `events` + `net:*`), surfacing latest stable versions via inline **Inlay Hints**, clickable **`↑ Update to <latest>` CodeLenses**, and **Hover / `Alt+Enter` Quick Fixes** (with native Undo support).

### 6. Android `VectorDrawable` Live Preview & Bidirectional SVG Converter
- Split Custom Editor (`web/vector/`) opens automatically beside `ic_*.xml` / `vd_*.xml` / `vec_*.xml` (or via `Open With` on any `*.xml`), rendering `<vector>`, `<group>` transforms, `<path>`, `<clip-path>`, `trimPath*`, `#AARRGGBB`, and `<gradient>` live with zoom/pan, grid, light/dark/checkerboard backgrounds, and tint preview.
- Bidirectional SVG ↔ Android `VectorDrawable` XML conversion via toolbar buttons or Project View context menu (`vector.svg-to-xml` / `vector.xml-to-svg`).

### 7. Persistent WebView Logcat (`android.logcat`)
- Dedicated bottom tool window (`web/logcat/`) bound to OpenIDEA theme tokens, defaulting to the active device and active project package (`package:mine`), with an inline **Start App** button to launch and auto-attach PID when stopped.
- Color-coded `3px` level gutter bars + `V/D/I/W/E/F` badges, `RingBuffer(maxLines)` (`android.logcat.maxLines`, default `10,000`) + `100ms` throttled virtual scroll, structured query (`tag:`, `-tag:`, `level:`, `pid:`, `/regex/`, keywords + `Cc`), pause/clear/export `.log`, and **1-click Kotlin/Java stacktrace jump-to-source**.

### 8. Lightweight Gradle Build & Run, APK Install, ADB Idea, Wi-Fi ADB, AVD & Scrcpy
- **Gradle Build & Run**: Static Groovy & Kotlin DSL parsing registers native OpenIDEA **Run Configurations** (`Android: app (debug)`, multi-dimension flavor variants) alongside **`Android: Build, Install & Run (Gradle)`**, chained with automatic 4-tier APK resolution, `adb install -r -t` conflict recovery (`INSTALL_FAILED_UPDATE_INCOMPATIBLE` / `VERSION_DOWNGRADE`), and app launch.
- **Right-Click `.apk` Install**: Right-click any `.apk` in the Project View to install directly onto the active device.
- **ADB Wi-Fi Debugging**: 1-click **USB → TCP/IP 5555** (auto-detects device WLAN IP), **Android 11+ Pairing (`adb pair`)**, recent Wi-Fi LRU reconnect, and per-device disconnect.
- **ADB Idea Quick Menu (`adb.quick-menu`)**: Start App (with `monkey` fallback), Restart, Kill, Clear Data, Clear Data & Restart, Uninstall, Manage Runtime Permissions, Send Deep Link (with per-project LRU history), Toggle Layout Bounds, and Configure Target Package / Activity.
- **AVD Emulator, Binary-Safe Screenshot, ADB Shell & Scrcpy**: Discover and launch local AVDs (`emulator -list-avds`), capture binary-safe screenshots with automatic cleanup, open managed `adb shell` terminals, and launch configurable `scrcpy` screen mirroring.

---

## Installation & Prerequisites

1. Build or obtain the signed package `owliao.android-otoolkit-0.5.1.oiplugin` (or link the source directory during development via `openidea-plugin link .`).
2. In OpenIDEA, open **Settings › Plugins › Install from Disk…** and select `owliao.android-otoolkit-0.5.1.oiplugin`.
3. Grant the required capabilities (`project.read`, `storage`, `process:adb`), and optionally enable extra capabilities (`process:gradle`, `process:scrcpy`, `process:emulator`, `project.write`, `editor.read`/`editor.write`, `events`, `net:*`) as needed.

### External CLI Dependencies (Not Auto-Downloaded)
All static IDE features (**Resource Navigation & Color Picker**, **Version Catalog**, **VectorDrawable Preview**, and **Binary APK Analyzer**) work **out of the box with zero external tools**.

Device debugging tools run locally on your machine and are **not auto-downloaded** by the WASM sandbox. The plugin includes a built-in **Environment & Install Guide** (click the wrench icon or **Setup** in the `Android OToolkit` sidebar) with OS-specific one-line install commands, copy buttons, and official download links:

- **ADB (`platform-tools`, Required for device debugging)**:
  - macOS: `brew install --cask android-platform-tools`
  - Windows: `winget install Google.PlatformTools`
  - Linux: `sudo apt install android-tools-adb`
  - Included automatically if Android Studio is installed.
- **Scrcpy (Optional, 60 FPS screen mirroring)**:
  - macOS: `brew install scrcpy` · Windows: `winget install Genymobile.scrcpy` · Linux: `sudo apt install scrcpy`
- **Gradle / Emulator (Optional)**: Projects with `./gradlew` auto-download Gradle on first run; Android Emulator is installed via Android Studio SDK Manager.

---

## Minimal Permissions Model

Android OToolkit strictly follows the **principle of least privilege** and never requests shell capabilities (`process:sh`, `process:bash`, `process:cmd`, or `process:powershell`).

| Capability | Level | Purpose |
| :--- | :---: | :--- |
| `project.read` | Required | Static scan of Gradle scripts, `AndroidManifest.xml`, `libs.versions.toml`, and `res/` |
| `storage` | Required | Persist active device, per-project target overrides, and Wi-Fi / Deep Link LRU history |
| `process:adb` | Required | Device discovery, Wi-Fi ADB, ADB Idea actions, File Explorer, Shell, Screenshot, and Logcat |
| `process:scrcpy` | Optional | Launch Scrcpy screen mirroring in a managed Terminal tab |
| `process:gradle` | Optional | Lightweight Gradle Build & Run and top-bar Run Configurations |
| `process:emulator` | Optional | List local AVDs (`emulator -list-avds`) and launch emulators in managed Terminal tabs |
| `project.write` | Optional | Save screenshots into custom `android.screenshotDir` or save converted SVG/VectorDrawable files |
| `editor.read` / `editor.write` | Optional | Read open editor buffers and apply native Undo-able 1-click Version Catalog upgrades |
| `events` | Optional | Observe `file-opened` / `file-saved` events for silent Version Catalog update checks & device auto-detect |
| `net:dl.google.com` / `net:repo1.maven.org` / `net:plugins.gradle.org` | Optional | Query remote `maven-metadata.xml` for latest stable dependency versions (gracefully skipped offline) |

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
| `android.logcat.maxLines` | `integer` | `10000` | WebView Logcat ring buffer capacity |

---

## Platform & Troubleshooting

- **macOS (`adb` not found in GUI `PATH`)**: Add `~/Library/Android/sdk/platform-tools` to `~/.zprofile`, or open **Settings › Plugins › Android OToolkit › Permissions** and click **Choose executable…** to bind `adb` directly.
- **Windows**: Ensure `%LOCALAPPDATA%\Android\Sdk\platform-tools\adb.exe` is in `PATH` or bound in plugin permissions. All parsers normalize `\r\n` and `/` paths automatically.
- **Linux (`no permissions`)**: Install `android-udev-rules`, add your user to the `plugdev` group, run `adb kill-server`, and reconnect USB.
- **After Reloading a Dev Plugin (Top Run Bar)**: If running a top-bar `Android: app (debug)` configuration right after clicking **Reload** in Plugins Settings shows *"the plugin that detected this configuration is no longer enabled"*, click **`⋮ › Reload Run Configurations`** on the Run bar (or launch via the sidebar **`Build, Install & Run`** button).

---

## Development, Testing & Packaging

```bash
# 1. Run native unit & MockHost integration tests
cargo test

# 2. Run APK Analyzer pure-JS parser tests
node tests/apk_parser_test.mjs

# 3. Strict lint check
cargo clippy --all-targets -- -D warnings

# 4. Build optimized release WASM bundle & validate manifest/SVGs
openidea-plugin build
openidea-plugin check .

# 5. Sign and package for release (keep publisher.key outside Git!)
openidea-plugin keygen publisher.key
openidea-plugin pack . --key publisher.key --publisher owliao
```

## Author & License

- **Author**: owliao (`owliao@outlook.com`)
- **License**: MIT
