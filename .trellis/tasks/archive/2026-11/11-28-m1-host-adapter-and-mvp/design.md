# Phase 2 Design: M1 Host Adapter, Device Center & v0.1.0 MVP

## 1. Architecture & Module Boundaries

Phase 2 builds the thin OpenIDEA host adapter, interactive workflows, and `Body::Tree` sidebar on top of the Phase 1 pure-Rust core layer (`models`, `error`, `validation`, `adb/devices` parsers, `project/{gradle,manifest}`).

```text
src/
├── lib.rs                 # AndroidOToolkit state machine, Plugin & Views exports, command dispatch, resolve_active_device
├── state.rs               # 5 host::storage keys, per-project key scoping, LRU (8/10), host::setting_* reader
├── models.rs              # (Phase 1 pure) + small display helpers on Device
├── error.rs               # (Phase 1 pure) + UntrustedProject detection in diagnose_host_error
├── validation.rs          # (Phase 1 pure) + validate_wifi_endpoint, validate_activity_name, validate_permission_name, validate_scrcpy_bit_rate
├── adb/
│   ├── mod.rs             # Unified adb executor (run_adb / run_adb_raw / run_adb_for_device / probe / offline reconnect)
│   ├── devices.rs         # (Phase 1 pure parsers) + list_devices, USB->Wi-Fi 5555, adb pair, connect/disconnect
│   └── actions.rs         # ADB Idea actions, permissions, deep link, layout bounds, adb shell, binary-safe screenshot
├── project/
│   ├── mod.rs             # (Phase 1 pure) re-exports + scanner export
│   ├── gradle.rs          # (Phase 1 pure)
│   ├── manifest.rs        # (Phase 1 pure)
│   └── scanner.rs         # Thin host::Project scanner calling Phase 1 pure parsers -> AndroidProject
├── runner/
│   ├── mod.rs             # Re-exports scrcpy
│   └── scrcpy.rs          # Pure build_scrcpy_args + headless error detector + host::open_terminal launcher
└── views/
    ├── mod.rs             # Re-exports device_tree
    └── device_tree.rs     # Pure zero-I/O Body::Tree renderer + centralized Key builders & rsplit_once parser
```

**Layering Rules**:
- `views/device_tree.rs` and `runner/scrcpy.rs` arg builders remain **pure Rust (zero `host::*` calls)** so UI rendering and command construction are deterministically unit-tested and guaranteed `< 5ms`.
- All `host::storage` keys and LRU truncation live exclusively in `src/state.rs`.
- All ADB process invocations flow through `src/adb/mod.rs` and map failures through `src/error.rs`.
- All device-dependent commands resolve their target device via `AndroidOToolkit::resolve_active_device()` in `src/lib.rs`.

---

## 2. Persistence & Settings Contract (`src/state.rs`)

### 2.1 Storage Keys & Per-Project Scoping
OpenIDEA `host::storage` is a plugin-global UTF-8 KV store. To isolate per-project state across multiple open Android workspaces without inventing custom schema wrappers:

| Logical Key | Constant | Scope | Storage Key Format | Value Format |
| :--- | :--- | :--- | :--- | :--- |
| Active device | `KEY_ACTIVE_DEVICE` | Global | `android.active_device` | Raw `serial` string |
| Target override | `KEY_TARGET_OVERRIDE` | Project | `android.target_override` or `android.target_override.<fnv1a64_hex>` | JSON `AppTargetOverride` |
| Recent Wi-Fi | `KEY_RECENT_WIFI` | Global | `android.recent_wifi` | JSON `Vec<String>` (LRU max **8**) |
| Recent Deep Links | `KEY_RECENT_DEEPLINKS` | Project | `android.recent_deeplinks` or `android.recent_deeplinks.<fnv1a64_hex>` | JSON `Vec<String>` (LRU max **10**) |
| Scrcpy options | `KEY_SCRCPY_OPTS` | Global | `android.scrcpy_opts` | JSON `ScrcpyOptions` |

- `normalize_project_root(root: &str) -> String`: replaces `\` with `/` and trims trailing `/` (preserving `"/"`).
- `scoped_project_key(base, project_root)`: computes deterministic 64-bit FNV-1a hash of normalized root → `format!("{base}.{hash:016x}")`; returns `base` when `project_root` is `None`/empty.
- `push_lru(list: &mut Vec<String>, item: &str, max_len: usize) -> bool`: trims item, rejects empty, removes existing exact duplicates, inserts at index `0`, truncates to `max_len`.

### 2.2 Settings Resolution (`PluginSettings`)
Reads OpenIDEA settings on demand via `host::setting_string`, `host::setting_bool`, `host::setting_number`:
- `default_package_name: Option<String>` (`android.defaultPackageName`, empty trimmed → `None`)
- `default_launch_activity: Option<String>` (`android.defaultLaunchActivity`, empty trimmed → `None`)
- `screenshot_dir: String` (`android.screenshotDir`, trimmed)
- `scrcpy: ScrcpyOptions` (`android.scrcpy.{maxSize, bitRate, turnScreenOff, alwaysOnTop, stayAwake}`, falling back to `PersistedState.scrcpy_options` then `ScrcpyOptions::default()`).

---

## 3. State Machine & Target Resolution (`src/lib.rs`)

### 3.1 `AndroidOToolkit` Struct
```rust
#[derive(Default)]
pub struct AndroidOToolkit {
    initialized: bool,
    devices_loaded: bool,
    granted_capabilities: HashSet<String>,
    env_error: Option<OToolkitError>,
    last_status: String,
    cached_project_root: Option<String>,
    cached_project: Option<AndroidProject>,
    cached_devices: Vec<Device>,
    expanded_nodes: HashSet<String>,
    state: PersistedState,
    pending_deploys: HashMap<String, PendingDeployPipeline>,
}
```
- `activate(&mut self, ctx: &Context)`: stores `ctx.capabilities`, loads global `PersistedState` (fast storage KV read only, no external CLI), seeds default `expanded_nodes` (`section:devices`, `section:app`, `section:recent`).
- `ensure_loaded(&mut self, project: Option<&host::Project>)`:
  - Resolves current `project_root = project.and_then(|p| p.root().ok())`.
  - Reloads `state` and scans `cached_project` via `project::scanner::scan_workspace_project` on first run or whenever `project_root` changes.
  - Ensures active device node `dev:<serial>` is expanded by default on initial load.
- `Views::render()`: strictly builds a `DeviceTreeSnapshot` from in-memory fields and delegates to `views::device_tree::render_device_tree(&snapshot)`. **Zero external process or filesystem calls.**

### 3.2 `resolve_active_device()` (4-Branch Contract)
1. If `!self.devices_loaded` (or `self.cached_devices.is_empty()`), silently refresh via `adb::devices::list_devices(true)`.
2. Filter `online = cached_devices.iter().filter(|d| d.state.is_online())`.
3. **Branch 1 (Cached online)**: `state.active_device_serial` matches an online device → return it.
4. **Branch 2 (Single online)**: `online.len() == 1` → auto-select, persist `android.active_device`, expand node, refresh view, return it.
5. **Branch 3 (Multiple online)**: `online.len() >= 2` → `host::pick("Select Active Android Device", &items)`; on choice, persist & refresh view & return; on `None` (Esc/cancel), return `Err(Error::Cancelled)`.
6. **Branch 4 (Zero online)**:
   - Any `DeviceState::Unauthorized` → `OToolkitError::DeviceUnauthorized { serial }`
   - Any `DeviceState::NoPermissions` → `OToolkitError::AdbFailed` with `RecoveryAction::ShowUdevGuide`
   - Any `DeviceState::Offline` → `OToolkitError::DeviceOffline { serial }`
   - Otherwise → `OToolkitError::NoDeviceConnected`

### 3.3 `resolve_target_app()` Precedence
Returns `Option<ResolvedAppTarget>`:
1. Locate selected `(module, variant)` in `cached_project`:
   - Honor `target_override.module_path` (default: first module) and `target_override.variant_name` (default: first variant with `build_type == "debug"`, else first variant).
2. `application_id` priority: `target_override.application_id` > `android.defaultPackageName` > `variant.application_id` > `module.base_application_id` > `module.namespace`.
3. `launcher_activity` priority: `target_override.launcher_activity` > `android.defaultLaunchActivity` > `module.launcher_activity` (normalized if relative and namespace known).
4. If `application_id` is still `None`, commands requiring a package return `OToolkitError::PackageNotDetected` (and `app.configure-target` can be triggered directly).

---

## 4. ADB Execution, Validation Extensions & Actions

### 4.1 Validation Extensions (`src/validation.rs`)
Keep all input whitelists in `src/validation.rs`:
- `validate_wifi_endpoint(raw: &str) -> Result<(&str, u16), OToolkitError>`: trimmed, must split via `rsplit_once(':')` into non-empty host (ASCII alnum + `.` `:` `-` `[` `]`, not starting with `-`) and valid `u16` port `> 0`; rejects whitespace/control chars.
- `validate_activity_name(raw: &str) -> Result<&str, OToolkitError>`: non-empty, not starting with `-`, max 256 bytes, ASCII alnum + `.` `_` `$` `/`.
- `validate_permission_name(raw: &str) -> Result<&str, OToolkitError>`: non-empty, not starting with `-`, max 256 bytes, contains `.`, ASCII alnum + `.` `_`.
- `validate_scrcpy_bit_rate(raw: &str) -> Result<&str, OToolkitError>`: non-empty, not starting with `-`, max 32 bytes, ASCII alnum only (e.g. `8M`, `4000K`, `8000000`).

### 4.2 Unified ADB Executor (`src/adb/mod.rs`)
- `run_adb_raw(args: &[&str]) -> Result<ProcessOutput, OToolkitError>`:
  - Wraps `host::run_command(&Command::new("adb").args(args), None, None)`.
  - Maps `openidea_plugin::Error`: if lowercase message contains `"untrusted"` or `"restricted"` → `OToolkitError::UntrustedProject`, else `error::diagnose_host_error("adb", &msg)`.
- `run_adb(args, ctx)` & `run_adb_for_device(serial, args, ctx)`:
  - Validates `serial` before prepending `["-s", serial]`.
  - If a command on a `Wifi` device fails with `DeviceOffline`, executes one best-effort `adb reconnect` (and `adb connect <serial>`) and retries the command once.
- Special output checks:
  - `adb connect` and `adb pair` often exit `0` while printing `"unable to connect to ..."` or `"Failed:"` to `stdout`; `adb/devices.rs` inspects stdout/stderr through `diagnose_adb_output`.
  - `am start` exits `0` while printing `"Error: Activity class {...} does not exist."` to `stdout`; `adb/actions.rs` checks combined output and automatically falls back to `monkey -p <pkg> -c android.intent.category.LAUNCHER 1`.
  - `pm clear` must observe `"Success"` in `stdout`.
  - `adb uninstall` routes non-zero / `"Failure"` through `diagnose_adb_output`; when `diag.non_fatal` (`Unknown package`), returns a friendly `Info` message instead of erroring.

### 4.3 Binary-Safe Screenshot (`src/adb/actions.rs`)
1. Open `host::begin_task("Taking Android Screenshot...", true)`.
2. Destination selection:
   - Filename: `screenshot_<unix_secs>.png` (with monotonic suffix if needed).
   - If `android.screenshotDir` is non-empty, safe relative (no leading `/`, no `..`, normalized `/`), project is open, and `project.write` capability is granted → `<project_root>/<dir>/<filename>` (only if dir exists or after creating via host; otherwise fallback cleanly to `plugin_dir()` with notice).
   - Otherwise → `<host::fs::plugin_dir()>/<filename>`.
3. Execute `adb -s <serial> shell screencap -p /data/local/tmp/openidea_cap.png`.
4. Execute `adb -s <serial> pull /data/local/tmp/openidea_cap.png <local_path>`.
5. **Unconditional cleanup**: run `adb -s <serial> shell rm -f /data/local/tmp/openidea_cap.png` regardless of whether step 3 or 4 failed.
6. On success: `let _ = host::open_location(&local_path, 0, 0);` and notify saved path.

---

## 5. Scrcpy Runner (`src/runner/scrcpy.rs`)

- Pure `build_scrcpy_args(serial, model, opts)`:
  - Validates `serial` (`validate_serial`) and non-empty `opts.bit_rate` (`validate_scrcpy_bit_rate`).
  - Always passes `-s <serial>` and `--window-title "Android OToolkit · <model>"`.
  - Conditionally passes `-m <max_size>` (`> 0`), `-b <bit_rate>`, `--stay-awake`, `--turn-screen-off`, `--always-on-top`.
- `launch_scrcpy(device, opts)`:
  - Invokes `host::open_terminal(&format!("Scrcpy · {model}"), "scrcpy", &args)`.
  - On `Error::Denied` or binary missing: translates via `diagnose_host_error("scrcpy", ...)` and notifies install/permission instructions without crashing.
  - On headless display errors (`is_headless_display_error`): shows dedicated guidance explaining `scrcpy` requires a local GUI session (not headless remote `openidea-server`).

---

## 6. `Body::Tree` View & Key Routing (`src/views/device_tree.rs`)

### 6.1 Key Protocol (Wi-Fi Safe!)
Wi-Fi device serials contain a colon (e.g. `192.168.1.23:5555`). Therefore:
- Encoding: `dev_act:<serial>:<action_suffix>` (e.g. `dev_act:192.168.1.23:5555:scrcpy`).
- Decoding: strip `"dev_act:"` then use **`rsplit_once(':')`** → `("192.168.1.23:5555", "scrcpy")`. Never use `split(':')`!
- All key strings are built and parsed exclusively in `src/views/device_tree.rs` via `TreeAction`, `DeviceActionKind`, and `AppActionKind`.

### 6.2 `plugin.toml` `v0.1.0` Command Manifest (19 Lowercase Kebab-Case Commands)
- `adb.quick-menu`, `devices.refresh`, `devices.select`, `wifi.connect-usb`, `wifi.pair`
- `app.start`, `app.restart`, `app.clear-and-restart`, `app.clear-data`, `app.kill`, `app.uninstall`, `app.permissions`, `app.deep-link`, `app.configure-target`
- `device.layout-bounds`, `device.scrcpy`, `device.logcat`, `device.shell`, `device.screenshot`

M0 spike leftovers removed from `plugin.toml` for `v0.1.0`:
- `spike.gradle-run`, `device.logcat-web`, `emulator.launch`
- `[[contributes.views]] id = "android.logcat"` (commented out until M3)
- `[[contributes.runDetectors]]` & `[[contributes.runConfigurations]]` (re-enabled in Phase 3 M2 Step 3.1 when real Gradle Run lands)

---

## 7. Trade-Offs & Compatibility Notes

- **Native `ProcessLog` kept for `device.logcat` in `v0.1.0`**: Although full M2 Logcat presets arrive in Step 3.2, keeping the M0-verified `host::open_log_tab` implementation (with optional `pidof -s <pkg>` for `logcat_app` and `-T 200` + `Errors Only`/`Crash Buffer` toggles) ensures all 4 toolbar buttons and device tree nodes in Step 2.5 are genuinely functional in `v0.1.0`.
- **Per-project storage key hashing**: Hashing normalized project root with FNV-1a keeps storage keys short, ASCII-safe, and free of path-delimiter collisions across Windows/macOS/Linux while avoiding mutating global state when switching projects.
- **Rollback shape**: Each module (`state.rs`, `project/scanner.rs`, `adb/*`, `runner/scrcpy.rs`, `views/device_tree.rs`, `lib.rs`) has isolated unit/`MockHost` tests; `plugin.toml` and `src/lib.rs` wire them cleanly without modifying any Phase 1 pure parser contracts.
