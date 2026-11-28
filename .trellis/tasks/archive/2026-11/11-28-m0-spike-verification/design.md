# Design — Phase 0: M0 Spike Verification (S-01 ~ S-04)

## 1. Architecture & Boundaries

M0 introduces two clean, isolated areas:

1. **Plugin Root Scaffold (`/Users/owliao/project/OToolkit/`)**:
   - Permanent project skeleton (`Cargo.toml`, `plugin.toml`, `icon.svg`, `icon-dark.svg`, `src/lib.rs`) aligned with the real installed `openidea-plugin` SDK APIs.
   - Temporary spike-only commands/views (clearly tagged `spike.*` or guarded so they can be replaced cleanly in Phase 1/2) to exercise S-01 through S-04 inside OpenIDEA without pulling in unfinished business logic.
2. **Ephemeral Android Test Project (`/Users/owliao/project/OToolkit/.m0-android-sample/`, gitignored)**:
   - Added to `.gitignore` so the OToolkit repository remains clean of Android build artifacts.
   - Single-module `:app` Android project with Gradle Wrapper (`./gradlew`), `MainActivity` emitting periodic Logcat lines (`TAG="OToolkitM0"`), and an optional 32MB incompressible dummy raw asset toggle (or generated asset file) to verify S-03's >30MB APK installation within 60s.

## 2. SDK & Contract Verification Strategy

Because `android_otoolkit_plan.md` drafted `plugin.toml` and `openidea_plugin::host` calls against OpenIDEA docs prior to local compilation, **the first action after installing `openidea-plugin`** is to run `openidea-plugin new` into a temporary scratch directory (under `.trellis/tasks/11-28-m0-spike-verification/research/` or `/tmp`) and inspect the exact generated `Cargo.toml`, `plugin.toml`, `src/lib.rs`, and `openidea-plugin` crate source/WIT definitions.

We will persist exact verified findings in `.trellis/tasks/11-28-m0-spike-verification/research/sdk-contract.md`:
- Exact `openidea-plugin` crate source/version and target (`wasm32-wasip2`).
- Exact `plugin.toml` schema for `capabilities`, `contributes.views`, `contributes.commands`, `contributes.settings`, `contributes.fileActions`, `events`, and `engines.openidea`.
- Exact Rust trait signatures for `Plugin`, `Views`, `RunConfigurations`, `FileActions`, `on_event`, `tasks::begin`, `host::run_command` / `run_process` / `open_log_tab` / `open_terminal*` / `post_view_message`.
- Exact WebView JS bridge API (`window.openidea` / `pty-spawn`).

## 3. Spike Verification Matrix (S-01 ~ S-04)

| Spike | Plugin Entrypoint | Verification Mechanism | Decision / Fallback |
| :--- | :--- | :--- | :--- |
| **S-01** | Command `devices.refresh` + pure-memory `android.devices` view | Run `adb devices -l` via `process:adb`, display parsed raw count/serials in notification & memory-backed `Body::Tree` | Confirm `openidea-plugin check`, `link`, permission dialog, and `adb` path resolution (including macOS GUI `PATH` behavior) |
| **S-02** | `RunConfigurations` (`Android: app (debug)`) + spike command testing `./gradlew`, `process:gradle`, and `open_terminal_session` | Open `.m0-android-sample/` in OpenIDEA; execute each mode and observe build output + exit signal | Lock `android.gradleMode` default in priority order: `./gradlew` > `process:gradle` > `open_terminal_session` |
| **S-03** | `on_event(run-exited)` + `tasks::begin` | After S-02 build exits with code 0, install >30MB debug APK via `adb -s <serial> install -r -t <apk>` and launch via `am start -n com.owliao.m0sample/.MainActivity` | Pass if completes within 60s without 5s sync timeout; fallback: chain install inside Run/Terminal command |
| **S-04** | Command `device.logcat` (`open_log_tab`) + minimal spike WebView (`web/logcat/index.html` using `pty-spawn`) | Stream `adb -s <serial> logcat -v threadtime`, close tab/panel, then run `ps aux \| grep "[a]db.*logcat"` | Pass if zero dropped lines & zero zombie `adb` processes; fallback for M3: `start_stream` + `poll` |

## 4. Compatibility, Risks & Rollback

- **macOS GUI `PATH` Risk**: OpenIDEA launched from `/Applications/OpenIDEA.app` may not inherit `~/.zshrc` `PATH` containing `/Users/owliao/Library/Android/sdk/platform-tools`. S-01 will explicitly observe whether bare `"adb"` resolves in OpenIDEA GUI or requires `Settings › Plugins` / PATH configuration, documenting exact UX guidance in `.trellis/spec/rust-plugin/error-handling.md`.
- **JDK Availability Risk**: System `/usr/bin/java` currently reports no Java runtime. We will locate an installed JBR/JDK or install `openjdk@17` via Homebrew (`brew install openjdk@17`) before building `.m0-android-sample/`.
- **Interactive GUI Dependency**: OpenIDEA permission prompts, Run clicks, and tab closures require user interaction inside the OpenIDEA desktop window (or AppleScript/manual clicks). Each spike will clearly separate automated CLI/build/ADB verification from the exact 1–2 click steps needed in OpenIDEA GUI.
- **Rollback**:
  - `.m0-android-sample/` is gitignored and can be deleted cleanly after M0.
  - Temporary spike-only commands/WebView snippets will be kept minimal and clearly commented (`// M0-SPIKE`) so Phase 1/2 cleanly replaces them without leaving dead code.
