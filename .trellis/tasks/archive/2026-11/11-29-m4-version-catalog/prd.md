# Step 5.2: Gradle Version Catalog (`libs.versions.toml`) Navigation & Version Hints — PRD

## Goal & User Value

Provide Android developers with fast, accurate Gradle Version Catalog (`gradle/libs.versions.toml` and custom `*.versions.toml`) intelligence inside OpenIDEA: instant Go to Definition, Hover coordinates, Inline Version Hints (`inlay-hints`), Autocomplete across Gradle build scripts and TOML catalogs, plus an on-demand online latest-version update checker against Google Maven, Maven Central, and Gradle Plugin Portal.

## Confirmed Technical Facts (OpenIDEA v0.1.55 Source Verified)

1. **Editor Language IDs (`languages/{kotlin,groovy,toml}.toml`)**:
   - `*.gradle.kts` → `"kotlin"`, `*.gradle` → `"groovy"`, `*.toml` → `"toml"`.
2. **Editor Provider Exports (`crates/ide-host/src/plugins/providers.rs`, `sdk/rust/openidea-plugin/src/{providers,hover,inlay_hints,lib}.rs`)**:
   - `[[contributes.providers]]` with `kinds = ["definition", "hover", "inlay-hints", "completion"]` and `languages = ["kotlin", "groovy", "toml"]`.
   - Registered via `register_plugin!(AndroidOToolkit, views, run_configurations, providers, hover, inlay_hints);`.
   - Edit-path latency budget is **~50ms soft / 500ms hard**: provider calls NEVER perform network I/O, short-circuit non-Gradle/non-catalog files in `< 0.1ms`, and cache parsed catalogs keyed by `project.generation()`.
3. **Host HTTP & Diagnostics APIs (`sdk/rust/openidea-plugin/wit/io.wit`)**:
   - `host::fetch(&HttpRequest)` enforces per-host `net:<host>` optional capabilities (`optional:net:dl.google.com`, `optional:net:repo1.maven.org`, `optional:net:plugins.gradle.org`).
   - `host::publish_diagnostics(&path, &diagnostics)` publishes non-intrusive `Hint`/`Info` update markers on outdated entries inside `libs.versions.toml` (requires existing `project.read`).
4. **Dependencies & Security Red Lines**:
   - Zero new Rust crates: reuse `quick-xml` for `maven-metadata.xml` parsing and write a zero-dependency line-tracking TOML subset parser (no `regex` or `toml` crates).
   - Zero new `required` capabilities (`project.read`, `storage`, `process:adb` unchanged); all three `net:*` hosts are strictly `optional`.

## Scope & Functional Requirements

### In Scope

1. **FR-5.2.1 Static Gradle Version Catalog Parser (`src/project/version_catalog.rs`)**:
   - Discover default `gradle/libs.versions.toml` (`libs`) plus additional `gradle/<name>.versions.toml` catalogs (and custom catalog paths declared via `versionCatalogs { create("name") { from(files("...")) } }` in `settings.gradle(.kts)`).
   - Parse `[versions]`, `[libraries]`, `[plugins]`, `[bundles]` with exact 0-based line & UTF-16 character ranges:
     - String shorthand: `my-lib = "group:artifact:1.2.3"` and `my-plugin = "com.example.plugin:1.2.3"`.
     - Inline tables: `{ group = "...", name = "...", version.ref = "..." }`, `{ module = "g:a", version = "..." }`, `{ module = "g:a", version = { require = "..." } }`, `{ id = "...", version.ref = "..." }`.
     - `[bundles]` single-line and multi-line string arrays referencing `[libraries]` keys.
     - Preserve `#` comment skipping (ignoring `#` inside quotes) and both double/single quoted TOML strings.
   - Implement Gradle's official accessor normalization (`-`, `_`, `.` → dot-separated segment matching, e.g. `androidx-core-ktx` / `androidx_core_ktx` ↔ `libs.androidx.core.ktx`, plus camelCase segment equivalence like `coreKtx`).
2. **FR-5.2.2 Go to Definition (`Providers::definition`)**:
   - In `*.gradle` / `*.gradle.kts`:
     - `<catalog>.<lib.accessor>` → `[libraries]` key location in `<catalog>.versions.toml`.
     - `<catalog>.plugins.<plugin.accessor>` → `[plugins]` key location.
     - `<catalog>.bundles.<bundle.accessor>` → `[bundles]` key location.
     - `<catalog>.versions.<version.accessor>` → `[versions]` key location.
   - Inside `*.versions.toml`:
     - Cursor on `version.ref = "<key>"` → jumps to `[versions]` `<key>`.
     - Cursor on `"<lib-key>"` inside `[bundles]` → jumps to `[libraries]` `<lib-key>`.
3. **FR-5.2.3 Hover Documentation (`HoverProvider::hover`)**:
   - In `*.gradle` / `*.gradle.kts`: Markdown summary showing entry kind, full coordinate (`group:artifact:version` or plugin `id:version`), `[versions]` key if resolved via `version.ref`, bundle member list, and cached latest remote version (if previously checked).
   - Inside `*.versions.toml`: hover on `version.ref`, library/plugin/bundle entry, or `[versions]` key displays resolved value/coordinates and cached latest remote version (if available).
4. **FR-5.2.4 Inline Version Hints (`InlayHints::inlay_hints`)**:
   - In `*.gradle` / `*.gradle.kts` (within requested viewport `range`):
     - Show compact inline hint after `<catalog>.<alias>` references (`: 1.13.1`, `: 8.7.2`, `: 3 libs`, `: 35`).
   - Inside `*.versions.toml` (within requested viewport `range`):
     - Show resolved version inline next to `version.ref = "<key>"` (`= 8.7.2`).
     - When cached remote updates exist for a `[versions]` or inline-versioned entry, show `↑ <latest>` inline hint next to outdated entries.
5. **FR-5.2.5 Autocomplete (`Providers::completion`)**:
   - In `*.gradle` / `*.gradle.kts`: trigger on `<catalog>.` / `<catalog>.plugins.` / `<catalog>.bundles.` / `<catalog>.versions.` prefixes, returning matching normalized accessors with coordinate + version detail.
   - Inside `*.versions.toml`: complete `version.ref = "` values from `[versions]` and `[bundles]` array strings from `[libraries]`.
6. **FR-5.2.6 On-Demand Online Latest-Version Check (Approved Option B)**:
   - Command `catalog.check-updates` (`Android: Check Version Catalog Updates`, also in `projectView.context`):
     - Runs inside `host::begin_task(...)` with progress updates so slow networks never trigger the 5s sync timeout.
     - Queries `maven-metadata.xml` via `host::fetch` against `https://dl.google.com/dl/android/maven2/...` (Google/AndroidX groups first, fallback to Maven Central), `https://repo1.maven.org/maven2/...` (general Maven artifacts), and `https://plugins.gradle.org/m2/...` (Gradle plugins).
     - Parses `<versions><version>...</version></versions>` with `quick-xml` and computes latest compatible version via structured version comparator (prefers stable releases over alpha/beta/rc/snapshot unless the currently declared version is itself a pre-release).
     - Persists cached update map per project in `host::storage` (so `Hover` & `InlayHints` reflect results across idle reclaim), publishes `Hint` diagnostics on outdated lines in `*.versions.toml`, and shows a summary notification (or detailed read-only `ContentTab` report when updates are found).
     - Degrades gracefully when `net:*` capabilities are denied or offline without impacting any local features.

### Out of Scope

- Automatic background/on-keystroke network polling (strictly prohibited by 50ms edit-path budget and user privacy).
- Automatic bulk rewrite of `libs.versions.toml` versions (users review the report / hint and update intentionally; avoids unexpected breaking major upgrades).
- Private authenticated Maven repositories (Artifactory / Nexus credentials).
- Version bump to `0.4.0` (deferred until M4 parent wraps up).

## Acceptance Criteria

1. **Local Editor Intelligence**:
   - `Cmd/Ctrl+Click` on `libs.androidx.core.ktx`, `alias(libs.plugins.android.application)`, `libs.bundles.ui`, and `libs.versions.compileSdk` in `build.gradle.kts` & `build.gradle` jumps to the exact line/column in `gradle/libs.versions.toml`.
   - `Cmd/Ctrl+Click` inside `libs.versions.toml` on `version.ref = "agp"` jumps to `[versions] agp`, and on a bundle item jumps to `[libraries]`.
   - Hover displays accurate resolved coordinates/versions; Inlay Hints render cleanly inside both Gradle scripts and TOML; Completion suggests valid accessors and version keys.
   - Non-Gradle Kotlin/Groovy/TOML files (e.g. `MainActivity.kt`, `Cargo.toml`) short-circuit immediately with empty results and zero side effects.
2. **Online Update Check**:
   - Running `Android: Check Version Catalog Updates` fetches `maven-metadata.xml` (mocked in `MockHost` tests, live-verifiable on real Android projects), correctly selects newer stable versions over older ones (ignoring unstable alphas when on stable), persists results in `host::storage`, publishes `Hint` diagnostics on outdated lines, and updates `InlayHints` + `Hover` with `↑ <latest>`.
   - Denying `net:*` capabilities returns a clean explanatory notice without crashing or breaking local features.
3. **Engineering & Quality Gates**:
   - Unit & integration tests (`tests/version_catalog_tests.rs` + `MockHost` tests in `src/lib.rs`) cover TOML parsing, alias normalization, all 4 providers, Maven metadata parsing, semver comparison, caching, and denied-net graceful degradation.
   - `cargo test`, `cargo clippy --all-targets -- -D warnings`, static audit (0 prod `unwrap`/`expect`, 0 `innerHTML`, 0 `regex`), `openidea-plugin build`, and `openidea-plugin check` all pass with zero warnings.
