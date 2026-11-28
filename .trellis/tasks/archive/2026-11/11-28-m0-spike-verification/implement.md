# Implementation Plan — Phase 0: M0 Spike Verification (S-01 ~ S-04)

## Ordered Execution Checklist

### Stage 0: Toolchain & SDK Discovery (Pre-req)
- [ ] **0.0.1** Repair Rust toolchain: `rustup toolchain install stable`, `rustup default stable`, `rustup target add wasm32-wasip2`.
- [ ] **0.0.2** Install `openidea-plugin` CLI: `cargo install --locked --git https://github.com/l0ng-ai/openidea ide-host --bin openidea-plugin` and verify `openidea-plugin --help`.
- [ ] **0.0.3** Generate a throwaway template via `openidea-plugin new` in scratch dir, inspect actual `Cargo.toml`, `plugin.toml`, Rust SDK traits/host APIs, and WIT definitions; write findings to `.trellis/tasks/11-28-m0-spike-verification/research/sdk-contract.md`.
- [ ] **0.0.4** Ensure JDK 17+ is installed (detect existing JBR/JDK or install `openjdk@17` via Homebrew) so Gradle builds succeed.

### Stage 1: Step 0.1 — S-01 Scaffold & `process:adb` Verification
- [ ] **0.1.1** Initialize repo scaffold: `Cargo.toml` (lightweight deps only), `plugin.toml` (`id = "owliao.android-otoolkit"`, minimal `required`/`optional` capabilities, zero `process:sh`/`bash`/`cmd`), minimal `icon.svg` / `icon-dark.svg`, and `src/lib.rs` (pure-memory `android.devices` view + `devices.refresh` running `adb devices -l`).
- [ ] **0.1.2** Run `cargo test`, `openidea-plugin check`, `openidea-plugin build`, and `openidea-plugin link`.
- [ ] **0.1.3** Boot AVD `Medium_Phone_API_37.0` (or verify connected physical device) so `adb devices -l` shows an online device.
- [ ] **0.1.4** Verify in OpenIDEA GUI: permission prompt for `process:adb` appears, approval succeeds, and `devices.refresh` returns the live device list. Record result in `research/m0-results.md`.

### Stage 2: Step 0.2 — Minimal Android Sample & S-02 Gradle Verification
- [ ] **0.2.1** Add `.m0-android-sample/` to `.gitignore` and create minimal Android Gradle project (`.m0-android-sample/` with `settings.gradle.kts`, `build.gradle.kts`, `app/build.gradle.kts`, `app/src/main/AndroidManifest.xml`, `app/src/main/java/com/owliao/m0sample/MainActivity.java`, Gradle Wrapper, and a toggleable >30MB asset for S-03).
- [ ] **0.2.2** Verify `.m0-android-sample/` builds cleanly via `./gradlew :app:assembleDebug` and installs/launches via `adb`.
- [ ] **0.2.3** Add S-02 spike hooks in `src/lib.rs` / `plugin.toml` testing (1) `RunConfigurations` → `./gradlew`, (2) `optional:process:gradle`, and (3) `open_terminal_session`. Rebuild (`openidea-plugin build`).
- [ ] **0.2.4** Open `.m0-android-sample/` in OpenIDEA and verify all applicable Gradle strategies; lock default `android.gradleMode` and record results in `research/m0-results.md`.

### Stage 3: Step 0.3 — S-03 `run-exited` + 60s `tasks::begin` Install Verification
- [ ] **0.3.1** Wire `on_event(run-exited)` in `src/lib.rs` to detect build exit status 0, wrap `adb install -r -t` + `am start -n com.owliao.m0sample/.MainActivity` inside `tasks::begin`, and report timing/result.
- [ ] **0.3.2** Rebuild (`openidea-plugin build`) and run on `.m0-android-sample/` with >30MB debug APK in OpenIDEA; confirm install + launch completes within 60s without hitting the 5s sync timeout (or validate fallback). Record results in `research/m0-results.md`.

### Stage 4: Step 0.4 — S-04 Logcat Streaming & Process Cleanup Verification
- [ ] **0.4.1** Wire S-04 spike handlers for `open_log_tab` (`ProcessLog`) and minimal spike WebView (`pty-spawn`) running `adb -s <serial> logcat -v threadtime`.
- [ ] **0.4.2** Rebuild (`openidea-plugin build`), open both Logcat modes in OpenIDEA while `MainActivity` logs, verify real-time output, then close tabs/panels and verify via `ps aux | grep "[a]db.*logcat"` that zero zombie processes remain. Record results in `research/m0-results.md`.

### Stage 5: Spec Back-Propagation, Quality Check & Wrap-up
- [ ] **0.5.1** Clean up any throwaway spike-only artifacts that shouldn't stay in the clean scaffold (keep verified scaffold + documented findings).
- [ ] **0.5.2** Run `trellis-check` full verification (`cargo test`, `openidea-plugin check`, `openidea-plugin build`, security/manifest audit).
- [ ] **0.5.3** Run `trellis-update-spec` to write verified SDK contracts, `plugin.toml` syntax, `android.gradleMode` default, S-03/S-04 decisions, and macOS GUI `PATH` findings back into `.trellis/spec/rust-plugin/` and `.trellis/spec/webview/`.
- [ ] **0.5.4** Update `DEVELOPMENT_PLAN.md` Progress Dashboard & Steps `0.1`–`0.4` checkboxes.
- [ ] **0.5.5** Propose batched git commit plan per Trellis Phase 3.4.

## Validation Commands

```bash
# Rust & plugin checks
cargo test
openidea-plugin check
openidea-plugin build

# Android sample build & ADB sanity
cd .m0-android-sample && ./gradlew :app:assembleDebug
adb devices -l

# Zombie process check after S-04 tab close
ps aux | grep "[a]db.*logcat"
```

## Risky Files & Rollback Points

- `plugin.toml` & `Cargo.toml`: Must match the exact installed `openidea-plugin` SDK version; keep commit history clean so scaffold changes are easily inspectable.
- `.m0-android-sample/`: Strictly gitignored; disposable test harness.
- `.trellis/spec/**`: Update only with empirically verified behavior observed during M0, never guesses.
