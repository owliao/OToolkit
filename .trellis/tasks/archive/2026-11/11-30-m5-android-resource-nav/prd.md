# Step 6.1: Android Resource Navigation & Inline Color Preview (`R.*` / `@res` + `colors.xml`)

## Goal

Provide fast, offline, zero-LSP-overhead Android resource intelligence across Kotlin, Java, and XML editors inside OpenIDEA: Go to Definition, Hover preview, Inlay Hints, Completion, and native gutter Color Swatches with Color Picker support.

## Requirements

1. **Workspace Resource Indexer (`src/project/android_resources.rs`)**
   - Discover all `res/` roots across Android modules (`<module>/src/main/res` and flavor/buildType `res` folders) via `Project::list_dir` / `Project::read_file`, cached by `(project_root, project.generation())` (zero disk scans per keystroke; `< 50ms` provider budget).
   - Parse value XML resources (`res/values*/*.xml`) using existing `quick-xml` with exact 0-based line and UTF-16 column spans:
     - `<string name="...">`
     - `<color name="...">` (including recursive `@color/<alias>` resolution with cycle protection up to depth 8, plus `#RGB`, `#ARGB`, `#RRGGBB`, `#AARRGGBB` parsing)
     - `<dimen name="...">`, `<bool name="...">`, `<integer name="...">`, `<style name="...">`, `<string-array name="...">`, `<plurals name="...">`
   - Index file-based resources under `res/<type>[-qualifiers]/<stem>.<ext>`: `drawable`, `mipmap`, `layout`, `menu`, `xml`, `raw`, `anim`, `animator`, `font`, `navigation`.
   - Index layout ID declarations (`android:id="@+id/<name>"`) across `res/layout*/*.xml` with exact spans so `R.id.<name>` and `@id/<name>` jump straight to the view declaration.
   - Support unsaved live edits when the currently open document itself is a `res/values*/*.xml` or `res/layout*/*.xml` file.

2. **Editor Providers (`kotlin`, `java`, `xml`)**
   - **Go to Definition (`Providers::definition`)**:
     - Kotlin/Java: `R.<type>.<name>` (and `<pkg>.R.<type>.<name>`) → jumps to exact value tag / `@+id` span or resource file (returning all qualifier variants with default `values/` / base directory sorted first).
     - XML: `@<type>/<name>` and `@+<type>/<name>` (ignoring `@android:*` framework references) → jumps to definition.
   - **Hover (`HoverProvider::hover`)**:
     - `R.string.*` / `@string/*`: default value + multi-locale summary table (`values`, `values-zh-rCN`, etc.).
     - `R.color.*` / `@color/*`: resolved `#AARRGGBB` / `#RRGGBB` hex, alias chain (if any), and source file path.
     - `R.dimen.*` / `R.bool.*` / `R.integer.*` / `R.style.*` / `R.id.*` / file resources (`drawable`, `layout`, `mipmap`, etc.): resolved value or qualifier variant list.
   - **Inlay Hints (`InlayHints::inlay_hints`)**:
     - Show compact inline preview after `R.string.*` / `@string/*` (e.g. `: "Hello World"`, truncated cleanly at 32 chars), `R.color.*` / `@color/*` (`: #FF6200EE`), and `R.dimen.*` / `@dimen/*` (`: 16dp`).
   - **Completion (`Providers::completion`)**:
     - Kotlin/Java: `R.` suggests resource types (`string`, `color`, `drawable`, `layout`, `id`, `dimen`, `mipmap`, `style`, ...); `R.<type>.` suggests matching resource names with preview detail.
     - XML: inside `"@` suggests `@string/`, `@color/`, `@drawable/`, `@dimen/`, `@id/`, `@layout/`, `@style/`; after `@<type>/` suggests matching resource names with preview detail.
   - **Gutter Color Swatches & Color Picker (`LanguageFeatures::colors` + `color_presentations`)**:
     - XML (`res/**/*.xml`): emit `ColorInfo` for hex literals (`#RGB`, `#ARGB`, `#RRGGBB`, `#AARRGGBB`) with editable `color_presentations` preserving `#RRGGBB` / `#AARRGGBB`, AND emit resolved `ColorInfo` preview swatches for `@color/<name>` (with empty `color_presentations` so symbolic references are never overwritten with raw hex).
     - Kotlin/Java: emit `ColorInfo` for `Color(0xAARRGGBB)` literals (editable, formatted as `0xAARRGGBB`) AND resolved preview swatches for `R.color.<name>` (empty `color_presentations`).

3. **Non-Functional Constraints**
   - `required` capabilities stay strictly `["project.read", "storage", "process:adb"]`.
   - Zero new Rust crates (no `regex`), zero prod `unwrap()`/`expect()`, `< 50ms` editing hot path.
   - Must coexist cleanly with Step 5.2 Gradle Version Catalog providers on `kotlin`/`groovy`/`toml`.

## Acceptance Criteria

- [ ] `src/project/android_resources.rs` parses value XMLs (`string`, `color`, `dimen`, `bool`, `integer`, `style`, `string-array`, `plurals`), file resources, and `@+id` declarations with accurate UTF-16 spans and cycle-safe `@color/` alias resolution.
- [ ] Kotlin/Java `R.<type>.<name>` and XML `@<type>/<name>` support Go to Definition, Hover, Inlay Hints, and Completion without interfering with `build.gradle.kts` Version Catalog providers.
- [ ] `LanguageFeatures::colors` and `color_presentations` render gutter swatches in `colors.xml`, layout/VectorDrawable XML, and Kotlin/Java (`R.color.*` + `Color(0x...)`), allowing picker edits on hex literals while keeping symbolic references read-only.
- [ ] Unit + `MockHost` integration tests cover parsing, alias resolution, multi-locale hover, completion, color swatch/presentations, and non-Android fast short-circuit.
- [ ] Static audit, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `openidea-plugin build`, `openidea-plugin check`, and live OpenIDEA verification all pass.
