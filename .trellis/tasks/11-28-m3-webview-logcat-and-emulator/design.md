# Phase 4 (M3) Technical Design

## 1. Architecture Overview

Phase 4 adds two clean vertical slices onto the existing M1/M2 architecture without changing required capabilities (`project.read`, `storage`, `process:adb`) or adding any Rust crate dependencies:

1. **Persistent Bottom WebView Logcat (`web/logcat/` ↔ `src/views/logcat_bridge.rs` ↔ `src/project/mod.rs`)**
2. **AVD Emulator Launcher (`src/runner/emulator.rs` ↔ `src/views/device_tree.rs` ↔ `src/lib.rs`)**

```text
┌─────────────────────────────────────────────────────────────────────────┐
│ OpenIDEA Bottom Tool Window: android.logcat (sandboxed <iframe>)       │
│   web/logcat/index.html + style.css + app.js (Zero-Bundler Vanilla)    │
│                                                                         │
│  [ptyBridge.ts] <── pty-spawn / pty-ack (immediate!) / pty-kill ──>     │
│        adb -s <serial> logcat -v threadtime -T 200                      │
│                                                                         │
│  [openidea.postMessage / onMessage] <── JSON HostToWebMsg / WebToHostMsg│
└───────────────────────────────┬─────────────────────────────────────────┘
                                │ ViewEvent::Message / host::post_view_message
                                ▼
┌─────────────────────────────────────────────────────────────────────────┐
│ Rust WASM Plugin (AndroidOToolkit)                                      │
│  • src/views/logcat_bridge.rs : protocol types, context builder,        │
│    message dispatcher, PID query, clearDeviceLogcat, terminal fallback  │
│  • src/project/mod.rs         : resolve_source_location() + open_location│
│  • src/runner/emulator.rs     : parse_avd_list(), launch_avd()          │
│  • src/validation.rs          : validate_avd_name(), validate_file_name │
└─────────────────────────────────────────────────────────────────────────┘
```

## 2. WebView Logcat Protocol & Engine (`web/logcat/` & `src/views/logcat_bridge.rs`)

### 2.1 Single-Source JSON Protocol
Backward-compatible extension of `.trellis/spec/webview/streaming-and-protocol.md`:

```typescript
// WASM -> WebView (host::post_view_message("android.logcat", json))
type LogcatDeviceOption = {
  serial: string;
  name: string;
  transport: "USB" | "Wi-Fi" | "Emulator";
  online: boolean;
};

type HostToWebMsg =
  | {
      type: "context";
      serial?: string;
      model?: string;
      packageName?: string;
      pid?: string;
      namespace?: string;
      maxLines: number;
      defaultLevel: "V" | "D" | "I" | "W" | "E";
      devices: LogcatDeviceOption[];
      statusMessage?: string;
    }
  | { type: "clearConfirmed"; serial: string }
  | { type: "sourceResolved"; ok: boolean; message?: string; path?: string; line?: number }
  | { type: "notice"; level: "info" | "warn" | "error"; message: string };

// WebView -> WASM (window.openidea.postMessage(json))
type WebToHostMsg =
  | { type: "ready" }
  | { type: "refreshContext" }
  | { type: "switchDevice"; serial: string }
  | { type: "refreshPid"; serial: string; packageName: string }
  | { type: "startApp"; serial: string; packageName: string }
  | { type: "clearDeviceLogcat"; serial: string }
  | { type: "jumpToSource"; className: string; fileName: string; line: number };
```

### 2.2 OpenIDEA PTY Backpressure & Lifecycle Contract
- `WebView.tsx` intercepts messages with `op.startsWith("pty-")` inside `ptyBridge.ts` before forwarding non-PTY JSON to Rust (`ViewEvent::Message`).
- **Session spawn**:
  ```js
  window.openidea.postMessage(JSON.stringify({
    op: "pty-spawn",
    sessionId: `otoolkit-logcat-${++sessionSeq}`,
    program: "adb",
    args: ["-s", serial, "logcat", "-v", "threadtime", "-T", "200"],
    cols: 240,
    rows: 40,
  }));
  ```
  Note: `adb logcat` runs unfiltered at PTY level (still bounded with `-T 200` to stay far below 256 KiB) so the user can toggle `package:mine` ON/OFF, change level chips (`V+`/`D+`/`I+`/`W+`/`E`), or adjust queries instantaneously in-memory without restarting `adb`!
- **Immediate `pty-ack`**:
  In `window.openidea.onMessage`, when `msg.op === "pty-data"`:
  1. Immediately send `window.openidea.postMessage(JSON.stringify({ op: "pty-ack", sessionId: msg.sessionId, sequence: msg.sequence }))`.
  2. Ignore stale chunks whose `sessionId !== activeSessionId`.
  3. Feed `msg.data` into `incompleteLineBuffer` → strip `\r` → split `\n` → parse `threadtime` or continuation → push into `RingBuffer(maxLines)` → mark `dirty = true`.
- **Clean shutdown**:
  Send `pty-kill` on device switch, reconnect, stop, `beforeunload`, and `pagehide`.

### 2.3 Parsing, Stacktrace Detection & Virtual Scrolling (`web/logcat/app.js`)
- **`threadtime` regex**:
  `/^(\d{2}-\d{2}\s+(\d{2}:\d{2}:\d{2}\.\d{3}))\s+(\d+)\s+(\d+)\s+([VDIWEFA])\s+(.*?)\s*:\s?(.*)$/`
  - Maps `F`/`A` to level `"F"` (`LEVEL_ORDER = { V: 0, D: 1, I: 2, W: 3, E: 4, F: 5 }`).
  - Lines not matching header (excluding `--------- beginning of ...` banner lines which become subtle system info entries) inherit `{ pid, level, tag }` from `lastEntry` with `isContinuation = true`.
- **Stacktrace frame extraction** (pure helper, testable in Node):
  - Matches Java/Kotlin frames: `/^\s*at\s+([A-Za-z0-9_.$]+)\.[A-Za-z0-9_<>$]+\(([A-Za-z0-9_$-]+\.(?:kt|java)):(\d+)\)/`
  - Determines `isOwnSource`: returns `true` when `namespace` or `packageName` root prefix (first 2–3 segments, stripping `.debug`/`.staging` suffix) matches `className` prefix, and never matches `android.` / `androidx.` / `java.` / `kotlin.` / `dalvik.` / `com.android.` / `com.google.android.`.
- **Virtual scroll**:
  - Fixed `ROW_HEIGHT = 24` px, `OVERSCAN = 20`.
  - Inner spacer height = `filteredIndices.length * ROW_HEIGHT`.
  - Only rows `[startIdx..endIdx]` are materialized inside an absolutely-positioned viewport slice (or recycled DOM pool) using `textContent` strictly.
  - `setInterval(flushRender, 100)` recomputes filtered indices only when `dirty` or filter state changed, preserving auto-scroll to bottom unless `paused` or the user scrolled up.
- **Export `.log`**:
  - Uses OpenIDEA's built-in `window.openidea.saveFile({ name: "logcat_<serial>.log", data, filters: [{ name: "Log file", extensions: ["log", "txt"] }] })` (verified in `frame-bridge.js:224`).

### 2.4 Stacktrace Source Resolution (`src/project/mod.rs`)
`resolve_source_location(project: &Project, android_project: Option<&AndroidProject>, class_name: &str, file_name: &str) -> Option<String>`:
1. Validate `file_name` (single filename, `[A-Za-z0-9_$-]+\.(kt|java)`, no `/` or `..`) and `class_name` (`[A-Za-z0-9_.$]+`).
2. Strip inner-class/Lambda suffix: take substring before first `$` (`com.owliao.m0sample.MainActivity$onCreate$1` → `com.owliao.m0sample.MainActivity`).
3. Extract package directory: `rsplit_once('.')` → `pkg_dir = pkg.replace('.', "/")` (e.g., `com/owliao/m0sample`).
4. Build candidate source roots in priority order across all discovered `AndroidModule`s (falling back to `"app"` and `"."` if `android_project` is `None`):
   - `<mod>/src/main/kotlin/<pkg_dir>/<file_name>`
   - `<mod>/src/main/java/<pkg_dir>/<file_name>`
   - For each unique flavor and build type in `module.variants`:
     - `<mod>/src/<variant_or_flavor>/kotlin/<pkg_dir>/<file_name>`
     - `<mod>/src/<variant_or_flavor>/java/<pkg_dir>/<file_name>`
5. Check existence via `project.read(candidate).is_ok()` (within `project.read` sandbox, zero filesystem escapes).
6. If found, call `host::open_location(&candidate, line.max(1), 1)` and reply `HostToWebMsg::SourceResolved { ok: true, path: Some(candidate), line: Some(line), message: None }`.
7. If not found, reply `HostToWebMsg::SourceResolved { ok: false, path: None, line: None, message: Some(...) }`.

### 2.5 Dual Entry Compatibility (`android.devices` ↔ `android.logcat`)
- Bottom persistent **`Android Logcat`** (`android.logcat`) is now the primary Logcat experience.
- Clicking sidebar **`Logcat`** button / `device.logcat` / `Logcat (Current App)` still works seamlessly:
  - Pushes fresh `HostToWebMsg::Context` to `android.logcat` (if open) so the bottom WebView stays synchronized.
  - Also keeps `open_logcat_preset` (ANSI Terminal session) available for explicit `Logcat (All)` / `Logcat (Current App)` / Terminal fallback when needed, while updating the sidebar active-device/target actions to push context to `android.logcat` automatically on every `set_active_device`, `refresh_devices`, `cmd_configure_target`, `cmd_app_start`, and `execute_deploy_pipeline`.

## 3. AVD Emulator Launcher (`src/runner/emulator.rs`)

### 3.1 Validation & Parsing
- `src/validation.rs`: add `validate_avd_name(raw: &str) -> Result<&str, OToolkitError>`:
  - Non-empty, max 128 chars, must NOT start with `-`, allowed chars `[A-Za-z0-9._-]` only (matches Android AVD manager naming, e.g., `Medium_Phone_API_37.0`, `Pixel_8_Pro_API_35`).
- `src/runner/emulator.rs`:
  - `parse_avd_list(stdout: &str) -> Vec<String>`:
    - Splits lines (CRLF-safe), trims whitespace, ignores empty lines and emulator diagnostic/INFO/WARNING lines (e.g., `INFO    | ...`, `WARNING | ...`, `ERROR   | ...`), keeps valid AVD names via `validate_avd_name`, deduplicates preserving order.
  - `list_avds() -> Result<Vec<String>, OToolkitError>`:
    - Runs `host::run_process("emulator", &["-list-avds".into()], None, None)`.
    - Maps host/process failures through `diagnose_host_error("emulator", ...)` (`BinaryNotFound` / `CapabilityDenied` with macOS/Windows/Linux SDK `emulator` path hint).
  - `launch_avd(avd_name: &str) -> Result<String, OToolkitError>`:
    - Validates `avd_name` with `validate_avd_name`.
    - Builds `Command::new("emulator").args(["-avd", valid_avd])`.
    - Calls `host::open_terminal_session(&key, &title, &cmd)` where `key = format!("android-emulator-{}", sanitize_key_part(valid_avd))` and `title = format!("Emulator · {valid_avd}")`.
    - Note: `open_terminal_session` reuses an existing running tab for the same AVD (prevents accidental double-boot of the same AVD lockfile!) and terminates the emulator cleanly if the user closes the tab.

### 3.2 UI & Command Integration
- `plugin.toml`: add command `emulator.launch` (`title = "Android: Launch AVD Emulator"`, `category = "Android"`).
- `src/views/device_tree.rs`:
  - Add `TreeAction::LaunchEmulator` with key `act:launch_emulator`.
  - Render `▶ Launch AVD Emulator…` inside `SECTION_DEVICES` (both when 0 devices are online and at the bottom of the Devices list when devices are present).
- `src/lib.rs`:
  - Add `cmd_launch_emulator`: calls `emulator::list_avds()`, handles empty AVD list with actionable message, picks AVD via `host::pick` (or launches directly / confirms when 1 AVD exists — using `host::pick` even for 1 AVD or direct launch? Picking when `>= 2` and direct launch when `== 1` matches `resolve_active_device`'s zero-friction UX while showing a notification `Starting AVD '<name>'...`!).
  - On `BinaryNotFound` / `CapabilityDenied`, gracefully degrades with `format_error_with_hint(&err, "emulator")` notification (no duplicate hint).
  - Add `emulator.launch` entry to `adb.quick-menu`.

## 4. Capability & Red-Line Audit
- `plugin.toml` capabilities remain UNCHANGED:
  - `required = ["project.read", "storage", "process:adb"]`
  - `optional = ["process:scrcpy", "process:gradle", "process:emulator", "project.write"]`
- Zero new crates in `Cargo.toml`.
- Zero `unwrap()` / `expect()` in non-test Rust code.
- Zero external CLI/I/O in `Views::render()`.
- Zero raw-log `innerHTML` in `web/logcat/app.js`.
- Zero npm/bundler/CDN files in `web/logcat/`.
