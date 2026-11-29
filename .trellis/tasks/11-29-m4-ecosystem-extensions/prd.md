# Phase 5 (M4): Android Ecosystem Extensions (`v0.4.0`) — Parent PRD

## Goal & User Value

Expand OpenIDEA Android OToolkit beyond device debugging & Gradle Run (M1–M3) with three high-frequency Android authoring utilities directly inside OpenIDEA, keeping strict zero-bundler, zero-heavy-crate, minimal-capability standards.

## Child Task Map (Execution Order)

Each child task is independently planned, implemented, verified, committed, and archived in order:

| Order | Child Task | Scope | Key OpenIDEA v0.1.55 Extension Points |
| :---: | :--- | :--- | :--- |
| 1 | `11-29-m4-vectordrawable-preview` (Step 5.1) | `VectorDrawable` XML real-time preview & bidirectional SVG ↔ VectorDrawable converter | `[[contributes.customEditors]]` (`web`, `window.openidea.document`, `openFile`/`saveFile`) + commands |
| 2 | `11-29-m4-version-catalog` (Step 5.2) | `libs.versions.toml` Gradle Version Catalog navigation, hover, inlay version hints, and completion | `[[contributes.providers]]` (`definition`, `hover`, `inlay-hints`, `completion`) |
| 3 | `11-29-m4-strings-i18n-editor` (Step 5.3) | `strings.xml` multi-locale matrix editor with missing-translation audit and safe XML write-back | `[[contributes.customEditors]]` / WebView or editable `Body::Table` + `optional:project.write` |

## Cross-Child Constraints & Acceptance Criteria

- **Capabilities**: `required` stays strictly `["project.read", "storage", "process:adb"]`. Zero `process:sh`/`bash`/`cmd`; zero new required permissions.
- **Dependencies**: Zero `regex` crate; zero npm/Vite/Webpack/CDN in `web/`.
- **Quality Gates**: Every child passes `cargo test`, `cargo clippy --all-targets -- -D warnings`, static red-line audit (0 prod `unwrap`/`expect`, 0 raw `innerHTML`), `openidea-plugin build`, `openidea-plugin check`, and live OpenIDEA verification.
- **Release**: Bump plugin version to `0.4.0` once all three child tasks (or the user-approved M4 subset) are complete, and update `DEVELOPMENT_PLAN.md` and `README.md`.
