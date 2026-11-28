# Phase 0: M0 Spike Verification (S-01 ~ S-04)

## Goal

Establish a working OpenIDEA Rust/WASM plugin toolchain and scaffold for `owliao.android-otoolkit`, empirically verify all four high-uncertainty OpenIDEA host capabilities (**S-01 ~ S-04** from `DEVELOPMENT_PLAN.md` and `android_otoolkit_plan.md` §7.1) against a locally created minimal Android Gradle project and emulator/device, and persist all verified SDK contracts back into `.trellis/spec/` and `DEVELOPMENT_PLAN.md`.

## Confirmed Facts & Decisions

- **Plugin Identity**: `id = "owliao.android-otoolkit"`, author `owliao <2457968197@qq.com>`.
- **Scope**: Full M0 Spike verification (**S-01 ~ S-04**), including creating a minimal Android Gradle test project (`.m0-android-sample/`, gitignored) for S-02/S-03 verification.
- **Local Environment Baseline**:
  - OpenIDEA installed at `/Applications/OpenIDEA.app`.
  - Android SDK installed at `/Users/owliao/Library/Android/sdk` (`adb`, `emulator`, `build-tools/36.0.0`, `platforms/android-37.0`, AVD `Medium_Phone_API_37.0`).
  - `rustup` installed at `/Users/owliao/.cargo/bin/rustup`, but `stable-aarch64-apple-darwin` has an interrupted install (`missing manifest`), `wasm32-wasip2` target is absent, and `openidea-plugin` CLI is not installed.
  - System JDK is not yet configured (will detect JetBrains Toolbox Android Studio JBR or install `openjdk@17` via Homebrew for Gradle).
- **Hard Constraints** (`.trellis/spec/rust-plugin/`):
  - `plugin.toml` minimal capabilities: `required = ["project.read", "storage", "process:adb"]`, `optional = ["process:scrcpy", "process:gradle", "process:emulator", "project.write"]`; **strictly forbid** `process:sh`/`bash`/`cmd`/`powershell`.
  - `Cargo.toml` lightweight dependencies only (`openidea-plugin`, `serde`, `serde_json`, `quick-xml`; no `regex`).
  - `Views::render()` strictly pure in-memory (`< 5ms`), zero external CLI execution.

## Requirements

1. **R-00 — Local Toolchain Readiness**
   - Reinstall/repair Rust `stable` toolchain, set it as default, install `wasm32-wasip2` target, and install `openidea-plugin` CLI from `https://github.com/l0ng-ai/openidea`.
   - Ensure JDK 17+ is available for Gradle builds in S-02/S-03.
2. **R-01 — Step 0.1 / S-01: Plugin Scaffold & `process:adb` Permission Verification**
   - Initialize `Cargo.toml`, `plugin.toml`, minimal icons (`icon.svg` / `icon-dark.svg` if required by `openidea-plugin check`), and minimal `src/lib.rs` with a spike command & pure-memory `android.devices` view.
   - Pass `openidea-plugin check` and `openidea-plugin build` (`dist/plugin.wasm`).
   - Link plugin into local OpenIDEA (`openidea-plugin link`) and verify `process:adb` permission confirmation prompt + `adb devices -l` execution against a running Android emulator (`Medium_Phone_API_37.0`) or connected device.
3. **R-02 — Step 0.2 / S-02: Minimal Android Sample & Gradle Invocation Strategy**
   - Create a minimal, buildable Android Gradle project at `.m0-android-sample/` (gitignored; single `:app` module with `MainActivity`, `AndroidManifest.xml`, Gradle Wrapper `./gradlew`, targeting installed SDK `36`/`37`).
   - Verify OpenIDEA's real behavior for the three Gradle strategies: (1) `PluginRunConfiguration` invoking `./gradlew`, (2) `optional:process:gradle`, and (3) `open_terminal_session` invoking `./gradlew`.
   - Lock the default `android.gradleMode` strategy (priority: `./gradlew` > `process:gradle` > Terminal session) and record exact manifest/SDK API signatures.
4. **R-03 — Step 0.3 / S-03: `run-exited` Chained Deploy & 60s `tasks::begin` Install**
   - Verify subscribing to `run-exited` and chaining APK install (`adb install -r -t`, including >30MB APK stress check or asset padding in `.m0-android-sample`) + `am start` wrapped inside `tasks::begin` without triggering the 5s WASM sync timeout.
   - If host limitations prevent 60s install in `run-exited`, verify and document the fallback strategy (chained Run / Terminal execution).
5. **R-04 — Step 0.4 / S-04: Logcat Streaming & Process Zero-Leak Verification**
   - Verify `open_log_tab` (`ProcessLog`) and WebView `pty-spawn` (minimal spike HTML) executing `adb -s <serial> logcat -v threadtime`.
   - Verify real-time output without dropped lines and inspect `ps` after closing the tab/panel to confirm zero zombie `adb` processes (or document fallback `start_stream` + `poll` if `pty-spawn` has constraints).
6. **R-05 — Findings Capture & Progress Sync**
   - Record all empirical SDK signatures, `plugin.toml` schema adjustments, `android.gradleMode` default, and S-01~S-04 results in `.trellis/spec/rust-plugin/` and `.trellis/spec/webview/`.
   - Update `DEVELOPMENT_PLAN.md` Progress Dashboard and Phase 0 checklist (`0.1`–`0.4`).

## Acceptance Criteria

- [ ] `rustc`, `cargo`, `wasm32-wasip2`, and `openidea-plugin` CLI run cleanly; `cargo test`, `openidea-plugin check`, and `openidea-plugin build` succeed with zero warnings.
- [ ] `plugin.toml` strictly honors minimal capabilities (no `process:sh`/`bash`/`cmd`) and `Cargo.toml` honors lightweight dependency rules (no `regex`).
- [ ] `.m0-android-sample/` builds a valid debug APK locally via Gradle and installs/launches on `Medium_Phone_API_37.0` (or connected device).
- [ ] **S-01 PASS**: Local OpenIDEA loads `owliao.android-otoolkit`, prompts for `process:adb`, and returns live `adb devices -l` output.
- [ ] **S-02 PASS**: At least one Gradle invocation mode compiles `.m0-android-sample` inside OpenIDEA and triggers exit notification; `android.gradleMode` default is locked with evidence.
- [ ] **S-03 PASS**: `run-exited` → `tasks::begin` completes APK install (>30MB test APK) + `am start` within 60s without sync timeout, or verified fallback is documented.
- [ ] **S-04 PASS**: Logcat streams live lines in `ProcessLog` and WebView `pty-spawn` (or verified fallback), and `ps` confirms zero residual `adb logcat` processes after closing tabs.
- [ ] `.trellis/spec/` and `DEVELOPMENT_PLAN.md` are updated with verified SDK APIs and M0 spike conclusions.

## Out of Scope

- Full M1 pure-logic core modules (`models.rs`, `error.rs`, `validation.rs`, `project/*` full parsers, fixtures test suites — Phase 1, Steps 1.1–1.4).
- Production `Body::Tree` full action set, Wi-Fi pairing, ADB Idea commands, Scrcpy integration, and production WebView Logcat UI (Phases 2–4).
- Marketplace signing keys (`publisher.key`) and `.oiplugin` publishing.
