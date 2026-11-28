# Phase 1: M1 Pure-Logic Core & Fixtures Tests (Steps 1.1 ~ 1.4)

## Goal

Build the complete, zero-host-I/O pure-Rust core layer and static fixtures test suite for OpenIDEA Android OToolkit (`owliao.android-otoolkit`), covering `models.rs`, `error.rs`, `validation.rs`, `adb/devices.rs` (pure parsing), and `project/{mod,gradle,manifest}.rs` (Steps 1.1 ~ 1.4 in `DEVELOPMENT_PLAN.md`).

**Product & Engineering Value**:
- Locks down all core domain models, security defenses, error diagnostics, and ADB/Gradle/Manifest parsers with deterministic native `cargo test` coverage before wiring OpenIDEA host I/O in Phase 2 (`v0.1.0`).
- Guarantees cross-platform correctness (macOS, Windows CRLF/backslashes, Linux `no permissions`) and lightweight WASM bundle constraints (zero `regex` crate) from day one.

## Confirmed Facts & Constraints

- **Authoritative Specs & Design**:
  - Roadmap: `DEVELOPMENT_PLAN.md` §三 Phase 1 (Steps 1.1–1.4, L142–166).
  - Engineering Design: `android_otoolkit_plan.md` §4.1 (models, L294–391), §5.1 (errors/validation/ADB parsing, L429–549), §5.2 (Gradle & Manifest parsing, L558–593), §5.3.2 (`output-metadata.json`, L633–648).
  - Project Guidelines: `.trellis/spec/rust-plugin/{index,directory-structure,error-handling,security-and-adb,parsers-and-testing}.md` and `.trellis/spec/guides/cross-platform-thinking-guide.md`.
- **Current Repository State**:
  - `Cargo.toml` (`edition = "2024"`, `crate-type = ["cdylib", "rlib"]`) currently declares `openidea-plugin = v0.1.55`, `serde = "1"` (`derive`), and `serde_json = "1"`. `quick-xml` is not yet added (`quick-xml` 0.37.5 and 0.42.0 are present in the local Cargo cache).
  - `src/lib.rs` (L1–644) contains the passing M0 spike implementation (`SpikeDevice`, `parse_devices_minimal`, `AndroidOToolkit`, 2 unit tests).
  - `settings.schema.json` locks default `ScrcpyOptions` values: `max_size = 1080`, `bit_rate = "8M"`, `turn_screen_off = false`, `always_on_top = false`, `stay_awake = true`.
  - `m0-android-sample/` provides a verified AGP project (`settings.gradle.kts`, `app/build.gradle.kts`, `app/src/main/AndroidManifest.xml`, `app/build/outputs/apk/debug/output-metadata.json`) suitable as real-world fixture reference.
- **Hard Engineering Constraints**:
  - **Pure-Rust Layering**: All Phase 1 modules (`models.rs`, `error.rs`, `validation.rs`, `adb/devices.rs` parse functions, `project/{mod,gradle,manifest}.rs`) must perform **zero `host::*` calls and zero filesystem/process I/O** so `cargo test` runs natively without the OpenIDEA WASM runtime.
  - **Lightweight Dependencies**: Only `openidea-plugin`, `serde`, `serde_json`, and `quick-xml` are permitted in `Cargo.toml`; `regex` is strictly forbidden.
  - **Minimal Capabilities**: No changes to `plugin.toml` capabilities; `process:sh`/`bash`/`cmd`/`powershell` remain forbidden.
  - **No `unwrap()`/`expect()` in Production Code**: All non-test error paths return `OToolkitError` or `Option`/`Result`.
  - **Preserve M0 Runtime**: Keep existing M0 `src/lib.rs` behavior compiling cleanly with zero warnings while exposing the new pure modules (`pub mod`) for integration tests and Phase 2 adoption.

## Requirements

### R-1.1 — Core Data Models & Error Diagnostic System (Step 1.1)
- Implement `src/models.rs`:
  - `DeviceState` (`Device`, `Unauthorized`, `Offline`, `Recovery`, `NoPermissions`, `Unknown(String)`), `DeviceTransport` (`Usb`, `Wifi { host, port }`, `Emulator`), `Device`.
  - `AndroidProject`, `AndroidModule`, `BuildVariant`, `AppTargetOverride`, `PendingDeployPipeline`, `PersistedState`, `ScrcpyOptions` (with `Default` matching `settings.schema.json`), and `OutputMetadata` / `OutputElement`.
  - All persisted structs (`PersistedState`, `AppTargetOverride`, `ScrcpyOptions`) must derive `#[serde(default)]` for forward/backward compatibility across schema updates.
- Implement `src/error.rs`:
  - Unified `OToolkitError` enum covering all 10 required categories (`UntrustedProject`, `BinaryNotFound`, `CapabilityDenied`, `NoDeviceConnected`, `DeviceUnauthorized`, `DeviceOffline`, `PackageNotDetected`, `ApkNotFound`, `InvalidInput`, `AdbFailed`).
  - Explicit `RecoveryAction` enum modeling recoverable flows (`UninstallAndReinstall`, `DowngradeOrReinstall`, `AdbReconnect`, `FallbackMonkeyLaunch`, `OpenTargetConfig`, `ShowSdkPathGuide`, `OpenPluginPermissions`, `RefreshDevices`, `ShowUdevGuide`, `PromptWifiReconnect`).
  - Pure diagnostic mapping functions (`diagnose_adb_output` and `diagnose_host_error`) covering all 10+ documented ADB/host error patterns from `.trellis/spec/rust-plugin/error-handling.md`:
    1. `device unauthorized`
    2. `device offline`
    3. `no permissions`
    4. `INSTALL_FAILED_UPDATE_INCOMPATIBLE`
    5. `INSTALL_FAILED_VERSION_DOWNGRADE`
    6. `INSTALL_FAILED_TEST_ONLY`
    7. `INSTALL_FAILED_INSUFFICIENT_STORAGE`
    8. `Activity class {...} does not exist`
    9. `unable to connect to` / `Connection refused`
    10. `Unknown package` (uninstall context, non-fatal / friendly message)
    11. `no program was confirmed for adb` (M0 S-01 verified `Error::Denied` diagnostic)
  - Implement `Display`, `std::error::Error`, and conversion to `openidea_plugin::Error`.

### R-1.2 — Input Whitelist Validation & POSIX Shell Escaping (Step 1.2)
- Implement `src/validation.rs`:
  - `validate_serial(s: &str) -> Result<&str, OToolkitError>`: non-empty, must not start with `-`, len ≤ 128, ASCII alphanumeric + `.` `_` `:` `-`.
  - `validate_package_name(pkg: &str) -> Result<&str, OToolkitError>`: ≥ 2 dot-separated segments, each starting with ASCII letter or `_`, remaining bytes ASCII alphanumeric or `_`.
  - `validate_deep_link(uri: &str) -> Result<&str, OToolkitError>`: non-empty, len ≤ 2048, contains `://`, no whitespace or control characters (`b <= 0x20 || b == 0x7F`).
  - `shell_escape_posix(raw: &str) -> String`: wraps in single quotes `'...'`, replacing internal `'` with `'\''`.
- Implement `tests/validation_tests.rs` verifying valid inputs and rejecting malicious/malformed payloads (`-s`, `--flag`, invalid package identifiers, single-segment names, `;rm -rf /`, quotes, backticks, `$()`, newlines, tabs, control chars, over-length inputs) plus POSIX escaping invariants.

### R-1.3 — Pure ADB Devices & Device IP Parsers (Step 1.3)
- Implement `src/adb/mod.rs` and pure parsing functions in `src/adb/devices.rs`:
  - `parse_adb_devices_l(stdout: &str) -> Vec<Device>`:
    - Strips `\r\n` via `.trim()`, ignores blank lines, `* daemon ...` startup noise, and `List of devices attached`.
    - Handles both single-token states (`device`, `unauthorized`, `offline`, `recovery`, unknown) and Linux multi-token `no permissions (...)` lines without losing trailing metadata (`transport_id`).
    - Extracts `model` (converting `_` to spaces), `product`, `device` (`device_name`), `transport_id`.
    - Infers `DeviceTransport`: `emulator-*` → `Emulator`; `rsplit_once(':')` with valid `u16` port and non-empty host → `Wifi { host, port }`; otherwise → `Usb`.
  - `parse_device_ip(route_out: &str, wlan_out: Option<&str>) -> Option<String>`:
    - Priority 1: `ip route` line containing `wlan0` and `src <ipv4>` (non-loopback).
    - Priority 2: any `ip route` line containing `src <ipv4>` (non-loopback, preferring RFC1918 private subnets).
    - Priority 3: fallback to `ip -f inet addr show wlan0` (`inet <ipv4>/<mask>`, non-loopback).
- Add static fixtures under `tests/fixtures/adb/` and integration tests in `tests/adb_parse_tests.rs` covering USB, Wi-Fi, emulator, `unauthorized`, `offline`, `no permissions`, Windows CRLF, daemon noise, empty/header-only outputs, and multi-interface `ip route` + `wlan0` fallback samples.

### R-1.4 — Static Android Project Parsers: Gradle, Manifest & Output Metadata (Step 1.4)
- Add `quick-xml` dependency to `Cargo.toml` (no `regex`).
- Implement `src/project/gradle.rs`:
  - `strip_gradle_comments(src: &str) -> String`: single-pass state machine stripping `// ...` and `/* ... */` while preserving single-quoted, double-quoted, and triple-quoted string literals (including `https://...` and escaped quotes).
  - `parse_settings_gradle(src: &str) -> Vec<(String, String)>`: supports single-line/multi-line Groovy & Kotlin DSL `include`, `project(":xxx").projectDir = file("...")` overrides, default `:a:b` → `a/b` `/` path normalization, and order-preserving deduplication.
  - `resolve_settings_modules(settings_content: Option<&str>, has_app_build_gradle: bool) -> Vec<(String, String)>`: applies the `:app` fallback when settings yields no modules and `app/build.gradle(.kts)` exists.
  - `parse_build_gradle(gradle_path: &str, dir_rel: &str, src: &str) -> Option<ParsedGradleModule>`: brace-depth block scanner supporting Groovy & Kotlin DSL:
    - Detects Application modules (`com.android.application`, `libs.plugins.android.application`, `id("com.android.application")`, `alias(libs.plugins.androidApplication)`, or `android {` + `applicationId`).
    - Extracts `namespace`, `defaultConfig.applicationId`, `buildTypes` (Groovy `debug {}` and KTS `getByName`/`named`/`create`/`register`/`maybeCreate`; auto-ensures AGP default `debug` & `release`), `flavorDimensions`, and `productFlavors` (`dimension`, `applicationId`, `applicationIdSuffix`).
    - Generates Cartesian product `BuildVariant` list across flavor dimensions × buildTypes with camelCase variant names, `:module:assemble<UpperCamel>` tasks, and stacked `application_id` (`base + flavorSuffixes + buildTypeSuffix`).
- Implement `src/project/manifest.rs`:
  - `parse_android_manifest(xml: &str) -> Result<ManifestInfo, OToolkitError>` using `quick-xml` streaming reader:
    - Extracts `<manifest package="...">`, deduplicated `<uses-permission android:name="..."/>`, and Launcher `<activity>` / `<activity-alias>` whose `<intent-filter>` contains both `android.intent.action.MAIN` and `android.intent.category.LAUNCHER` while skipping `tools:node="remove"` or `android:enabled="false"`.
  - `normalize_activity_name(raw: &str, namespace: &str) -> String`.
- Implement `src/project/mod.rs`:
  - Module aggregation helper `assemble_android_module(gradle, manifest) -> AndroidModule` (merging manifest `package` fallback, normalizing `launcher_activity`, merging `permissions`).
  - Pure `parse_output_metadata(json: &str) -> Result<OutputMetadata, serde_json::Error>` and `extract_primary_apk_filename(json: &str) -> Option<String>`.
- Add static fixtures under `tests/fixtures/project/` and integration tests in `tests/project_parse_tests.rs` covering single-module Groovy, multi-module KTS (including `projectDir` override), comment & `https://` literal traps, multi-dimension `flavorDimensions` + `applicationIdSuffix`, non-application library modules (ignored), `<activity-alias>` & disabled/removed activities, relative `.ui.MainActivity` / bare `MainActivity` normalization, and `output-metadata.json`.

### R-1.5 — Crate Exposure, Quality Gates & Progress Sync
- Expose `pub mod models; pub mod error; pub mod validation; pub mod adb; pub mod project;` in `src/lib.rs` without breaking M0 spike functionality.
- Add unit tests for `models.rs` (serde default/roundtrip) and `error.rs` (all 10+ ADB/host diagnostic patterns).
- Update `DEVELOPMENT_PLAN.md` Progress Dashboard and Phase 1 checklist (`1.1`–`1.4`) upon completion.

## Acceptance Criteria

- [ ] **AC-1 (Models & Serde Compatibility)**: All required models in `src/models.rs` compile; deserializing `{}` into `PersistedState`, `AppTargetOverride`, and `ScrcpyOptions` succeeds via `#[serde(default)]` with `ScrcpyOptions::default()` matching `settings.schema.json`.
- [ ] **AC-2 (Error Diagnostics)**: `src/error.rs` models all 10 `OToolkitError` variants and maps all 10+ documented ADB stderr / OpenIDEA host error patterns to actionable messages and `RecoveryAction` values, verified by unit tests.
- [ ] **AC-3 (Security Validation)**: `tests/validation_tests.rs` passes for valid serials/packages/deep links and rejects all injection/malformed cases (`-s`, invalid identifiers, shell metacharacters, whitespace/control chars), and verifies `shell_escape_posix` single-quote escaping.
- [ ] **AC-4 (ADB & IP Parsers)**: `tests/adb_parse_tests.rs` passes against fixtures under `tests/fixtures/adb/` covering USB, Wi-Fi, emulator, `unauthorized`, `offline`, `no permissions`, Windows CRLF, `* daemon` noise, and `ip route` + `wlan0` fallback.
- [ ] **AC-5 (Gradle, Manifest & Metadata Parsers)**: `tests/project_parse_tests.rs` passes against fixtures under `tests/fixtures/project/` covering comment/URL preservation, single-module Groovy, multi-module KTS + `projectDir`, `:app` fallback, multi-dimension `flavorDimensions` Cartesian variants + suffixes, library module exclusion, `<activity-alias>`, disabled/removed activity skipping, `normalize_activity_name`, and `output-metadata.json`.
- [ ] **AC-6 (Engineering Guardrails)**: Zero `host::*` or filesystem/process I/O inside Phase 1 pure modules; zero `regex` dependency in `Cargo.toml`; zero `unwrap()`/`expect()` in production code; `cargo test`, `openidea-plugin check`, and `openidea-plugin build` all pass with zero warnings.
- [ ] **AC-7 (Progress Sync)**: `DEVELOPMENT_PLAN.md` reflects completed Steps `1.1`–`1.4`.

## Out of Scope

- `src/state.rs` (`host::storage` persistence & LRU runtime operations) and refactoring `src/lib.rs` state machine / `resolve_active_device()` (Phase 2, Step 2.1).
- Live `adb` process execution, Wi-Fi USB→5555 / `adb pair`, ADB Idea actions, screenshot capture, and `adb shell` (Phase 2, Steps 2.2–2.3).
- Scrcpy runner (`src/runner/scrcpy.rs`) and `Body::Tree` production sidebar (`src/views/device_tree.rs`) (Phase 2, Steps 2.4–2.5).
- Gradle Run pipeline execution (`src/runner/gradle_run.rs`), ProcessLog/WebView Logcat, APK context menu, and Emulator launch (Phases 3–4).
