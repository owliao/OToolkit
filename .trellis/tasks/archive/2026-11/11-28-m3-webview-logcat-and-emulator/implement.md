# Phase 4 (M3) Implementation Plan

## Execution Order

### Step 1 — Validation & Source Resolution (Pure Logic + Unit Tests)
1. [src/validation.rs](file:///Users/owliao/project/OToolkit/src/validation.rs):
   - Add `validate_avd_name` + unit tests (valid AVDs like `Medium_Phone_API_37.0`, rejecting leading `-`, spaces, `..`, shell metachars).
   - Add `validate_source_file_name` & `validate_jvm_class_name` for `jumpToSource` safety.
2. [src/project/mod.rs](file:///Users/owliao/project/OToolkit/src/project/mod.rs):
   - Add `strip_inner_class_suffix`, `candidate_source_paths`, and `resolve_source_location`.
   - Unit tests in `tests/project_parse_tests.rs` (Kotlin/Java, `$inner`, `$onCreate$1`, multi-module, flavors, external library `None`).

### Step 2 — AVD Emulator Launcher (`src/runner/emulator.rs`)
1. Create [src/runner/emulator.rs](file:///Users/owliao/project/OToolkit/src/runner/emulator.rs) and export in [src/runner/mod.rs](file:///Users/owliao/project/OToolkit/src/runner/mod.rs):
   - `parse_avd_list`, `list_avds`, `launch_avd`, plus `sdk_path_hint("emulator")` polish in [src/error.rs](file:///Users/owliao/project/OToolkit/src/error.rs).
   - `MockHost` unit tests: AVD list parsing (with INFO/WARNING noise and CRLF), single/multi launch, `BinaryNotFound` & `CapabilityDenied` graceful degradation.

### Step 3 — WebView Logcat Protocol Bridge (`src/views/logcat_bridge.rs` + `src/lib.rs` + `src/views/device_tree.rs`)
1. [src/views/logcat_bridge.rs](file:///Users/owliao/project/OToolkit/src/views/logcat_bridge.rs):
   - Define `VIEW_LOGCAT = "android.logcat"`, `LogcatDeviceOption`, `HostToWebMsg`, `WebToHostMsg` (`serde` tagged JSON).
   - Add `build_context_message`, `post_logcat_message`, `clear_device_logcat`, and `parse_web_message`.
   - Keep existing `open_logcat_preset` / `open_logcat_interactive` Terminal sessions working alongside the new WebView bridge.
   - Add `MockHost` unit tests for JSON roundtrip, `clearDeviceLogcat`, `refreshPid`, `jumpToSource`.
2. [src/views/device_tree.rs](file:///Users/owliao/project/OToolkit/src/views/device_tree.rs):
   - Add `TreeAction::LaunchEmulator` (`act:launch_emulator`) and render `▶ Launch AVD Emulator…` in `SECTION_DEVICES`.
3. [src/lib.rs](file:///Users/owliao/project/OToolkit/src/lib.rs):
   - Wire `emulator.launch` command, `TreeAction::LaunchEmulator`, and `adb.quick-menu` item.
   - Wire `Views::handle` for `VIEW_LOGCAT` (`ViewEvent::Message(raw)`): `ready`, `refreshContext`, `switchDevice`, `refreshPid`, `startApp`, `clearDeviceLogcat`, `jumpToSource`.
   - Push updated `HostToWebMsg::Context` to `VIEW_LOGCAT` on `set_active_device`, `refresh_devices`, `cmd_configure_target`, `cmd_app_start`, `cmd_app_restart`, `cmd_app_clear_and_restart`, and `execute_deploy_pipeline`.
   - Add `MockHost` integration tests for `android.logcat` message handling and `emulator.launch`.

### Step 4 — Zero-Bundler Vanilla WebView (`web/logcat/` + `plugin.toml`)
1. Create [web/logcat/index.html](file:///Users/owliao/project/OToolkit/web/logcat/index.html):
   - Single-line toolbar (device selector, count badge, `package:mine` pill + inline Start App CTA when stopped, structured query input + `Cc`, `V+`/`D+`/`I+`/`W+`/`E` chips, Pause / Clear View / Clear Device / Export `.log` monochrome SVG buttons) + virtual scroll log viewport + lightweight status footer + toast.
2. Create [web/logcat/style.css](file:///Users/owliao/project/OToolkit/web/logcat/style.css):
   - Bind `--openidea-*` Design Tokens with clean dark/light fallbacks, `data-theme="light|dark"` level palette (`V/D/I/W/E/F`), `3px` gutter bar, compact level pills, `E`/`W` soft row tint, project source link vs muted system frame.
3. Create [web/logcat/app.js](file:///Users/owliao/project/OToolkit/web/logcat/app.js):
   - `RingBuffer`, `parseLogcatLine`, `extractStackFrame`, `parseQueryTokens`, `matchesEntry` (exportable pure engine hook when running under Node for automated testing without breaking browser `<script>` loading!).
   - `pty-spawn` (`adb -s <serial> logcat -v threadtime -T 200`), **immediate `pty-ack`**, `incompleteLineBuffer`, `100ms` throttled batch filter & fixed-`24px` virtual scroll (`OVERSCAN = 20`), `textContent`-only DOM rendering, `window.openidea.saveFile` export, `beforeunload`/`pagehide` `pty-kill`.
4. Update [plugin.toml](file:///Users/owliao/project/OToolkit/plugin.toml) & [Cargo.toml](file:///Users/owliao/project/OToolkit/Cargo.toml):
   - Enable `[[contributes.views]]` for `android.logcat` (`location = "bottom"`, `web = "web/logcat/index.html"`).
   - Add `"on-view:android.logcat"` to `activation`.
   - Register `emulator.launch` command.
   - Bump version to `0.3.0`.

### Step 5 — Verification, Stress Benchmark & Docs Sync
1. Run JS engine unit + 30,000-line high-throughput stress test via `node`.
2. Run `cargo test`, `cargo clippy --all-targets -- -D warnings`, `openidea-plugin build`, `openidea-plugin check`.
3. Update [README.md](file:///Users/owliao/project/OToolkit/README.md), [DEVELOPMENT_PLAN.md](file:///Users/owliao/project/OToolkit/DEVELOPMENT_PLAN.md), and `.trellis/spec/webview/streaming-and-protocol.md` (with any newly added protocol fields like `startApp` / `switchDevice` / `maxLines`).
4. Ready for live OpenIDEA verification on `m0-android-sample` + `emulator-5554` (remembering the M0 WebKit cache note: Disable → Enable plugin or restart OpenIDEA after adding `web/logcat/`!).
