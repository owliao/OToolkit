# Phase 6 (M5): Android Power Tools & Release (`v0.5.0`) — Parent PRD

## Goal & User Value

Elevate OpenIDEA Android OToolkit from core debugging & build workflows into a comprehensive daily Android IDE companion covering resource navigation, live device filesystem inspection, APK binary analysis, and signed Marketplace release packaging — while preserving strict zero-bundler, zero-heavy-crate, minimal-capability guarantees.

## Child Task Map (Execution Order)

Each child task is independently planned, implemented, verified, committed, and archived in order:

| Order | Child Task | Scope | Key OpenIDEA v0.1.55 Extension Points |
| :---: | :--- | :--- | :--- |
| 1 | `11-30-m5-android-resource-nav` (Step 6.1) | Android `R.*` / `@res` Go-to-Definition, Hover, Inlay Hints, Completion & inline gutter Color Swatch / Color Picker | `[[contributes.providers]]` (`definition`, `hover`, `inlay-hints`, `completion`, `colors` across `kotlin`, `java`, `xml`) |
| 2 | `11-30-m5-device-file-explorer` (Step 6.2) | Device & Debug App sandbox (`run-as`) File Explorer with browse, pull/open, push/upload, mkdir, and delete | Dedicated Tool Window / WebView or `Body::Tree` + `adb shell ls` / `adb pull` / `adb push` + `host::begin_task` |
| 3 | `11-30-m5-apk-analyzer` (Step 6.3) | Zero-bundler `.apk` binary analyzer custom editor (ZIP size breakdown by DEX/res/lib ABI, binary AXML `AndroidManifest.xml` decoder, 1-click install) | `[[contributes.customEditors]]` (`patterns = ["*.apk"]`, `binary = true`, `web = "web/apk/index.html"`) |
| 4 | `11-30-m5-release-packaging` (Step 6.4) | `v0.5.0` version bump, README & roadmap update, signed `.oiplugin` packaging (`openidea-plugin pack`), and GitHub Release / Marketplace checklist | `openidea-plugin check/build/pack` |

## Cross-Child Constraints & Acceptance Criteria

- **Capabilities**: `required` stays strictly `["project.read", "storage", "process:adb"]`. Zero `process:sh`/`bash`/`cmd`; zero new required permissions.
- **Dependencies**: Zero `regex` crate; zero npm/Vite/Webpack/CDN in `web/`.
- **Quality Gates**: Every child passes static red-line audit (0 prod `unwrap`/`expect`, 0 raw `innerHTML`), `cargo test`, `cargo clippy --all-targets -- -D warnings`, `openidea-plugin build`, `openidea-plugin check`, and live OpenIDEA verification.
