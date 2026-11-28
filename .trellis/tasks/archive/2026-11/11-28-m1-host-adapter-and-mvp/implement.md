# Phase 2 Implementation Plan (Steps 2.1 ~ 2.6)

## 1. Ordered Execution Checklist

### Step 2.1 — Persistence (`state.rs`), Project Scanner & Core State Machine (`lib.rs`)
- [ ] Extend `src/models.rs` with small pure helper methods on `Device` (e.g. `display_name(&self) -> String`, `transport_label(&self) -> &'static str`) and `src/error.rs` with untrusted/restricted detection in `diagnose_host_error`.
- [ ] Extend `src/validation.rs` with `validate_wifi_endpoint`, `validate_activity_name`, `validate_permission_name`, and `validate_scrcpy_bit_rate`; add test coverage in `tests/validation_tests.rs`.
- [ ] Create `src/state.rs`:
  - Define the 5 storage key constants, `MAX_RECENT_WIFI = 8`, `MAX_RECENT_DEEPLINKS = 10`.
  - Implement `normalize_project_root`, `scoped_project_key`, `push_lru`, `load_state`, `save_active_device`, `save_target_override`, `record_recent_wifi`, `record_recent_deep_link`, `save_scrcpy_options`, and `read_plugin_settings`.
  - Add unit + `MockHost` tests for LRU deduplication/truncation, per-project key isolation, corrupt-JSON resilience, and settings precedence.
- [ ] Create `src/project/scanner.rs` and export from `src/project/mod.rs`:
  - Scan `host::Project` (`settings.gradle(.kts)`, `build.gradle(.kts)`, `AndroidManifest.xml`, `gradlew`) into `AndroidProject` via Phase 1 pure parsers.
  - Add `MockHost` tests for single-module, multi-module, and non-Android projects.

### Step 2.2 — Unified ADB Executor & Wi-Fi Wireless Debugging
- [ ] Expand `src/adb/mod.rs`:
  - Implement `AdbOutput`, `run_adb_raw`, `run_adb`, `run_adb_for_device` (with `validate_serial` + single Wi-Fi `DeviceOffline` auto-reconnect retry), `probe_adb_version`, `query_android_version`.
- [ ] Expand `src/adb/devices.rs` (preserving existing pure parsers):
  - Implement `list_devices`, `connect_usb_to_wifi` (`begin_task`), `pair_wifi_interactive` (`begin_task`), `connect_wifi_endpoint` (`begin_task`), `disconnect_wifi`.
  - Add `MockHost` tests covering device listing, missing `adb` error mapping, USB→Wi-Fi happy path & `wlan0` fallback, `adb pair` + `connect`, refusal diagnostics, and disconnect.

### Step 2.3 — ADB Idea Actions, Safe Screenshot & ADB Shell
- [ ] Create `src/adb/actions.rs` and export from `src/adb/mod.rs`:
  - Implement `start_app` (with `monkey` fallback on missing Activity), `kill_app`, `restart_app`, `clear_app_data`, `clear_and_restart_app`, `uninstall_app` (`begin_task` + non-fatal `Unknown package`), `manage_permissions`, `send_deep_link` (validate + `shell_escape_posix`), `toggle_layout_bounds` (`getprop` + `setprop` + `service call activity 1599295570`), `open_adb_shell` (`open_terminal`), `take_screenshot` (`begin_task` + device relay + guaranteed `rm -f` cleanup + `open_location`), and `open_process_logcat` (`open_log_tab` with optional `pidof` for App Only).
  - Add `MockHost` tests verifying `argv` safety, `shell_escape_posix` usage, `monkey` fallback, `Unknown package` non-fatal behavior, `service call activity 1599295570`, and screenshot cleanup on both success and pull failure.

### Step 2.4 — Scrcpy Mirroring Runner
- [ ] Create `src/runner/mod.rs` and `src/runner/scrcpy.rs`:
  - Implement pure `build_scrcpy_args`, `is_headless_display_error`, and `launch_scrcpy` via `host::open_terminal` with graceful degradation when `scrcpy` is missing or denied.
  - Add unit + `MockHost` tests covering option combinations (`max_size = 0` omission, flags, invalid serial/bit_rate rejection), headless detection, and denied/missing degradation.

### Step 2.5 — Zero-Blocking `Body::Tree` View, Key Routing & State Machine Wiring
- [ ] Create `src/views/mod.rs` and `src/views/device_tree.rs`:
  - Implement centralized key builders, `rsplit_once(':')` parser (`TreeAction`), and pure zero-I/O `render_device_tree(&DeviceTreeSnapshot) -> View`.
  - Add unit tests verifying all key round-trips (especially Wi-Fi `192.168.1.23:5555` serials), conditional device actions (USB vs Wi-Fi vs active vs unauthorized), and env warning card rendering.
- [ ] Refactor `src/lib.rs`:
  - Wire `AndroidOToolkit` state machine, `ensure_loaded`, `resolve_active_device()` (4 branches), `resolve_target_app()`, `adb.quick-menu`, `app.configure-target`, all 19 commands, `Views::render` (pure memory), `Views::handle` (toolbar, `Activate`, `Expand`, `Collapse`).
  - Export `register_plugin!(AndroidOToolkit, views)` and remove M0 spike leftovers.
  - Add `MockHost` integration tests for `resolve_active_device()` (all 4 branches), cold-start state recovery, `Views::render`/`Expand`/`Collapse`, and command dispatch.
- [ ] Update `plugin.toml` with all 19 lowercase kebab-case `v0.1.0` commands and remove M0 spike entries.

### Step 2.6 — Release Polish, Quality Gates & Progress Sync
- [ ] Review `icon.svg` and `icon-dark.svg` for visual clarity across light/dark themes.
- [ ] Author complete `README.md` (overview, feature highlights, commands, settings, permissions table, troubleshooting, build/pack guide).
- [ ] Run full validation suite (`cargo test`, `cargo clippy`, `openidea-plugin check`, `openidea-plugin build --release`).
- [ ] Update `DEVELOPMENT_PLAN.md` Progress Dashboard and Phase 2 checklist (`2.1`–`2.6`).
- [ ] Run `trellis-check` and `trellis-update-spec` review before Phase 3.4 commit.

---

## 2. Validation Commands

```bash
# 1. Native unit & MockHost integration tests
cargo test

# 2. Strict lint hygiene
cargo clippy --all-targets -- -D warnings

# 3. OpenIDEA manifest & capability check (zero warnings)
openidea-plugin check

# 4. Release WASM build verification (size & clean compile)
openidea-plugin build --release
```

---

## 3. Risky Areas & Rollback Points

| Risk | Mitigation | Rollback Point |
| :--- | :--- | :--- |
| **Wi-Fi serial colon collision (`dev_act:192.168.1.23:5555:scrcpy`)** | Parse `dev_act:` keys strictly with `rsplit_once(':')` and lock with dedicated unit tests. | Isolated to `src/views/device_tree.rs`. |
| **ADB commands exiting `0` on logical failure (`am start`, `adb connect`, `pm clear`)** | Inspect `stdout` + `stderr` in `adb/devices.rs` and `adb/actions.rs` via `diagnose_adb_output`, not just exit code. | Isolated to `src/adb/{devices,actions}.rs`. |
| **Screenshot leaving temp PNG on device on pull failure** | Run `rm -f /data/local/tmp/openidea_cap.png` unconditionally after `screencap`/`pull` regardless of error, verified by `MockHost` failure test. | Isolated to `src/adb/actions.rs`. |
| **`host::storage` global namespace clobbering multi-project overrides** | Scope `android.target_override` and `android.recent_deeplinks` by deterministic FNV-1a hash of normalized project root. | Isolated to `src/state.rs`. |
| **Sandbox restricting `cargo` / `openidea-plugin` binaries** | Attempt sandboxed first; only elevate the single `cargo` / `openidea-plugin` command if macOS sandbox blocks `~/.cargo/bin`. | N/A |

---

## 4. Pre-Start Checklist

- [x] `prd.md` converged and lossless (no blocking open questions).
- [x] `design.md` specifies exact contracts, state machine, storage scoping, and key protocol.
- [x] `implement.md` defines ordered Steps 2.1–2.6 and validation gates.
- [ ] User explicitly approves this planning summary before running `task.py start 11-28-m1-host-adapter-and-mvp`.
