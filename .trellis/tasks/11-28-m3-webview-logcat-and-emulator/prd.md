# Phase 4 (M3): Persistent WebView Logcat & AVD Emulator Launcher (`v0.3.0`)

## 1. Goal & Motivation

Upgrade OpenIDEA Android OToolkit from M2's terminal-based Logcat (`v0.2.0`) to a dedicated, Android Studio–grade persistent bottom **Android Logcat** WebView (`android.logcat`) and close the emulator workflow gap by adding **AVD Emulator discovery & hosted launch** (`optional:process:emulator`).

Specifically, this milestone solves two concrete user pain points observed during M1/M2 live testing:
1. OpenIDEA's built-in `Logcat` panel has no level badge column, muted `V/D/I` colors, and no default package filter; users want a dedicated bottom **Android Logcat** panel that immediately defaults to the active project package (`package:mine`), shows color-coded `V/D/I/W/E/F` badges + `3px` level gutter bars, supports structured filtering, and jumps directly to Kotlin/Java source lines on stacktrace click.
2. When no device/emulator is connected yet, users should be able to list local AVDs and launch an Android Emulator directly from `Android OToolkit` (sidebar + command palette + Quick Menu) without leaving the IDE.

## 2. Scope

### In Scope (Steps 4.1 ~ 4.5)
- **Step 4.1 — Zero-Bundler Vanilla WebView UI (`web/logcat/`)**:
  - Enable `[[contributes.views]]` bottom view `id = "android.logcat"`, `title = "Android Logcat"`, `location = "bottom"`, `web = "web/logcat/index.html"` and add `"on-view:android.logcat"` to `activation`.
  - Pure Vanilla `web/logcat/index.html`, `web/logcat/style.css`, `web/logcat/app.js` (zero npm/bundler/CDN).
  - Visual alignment with `docs/ui-prototype.html` and `.trellis/spec/webview/vanilla-ui-and-tokens.md`: JetBrains Islands borders, monochrome `1.5px–1.8px` inline SVG icons, OpenIDEA `--openidea-*` CSS Design Tokens + `data-theme="light|dark"` + `openidea.onThemeChange`, `3px` level gutter bars, compact `V/D/I/W/E/F` badges, `E`/`W` soft row tint, project vs system stacktrace styling.
- **Step 4.2 — High-Throughput Streaming Engine, Ring Buffer & Combined Query Filter (`web/logcat/app.js`)**:
  - `pty-spawn` streaming `adb -s <serial> logcat -v threadtime -T 200` with **immediate `pty-ack` on line 1 of `pty-data`** (strict compliance with OpenIDEA's 256 KiB PTY backpressure limit).
  - `incompleteLineBuffer` cross-chunk stitching + `\r` stripping.
  - `threadtime` parser + stacktrace continuation inheritance (`isContinuation: true`, inheriting `pid`/`level`/`tag`).
  - Fixed-capacity `RingBuffer(maxLines)` (configurable via `android.logcat.maxLines`, default `10000`) + `100ms` throttled batch filter & fixed-height (`24px`) virtual scroll (`overscan = 20`).
  - Combined AND query syntax: `tag:`, `-tag:`, `level:`, `pid:`, `/regex/` (graceful invalid-regex indicator), keywords, plus `Cc` case-sensitive toggle, `package:mine` pill toggle, quick level chips (`V+`/`D+`/`I+`/`W+`/`E`), Pause auto-scroll, Clear view / Clear device logcat (`adb logcat -c`), and Export `.log` via `window.openidea.saveFile`.
  - Strict XSS safety: all device log strings rendered exclusively via `textContent`.
- **Step 4.3 — WASM ↔ WebView Protocol Bridge & Stacktrace Jump-to-Source**:
  - Implement `HostToWebMsg` / `WebToHostMsg` JSON contract in `src/views/logcat_bridge.rs` and `src/lib.rs` (`Views::handle` for `android.logcat`).
  - Push `context` (`serial`, `model`, `packageName`, `pid`, `namespace`, `maxLines`, `defaultLevel`, `devices`) on `ready`, device switch/refresh, target switch, app start, and deploy completion.
  - Support `refreshPid`, `startApp` (one-click Start & Attach when target app is not running), `switchDevice`, `clearDeviceLogcat`, and `jumpToSource`.
  - Implement `resolve_source_location` in `src/project/mod.rs`: strip `$inner` / Lambda suffixes, derive package path, probe `<module>/src/{main,<flavors>,<buildTypes>}/{kotlin,java}/<pkg>/<fileName>` across workspace modules, open via `host::open_location(rel_path, line, 1)`, or reply `sourceResolved { ok: false, message }` for external library frames.
  - Clean `pty-kill` on device switch, stop, and `beforeunload`/`pagehide` (zero zombie `adb` processes).
- **Step 4.4 — AVD Emulator Discovery & Hosted Launch (FR-08)**:
  - New `src/runner/emulator.rs` utilizing existing `optional:process:emulator` capability (zero new permissions).
  - Pure `parse_avd_list` + strict `validate_avd_name` (blocks flag injection / path traversal / whitespace).
  - List AVDs via `emulator -list-avds`, let user pick AVD (or auto-launch when picking from sidebar/command), and host via `host::open_terminal_session("android-emulator-<sanitized>", "Emulator · <avd>", &Command::new("emulator").args(["-avd", avd]))`.
  - Expose via command `emulator.launch` (`Android: Launch AVD Emulator`), `adb.quick-menu`, and `android.devices` tree (`▶ Launch AVD Emulator…` under Devices section, accessible even when 0 devices are online).
  - Graceful degradation when `emulator` is missing or `optional:process:emulator` is not granted.
- **Step 4.5 — Verification, Stress Check & `v0.3.0` Release Prep**:
  - Rust unit + `MockHost` tests covering WebView message bridge, `resolve_source_location`, and AVD emulator parsing/validation/launch/degradation.
  - Automated JS engine unit & high-throughput benchmark (`>= 10,000` lines burst, verifying RingBuffer cap, continuation inheritance, query filters, stacktrace extraction).
  - Full gate: `cargo test`, `cargo clippy --all-targets -- -D warnings`, `openidea-plugin build`, `openidea-plugin check` (0 warnings, validating `web/logcat/` packaging).
  - Bump version to `0.3.0` (`plugin.toml`, `Cargo.toml`) and update `README.md`, `DEVELOPMENT_PLAN.md`, and `.trellis/spec/`.

### Out of Scope
- Phase 5 (M4) ecosystem features (`VectorDrawable` preview, `libs.versions.toml` catalog, `strings.xml` editor).
- External frontend build pipelines (`npm`, Vite, React, CDN assets).
- Requesting any shell capability (`process:sh`/`bash`/`cmd`/`powershell`).

## 3. Acceptance Criteria

1. Bottom **Android Logcat** (`android.logcat`) loads cleanly with zero console errors, adapts to both light and dark OpenIDEA themes, and uses zero external CDN/bundler assets.
2. Opening **Android Logcat** defaults to the active device and active project package (`package:mine` enabled when a package is detected); when the app is stopped, offers a 1-click **Start App** action right inside the Logcat bar to launch and attach PID.
3. Log rows render `3px` colored level bar + `V/D/I/W/E/F` badge + tabular timestamp + tag + message, with `E`/`W` soft row tint and `textContent`-only DOM writes.
4. Combined filter (`tag:`, `-tag:`, `level:`, `pid:`, `/regex/`, keywords, `Cc`) and `RingBuffer(maxLines)` + `100ms` throttled virtual scroll remain smooth under `> 1,000 lines/s` bursts without triggering `PTY output limit exceeded`.
5. Clicking a project Kotlin/Java stacktrace frame (including `$inner` / Lambda classes) jumps directly to the exact file and line in OpenIDEA's editor; external library frames show a friendly non-fatal notice.
6. Switching devices or closing/reloading the view leaves zero orphan `adb logcat` processes.
7. `Android: Launch AVD Emulator` lists local AVDs via `emulator -list-avds`, starts the chosen AVD in a managed terminal session, and degrades gracefully if `emulator` is unavailable or ungranted.
8. `cargo test`, `cargo clippy --all-targets -- -D warnings`, `openidea-plugin build`, and `openidea-plugin check` all pass with 0 warnings.
