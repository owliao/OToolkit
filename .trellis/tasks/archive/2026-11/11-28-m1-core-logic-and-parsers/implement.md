# Phase 1 Implementation Plan (Steps 1.1 ~ 1.4)

## 1. Ordered Execution Checklist

### Step 1.1 — Core Data Models & Error Diagnostic System
- [ ] Create `src/models.rs`:
  - Define `DeviceState` (including `NoPermissions` + `is_online()`), `DeviceTransport`, `Device`.
  - Define `AndroidProject`, `AndroidModule`, `BuildVariant`, `AppTargetOverride`, `PendingDeployPipeline`, `PersistedState`, `ScrcpyOptions` (with `Default` + field defaults matching `settings.schema.json`), `OutputMetadata`, `OutputElement`.
  - Add unit tests verifying `#[serde(default)]` deserialization from `{}` and partial JSON objects plus round-trip serialization.
- [ ] Create `src/error.rs`:
  - Define `OToolkitError`, `RecoveryAction`, `AdbErrorContext`, `AdbDiagnostic`.
  - Implement `Display`, `std::error::Error`, `From<OToolkitError> for openidea_plugin::Error`.
  - Implement `diagnose_adb_output(...)` and `diagnose_host_error(...)` covering all 10+ ADB/host error categories from `.trellis/spec/rust-plugin/error-handling.md`.
  - Add unit tests verifying every error category, recovery action, and non-fatal `Unknown package` classification.

### Step 1.2 — Input Whitelist Validation & POSIX Shell Escaping
- [ ] Create `src/validation.rs`:
  - Implement `validate_serial`, `validate_package_name`, `validate_deep_link`, `shell_escape_posix`.
- [ ] Create `tests/validation_tests.rs`:
  - Test valid & invalid serials (including `-s`, `--help`, >128 chars, spaces, shell metachars).
  - Test valid & invalid package names (single segment, leading digit, hyphen, double/leading/trailing dots, underscores).
  - Test valid & invalid deep links (missing scheme, `;rm -rf /`, quotes, backticks, `$()`, `\n`/`\r`/`\t`/0x7F, >2048 chars).
  - Test `shell_escape_posix` (empty string, single quotes, multiple single quotes, injection strings, Unicode).

### Step 1.3 — Pure ADB Devices & Device IP Parsers + Fixtures
- [ ] Create `src/adb/mod.rs` and `src/adb/devices.rs`:
  - Implement `parse_adb_devices_l(stdout: &str) -> Vec<Device>`.
  - Implement `parse_device_ip(route_out: &str, wlan_out: Option<&str>) -> Option<String>`.
- [ ] Create static fixtures under `tests/fixtures/adb/`:
  - `devices_mixed_unix.txt` (USB + Wi-Fi + emulator + `unauthorized` + `offline` + `recovery`)
  - `devices_windows_crlf_daemon.txt` (Windows `\r\n` + `* daemon` startup noise)
  - `devices_linux_no_permissions.txt` (Linux udev `no permissions (...)` with `transport_id`)
  - `ip_route_multi_nic.txt` (multi-interface `ip route` with `wlan0`, `rmnet_data0`, `lo`)
  - `ip_addr_wlan0.txt` (`ip -f inet addr show wlan0` fallback output)
- [ ] Create `tests/adb_parse_tests.rs`:
  - Verify all fixtures plus edge cases (empty/header-only output, IPv4 private preference, loopback rejection, malformed IP tokens, model `_` → space formatting).

### Step 1.4 — Gradle, Manifest & Output Metadata Static Parsers + Fixtures
- [ ] Add `quick-xml = "0.37"` to `Cargo.toml` (confirm zero `regex` dependency).
- [ ] Create `src/project/gradle.rs`:
  - Implement `strip_gradle_comments` (single-pass state machine preserving single/double/triple quotes and `https://`).
  - Implement `parse_settings_gradle` and `resolve_settings_modules` (Groovy + KTS multiline `include`, `projectDir` override, `:app` fallback).
  - Implement `parse_build_gradle` (application detection, brace-depth block scanner, Groovy + KTS `buildTypes` with `debug`/`release` defaults, `flavorDimensions` × `productFlavors` Cartesian product, stacked `applicationIdSuffix`).
- [ ] Create `src/project/manifest.rs`:
  - Implement `parse_android_manifest` via `quick-xml` streaming reader (`<manifest package>`, `<uses-permission>` dedup, `<activity>` & `<activity-alias>` MAIN+LAUNCHER, skipping `tools:node="remove"` & `android:enabled="false"`).
  - Implement `normalize_activity_name`.
- [ ] Create `src/project/mod.rs`:
  - Re-export `gradle` and `manifest`.
  - Implement `assemble_android_module` and `parse_output_metadata` / `extract_primary_apk_filename`.
- [ ] Create static fixtures under `tests/fixtures/project/`:
  - `settings_groovy_multiline.gradle` (single quotes, multiline `include`, `projectDir` override, comments)
  - `settings_kts_multi_module.gradle.kts` (`include(...)`, `project(...).projectDir = file(...)`, `includeBuild` decoy)
  - `build_groovy_single.gradle` (single-module Groovy, `//` + `/* */` comment traps, `https://` string literal)
  - `build_kts_flavors.gradle.kts` (KTS `getByName`/`create`, multi-dimension `flavorDimensions`, `applicationId` + `applicationIdSuffix`)
  - `build_kts_library.gradle.kts` (`com.android.library` — must be ignored)
  - `manifest_standard.xml` (legacy `package`, permissions with duplicates, relative `.ui.MainActivity`)
  - `manifest_alias_and_disabled.xml` (disabled activity, `tools:node="remove"` activity, enabled `<activity-alias>` launcher)
  - `output_metadata_debug.json` (real AGP v3 format)
- [ ] Create `tests/project_parse_tests.rs` asserting every fixture and edge case.

### Step 1.5 — Wire Crate Exports, Verify Gates & Sync Progress
- [ ] Export `pub mod adb; pub mod error; pub mod models; pub mod project; pub mod validation;` in `src/lib.rs` (preserving existing M0 code).
- [ ] Run full verification suite (below).
- [ ] Update `DEVELOPMENT_PLAN.md` Progress Dashboard & Phase 1 checklist (`1.1`–`1.4`).
- [ ] Run `trellis-check` and `trellis-update-spec` review before Phase 3.4 commit.

---

## 2. Validation Commands

```bash
# 1. Native unit + integration tests (all pure-logic modules + fixtures)
cargo test

# 2. Strict compiler/clippy lint hygiene (if clippy installed)
cargo clippy --all-targets -- -D warnings

# 3. OpenIDEA manifest & WASM plugin static verification (zero warnings)
openidea-plugin check

# 4. Verify WASM release/debug compilation still succeeds cleanly
openidea-plugin build
```

---

## 3. Risky Areas & Rollback Points

| Risk | Mitigation | Rollback Point |
| :--- | :--- | :--- |
| **`quick-xml` API differences in `0.37`** (e.g., `BytesStart::attributes()` / `unescape_value`) | Check exact API against cached `quick-xml-0.37.5` during Step 1.4; keep streaming parser minimal and zero-allocation where simple. | Step 1.4 isolated to `Cargo.toml` + `src/project/manifest.rs`. |
| **Groovy/KTS DSL syntax diversity** (`flavorDimensions += listOf(...)`, `getByName("debug")`, `create("free")`, nested blocks inside `buildTypes`) | Track brace depth strictly per sub-block so nested `signingConfig { ... }` or `proguardFiles(...)` never corrupt sibling block detection; lock with KTS + Groovy fixtures. | Pure functions in `src/project/gradle.rs`; easy to iterate without touching other modules. |
| **WASM `cdylib` warnings on newly exported pure items** | `Cargo.toml` already has `crate-type = ["cdylib", "rlib"]`; verify `openidea-plugin check` & `openidea-plugin build` emit zero warnings. | `src/lib.rs` only adds 5 `pub mod` lines. |
| **Sandbox restriction on `cargo` binary** | Test in sandbox first; if macOS sandbox blocks `~/.cargo/bin/cargo`, request unsandboxed execution solely for `cargo` / `openidea-plugin` commands. | N/A |

---

## 4. Pre-Start Checklist

- [x] `prd.md` converged and lossless (no blocking open questions).
- [x] `design.md` specifies exact contracts, state machines, and boundaries.
- [x] `implement.md` defines ordered steps and verification gates.
- [ ] User explicitly approves this planning summary before running `task.py start 11-28-m1-core-logic-and-parsers`.
