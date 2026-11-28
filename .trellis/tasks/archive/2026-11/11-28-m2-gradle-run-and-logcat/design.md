# Phase 3 Design: M2 Lightweight Gradle Run, Native Logcat & APK Install

## 1. Architecture & Module Boundaries

Phase 3 adds the M2 build/deploy/logcat execution layer cleanly onto the Phase 1–2 architecture without breaking any existing pure parsers or zero-blocking `Views::render()` guarantees:

```text
src/
├── lib.rs                    # Registers `views, run_configurations`; handles `handle_events(run-exited / terminal-exited)`, `app.build-and-run`, `apk.install`, `device.logcat`
├── state.rs                  # Adds `gradle_mode` & `logcat_default_level` to `PluginSettings`
├── adb/
│   └── actions.rs            # Adds shared `install_apk_with_recovery()` (reused by Gradle Run & `.apk` context menu); moves Logcat out to `views/logcat_bridge.rs`
├── runner/
│   ├── mod.rs                # Exports `gradle_run` & `scrcpy`
│   ├── gradle_run.rs         # Dynamic RunConfigurations, start_build_and_run, APK resolution (`find_built_apk` + pure `rank_apk_candidates`), chained deploy
│   └── scrcpy.rs             # Unchanged
└── views/
    ├── mod.rs                # Exports `device_tree` & `logcat_bridge`
    ├── device_tree.rs        # Adds `AppActionKind::BuildRun` (`app_act:build_run`)
    └── logcat_bridge.rs      # M2 native `ProcessLog` presets (`AppOnly` / `All` / `ErrorsOnly` / `CrashBuffer`) & level filter
```

---

## 2. Gradle Build & Run Pipeline (`src/runner/gradle_run.rs`)

### 2.1 Dual Registration & Config ID Encoding
- **Static Detector (`plugin.toml`)**:
  ```toml
  [[contributes.runDetectors]]
  id = "android-gradle"
  name = "Android Gradle"
  files = ["settings.gradle", "settings.gradle.kts", "build.gradle", "build.gradle.kts"]
  command = "gradle"
  args = []
  ```
  Invoked via `host::start_run("android-gradle", &[variant.assemble_task], false)` when triggered from `app.build-and-run` command or sidebar `app_act:build_run`.
- **Dynamic `RunConfigurations` (`impl RunConfigurations`)**:
  - `build_run_configurations(project: &AndroidProject) -> Vec<PluginRunConfiguration>`:
    - For each module and each variant, constructs:
      - `id`: `format!("android-run::{}::{}", module.gradle_path, variant.name)`
      - `name`: `format!("Android: {} ({})", module_display, variant.name)` (e.g. `Android: app (debug)`)
      - `program`: `"gradle"`
      - `args`: `vec![variant.assemble_task.clone()]`
  - Pure helper `parse_run_config_id(config_id: &str) -> Option<(&str, &str)>` decodes `("module_gradle_path", "variant_name")` so when the user runs directly from OpenIDEA's top Run dropdown, `handle_events` can still map `RunExited.config` back to the exact `(module, variant)`!
  - In `RunConfigurations::configurations(&mut self, project_root: &str)`: loads/scans `project` via `host::project_of(project_root).or_else(host::invoking_project)` if `cached_project` is absent or root differs, then calls `build_run_configurations`.

### 2.2 `pending_deploys` Concurrency & Event Flow
- `AndroidOToolkit.pending_deploys: HashMap<String, PendingDeployPipeline>` is keyed by `module_gradle_path` (e.g. `":app"`).
- Starting a build via `app.build-and-run` overwrites `pending_deploys[module_path]` with the new `run_id`.
- On `Event::run_exited()` / `Event::terminal_exited()` in `Plugin::handle_events`:
  1. Look up if any `pending_deploys` entry matches `op_id`:
     - Found → `remove` it.
     - If `aborted || status != Some(0)` → notify build failed/cancelled and return (never install stale APK).
     - If `status == Some(0)` → run `deploy_built_apk(...)`.
  2. If `op_id` was NOT matched in `pending_deploys`, check if `exited.config` parses via `parse_run_config_id(&exited.config)` → `(module_path, variant_name)`:
     - If `pending_deploys` currently holds a **different** entry for `module_path`, skip (a newer explicit run owns this module).
     - Otherwise, if `!aborted && status == Some(0)`, synthesize a `PendingDeployPipeline` using the cached/scanned project + `resolve_active_device()` and run `deploy_built_apk(...)`!
     - If `aborted || status != Some(0)`, notify build failed/cancelled.

### 2.3 APK Discovery (`find_built_apk`)
Pure & testable path helpers:
1. **Override**: `custom_apk_path` non-empty → normalize `/` → resolve against `project_root` if relative → verify `project.exists(...)` → return absolute path.
2. **`output-metadata.json`**:
   - Pure `expected_metadata_rel_dir(module_dir_rel: &str, variant: &BuildVariant) -> String`:
     - No flavors: `{module_dir_rel}/build/outputs/apk/{build_type}`
     - With flavors (`["free", "staging"]`): `{module_dir_rel}/build/outputs/apk/freeStaging/{build_type}` (lowerCamelCase joined flavor dir, matching AGP!).
   - Read `{dir}/output-metadata.json` via `project.read_file(...)` → `project::extract_primary_apk_filename(&json)` → verify file exists → return `{project_root}/{dir}/{filename}`.
3. **Fallback Scan**:
   - `project.find_files(&format!("{module_dir_rel}/build/outputs/apk/**/*.apk"), 64)`.
   - Pure `rank_apk_candidates(paths: &[String], variant: &BuildVariant) -> Vec<String>`:
     - Normalize `/` and drop any path containing `/androidTest/` or `-androidTest` or ending with `-unsigned.apk` (case-insensitive).
     - Score each path: exact variant segment match (+4), build_type segment match (+2), each flavor match (+2), filename containing variant (+1).
     - Keep highest-scoring candidates sorted deterministically.
   - 1 top candidate → return it; `>= 2` tied candidates → `host::pick("Select Built APK to Install", &items)`; 0 candidates → `Err(OToolkitError::ApkNotFound { searched_dir })`.

---

## 3. Shared APK Install & Conflict Recovery (`src/adb/actions.rs`)

```rust
pub struct InstallResult {
    pub message: String,
    pub recovered_via: Option<&'static str>,
}

pub fn install_apk_with_recovery(
    serial: &str,
    apk_path: &str,
    known_package: Option<&str>,
) -> Result<InstallResult, Error>
```
Flow inside `host::begin_task("Android OToolkit: Installing APK...", true)`:
1. Validate `serial` and non-empty `apk_path` (reject leading `-` and control chars via `validation::validate_apk_path`).
2. Run `adb -s <serial> install -r -t <apk_path>` via `run_adb_for_device_raw`.
3. If `status == Some(0)` and `stdout.contains("Success")` and `!stdout.contains("Failure")` → `Ok`.
4. Otherwise call `error::diagnose_adb_output("install", status, &stdout, &stderr, &ctx)`:
   - **`INSTALL_FAILED_UPDATE_INCOMPATIBLE`**:
     - `host::pick("Signature Conflict — Uninstall existing app and reinstall?", &[UninstallAndReinstall, Cancel])`.
     - If confirmed: determine package (from `known_package`, or prompt `host::input("Package name to uninstall", None)` for standalone APKs), validate package, run `adb uninstall <pkg>`, retry `adb install -r -t <apk_path>`.
   - **`INSTALL_FAILED_VERSION_DOWNGRADE`**:
     - `host::pick("Version Downgrade Conflict", &[DowngradeFlag (-d), UninstallAndReinstall, Cancel])`.
     - If `-d` → retry `adb install -r -t -d <apk_path>`.
     - If uninstall & reinstall → uninstall `<pkg>` then `adb install -r -t <apk_path>`.
   - Otherwise return `Err(diag.error.into())`.

---

## 4. Native `ProcessLog` Logcat Bridge (`src/views/logcat_bridge.rs`)

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogcatPreset {
    AppOnly,
    All,
    ErrorsOnly,
    CrashBuffer,
}
```
- Pure `build_logcat_args(serial: &str, preset: LogcatPreset, pid: Option<&str>, default_level: &str) -> Result<Vec<String>, OToolkitError>`:
  - Always includes `["-s", serial, "logcat", "-v", "threadtime", "-T", "200"]`.
  - `AppOnly` + `Some(pid)` → appends `--pid={pid}` + level filter if `default_level` in `D/I/W/E` (`*:{level}`).
  - `All` → appends `*:{level}` when `default_level` in `D/I/W/E`.
  - `ErrorsOnly` → appends `*:E`.
  - `CrashBuffer` → appends `-b crash`.
- `open_logcat_preset(device: &Device, preset: LogcatPreset, package_name: Option<&str>, default_level: &str) -> Result<String, OToolkitError>`:
  - Resolves `pidof -s <pkg>` when `preset == LogcatPreset::AppOnly`; notifies & falls back to `All` when app is not running.
  - Builds `ProcessLog` with toggles `errors` (`Errors Only (*:E)`) and `crash` (`Crash Buffer`, `-b crash`), calls `host::open_log_tab`.
- `open_logcat_interactive(...)`: prompts `host::pick` across the 4 presets (showing resolved package subtitle for `App Only`), then delegates to `open_logcat_preset`.

---

## 5. Right-Click `.apk` Installation & Duplicate-Hint Fix

### 5.1 `apk.install` (`plugin.toml` + `src/lib.rs`)
- Manifest:
  ```toml
  [[contributes.commands]]
  id = "apk.install"
  title = "Android: Install APK on Device"
  category = "Android"

  [[contributes.menus]]
  menu = "projectView.context"
  command = "apk.install"
  ```
- Path extraction order:
  1. First `.apk` path (case-insensitive) in `ctx.selected_paths()`.
  2. Else if `arg` is `Some(raw)` (JSON `{"path": "..."}` or plain `.apk` path) and ends with `.apk` → use it.
  3. Else open `host::pick_file("Select Android APK to Install", &FileDialog { save: false, name: None, filters: vec![FileFilter { name: "Android APK".into(), extensions: vec!["apk".into()] }] })`.
- Resolves device via `resolve_active_device()`, calls `install_apk_with_recovery(&dev.serial, &apk_path, self.resolve_target_app().map(|t| t.application_id).as_deref())`, and notifies result.

### 5.2 Duplicate Hint Fix (`src/lib.rs`)
- Helper `format_error_with_hint(err: &OToolkitError, program: &str) -> String`:
  - Returns `err.to_string()` directly when `matches!(err, OToolkitError::BinaryNotFound { .. })` (which already embeds `hint`), and only appends `sdk_path_hint(program)` for non-`BinaryNotFound` variants (such as `CapabilityDenied` or `AdbFailed`).
- Used by both `cmd_launch_scrcpy` and `handle_env_warning_click`.

---

## 6. Compatibility & Rollback
- Adding `PluginSettings.{gradle_mode, logcat_default_level}` is purely additive (`Default` preserves `"gradle"` and `"D"`).
- `plugin.toml` bumps version to `0.2.0` and keeps all 19 `v0.1.0` commands intact while adding `app.build-and-run` and `apk.install` (total 21 commands).
- `src/runner/gradle_run.rs` and `src/views/logcat_bridge.rs` are isolated modules with full `MockHost` test suites.
