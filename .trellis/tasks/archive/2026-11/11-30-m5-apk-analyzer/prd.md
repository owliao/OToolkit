# Step 6.3: APK Analyzer Custom Editor (`android.apk-analyzer`)

## Goal

Provide an Android Studio APK Analyzer-style zero-bundler Custom Editor inside OpenIDEA: clicking any `.apk` file in the workspace opens a rich visual analysis tab showing instant ZIP size breakdown (DEX / native `lib/<abi>` / `res/` / `assets/` / `META-INF`), signature scheme detection (v1 / v2 / v3), decoded binary `AndroidManifest.xml` metadata & permissions/components, and a 1-click **Install on Device** button — working smoothly even on 100+ MB APKs without loading the full archive into memory.

## Requirements

1. **Binary Custom Editor Registration (`plugin.toml`)**
   - Declare `[[contributes.customEditors]]` with `id = "android.apk-analyzer"`, `title = "Android APK Analyzer"`, `patterns = ["*.apk"]`, `priority = "default"`, `layout = "tab"`, `web = "web/apk/index.html"`, `binary = true` (bump `engines.openidea = "^1.16"`, verified against OpenIDEA v0.1.55 API 1.18).
   - Keep `required` capabilities strictly `["project.read", "storage", "process:adb"]`.

2. **Streaming ZIP & APK Signing Block Parser (`web/apk/apk-parser.js`)**
   - Uses OpenIDEA's `openidea.document.size()` + chunked `openidea.document.readRange(offset, length)` (`<= 1 MiB` per call) to read only the End of Central Directory (EOCD), ZIP64 EOCD (if present), and Central Directory (`PK\x01\x02`) — **O(Central Directory)** memory, never loading the entire APK!
   - Computes exact **APK Size Breakdown**:
     - Total file size (Download/APK size) vs Uncompressed size & entry count.
     - Categorized breakdown with stacked bar & table: **DEX (`classes*.dex`)**, **Native Libs (`lib/<abi>/*.so`, plus per-ABI breakdown: `arm64-v8a`, `armeabi-v7a`, `x86_64`, `x86`)**, **Resources (`res/` + `resources.arsc`)**, **Assets (`assets/`)**, **META-INF / Signatures**, and **Other**.
   - **Signature Scheme Detection**:
     - v1 JAR signature: presence of `META-INF/*.RSA` / `*.DSA` / `*.EC`.
     - v2 / v3 APK Signature Scheme: inspects the **APK Signing Block** (`"APK Sig Block 42"` magic immediately before the Central Directory offset) for scheme IDs `0x7109871a` (v2) and `0xf05368c0` / `0x1b93ad61` (v3 / v3.1).
   - **Interactive Entry Explorer**: searchable/sortable table of APK entries (filter by category or filename, sort by compressed size, raw size, or path) + hierarchical folder summary.

3. **Binary `AndroidManifest.xml` (`AXML`) Decoder (`web/apk/apk-parser.js`)**
   - Reads ONLY `AndroidManifest.xml` bytes via `readRange(localHeaderOffset, ...)` and inflates DEFLATE entries using the standard Web **`DecompressionStream("deflate-raw")`** (zero external JS libraries; supports STORED method 0 and DEFLATE method 8).
   - Pure-JS **Android Binary XML (`AXML`)** parser (UTF-8 & UTF-16 StringPool, ResourceIdMap, StartNamespace/StartElement/EndElement, typed attributes: string, int/hex, bool, reference, dimension/fraction).
   - Surfaces structured summary cards & tables:
     - `package` (`applicationId`), `versionName`, `versionCode`
     - `minSdkVersion`, `targetSdkVersion`, `compileSdkVersion`, `debuggable` badge
     - Permissions list (`<uses-permission>`)
     - Components list (`<activity>`, `<service>`, `<receiver>`, `<provider>` with Launcher and `exported="true"` badges)
     - Full pretty-printed decoded XML tab with copy button.

4. **1-Click Install on Active Device (`src/lib.rs`)**
   - Toolbar button **Install APK on Device** posts `{ type: "installApk" }` via `openidea.postMessage` to Rust `Views::handle("android.apk-analyzer", ...)`, which reads `ctx.editor().path()` and delegates to our existing `cmd_install_apk` (60s task budget + `INSTALL_FAILED_UPDATE_INCOMPATIBLE` / `DOWNGRADE` conflict recovery), posting status feedback back to the tab.

5. **Non-Functional Constraints & Verification**
   - Zero bundler/npm/CDN, zero raw `innerHTML` in `web/apk/`, zero new Rust crates, zero prod `unwrap()`/`expect()`.
   - Pure-JS parser (`web/apk/apk-parser.js`) tested via **Node.js automated unit test** against synthetic ZIP + AXML + APK Signing Block fixtures (plus `MockHost` Rust test verifying `android.apk-analyzer` install message routing!).

## Acceptance Criteria

- [ ] Clicking any `.apk` in OpenIDEA opens the APK Analyzer tab in `< 100ms` without loading full APK bytes into memory.
- [ ] Accurately displays total/uncompressed size, category breakdown (DEX, per-ABI Native Libs, Resources, Assets, META-INF), v1/v2/v3 signature badges, and searchable/sortable file list.
- [ ] Decodes binary `AndroidManifest.xml` (`AXML`) cleanly into package/version/SDK/debuggable cards, permissions, components, and formatted XML text.
- [ ] 1-click **Install APK on Device** button invokes `cmd_install_apk` for the open `.apk` with full conflict recovery.
- [ ] Node unit tests for ZIP/SigningBlock/AXML parser, Rust `MockHost` tests, static red-line audit, `cargo clippy`, `openidea-plugin build`, `openidea-plugin check`, and live OpenIDEA verification all pass.
