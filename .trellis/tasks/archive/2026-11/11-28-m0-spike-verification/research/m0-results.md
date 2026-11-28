# M0 Spike Verification Results (`11-28-m0-spike-verification`)

## Automated / Static Verification Results (Completed)

### 1. Toolchain & Build Gate
- **Rust**: `rustc 1.100.1`, `cargo 1.100.1`, target `wasm32-wasip2` installed.
- **OpenIDEA CLI**: `openidea-plugin` (`ide-host v0.1.55`, commit `ba880dac`) installed at `/Users/owliao/.cargo/bin/openidea-plugin`.
- **Java / Gradle**: Homebrew `openjdk@17` + `gradle 9.9.2` installed.
- **Plugin Scaffold**:
  - `cargo test`: **2 passed, 0 failed**.
  - `openidea-plugin build` → `dist/plugin.wasm` (**254.9 KiB**, plugin API 1.18).
  - `openidea-plugin check`: **ok (0 warnings)**.
  - `openidea-plugin link`: linked `owliao.android-otoolkit` (`/Users/owliao/project/OToolkit`).
- **M0 Android Sample (`.m0-android-sample/`, gitignored)**:
  - AGP `9.5.3` + Gradle `9.9.2` + `compileSdk = 37`, `buildToolsVersion = "36.0.0"`, `org.gradle.java.home` pinned to `openjdk@17`.
  - `/opt/homebrew/bin/gradle :app:assembleDebug`: **BUILD SUCCESSFUL in 39s**.
  - Produced `app/build/outputs/apk/debug/app-debug.apk` (**33 MB**, >30MB for S-03) and valid `output-metadata.json` (`version: 3`, `applicationId: "com.owliao.m0sample.debug"`).

### 2. Critical SDK & Host Findings (Verified Against `l0ng-ai/openidea v0.1.55`)
1. **Command ID Case Constraint (Caught by `openidea-plugin check`)**:
   - `contributes.commands[*].id` MUST match lowercase `[a-z0-9][a-z0-9._-]*` (max 64). CamelCase IDs (e.g., `spike.gradleRun`, `adb.quickMenu`) are rejected!
2. **S-02 Source-Level Finding (`Capability::Process`)**:
   - `crates/ide-extension/src/capability.rs:352` explicitly rejects relative paths in `process:<arg>` (`"use a program name or an absolute path"`).
   - Both `PluginRunConfiguration.program` and `open_terminal_session` enforce `self.require(Capability::Process(program))`.
   - Therefore, `./gradlew` cannot be declared or invoked directly by a plugin without violating the zero-shell (`process:sh`) rule; `optional = ["process:gradle"]` is the sanctioned strategy (`android.gradleMode` default → `"gradle"`).
3. **S-04 WebView `pty-spawn` Protocol**:
   - Web frame PTYs MUST send `{ op: "pty-ack", sessionId, sequence }` after consuming each `pty-data` chunk (only 1 unacknowledged chunk allowed; 256 Ki UTF-16 cap).
   - Host automatically terminates PTYs on unmount, reload, disable, grant change, project switch, or window close.
4. **Right-Click `.apk` Install**:
   - Uses `[[contributes.menus]]` (`menu = "projectView.context"`) + `ctx.selected_paths()`, NOT `FileActions` (which is for editor quick-fix code actions).
5. **macOS GUI `PATH` Observation**:
   - Login shell (`zsh -l`) has `/opt/homebrew/bin/gradle`, but does NOT have `/Users/owliao/Library/Android/sdk/platform-tools` (`adb not found`).

## Interactive OpenIDEA Desktop Verification (All PASS — 2026-11-28)
- [x] **S-01 PASS**: Linked plugin loaded in OpenIDEA; pinned `/Users/owliao/Library/Android/sdk/platform-tools/adb` via `Settings › Plugins › Choose executable...`; `devices.refresh` returned live `emulator-5554` (`Medium_Phone_API_37.0`).
- [x] **S-02 PASS**: Both static `[[contributes.runDetectors]]` (`id = "android-gradle"`, `command = "gradle"`, dynamic `:app:assembleDebug` args via `host::start_run`) AND `host::open_terminal_session` compiled `m0-android-sample` cleanly and emitted completion events. Locked default `android.gradleMode = "gradle"`.
  - Crucial finding: dynamic `RunConfigurations` is only refreshed when opening the top Run dropdown; commands calling `host::start_run` must target static `runDetectors`!
- [x] **S-03 PASS**: Both `Event::run_exited()` and `Event::terminal_exited()` triggered `host::begin_task` → `adb -s emulator-5554 install -r -t app-debug.apk` (**33 MB**) → `am start -n com.owliao.m0sample.debug/com.owliao.m0sample.MainActivity` within 60s without 5s WASM sync timeout. Verified `topResumedActivity` live on `emulator-5554` (PID 7413/7715).
- [x] **S-04 PASS**: Both native `host::open_log_tab` (`ProcessLog` with `-T 200`) and WebView `pty-spawn` (`v2`, `-T 100` + immediate `pty-ack`) streamed live `OToolkitM0` heartbeat logs for 30s+ without `PTY output limit exceeded`. After stopping/closing, `ps` confirmed **ZERO** residual `adb logcat` processes (`ZERO_ADB_LOGCAT_PROCESSES`).
  - Crucial findings: (1) Android's unbounded `adb logcat` initial burst (10.36 MB) immediately exceeds OpenIDEA's 256 KiB PTY pending output cap unless `-T <N>` is passed; (2) WebKit caches `web/` assets across WASM Reload until Disable→Enable or IDE restart.
