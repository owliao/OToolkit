# Phase 2: M1 Host Adapter, Device Center & v0.1.0 MVP (Steps 2.1 ~ 2.6)

## Goal

Deliver the complete, production-ready `v0.1.0` MVP of OpenIDEA Android OToolkit (`owliao.android-otoolkit`) by wiring the Phase 1 pure-Rust core layer to OpenIDEA host APIs: `host::storage` persistence & LRU (`state.rs`), `AndroidOToolkit` cold-start state machine & `resolve_active_device()` (`lib.rs`), unified ADB executor & Wi-Fi workflows (`adb/mod.rs`, `adb/devices.rs`), full ADB Idea actions / shell / binary-safe screenshot (`adb/actions.rs`), Scrcpy terminal runner (`runner/scrcpy.rs`), zero-blocking `Body::Tree` sidebar & routing (`views/device_tree.rs`), and `v0.1.0` release packaging readiness (Steps 2.1 ~ 2.6 in `DEVELOPMENT_PLAN.md`).

**Product & Engineering Value**:
- Turns OToolkit from an M0 spike + pure-logic library into an installable, zero-blocking OpenIDEA plugin covering FR-01 through FR-05 (Device Center, ADB Wi-Fi, ADB Idea actions, Device quick tools, Scrcpy mirroring).
- Guarantees cold-start resilience across OpenIDEA WASM idle reclamation, dual-defense command injection safety, graceful degradation when `adb`/`scrcpy`/`project.write` are unavailable, and zero zombie child processes.

## Confirmed Facts & Constraints

- **Authoritative Sources**:
  - Roadmap: `DEVELOPMENT_PLAN.md` §三 Phase 2 (Steps 2.1–2.6, L169–202).
  - Engineering Design: `android_otoolkit_plan.md` §2 (UX & commands, L49–133), §3 (`plugin.toml`, L136–289), §4.2–4.3 (storage & state machine, L393–424), §5.1 (ADB & screenshot, L429–555), §5.4 (Scrcpy, L657–669), §6.1 (cross-platform/remote, L726–734), §8.2–8.3 (regression & release, L814–831).
  - Project Specs: `.trellis/spec/rust-plugin/{index,directory-structure,wasm-runtime-and-ui,security-and-adb,error-handling}.md` and `.trellis/spec/guides/{cross-layer,cross-platform,code-reuse}-thinking-guide.md`.
- **Verified Codebase & SDK Facts (`openidea-plugin` v0.1.55 / API 1.18)**:
  - Phase 1 pure-Rust modules are complete and tested (41 passing tests, 0 clippy warnings): `src/models.rs`, `src/error.rs`, `src/validation.rs`, `src/adb/devices.rs` (pure parsers), `src/project/{mod,gradle,manifest}.rs`.
  - `openidea-plugin` ships `openidea_plugin::mock::MockHost` on non-wasm targets, enabling full native `cargo test` coverage for storage, settings, process execution, views, terminals, and tasks.
  - `host::storage` is plugin-global (`get`/`set`/`delete`/`keys`); project-scoped keys (`android.target_override`, `android.recent_deeplinks`) must be deterministically scoped per normalized project root so multiple open Android projects do not overwrite each other.
  - `host::setting`, `host::setting_string`, `host::setting_bool`, and `host::setting_number` read OpenIDEA settings with project-over-global-over-schema-default resolution.
  - `host::fs::plugin_dir()` returns the plugin's private persistent `0700` directory requiring no `fs.*` or `project.write` grant, and `host::open_location(path, 0, 0)` opens files inside it directly.
  - `openidea-plugin check` enforces lowercase kebab-case Command IDs (`[a-z0-9][a-z0-9._-]*`, max 64 chars); camelCase command IDs like `adb.quickMenu` are rejected.
  - `icon.svg` and `icon-dark.svg` exist (24×24 dual-theme SVGs); `README.md` is currently a 1-line placeholder (`# OToolkit`).
  - `src/lib.rs` and `plugin.toml` still contain M0 spike artifacts (`spike.gradle-run`, hardcoded `m0-android-sample`, `SpikeDevice`, `android.logcat` WebView stub, `emulator.launch`, `RunConfigurations` M0 stub) that must be replaced with clean `v0.1.0` production code.
- **Hard Engineering Constraints**:
  - **Zero-Blocking UI**: `Views::render()` strictly reads in-memory state (`< 5ms`); zero external CLI or heavy file I/O inside `render()`.
  - **Minimal Capabilities**: Keep `required = ["project.read", "storage", "process:adb"]` and `optional = ["process:scrcpy", "process:gradle", "process:emulator", "project.write"]`; never request `process:sh`/`bash`/`cmd`/`powershell`.
  - **Dual-Defense Security**: Every `serial`, `package`, `deep_link`, `wifi_endpoint`, `activity`, and `permission` passes through `src/validation.rs`; every dynamic argument passed to `adb shell` is escaped via `shell_escape_posix`.
  - **Timeout & Process Lifecycle**: 5–60s operations (`wifi.connect-usb`, `wifi.pair`, Wi-Fi reconnect, `app.uninstall`, `device.screenshot`) wrap `host::begin_task`; interactive/long-lived processes (`adb shell`, `scrcpy`, `logcat`) are managed by `host::open_terminal` / `host::open_log_tab`.
  - **Lightweight Dependencies & Hygiene**: Keep `Cargo.toml` dependencies restricted to `openidea-plugin`, `serde`, `serde_json`, `quick-xml` (no `regex`); zero `unwrap()`/`expect()` in production code.

## Requirements

### R-2.1 — Persistence, LRU & Plugin State Machine (Step 2.1)
- Implement `src/state.rs` as the single source of truth for all 5 `host::storage` keys (`android.active_device`, `android.target_override`, `android.recent_wifi`, `android.recent_deeplinks`, `android.scrcpy_opts`):
  - Deterministic per-project scoping for `android.target_override` and `android.recent_deeplinks` using normalized project root (falling back to bare keys when no project is open).
  - Deduplicated LRU helpers with strict caps: `recent_wifi` max **8**, `recent_deeplinks` max **10**.
  - Resilient deserialization (corrupt/missing storage values fall back to `Default` without panicking).
  - Settings loader reading `android.defaultPackageName`, `android.defaultLaunchActivity`, `android.scrcpy.*`, and `android.screenshotDir` via `host::setting_*`.
- Add `src/project/scanner.rs` (keeping `src/project/{mod,gradle,manifest}.rs` 100% pure) to scan an open `host::Project` into `AndroidProject` using Phase 1 parsers.
- Refactor `src/lib.rs` into the production `AndroidOToolkit` state machine:
  - Cold-start hydration (`activate` + `ensure_loaded`) restoring `PersistedState`, default `expanded_nodes`, and cached `AndroidProject`.
  - Single-source `resolve_active_device()` implementing all 4 branches (online cached serial → single online auto-select & persist → `≥ 2` online `host::pick` & persist → 0 online diagnostic for `Unauthorized`/`NoPermissions`/`Offline`/`NoDeviceConnected`).
  - Single-source `resolve_target_app()` resolving target `applicationId`, `launcher_activity`, `permissions`, and `custom_apk_path` across `AppTargetOverride` > OpenIDEA settings > parsed `AndroidProject`.

### R-2.2 — Unified ADB Executor & Wi-Fi Wireless Debugging (Step 2.2)
- Expand `src/adb/mod.rs` with unified `adb` execution helpers:
  - Validate serials before `-s <serial>`, route host errors through `error::diagnose_host_error("adb", ...)` (including untrusted/restricted detection → `UntrustedProject`) and command failures through `error::diagnose_adb_output(...)`.
  - Provide `probe_adb_version()` and best-effort `query_android_version(serial)` (`getprop ro.build.version.release`).
  - Auto-attempt `adb reconnect` once when a Wi-Fi device reports `device offline`.
- Expand `src/adb/devices.rs` (preserving existing pure parsers) with host device & Wi-Fi workflows:
  - `devices.refresh`: run `adb devices -l`, update `cached_devices` (clearing or recording `env_error`), refresh `cached_project`, reconcile `active_device_serial`, and call `host::refresh_view("android.devices")`.
  - `devices.select`: silently refresh devices, prompt `host::pick` to select and persist active device.
  - `wifi.connect-usb` (wrapped in `host::begin_task`): resolve target USB device → `ip route` (with `wlan0` fallback) → `adb tcpip 5555` → `adb connect <ip>:5555` → record in `recent_wifi` LRU → switch active device & refresh view.
  - `wifi.pair` (wrapped in `host::begin_task`): interactive `host::input` for Pairing `IP:Port`, 6-digit pairing code, `adb pair`, then Connect `IP:Port` (prefilled with IP) → `adb connect` → record in `recent_wifi` LRU → switch active device.
  - Support Wi-Fi disconnect (`adb disconnect <endpoint>`) and one-click recent Wi-Fi reconnect (`host::begin_task`).
- Extend `src/validation.rs` with `validate_wifi_endpoint`, `validate_activity_name`, `validate_permission_name`, and `validate_scrcpy_bit_rate` (with tests in `tests/validation_tests.rs`).

### R-2.3 — ADB Idea Actions, Safe Screenshot & ADB Shell (Step 2.3)
- Implement `src/adb/actions.rs` covering all M1 app & device actions:
  - `adb.quick-menu`: aggregated `host::pick` quick menu displaying current active device & target package, dispatching to any M1 action.
  - `app.start`: `am start -n <pkg>/<activity>` with automatic `monkey -p <pkg> -c android.intent.category.LAUNCHER 1` fallback when activity is absent or device reports `Activity class ... does not exist`.
  - `app.kill`: `am force-stop <pkg>`.
  - `app.restart`: `am force-stop` → `app.start`.
  - `app.clear-data`: `pm clear <pkg>` (verifying `Success`).
  - `app.clear-and-restart`: `pm clear <pkg>` → `app.start`.
  - `app.uninstall` (`host::begin_task`): `adb uninstall <pkg>`, handling `Unknown package` as a friendly non-fatal notice.
  - `app.permissions`: list Manifest `<uses-permission>` entries (plus manual entry option) → `host::pick` permission → `host::pick` `Grant` / `Revoke` → `pm grant/revoke`.
  - `app.deep-link`: show recent Deep Link history (with `New Deep Link…` first) or input directly → `validate_deep_link` + `shell_escape_posix` → `am start -a android.intent.action.VIEW -d <escaped>` → record in `recent_deeplinks` LRU (max 10).
  - `app.configure-target`: `host::pick` detected `(module, variant)` or `Manual Override…` (`applicationId`, `launcher_activity`, `custom_apk_path`) or `Reset to Auto-Detect` → persist via `state.rs` & refresh view.
  - `device.layout-bounds`: read `getprop debug.layout` → invert & `setprop debug.layout <true|false>` → run `service call activity 1599295570` for immediate effect → notify new state.
  - `device.shell`: `host::open_terminal("ADB Shell · <model>", "adb", &["-s", serial, "shell"])`.
  - `device.screenshot` (`host::begin_task`): binary-safe device relay (`shell screencap -p /data/local/tmp/openidea_cap.png` → `pull` to `plugin_dir()` or validated project-relative `android.screenshotDir` when `project.write` is granted → guaranteed cleanup `shell rm -f /data/local/tmp/openidea_cap.png` even on failure → `host::open_location` preview & notify path).
- Keep `device.logcat` working via native `ProcessLog` (`adb -s <serial> logcat -v threadtime -T 200` with optional `App Only` PID resolution + `Errors Only` + `Crash Buffer` toggles) so `btn:logcat` and `dev_act:<serial>:logcat_app|logcat_all` in the sidebar work out of the box in `v0.1.0`.

### R-2.4 — Scrcpy Mirroring Runner (Step 2.4)
- Implement `src/runner/mod.rs` and `src/runner/scrcpy.rs`:
  - Pure `build_scrcpy_args(serial, model, &ScrcpyOptions)` validating `serial` and `bit_rate` and assembling `-s`, `--window-title`, optional `-m`, `-b`, `--stay-awake`, `--turn-screen-off`, `--always-on-top`.
  - Pure `is_headless_display_error(text)` detecting remote headless Linux `SDL`/`DISPLAY` errors.
  - `launch_scrcpy(device, &ScrcpyOptions)` launching via `host::open_terminal("Scrcpy · <model>", "scrcpy", &args)` so multiple devices open independent tabs and closing a tab kills `scrcpy`.
  - Graceful degradation when `optional:process:scrcpy` is denied or `scrcpy` is not installed (clear install/permission guidance without crashing).

### R-2.5 — Zero-Blocking `Body::Tree` Sidebar & Routing (Step 2.5)
- Implement `src/views/mod.rs` and `src/views/device_tree.rs` as a pure, zero-I/O rendering & key-routing module:
  - Centralized key builders & parser (`TreeAction`) supporting all toolbar buttons (`btn:refresh`, `btn:wifi`, `btn:quick_menu`, `btn:logcat`), sections (`section:env_warning`, `section:devices`, `section:app`, `section:recent`), device nodes (`dev:<serial>`), device actions (`dev_act:<serial>:<action>`, parsed with `rsplit_once(':')` so Wi-Fi `host:port` serials never split incorrectly), app actions (`app_act:<action>`), and recent items (`recent_wifi:<index>`, `recent_link:<index>`).
  - Conditional rendering rules: `section:env_warning` only on error; `activate` only on non-active online devices; `wifi_switch` only on USB online devices; `wifi_disconn` only on Wi-Fi devices.
  - Expand/collapse state persisted in memory (`expanded_nodes`) via `ViewEvent::Expand` / `ViewEvent::Collapse` + `host::refresh_view`.
- Update `plugin.toml` to declare the clean `v0.1.0` command set (all 19 lowercase kebab-case commands) and remove M0 spike leftovers (`spike.gradle-run`, `device.logcat-web`, `emulator.launch`, M0 `RunConfigurations`, and the unfinished M3 `android.logcat` WebView entry).

### R-2.6 — Release Polish, Quality Gates & Progress Sync (Step 2.6)
- Verify dual-theme icons (`icon.svg`, `icon-dark.svg`) and author a complete, publication-ready `README.md` (overview, features, commands, settings, minimal permission table, cross-platform/remote troubleshooting, build/pack guide).
- Add comprehensive native unit & `MockHost` integration tests covering `state.rs`, `validation.rs` extensions, `adb` execution/actions/Wi-Fi/screenshot cleanup, `scrcpy` arg building & degradation, `device_tree.rs` key round-trip (including Wi-Fi `ip:port` serials) & rendering, and `AndroidOToolkit` state machine (`resolve_active_device`, cold-start restore, command/view dispatch).
- Pass all release gates: `cargo test`, `cargo clippy --all-targets -- -D warnings`, `openidea-plugin check` (0 warnings), and `openidea-plugin build --release`.
- Update `DEVELOPMENT_PLAN.md` Progress Dashboard & Phase 2 checklist (`2.1`–`2.6`) and provide a clear manual real-device regression & `openidea-plugin pack` publishing guide (never generating or committing `publisher.key` to Git).

## Acceptance Criteria

- [ ] **AC-1 (Persistence, LRU & Cold Start)**: `src/state.rs` manages all 5 storage keys with deterministic per-project scoping for `target_override` and `recent_deeplinks`, caps `recent_wifi` at 8 and `recent_deeplinks` at 10 with deduplication, and survives WASM cold-start reconstruction (verified via `MockHost` tests).
- [ ] **AC-2 (Device Resolution & ADB/Wi-Fi)**: `resolve_active_device()` implements all 4 branches (cached online, single auto-select, multi-device `host::pick`, zero-device diagnostics); USB→Wi-Fi 5555, `adb pair`, disconnect, and recent Wi-Fi reconnect are wrapped in `begin_task` and surface structured `OToolkitError` diagnostics without panicking when `adb` is missing.
- [ ] **AC-3 (ADB Idea, Shell & Safe Screenshot)**: All 10+ ADB Idea actions, `adb.quick-menu`, `app.configure-target`, `device.shell` (`open_terminal`), and `device.screenshot` work end-to-end; `app.start` falls back to `monkey` on missing Activity; `app.uninstall` treats `Unknown package` as non-fatal; `app.deep-link` validates + POSIX-escapes URIs; `device.layout-bounds` invokes `service call activity 1599295570`; `device.screenshot` uses device temp relay and executes `rm -f` cleanup even when `pull` fails.
- [ ] **AC-4 (Scrcpy Runner)**: `src/runner/scrcpy.rs` builds validated `argv` from `ScrcpyOptions`, launches via `host::open_terminal`, detects headless `SDL`/`DISPLAY` errors, and degrades gracefully when `scrcpy` is missing or denied.
- [ ] **AC-5 (Zero-Blocking Tree & Clean Manifest)**: `Views::render()` executes zero external processes/I/O, maintains `expanded_nodes` on `Expand`/`Collapse`, routes all `dev_act:<serial>:<act>` keys cleanly including Wi-Fi `host:port` serials, and `plugin.toml` declares all 19 lowercase kebab-case `v0.1.0` commands with zero M0 spike remnants.
- [ ] **AC-6 (Release Gates & Docs)**: `README.md` and dual-theme icons are complete; `cargo test`, `cargo clippy --all-targets -- -D warnings`, `openidea-plugin check`, and `openidea-plugin build --release` all pass with zero warnings; no `unwrap()`/`expect()` in production code; no `regex` crate; no `process:sh`/`bash`/`cmd` capability; `DEVELOPMENT_PLAN.md` updated.

## Out of Scope

- Production Gradle Build & Run pipeline (`src/runner/gradle_run.rs`, dynamic `RunConfigurations`, `pending_deploys` + `output-metadata.json` + signature-conflict recovery) — deferred to **Phase 3 (M2, Step 3.1)**.
- `.apk` right-click project-view context menu installation — deferred to **Phase 3 (M2, Step 3.3)**.
- Persistent WebView Logcat (`web/logcat/`, `HostToWebMsg`/`WebToHostMsg`, virtual scroll, stacktrace jump-to-source) and AVD Emulator launcher (`src/runner/emulator.rs`) — deferred to **Phase 4 (M3, Steps 4.1–4.4)**.
- Generating/committing `publisher.key`, recording screen GIFs, or opening external GitHub PRs to `l0ng-ai/openidea-plugins` (manual release steps performed by the maintainer after reviewing build output).
