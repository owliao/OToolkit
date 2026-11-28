# Phase 1 Design: M1 Pure-Logic Core & Fixtures Tests

## 1. Architecture & Module Boundaries

Phase 1 introduces the **pure-logic core layer** of `openidea-android-otoolkit`, strictly decoupled from `openidea_plugin::host` and OS filesystem/process I/O. Because `Cargo.toml` configures `crate-type = ["cdylib", "rlib"]`, exporting these modules as `pub mod` in `src/lib.rs` allows:
1. Native `cargo test` execution (unit tests + `tests/*.rs` integration suites) without a WASM host.
2. Direct consumption by Phase 2–4 thin host adapter modules (`state.rs`, `adb/actions.rs`, `runner/*`, `views/*`) compiled to `wasm32-wasip2`.

```text
src/
├── lib.rs                 # Existing M0 spike runtime (preserved) + `pub mod` exports
├── models.rs              # Pure domain & persisted data models (zero host I/O)
├── error.rs               # OToolkitError, RecoveryAction, stderr/host diagnostics
├── validation.rs          # Whitelist validators + shell_escape_posix
├── adb/
│   ├── mod.rs             # Re-exports pure parsers (Phase 2 adds host executor)
│   └── devices.rs         # parse_adb_devices_l, parse_device_ip
└── project/
    ├── mod.rs             # assemble_android_module, parse_output_metadata, re-exports
    ├── gradle.rs          # strip_gradle_comments, settings/build Groovy+KTS parsers
    └── manifest.rs        # quick-xml streaming AndroidManifest.xml parser

tests/
├── fixtures/
│   ├── adb/               # devices -l & ip route / wlan0 text samples
│   └── project/           # Groovy/KTS settings, build.gradle, manifests, output-metadata
├── validation_tests.rs
├── adb_parse_tests.rs
└── project_parse_tests.rs
```

**Dependency Graph (Acyclic)**:
- `models.rs` → `serde`, `serde_json`
- `error.rs` → `openidea_plugin::Error` (conversion only, zero `host::*` calls)
- `validation.rs` → `error.rs`
- `adb/devices.rs` → `models.rs`
- `project/gradle.rs` → `models.rs`
- `project/manifest.rs` → `quick_xml`, `error.rs`
- `project/mod.rs` → `models.rs`, `gradle.rs`, `manifest.rs`, `serde_json`

---

## 2. Data Models Contract (`src/models.rs`)

### 2.1 Device Models
- `DeviceState`:
  - `Device`, `Unauthorized`, `Offline`, `Recovery`, `NoPermissions`, `Unknown(String)`
  - Helper `pub fn is_online(&self) -> bool` (`matches!(self, Self::Device)`).
  - Rationale for explicit `NoPermissions`: Linux `adb devices -l` outputs multi-word `no permissions (...)` which requires dedicated recognition for `android-udev-rules` guidance (`.trellis/spec/guides/cross-platform-thinking-guide.md`).
- `DeviceTransport`:
  - `Usb`
  - `Wifi { host: String, port: u16 }`
  - `Emulator`
- `Device`:
  - `serial`, `state`, `transport`, `model`, `product`, `device_name`, `transport_id`, `android_version`.
  - Derives `Debug, Clone, PartialEq, Eq, Serialize, Deserialize`.

### 2.2 Project & Deploy Models
- `AndroidProject`: `root_path: String`, `modules: Vec<AndroidModule>`, `has_gradlew: bool`
- `AndroidModule`: `gradle_path`, `dir_rel`, `base_application_id`, `namespace`, `launcher_activity`, `permissions`, `variants`
- `BuildVariant`: `name`, `flavors: Vec<String>`, `build_type`, `application_id`, `assemble_task`
- `PendingDeployPipeline`: `run_id`, `module_gradle_path`, `module_dir_rel`, `variant`, `device_serial`, `launcher_activity`, `auto_open_logcat`
- `OutputMetadata` / `OutputElement` (`#[serde(rename_all = "camelCase")]`): matches AGP `output-metadata.json` v3 schema verified in `m0-android-sample/app/build/outputs/apk/debug/output-metadata.json`.

### 2.3 Persisted State & Schema Evolution
All persisted structs carry `#[serde(default)]` and `Default`:
- `AppTargetOverride`: all 5 fields `Option<String>`, `#[serde(default)]`.
- `PersistedState`: `active_device_serial`, `target_override`, `recent_wifi_hosts`, `recent_deep_links`, `scrcpy_options`, `#[serde(default)]`.
- `ScrcpyOptions`: `#[serde(default)]` with custom `Default` matching `settings.schema.json`:
  - `max_size: 1080`
  - `bit_rate: "8M".to_owned()`
  - `turn_screen_off: false`
  - `always_on_top: false`
  - `stay_awake: true`
  - Individual field `#[serde(default = "...")]` helpers ensure partial JSON objects (e.g., `{"max_size": 720}`) preserve non-zero defaults (`bit_rate = "8M"`, `stay_awake = true`) instead of Rust's `0`/`""`/`false`!

---

## 3. Error Taxonomy & Diagnostic Mapping (`src/error.rs`)

### 3.1 Core Enums
- `OToolkitError` (`Debug, Clone, PartialEq, Eq`):
  - `UntrustedProject`
  - `BinaryNotFound { program: &'static str, hint: String }`
  - `CapabilityDenied { capability: String }`
  - `NoDeviceConnected`
  - `DeviceUnauthorized { serial: String }`
  - `DeviceOffline { serial: String }`
  - `PackageNotDetected`
  - `ApkNotFound { searched_dir: String }`
  - `InvalidInput { field: &'static str, reason: String }`
  - `AdbFailed { subcommand: String, exit_code: i32, stderr: String, recovery: Option<RecoveryAction> }`
- `RecoveryAction` (`Debug, Clone, PartialEq, Eq`):
  - `UninstallAndReinstall { serial: String, package: String, apk_path: String }`
  - `DowngradeOrReinstall { serial: String, package: String, apk_path: String }`
  - `AdbReconnect { serial: String }`
  - `FallbackMonkeyLaunch { serial: String, package: String }`
  - `OpenTargetConfig`
  - `ShowSdkPathGuide`
  - `OpenPluginPermissions { program: &'static str }`
  - `RefreshDevices`
  - `ShowUdevGuide`
  - `PromptWifiReconnect`

### 3.2 Diagnostic Context & Pure Mapper
Introduce lightweight context + result structs so callers (Phase 2/3) pass whatever metadata they have without duplicating string matching:
```rust
#[derive(Debug, Clone, Default)]
pub struct AdbErrorContext {
    pub serial: Option<String>,
    pub package: Option<String>,
    pub apk_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbDiagnostic {
    pub error: OToolkitError,
    pub user_message: String,
    pub non_fatal: bool, // true for e.g. uninstall "Unknown package"
}
```
`diagnose_adb_output(subcommand: &str, exit_code: i32, stdout: &str, stderr: &str, ctx: &AdbErrorContext) -> AdbDiagnostic`:
- Inspects combined `stderr` + `stdout` (since `adb install` / `adb uninstall` / `am start` often emit error tokens like `Failure [INSTALL_FAILED_...]` or `Unknown package` on **stdout** rather than stderr!).
- Deterministic priority matching:
  1. `device unauthorized` → `DeviceUnauthorized { serial }` + `RefreshDevices` hint.
  2. `device offline` → `DeviceOffline { serial }` + `AdbReconnect` hint.
  3. `no permissions` → `AdbFailed` with `ShowUdevGuide` (`android-udev-rules`).
  4. `INSTALL_FAILED_UPDATE_INCOMPATIBLE` → `AdbFailed` with `UninstallAndReinstall` (when context supplies serial/package/apk_path, else `None` with clear message).
  5. `INSTALL_FAILED_VERSION_DOWNGRADE` → `AdbFailed` with `DowngradeOrReinstall`.
  6. `INSTALL_FAILED_TEST_ONLY` → `AdbFailed` noting `-t` flag requirement.
  7. `INSTALL_FAILED_INSUFFICIENT_STORAGE` → `AdbFailed` prompting storage cleanup.
  8. `Activity class` + `does not exist` → `AdbFailed` with `FallbackMonkeyLaunch` (if serial+package present) or `OpenTargetConfig`.
  9. `unable to connect to` or `Connection refused` → `AdbFailed` with `PromptWifiReconnect`.
  10. `Unknown package` (or `DELETE_FAILED_INTERNAL_ERROR` / uninstall context with `Unknown package`) → `non_fatal: true`, friendly message `"App is not installed on this device"`.
  11. Default fallback → `AdbFailed { subcommand, exit_code, stderr, recovery: None }`.

`diagnose_host_error(program: &'static str, raw_err: &str) -> OToolkitError`:
- Matches M0 S-01 verified message `no program was confirmed for` → `BinaryNotFound { program, hint }` guiding `Settings › Plugins › Android OToolkit › Permissions › Choose executable...` (or `Reload Environment` + `Reset executable`), paired with helper `host_error_recovery()` returning `OpenPluginPermissions { program }`.
- Matches `not found` / `No such file or directory` / `ENOENT` → `BinaryNotFound` with cross-platform SDK path hints (macOS `~/Library/Android/sdk/platform-tools/adb`, Windows `%LOCALAPPDATA%\Android\Sdk\platform-tools\adb.exe`, Linux `platform-tools/adb`).
- Matches `denied` / `permission` → `CapabilityDenied`.

---

## 4. Input Validation & POSIX Escaping (`src/validation.rs`)

Strictly implements the dual defense contract in `.trellis/spec/rust-plugin/security-and-adb.md`:
1. `validate_serial(s)`: rejects empty, leading `-`, `len > 128`, or bytes outside `[A-Za-z0-9._:-]`.
2. `validate_package_name(pkg)`: splits on `.`, requires `>= 2` non-empty segments, each starting with `[A-Za-z_]` and continuing with `[A-Za-z0-9_]`. (Rejects leading/trailing/double dots automatically since empty segments fail the first-byte check.)
3. `validate_deep_link(uri)`: rejects empty, `len > 2048`, missing `://`, empty scheme before `://`, or any byte `<= 0x20` or `== 0x7F`.
4. `shell_escape_posix(raw)`: wraps in `'...'`, turning every `'` into `'\''`. Guarantees metacharacters (`;`, `|`, `&`, `$()`, `` ` ``, `*`, `?`, `\`, `"`) are inert inside Android `/system/bin/sh`.

---

## 5. ADB & IP Route Pure Parsers (`src/adb/devices.rs`)

### 5.1 `parse_adb_devices_l(stdout: &str) -> Vec<Device>`
Line-by-line state parser:
1. Trim whitespace (`\r\n`, spaces, tabs). Skip empty lines, `* daemon` lines, and `List of devices attached`.
2. Split off `serial` (first whitespace-delimited token) and remainder `rest`.
3. Detect state on `rest`:
   - If `rest` starts with `"no permissions"` (exact or followed by whitespace/punctuation): set `state = DeviceState::NoPermissions`. Scan remaining tokens after `"no permissions"` for `k:v` metadata (skipping parenthesized/bracketed help prose, keeping tokens like `transport_id:3`).
   - Otherwise take the next whitespace token as `state_str`: `"device"` → `Device`, `"unauthorized"` → `Unauthorized`, `"offline"` → `Offline`, `"recovery"` → `Recovery`, other → `Unknown(state_str.to_owned())`.
4. Parse remaining `k:v` tokens:
   - `model:<v>` → `Some(v.replace('_', " "))`
   - `product:<v>` → `Some(v)`
   - `device:<v>` → `Some(v)`
   - `transport_id:<v>` → `Some(v)`
5. Infer `DeviceTransport`:
   - `serial.starts_with("emulator-")` → `DeviceTransport::Emulator`
   - `serial.rsplit_once(':')` where `!host.is_empty()` and `port.parse::<u16>().is_ok()` → `DeviceTransport::Wifi { host, port }`
   - Otherwise → `DeviceTransport::Usb`.

### 5.2 `parse_device_ip(route_out: &str, wlan_out: Option<&str>) -> Option<String>`
1. Helper `extract_src_ip(line: &str) -> Option<Ipv4Addr>`: walks whitespace tokens; when token == `"src"`, parses next token as `Ipv4Addr` and rejects loopback (`ip.is_loopback()`).
2. Scan `route_out.lines()`:
   - Tier 1: line contains interface token `"wlan0"` (e.g., `dev wlan0`) and valid non-loopback `src <ip>` → return immediately.
   - Tier 2: first non-loopback RFC1918 private IPv4 (`ip.is_private()`) found via `src <ip>` across any interface (saved as best fallback).
   - Tier 3: first non-loopback non-link-local IPv4 found via `src <ip>` (saved if no private IP found).
3. If `route_out` yields nothing and `wlan_out` is `Some(text)`:
   - Scan lines for token `"inet"` followed by `<ip>/<prefix>`, parse `<ip>` as `Ipv4Addr`, reject loopback, return first match.

---

## 6. Static Android Project Parsers (`src/project/`)

### 6.1 Comment Stripper (`strip_gradle_comments`)
Single-pass byte/char state machine with states:
- `Normal`
- `LineComment` (until `\n`, preserving `\n` so line boundaries stay intact!)
- `BlockComment` (until `*/`, preserving `\n` characters to keep line boundaries)
- `SingleQuote` (`'...'`, honoring `\\` and `\'`)
- `DoubleQuote` (`"..."`, honoring `\\` and `\"`)
- `TripleSingleQuote` (`'''...'''`)
- `TripleDoubleQuote` (`"""..."""`)

Preserves all string contents intact (including `https://example.com` and `/* not a comment */` inside quotes).

### 6.2 `settings.gradle(.kts)` Module Discovery (`parse_settings_gradle`)
1. Run `strip_gradle_comments(src)`.
2. Scan for `include` statements (word boundary before `include`, followed by whitespace or `(` — avoiding false matches on identifiers like `includeBuild`!):
   - If followed by `(`: collect all quoted string literals until matching `)`.
   - Otherwise (Groovy unparenthesized `include ':app', ':core:net'` including trailing-comma multiline continuation): collect comma-separated quoted string literals across continuation lines.
   - Normalize each module path: ensure leading `:`, trim whitespace.
   - Default `dir_rel`: strip leading `:`, replace `:` with `/` (e.g., `:core:net` → `core/net`).
3. Scan for `project("<mod>").projectDir = file("<dir>")` (and KTS `File(...)` / `file(...)` with single or double quotes, optional `rootDir` prefix ignored or handled cleanly):
   - Normalize `dir` slashes (`\` → `/`, trim leading `./` and trailing `/`).
   - Override matching module's `dir_rel` in the map.
4. `resolve_settings_modules(settings_content, has_app_build_gradle)`:
   - If parsed list is empty and `has_app_build_gradle` is true, returns `[ (":app", "app") ]`.

### 6.3 `build.gradle(.kts)` Brace-Depth Block Lexer (`parse_build_gradle`)
Zero-`regex` tokenizer & brace-depth block extractor:
1. Run `strip_gradle_comments(src)`.
2. **Application module check**:
   - Returns `None` if not an application module.
   - Recognized if source contains any of: `com.android.application`, `libs.plugins.android.application`, `libs.plugins.androidApplication`, or (contains `android` block AND `applicationId`).
   - Library modules (`com.android.library`) without `applicationId` return `None`.
3. **Block extractor `find_named_block(src, name)`**:
   - Scans tokens outside string literals for identifier `name` immediately followed by `{`, then captures the balanced `{ ... }` slice tracking string literals and brace depth.
4. Inside `android { ... }`:
   - `namespace`: scans top-level (depth 0 inside `android`) for `namespace` followed by `=` or whitespace + quoted string.
   - `flavorDimensions`: supports:
     - Groovy: `flavorDimensions "tier", "env"` or `flavorDimensions("tier", "env")`
     - KTS: `flavorDimensions += listOf("tier", "env")`, `flavorDimensions += "tier"`, `flavorDimensions.add("tier")`, `flavorDimensions.addAll(listOf(...))`
   - `defaultConfig { ... }`: extracts `applicationId`.
   - `buildTypes { ... }`: iterates direct child blocks (depth 0 → 1):
     - Supports Groovy `<name> { ... }` and KTS `getByName("<name>") { ... }`, `named("<name>") { ... }`, `create("<name>") { ... }`, `maybeCreate("<name>") { ... }`, `register("<name>") { ... }`.
     - Extracts `applicationIdSuffix` and optional `applicationId`.
     - Ensures `"debug"` and `"release"` exist (inserting empty default entries if absent, preserving deterministic order: `debug`, `release`, then custom build types).
   - `productFlavors { ... }`: iterates direct child blocks using the same Groovy/KTS header parser:
     - Extracts `dimension`, `applicationId`, `applicationIdSuffix`.
5. **Variant Cartesian Product**:
   - Base `application_id` = `defaultConfig.applicationId` (or `namespace` fallback when `applicationId` omitted).
   - If `productFlavors` is empty: generate one `BuildVariant` per `buildType`.
   - If `productFlavors` is non-empty:
     - Determine ordered dimensions from `flavorDimensions` (if empty, collect unique dimensions in flavor discovery order; flavors without explicit `dimension` fall into the single dimension if only 1 exists, or `"default"`).
     - Compute Cartesian product across non-empty dimension buckets, then pair with each `buildType`.
     - Naming:
       - `name`: first segment lowercase-initial, subsequent segments UpperCamelCase (e.g., `["free", "staging"]` + `"debug"` → `"freeStagingDebug"`).
       - `assemble_task`: `format!("{gradle_path}:assemble{upper_camel}")` (e.g., `":app:assembleFreeStagingDebug"`).
       - `application_id`: start from last flavor overriding `applicationId` (or `base`), append each flavor's `applicationIdSuffix` in dimension order, then append `buildType.applicationIdSuffix`.

### 6.4 `AndroidManifest.xml` Streaming Parser (`src/project/manifest.rs`)
Uses `quick_xml::Reader` (`quick-xml = "0.37"`, cached locally, zero extra features needed):
- Tracks element state via lightweight booleans + depth counter:
  - `<manifest>`: reads `package` attribute.
  - `<uses-permission>`: reads `android:name`, inserts into `permissions` if not already seen.
  - `<activity>` / `<activity-alias>` (`Event::Start` only — empty self-closing activity cannot contain an `<intent-filter>`):
    - Checks `tools:node == "remove"` or `android:enabled == "false"`; if so, marks `active_component = None` (ignored).
    - Otherwise records `active_component = Some(android_name)` and `component_depth`.
  - `<intent-filter>` inside an active component: resets `has_main = false; has_launcher = false; in_intent_filter = true`.
  - `<action>` / `<category>` inside `<intent-filter>`: sets `has_main` on `android.intent.action.MAIN`, `has_launcher` on `android.intent.category.LAUNCHER`.
  - On `</intent-filter>`: if `has_main && has_launcher && launcher_activity.is_none()`, saves `active_component`.
  - On `</activity>` / `</activity-alias>`: clears `active_component`.
- `normalize_activity_name(raw, namespace)`:
  - If `namespace.is_empty()` → `raw.to_owned()`.
  - If `raw.starts_with('.')` → `format!("{namespace}{raw}")`.
  - If `!raw.contains('.')` → `format!("{namespace}.{raw}")`.
  - Else → `raw.to_owned()`.

---

## 7. Tradeoffs, Compatibility & Rollback

- **`quick-xml` Version Choice**: Pin `quick-xml = "0.37"` (matching locally cached `quick-xml-0.37.5.crate` so offline builds/tests work cleanly without network surprises; note `0.37` is mature and lightweight for `wasm32-wasip2`).
- **No `regex` Crate**: Hand-written state machines keep WASM binary size small and avoid compile-time/runtime overhead. Edge cases (triple quotes, escaped quotes, KTS `getByName`/`create`, multi-word `no permissions`) are explicitly locked via fixture tests.
- **M0 Spike Preservation**: `src/lib.rs` retains M0 spike commands untouched during Phase 1 (only adding `pub mod` declarations), eliminating any risk of breaking `openidea-plugin check` / M0 behavior before Phase 2's full state-machine integration.
- **Rollback**: Every Phase 1 module is additive (`src/models.rs`, `src/error.rs`, `src/validation.rs`, `src/adb/`, `src/project/`, `tests/`), with minimal edits to `Cargo.toml` and `src/lib.rs`. Rolling back any step is isolated and trivial.
