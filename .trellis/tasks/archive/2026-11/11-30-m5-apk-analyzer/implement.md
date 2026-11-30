# Step 6.3 Implementation Plan — APK Analyzer Custom Editor

## Ordered File Changes

1. **`plugin.toml`**
   - Update `engines.openidea = "^1.16"` (required for `customEditors.binary = true`; OpenIDEA v0.1.55 runs API 1.18).
   - Add `[[contributes.customEditors]]` for `android.apk-analyzer` (`patterns = ["*.apk"]`, `priority = "default"`, `layout = "tab"`, `web = "web/apk/index.html"`, `binary = true`).
   - Keep `required = ["project.read", "storage", "process:adb"]` strictly unchanged.

2. **`web/apk/apk-parser.js`**
   - Pure-JS zero-dependency ZIP Central Directory reader (chunked `readRange`), APK Signing Block v1/v2/v3 detector, DEFLATE inflater (`DecompressionStream("deflate-raw")` with Node `zlib` fallback in test harness), Android Binary XML (`AXML`) decoder, and APK size/ABI categorizer.
   - Dual-export (`window.ApkParser` + `module.exports`) so we can run automated Node.js unit tests directly against real ZIP + AXML + Signing Block binary fixtures.

3. **`web/apk/{index.html,styles.css,app.js}`**
   - Zero-bundler, OpenIDEA-themed APK Analyzer UI with:
     - Top header: APK filename, file size / uncompressed size badges, signature scheme badges (`v1` / `v2` / `v3`), and 1-click **Install on Device** button.
     - 4 clean tabs:
       1. **Overview**: Package / Version / SDK / Debuggable summary cards + visual stacked size breakdown bar + Category & Native ABI tables + Top 15 Largest Files.
       2. **Files**: Searchable & sortable full APK entry table (filter by category chip or filename, sort by compressed size / raw size / path).
       3. **Manifest**: Structured Permissions & Components (`Activities` with Launcher badge, `Services`, `Receivers`, `Providers` with `exported` badge).
       4. **Decoded XML**: Pretty-printed `AndroidManifest.xml` with 1-click Copy button.
   - Zero raw `innerHTML` (strictly `document.createElement` + `textContent`).

4. **`src/lib.rs`**
   - Define `pub const VIEW_APK_ANALYZER: &str = "android.apk-analyzer";`.
   - Handle `ViewEvent::Message` for `VIEW_APK_ANALYZER` (`{ "type": "installApk" }`) by resolving the open APK path from `ctx.editor()` / `ctx.selected_paths()` and calling `cmd_install_apk`, then posting `{ "type": "installResult", "ok": ..., "message": ... }` via `host::post_view_message(VIEW_APK_ANALYZER, ...)`.
   - Add `MockHost` unit test verifying `VIEW_APK_ANALYZER` `"installApk"` message invokes `adb install` on the open `.apk`.

5. **Tests & Verification Gate**
   - Add Node.js unit test script (`tests/apk_parser_test.mjs`) testing synthetic ZIP + STORED/DEFLATE `AndroidManifest.xml` (AXML UTF-8 + UTF-16 + ResourceIdMap) + APK Signing Block v2/v3 + ABI breakdown.
   - Run static red-line audit (0 prod `unwrap`/`expect`, 0 `innerHTML` in `web/`, 0 `regex`), `node tests/apk_parser_test.mjs`, `node --check web/apk/app.js`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `openidea-plugin build`, and `openidea-plugin check`.
