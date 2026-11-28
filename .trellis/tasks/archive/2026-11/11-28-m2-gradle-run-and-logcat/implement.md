# Phase 3 Implementation Plan (Steps 3.1 ~ 3.4)

## 1. Ordered Execution Checklist

### Step 3.1 — Lightweight Gradle Build & Run Pipeline & Shared Install Recovery
- [ ] Extend `src/validation.rs` with `validate_apk_path(path: &str)` and add tests in `tests/validation_tests.rs`.
- [ ] Extend `src/state.rs` `PluginSettings` to read `android.gradleMode` (default `"gradle"`) and `android.logcat.defaultLevel` (default `"D"`), with `MockHost` tests.
- [ ] Add shared `install_apk_with_recovery` (with `INSTALL_FAILED_UPDATE_INCOMPATIBLE` & `INSTALL_FAILED_VERSION_DOWNGRADE` recovery flows inside `host::begin_task`) to `src/adb/actions.rs`, with `MockHost` tests covering success, signature conflict recovery, downgrade `-d` recovery, and cancellation.
- [ ] Create `src/runner/gradle_run.rs` and export from `src/runner/mod.rs`:
  - `build_run_configurations`, `parse_run_config_id`, `expected_metadata_rel_dir`, `rank_apk_candidates`, `find_built_apk`, `start_build_pipeline`, and `deploy_built_apk`.
  - Add unit + `MockHost` tests (single/multi-module configs, `output-metadata.json` resolution, fallback scan excluding `androidTest`/`-unsigned.apk`, multi-candidate `pick`, `ApkNotFound`).

### Step 3.2 — Native `ProcessLog` Logcat Presets
- [ ] Create `src/views/logcat_bridge.rs` and export from `src/views/mod.rs`:
  - Implement `LogcatPreset`, pure `build_logcat_args`, `open_logcat_preset` (with `pidof -s` + fallback notice), and `open_logcat_interactive`.
  - Remove old `open_process_logcat` from `src/adb/actions.rs` so Logcat lives in a single authoritative module.
  - Add unit + `MockHost` tests covering all 4 presets, `android.logcat.defaultLevel`, running PID, and not-running fallback.

### Step 3.3 — Right-Click `.apk` Installation, Sidebar/Manifest Wiring & Duplicate-Hint Fix
- [ ] Update `src/views/device_tree.rs` to add `AppActionKind::BuildRun` (`app_act:build_run` — `▶ Build, Install & Run`) under `section:app`.
- [ ] Update `src/lib.rs`:
  - Implement `RunConfigurations` for `AndroidOToolkit` and export `register_plugin!(AndroidOToolkit, views, run_configurations)`.
  - Implement `Plugin::handle_events` handling `run-exited` & `terminal-exited` with `pending_deploys[module_path]` deduplication + direct dynamic RunConfiguration chaining.
  - Wire `app.build-and-run`, `apk.install` (`ctx.selected_paths()` + `arg` + `host::pick_file`), `device.logcat` (`logcat_bridge::open_logcat_interactive`), and sidebar `app_act:build_run` / `logcat_app` / `logcat_all`.
  - Fix duplicate `sdk_path_hint` lines in `cmd_launch_scrcpy` and `handle_env_warning_click` with a unit test.
  - Add `MockHost` E2E tests for stale `run_id` suppression, build failure abort, full build→install→launch chain, and `.apk` context menu install.
- [ ] Update `plugin.toml` & `Cargo.toml`:
  - Bump version to `0.2.0`.
  - Add `"on-event:run-exited"` to `activation`.
  - Add `[[contributes.runDetectors]]` (`android-gradle`), `[[contributes.runConfigurations]]`, `app.build-and-run`, `apk.install`, and `[[contributes.menus]]` (`projectView.context` → `apk.install`).

### Step 3.4 — M2 E2E Verification, Docs & Progress Sync
- [ ] Update `README.md` for `v0.2.0` (Gradle Build & Run, ProcessLog Logcat presets, `.apk` right-click install, updated 21-command table).
- [ ] Run full automated verification suite (`cargo test`, `cargo clippy --all-targets -- -D warnings`, `openidea-plugin build`, `openidea-plugin check`).
- [ ] Add `tests/project_parse_tests.rs` assertions for `gradle_run` pure helpers (`expected_metadata_rel_dir`, `rank_apk_candidates`, `build_run_configurations`).
- [ ] Run `trellis-check`, `trellis-update-spec` review, and update `DEVELOPMENT_PLAN.md` Progress Dashboard & Phase 3 checklist (`3.1`–`3.4`).

---

## 2. Validation Commands

```bash
# 1. Native unit, fixtures & MockHost integration tests
cargo test

# 2. Strict lint hygiene
cargo clippy --all-targets -- -D warnings

# 3. Release WASM bundle build
openidea-plugin build

# 4. Manifest, capability & WASM static verification (zero warnings)
openidea-plugin check
```

---

## 3. Risky Areas & Rollback Points

| Risk | Mitigation | Rollback Point |
| :--- | :--- | :--- |
| **Stale `run_id` installing outdated APK after fast re-trigger** | Key `pending_deploys` by `module_gradle_path` and match exact `run_id` in `handle_events`; covered by dedicated `MockHost` concurrency test. | Isolated to `src/lib.rs` `handle_events`. |
| **Top-bar dynamic RunConfiguration not triggering deploy** | Encode `(module_gradle_path, variant_name)` in `PluginRunConfiguration.id` and fall back to `exited.config` lookup when no newer `pending_deploys` entry owns the module. | Isolated to `src/runner/gradle_run.rs` + `src/lib.rs`. |
| **Standalone `.apk` signature conflict without known package name** | Fall back to `host::input` to ask package name before uninstalling when `known_package` is `None`. | Isolated to `src/adb/actions.rs`. |
| **Empty/non-APK selection on `projectView.context`** | Filter `.apk` paths first, then gracefully open `host::pick_file` filtered to `.apk` instead of throwing an error. | Isolated to `src/lib.rs` `cmd_install_apk`. |

---

## 4. Pre-Start Checklist

- [x] `prd.md` converged and lossless (no blocking open questions).
- [x] `design.md` specifies exact dual Run registration, `pending_deploys` state machine, APK ranking, Logcat presets, and `projectView.context` contract.
- [x] `implement.md` defines ordered Steps 3.1–3.4 and validation gates.
- [ ] User explicitly approves this planning summary before running `task.py start 11-28-m2-gradle-run-and-logcat`.
