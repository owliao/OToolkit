# Step 5.2: Gradle Version Catalog (`libs.versions.toml`) — Implementation Plan

## Ordered Implementation Checklist

### 1. Pure-Rust Version Catalog Parser & Accessor Engine (`src/project/version_catalog.rs`)
- [ ] Create `src/project/version_catalog.rs` and export from `src/project/mod.rs`.
- [ ] Implement line-tracking TOML parser (zero `regex`/`toml` crates, zero prod `unwrap`/`expect`):
  - `[versions]`, `[libraries]`, `[plugins]`, `[bundles]` sections
  - Shorthand strings, inline tables, nested `version = { ref / require / strictly }`, multi-line bundle arrays, `#` comments outside quotes, UTF-16 columns
- [ ] Implement Gradle alias normalization & matching (`normalize_accessor_key`, `find_by_gradle_accessor`, `extract_gradle_catalog_refs`, `extract_toml_ref_at`, `find_completion_context`).
- [ ] Implement workspace catalog discovery (`discover_catalogs(&Project)`) reading `gradle/libs.versions.toml`, `settings.gradle(.kts)` `versionCatalogs`, and `gradle/*.versions.toml`.

### 2. Maven Metadata Parser & Online Update Checker (`src/tools/maven_updates.rs`)
- [ ] Create `src/tools/maven_updates.rs` and export from `src/tools/mod.rs`.
- [ ] Implement `parse_maven_metadata_versions(xml: &str) -> Vec<String>` using `quick-xml`.
- [ ] Implement structured version comparator (`compare_versions`, `is_prerelease`, `pick_latest_version`).
- [ ] Implement `check_catalog_updates(catalog: &VersionCatalog)` using `host::fetch` (`optional:net:dl.google.com`, `optional:net:repo1.maven.org`, `optional:net:plugins.gradle.org`) with deduplication, graceful `Error::Denied` handling, `host::storage` caching, `host::publish_diagnostics`, and Markdown report generation.

### 3. OpenIDEA Providers, Hover, InlayHints & Manifest (`src/lib.rs`, `plugin.toml`, `src/state.rs`)
- [ ] Add `CatalogUpdateCache` storage load/save helpers in `src/state.rs` (`android.catalog_updates.<hash>`).
- [ ] Update `plugin.toml`:
  - Add `"on-language:kotlin"`, `"on-language:groovy"`, `"on-language:toml"` to `activation`.
  - Add `"net:dl.google.com"`, `"net:repo1.maven.org"`, `"net:plugins.gradle.org"` to `[capabilities].optional`.
  - Add `[[contributes.providers]]` (`definition`, `hover`, `inlay-hints`, `completion` for `["kotlin", "groovy", "toml"]`).
  - Add `catalog.check-updates` command + `projectView.context` menu entry.
- [ ] Implement `Providers`, `HoverProvider`, and `InlayHints` for `AndroidOToolkit` in `src/lib.rs` with `project.generation()` caching and `< 0.1ms` fast-path skip for non-Gradle/non-catalog files.
- [ ] Register `providers, hover, inlay_hints` in `register_plugin!(...)`.

### 4. Tests, Audits & Specs
- [ ] Create `tests/version_catalog_tests.rs` testing:
  - Full `libs.versions.toml` parsing (shorthand, inline tables, rich versions, multi-line bundles, comments, UTF-16 ranges)
  - Gradle accessor normalization & extraction (`libs.androidx.core.ktx`, `libs.plugins.*`, `libs.bundles.*`, `libs.versions.*`, `.get()`)
  - Maven metadata XML parsing & semver comparator (stable vs alpha/beta/rc)
- [ ] Add `MockHost` integration tests in `src/lib.rs` covering:
  - `Providers::definition` & `completion`, `HoverProvider::hover`, `InlayHints::inlay_hints` in both `build.gradle.kts` and `libs.versions.toml`
  - Non-Gradle `.kt` fast-path skip
  - `catalog.check-updates` with mocked HTTP responses (publishes `Hint` diagnostics + persists cache + enriches hover/inlay hints) and denied `net:*` graceful fallback
- [ ] Run static audit (0 prod `unwrap`/`expect`, 0 `innerHTML`, 0 `regex`), `cargo test`, `cargo clippy --all-targets -- -D warnings`, `openidea-plugin build`, `openidea-plugin check`.
- [ ] Update `.trellis/spec/rust-plugin/` with verified `Providers`/`HoverProvider`/`InlayHints`/`host::fetch` findings & `DEVELOPMENT_PLAN.md` Step 5.2 status.
- [ ] Add a sample `gradle/libs.versions.toml` in gitignored `m0-android-sample` for live OpenIDEA verification.

## Validation Commands

```bash
# Static audit (sandboxed)
python3 -c '...'

# Full Rust tests, clippy, release WASM build, manifest check
cargo test && cargo clippy --all-targets -- -D warnings && openidea-plugin build && openidea-plugin check
```
