# Step 6.1 Implementation Plan — Android Resource Navigation & Inline Color Preview

## Ordered File Changes

1. **`plugin.toml`**
   - Add `"on-language:java"` and `"on-language:xml"` to `activation`.
   - Update `[[contributes.providers]]`:
     - `kinds = ["definition", "hover", "inlay-hints", "completion", "code-actions", "code-lenses", "colors"]`
     - `languages = ["kotlin", "java", "xml", "groovy", "toml"]`
   - Keep `required = ["project.read", "storage", "process:adb"]` strictly unchanged.

2. **`src/project/android_resources.rs` & `src/project/mod.rs`**
   - Implement `LineIndex`, `ResourceType`, `ResourceEntry`, `ResourceRef`, `RgbaColor`, `ResourceCompletionContext`, `ResourceWorkspaceIndex`.
   - Implement `parse_values_xml`, `parse_layout_ids`, `discover_resources`, `resolve_color_value` (with cycle guard).
   - Implement `extract_code_resource_refs`, `extract_xml_resource_refs`, `find_code_resource_completion`, `find_xml_resource_completion`.
   - Implement `extract_color_infos`, `format_color_presentations`, and `parse_android_hex_color`.
   - Export `pub mod android_resources;` in `src/project/mod.rs`.

3. **`src/lib.rs`**
   - Add `resource_cache: Option<android_resources::ResourceWorkspaceIndex>` to `AndroidOToolkit`.
   - Add `resources_for_document(&mut self, doc: &Document) -> Option<android_resources::ResourceWorkspaceIndex>` (fast generation cache + live document overlay for open `res/` XML files).
   - Wire `Providers::definition`, `Providers::completion`, `HoverProvider::hover`, and `InlayHints::inlay_hints` for Android Kotlin/Java/XML files cleanly alongside existing Gradle/TOML handlers.
   - Implement `LanguageFeatures::colors` and `LanguageFeatures::color_presentations`.
   - Add `MockHost` end-to-end tests covering `R.string.*`, `R.color.*`, `R.drawable.*`, `R.id.*`, `@string/`, `@color/`, completion, hover multi-locale table, inlay hints, and gutter color swatch + color picker presentations.

4. **`tests/android_resources_tests.rs`**
   - Dedicated parser/scanner unit tests: `values/strings.xml`, `values-zh-rCN/strings.xml`, `values/colors.xml` (including `@color/` alias & cycle safety), `values/dimens.xml`, `layout/activity_main.xml` (`@+id`), Kotlin/Java comment/string skipping, XML `@android:` skipping, hex color parsing/formatting, and completion contexts.

5. **Sample Demo Fixtures & Verification Gate**
   - Add `colors.xml`, `strings.xml`, `values-zh-rCN/strings.xml`, and `activity_main.xml` + `MainActivity.kt` references in gitignored `m0-android-sample/` for immediate live testing in OpenIDEA.
   - Run static red-line audit (0 prod `unwrap`/`expect`, 0 `innerHTML`, 0 `regex`), `cargo test`, `cargo clippy --all-targets -- -D warnings`, `openidea-plugin build`, and `openidea-plugin check`.
   - Sync verified `colors` provider notes into `.trellis/spec/rust-plugin/wasm-runtime-and-ui.md` and `DEVELOPMENT_PLAN.md`.
