# Phase 3: M2 Lightweight Gradle Run, Native Logcat & APK Install (Steps 3.1 ~ 3.4)

## Goal

Deliver the zero-window-switching Android development loop for OpenIDEA Android OToolkit (`v0.2.0`, Phase 3 / M2, Steps 3.1 ~ 3.4 in `DEVELOPMENT_PLAN.md`): **edit code → Gradle Build & Run → locate APK → `adb install -r -t` (with one-click signature/downgrade recovery) → launch app → native `ProcessLog` Logcat verification**, plus one-click `.apk` right-click installation from the Project View and a minor Phase 2 notification deduplication fix.

**Product & Engineering Value**:
- Completes the end-to-end build/deploy/verify cycle (FR-06, FR-07 M2, FR-04 M2) inside OpenIDEA without launching Android Studio or switching to an external terminal.
- Guarantees concurrent build safety (`pending_deploys` deduplication), zero zombie processes (`ProcessLog` / Run Tool Window managed lifecycle), and actionable recovery for the two most frequent ADB install conflicts (`INSTALL_FAILED_UPDATE_INCOMPATIBLE` and `INSTALL_FAILED_VERSION_DOWNGRADE`).

## Confirmed Facts & Constraints

- **Authoritative Sources**:
  - Roadmap: `DEVELOPMENT_PLAN.md` §三 Phase 3 (Steps 3.1–3.4, L205–226).
  - Engineering Design: `android_otoolkit_plan.md` §5.3 (Gradle Build & Run pipeline, `output-metadata.json`, L596–655), §5.5 阶段一 (M2 `ProcessLog` Logcat, L672–680), §7.2 M2 (L792–795).
  - Project Specs: `.trellis/spec/rust-plugin/{wasm-runtime-and-ui,parsers-and-testing,directory-structure,error-handling,security-and-adb}.md`.
- **Verified OpenIDEA v0.1.55 / API 1.18 Runtime Facts**:
  - **Dual Run Registration (M0 S-02/S-03 locked)**: OpenIDEA refreshes dynamic `RunConfigurations` lazily when the Run dropdown opens; direct `host::start_run` calls from commands/sidebar must target a static `[[contributes.runDetectors]]` (`id = "android-gradle"`, `command = "gradle"`, `args = []`) while `impl RunConfigurations` populates per-variant entries in the top Run dropdown (`register_plugin!(AndroidOToolkit, views, run_configurations)`). `Capability::from_str` rejects relative paths (`process:./gradlew`).
  - **Completion Events**: `Event::run_exited()` carries `{ id, config, status, killed }` and `Event::terminal_exited()` carries `{ id, key, status, closed }`; both are delivered for plugin-owned runs without needing `events` capability, including across WASM idle reclamation (`activation` includes `"on-event:run-exited"`).
  - **APK Context Menu**: `[[contributes.menus]]` with `menu = "projectView.context"` registers a Project View right-click item whose selected file paths arrive in `ctx.selected_paths()` (OpenIDEA does not expose a `resourceExtname` `when` key, so the command validates `.apk` selection and falls back to `host::pick_file` when invoked from Command Palette or without an `.apk` selection).
  - **Existing Phase 1 & Phase 2 Code**:
    - Pure Gradle/Manifest/`output-metadata.json` parsers already live in `src/project/{gradle,manifest,mod}.rs` (with `extract_primary_apk_filename`).
    - `PendingDeployPipeline` already exists in `src/models.rs`; `OToolkitError` & `RecoveryAction::{UninstallAndReinstall, DowngradeOrReinstall}` already exist in `src/error.rs`.
    - `openidea-plugin build` builds `wasm32-wasip2` release by default (no `--release` flag); `MockHost` supports testing `RunConfigurations`, `start_run`, `open_terminal_session`, `open_log_tab`, `selected_paths`, and `handle_events`.
  - **Phase 2 Polish Item**: `cmd_launch_scrcpy` and `handle_env_warning_click` in `src/lib.rs` append `sdk_path_hint(...)` unconditionally even when `OToolkitError::BinaryNotFound` already embeds that hint in its `Display` output.
- **Hard Engineering Constraints**:
  - Maintain minimal capabilities (`required = ["project.read", "storage", "process:adb"]`, `optional = ["process:scrcpy", "process:gradle", "process:emulator", "project.write"]`); never add `process:sh`/`bash`/`cmd` or `regex`.
  - Keep `Views::render()` strictly pure in-memory (`< 5ms`); wrap APK install + launch in `host::begin_task` (60s budget); keep `adb logcat` strictly bounded with `-T 200` inside `host::open_log_tab`.
  - Zero `unwrap()`/`expect()` in production code; all serial/package/activity/path inputs validated through `src/validation.rs`.

## Requirements

### R-3.1 — Lightweight Gradle Build & Run Pipeline (Step 3.1)
- Create `src/runner/gradle_run.rs` (exported from `src/runner/mod.rs`):
  - **Dynamic Run Configurations (`build_run_configurations`)**: generate one `PluginRunConfiguration` per discovered `(module, variant)` (e.g. `Android: app (debug)`, `Android: app (freeDebug)`), with deterministic `id` encoding `(module_gradle_path, variant_name)`, `program = "gradle"`, `args = [variant.assemble_task]`.
  - **Start Build & Deploy (`start_build_and_run`)**:
    - Pre-check active online device via `resolve_active_device()` before starting Gradle so missing-device errors fail immediately.
    - Respect `android.gradleMode` setting (`"gradle"` / `"auto"` default → `host::start_run("android-gradle", &[task], false)`; `"terminal"` → `host::open_terminal_session`; `"gradlew"` → warn about OpenIDEA relative-path policy and fall back to `"gradle"`).
    - Record `pending_deploys[module_gradle_path] = PendingDeployPipeline { run_id, ... }`, superseding any older in-flight build for that module.
  - **Event Completion & Deduplication (`handle_build_completion`)**:
    - Handle both `Event::run_exited()` and `Event::terminal_exited()` in `Plugin::handle_events`.
    - When `pending_deploys` has an entry for the module: only proceed if `entry.run_id == event_id` (and immediately `remove`); silently ignore stale/superseded `run_id` exits.
    - When triggered directly from a dynamic top-bar `PluginRunConfiguration` (matched by `exited.config` and no newer `pending_deploys` entry exists for that module): infer `(module, variant)` and chain-deploy automatically.
    - Abort install and notify clearly when `status != Some(0)` or `killed/closed == true`.
  - **APK Resolution (`find_built_apk` + pure `rank_apk_candidates`)**:
    - Priority 1: `target_override.custom_apk_path` (if configured and exists).
    - Priority 2: Standard AGP `<module_dir>/build/outputs/apk/<flavors_camel>/<build_type>/output-metadata.json` (`<build_type>` directly when no flavors) parsed via `project::extract_primary_apk_filename`.
    - Priority 3: Fallback scan under `<module_dir>/build/outputs/apk/**/*.apk` excluding `androidTest` and `-unsigned.apk`, ranked by variant/build_type/flavor match score; prompt `host::pick` if multiple top candidates tie; return `OToolkitError::ApkNotFound` if none exist.
  - **Chained Install & Launch**:
    - Wrap install + launch inside `host::begin_task` (60s budget).
    - Install via shared `adb::actions::install_apk_with_recovery` (`adb -s <serial> install -r -t <apk>`), handling `INSTALL_FAILED_UPDATE_INCOMPATIBLE` (uninstall old package & reinstall) and `INSTALL_FAILED_VERSION_DOWNGRADE` (`-d` downgrade or uninstall & reinstall) via `host::pick`.
    - Launch via `adb::actions::start_app` (including `monkey` fallback) and notify `"Deployed <app_id> to <model>"`.
- Register `[[contributes.runDetectors]]` (`id = "android-gradle"`), `[[contributes.runConfigurations]]`, `app.build-and-run` command, and `"on-event:run-exited"` activation in `plugin.toml`; export `register_plugin!(AndroidOToolkit, views, run_configurations)`.
- Add `app_act:build_run` (`▶ Build, Install & Run`) to `src/views/device_tree.rs` and `adb.quick-menu`.

### R-3.2 — Native `ProcessLog` Logcat Presets (Step 3.2)
- Create `src/views/logcat_bridge.rs` (exported from `src/views/mod.rs`) as the dedicated Logcat launcher module (ready for M3 WebView bridge expansion):
  - Support presets: `AppOnly` (`pidof -s <pkg>` → `--pid=<pid>`, falling back to full stream with info notification when app is not running), `All` (respecting `android.logcat.defaultLevel` setting `V/D/I/W/E`), `ErrorsOnly` (`*:E`), and `CrashBuffer` (`-b crash`).
  - Always pass `-v threadtime -T 200` and attach live `ProcessLog` toggles (`Errors Only (*:E)`, `Crash Buffer (-b crash)`).
  - Wire `device.logcat` command / toolbar `btn:logcat` to a preset picker (showing resolved target package), while sidebar device nodes `logcat_app` / `logcat_all` launch their preset directly in 1 click.

### R-3.3 — Right-Click `.apk` Installation (`projectView.context`) (Step 3.3)
- Add `apk.install` command (`Android: Install APK on Device`) and `[[contributes.menus]]` (`menu = "projectView.context"`, `command = "apk.install"`) in `plugin.toml`.
- Validate selected path(s) from `ctx.selected_paths()` (or `arg` fallback) for `.apk` suffix; if invoked without a selected `.apk`, prompt `host::pick_file` filtered to `apk`.
- Reuse `resolve_active_device()` and shared `adb::actions::install_apk_with_recovery` (wrapped in `host::begin_task`, `-r -t`, signature/downgrade conflict recovery — prompting for package name if uninstalling for a standalone APK whose package is not detected).

### R-3.4 — Phase 2 Polish, E2E Acceptance & `v0.2.0` Release Prep (Step 3.4)
- Fix duplicate `sdk_path_hint` lines in `cmd_launch_scrcpy` and `handle_env_warning_click` in `src/lib.rs` (plus regression test).
- Add comprehensive unit & `MockHost` integration tests covering:
  - Dynamic `RunConfigurations` generation (single-module & multi-module flavors)
  - `find_built_apk` (custom override, `output-metadata.json`, fallback ranking excluding `androidTest`/`-unsigned.apk`, multi-candidate `pick`, `ApkNotFound`)
  - `pending_deploys` stale `run_id` suppression, build failure abort, direct dynamic RunConfiguration completion, and successful install + launch chain
  - `install_apk_with_recovery` (`INSTALL_FAILED_UPDATE_INCOMPATIBLE` uninstall+reinstall and `INSTALL_FAILED_VERSION_DOWNGRADE` `-d` / uninstall+reinstall)
  - `logcat_bridge` presets (`AppOnly` with running PID & fallback when not running, `defaultLevel`, `ErrorsOnly`, `CrashBuffer`)
  - `apk.install` from `ctx.selected_paths()` and `pick_file` fallback
- Bump version to `0.2.0` in `Cargo.toml` and `plugin.toml`, update `README.md` with M2 capabilities, and verify all release gates (`cargo test`, `cargo clippy --all-targets -- -D warnings`, `openidea-plugin build`, `openidea-plugin check`).
- Perform real-project Gradle + Emulator smoke verification on `m0-android-sample` (build → APK locate → install → launch) if environment permits, and sync `DEVELOPMENT_PLAN.md` & `.trellis/spec/`.

## Acceptance Criteria

- [ ] **AC-1 (Gradle Build & Run + Deduplication)**: Dynamic `RunConfigurations` lists discovered Android modules/variants; `app.build-and-run` and top-bar Run configurations chain-deploy on exit 0, abort install on non-zero/killed build, and ignore stale `run_id` exits when re-triggered.
- [ ] **AC-2 (APK Discovery & Install Conflict Recovery)**: `find_built_apk` follows exact 4-tier priority (`custom_apk_path` → `output-metadata.json` → filtered fallback scan → `pick`/`ApkNotFound`); `INSTALL_FAILED_UPDATE_INCOMPATIBLE` and `INSTALL_FAILED_VERSION_DOWNGRADE` offer one-click interactive recovery inside `host::begin_task`.
- [ ] **AC-3 (Native `ProcessLog` Logcat Presets)**: `src/views/logcat_bridge.rs` launches `ProcessLog` tabs with `-T 200`, supports `App Only` (with `pidof` & not-running fallback), `All` (honoring `android.logcat.defaultLevel`), `Errors Only`, and `Crash Buffer`, with zero zombie processes.
- [ ] **AC-4 (Right-Click `.apk` Install)**: `projectView.context` menu registers `apk.install`, installs `.apk` from `ctx.selected_paths()` (or `pick_file` fallback) onto `resolve_active_device()` using the shared install + recovery flow.
- [ ] **AC-5 (Polish, Version & Gates)**: Duplicate `sdk_path_hint` bug fixed with test; `Cargo.toml`/`plugin.toml` at `0.2.0`; `README.md` & `DEVELOPMENT_PLAN.md` updated; `cargo test`, `cargo clippy --all-targets -- -D warnings`, `openidea-plugin build`, and `openidea-plugin check` all pass with zero warnings.

## Out of Scope

- Persistent WebView Logcat (`web/logcat/` virtual scroll, ring buffer, combined query engine, stacktrace jump-to-source) — deferred to **Phase 4 (M3, Steps 4.1–4.3)**.
- AVD Emulator launcher (`src/runner/emulator.rs`) — deferred to **Phase 4 (M3, Step 4.4)** unless explicitly pulled forward during review.
- `VectorDrawable` preview, Version Catalog, and `strings.xml` table editor — deferred to **Phase 5 (M4)**.
