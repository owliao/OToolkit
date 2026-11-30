# Step 5.3: `strings.xml` Multi-Language Table Editor

## Goal

Provide an Android Studio Translations Editor-style multi-locale `strings.xml` matrix editor inside OpenIDEA that aggregates `res/values/strings.xml` and all `res/values-*/strings.xml` for an Android module, surfaces missing translations and format-specifier mismatches, supports fast search/filtering, and writes edits back safely while preserving XML comments and Android escaping.

## Confirmed Facts & Technical Constraints

- **OpenIDEA Extension Point**: Zero-bundler Vanilla WebView (`web/strings/{index.html,styles.css,app.js}`) hosted via `[[contributes.customEditors]]` (`web = "web/strings/index.html"`) + Rust WASM bridge (`Views::handle` with `ViewEvent::Message` + `host::post_view_message`), consistent with Step 4 (`web/logcat/`) and Step 5.1 (`web/vector/`).
- **Capabilities**: `required` remains strictly `["project.read", "storage", "process:adb"]`. Writing edits back uses already-declared optional `project.write` (gracefully prompting or falling back to preview/copy if denied).
- **Dependencies**: Uses existing `quick-xml` (zero new Rust crates, zero `regex` crate, zero npm/bundler/CDN, zero raw `innerHTML` in `web/`).
- **XML Fidelity**: Must support `<string name="..." translatable="false">...</string>`, Android escape sequences (`\'`, `\"`, `\n`, `&amp;`, `&lt;`), inline formatting/CDATA, and preserve unrelated tags (`<string-array>`, `<plurals>`) and comments when writing back.

## Core Scope (MVP Draft)

- Aggregate all `values*/strings.xml` under the active module's `src/main/res/` (with module switcher for multi-module Android projects).
- Spreadsheet-like matrix table: Key | Default (`values`) | Locale columns (`values-zh-rCN`, `values-ja`, etc.) | Untranslatable flag.
- Search & filters: search by key/value, "Missing Only" filter, "Format Mismatch" filter (`%s`/`%1$d` placeholder check).
- Editing actions: inline cell edit, Add Key, Delete Key, Toggle `translatable="false"`, Add Locale (creates `values-<locale>/strings.xml`), safe XML write-back.
- M4 wrap-up: once Step 5.3 is verified, bump plugin version to `0.4.0` and update `README.md` / `DEVELOPMENT_PLAN.md`.

## Open Product Decisions

1. **Opening Entry Mode for `strings.xml`** *(pending user decision)*:
   - Option A (Recommended): `priority = "option"`, `layout = "tab"` + a 1-click line-1 CodeLens (`🌐 Open Translations Editor`) at the top of `strings.xml` (mirroring Android Studio's "Open editor" banner) + Command Palette / right-click menu.
   - Option B: `priority = "default"`, `layout = "tab"` (clicking any `strings.xml` opens directly in the table editor).
   - Option C: `priority = "default"`, `layout = "split"` (clicking `strings.xml` opens XML + table side by side).

## Acceptance Criteria

- [ ] Aggregates `values/strings.xml` and all `values-*/strings.xml` accurately with locale qualifier parsing (`values-zh-rCN`, `values-b+zh+Hans`, etc.).
- [ ] Detects missing translations (respecting `translatable="false"`) and printf placeholder mismatches (`%s`, `%1$d`).
- [ ] Supports search, missing-only filter, inline cell editing, add/delete key, add locale, and safe XML write-back preserving comments & sibling tags (`<plurals>`, `<string-array>`).
- [ ] Passes static red-line audit, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `openidea-plugin build`, `openidea-plugin check`, and live OpenIDEA verification.
