# Step 5.2: Gradle Version Catalog (`libs.versions.toml`) — Technical Design

## 1. Architecture & Data Flow

```mermaid
flowchart LR
    subgraph Editor["OpenIDEA Editor (50ms edit path)"]
        KT["build.gradle.kts / build.gradle\n(kotlin / groovy)"]
        TOML["gradle/*.versions.toml\n(toml)"]
    end

    subgraph Plugin["AndroidOToolkit (wasm32-wasip2)"]
        CACHE["CatalogCache\n(project_root + project.generation())"]
        PARSER["src/project/version_catalog.rs\n(Pure line-tracking TOML parser +\nGradle accessor normalizer)"]
        PROV["Providers / HoverProvider / InlayHints\n(zero network, < 2ms)"]
        UPD["src/tools/maven_updates.rs\n(On-demand maven-metadata.xml\nfetcher + version comparator)"]
        STORE["host::storage\n(android.catalog_updates.<hash>)"]
    end

    KT --> PROV
    TOML --> PROV
    PROV --> CACHE --> PARSER
    PROV -.reads cached latest.-> STORE
    UPD -->|"host::fetch (optional net:*)"| MAVEN["dl.google.com\nrepo1.maven.org\nplugins.gradle.org"]
    UPD --> STORE
    UPD -->|"host::publish_diagnostics"| TOML
```

---

## 2. Manifest & Trait Registration

### `plugin.toml`
- `activation`: add `"on-language:kotlin"`, `"on-language:groovy"`, `"on-language:toml"`.
- `[capabilities].optional`: add `"net:dl.google.com"`, `"net:repo1.maven.org"`, `"net:plugins.gradle.org"` (all optional; `required` unchanged).
- `[[contributes.providers]]`:
  ```toml
  [[contributes.providers]]
  kinds = ["definition", "hover", "inlay-hints", "completion"]
  languages = ["kotlin", "groovy", "toml"]
  ```
- Command & Menu:
  - `catalog.check-updates` (`Android: Check Version Catalog Updates`, `category = "Android"`) + `projectView.context` menu entry.

### `src/lib.rs`
```rust
register_plugin!(
    AndroidOToolkit,
    views,
    run_configurations,
    providers,
    hover,
    inlay_hints
);
```

---

## 3. Version Catalog Parser & Accessor Model (`src/project/version_catalog.rs`)

### 3.1 Core Data Structures
- `VersionCatalog`:
  - `alias: String` (e.g., `"libs"`, `"testLibs"`)
  - `abs_path: String` & `rel_path: String` (e.g., `"gradle/libs.versions.toml"`)
  - `versions: Vec<VersionEntry>` (`key`, `value`, `range: TextRange`)
  - `libraries: Vec<LibraryEntry>` (`key`, `accessor`, `group`, `artifact`, `version: VersionSpec`, `range`, `version_ref_range: Option<TextRange>`)
  - `plugins: Vec<PluginEntry>` (`key`, `accessor`, `id`, `version: VersionSpec`, `range`, `version_ref_range: Option<TextRange>`)
  - `bundles: Vec<BundleEntry>` (`key`, `accessor`, `members: Vec<(String, TextRange)>`, `range`)
- `VersionSpec`: `Literal(String)` | `Ref(String)` | `Rich(String)` | `None`
- `TextRange`: `{ line: u32, start_col: u32, end_col: u32 }` (0-based line, UTF-16 code-unit column for exact OpenIDEA `Position`/`Range` alignment).

### 3.2 Gradle Alias Normalization Rules
Per Gradle Version Catalogs specification:
- Separators `-`, `_`, `.` split an alias into segments, and consecutive segments join with `.` in Gradle accessors (`androidx-core-ktx` → `androidx.core.ktx`).
- CamelCase sub-words inside a segment are preserved in normalized lookups by comparing canonical lowercase dot-split tokens (`normalize_accessor_key("androidx-core-ktx") == normalize_accessor_key("androidx.core.ktx") == "androidx.core.ktx"`, and also handling `coreKtx` ↔ `core.ktx` when matching `[versions]`/`[libraries]` aliases!).
- Special Gradle reserved accessor prefixes: `libs.versions.<v>`, `libs.plugins.<p>`, `libs.bundles.<b>`, and default `libs.<lib>` (with `.get()` or `.asProvider()` trailing calls cleanly stripped when extracting the reference under cursor!).

### 3.3 Catalog Discovery & Generation-Keyed Cache
- Fast file-path guard at the top of every provider method:
  - `is_gradle_build_file(path)`: basename ends with `.gradle` or `.gradle.kts`.
  - `is_version_catalog_file(path)`: basename ends with `.versions.toml`.
  - Any other `.kt`/`.groovy`/`.toml` file returns immediately (`Vec::new()` / `None`) in `< 0.05ms`!
- `CatalogWorkspaceCache`:
  - Stores `{ project_root: String, generation: u64, catalogs: Vec<VersionCatalog> }`.
  - On each provider call for a Gradle/catalog file: obtains `project = host::project_of(&doc.path)`, checks `project.generation()`. If `root` and `generation` match the cache, reuses parsed catalogs directly with zero file I/O!
  - If `doc.path` is itself a `*.versions.toml`, re-parses `doc.text` directly (captures unsaved edits live!).
  - Discovery order:
    1. `gradle/libs.versions.toml` → alias `"libs"` (if exists)
    2. Parse `settings.gradle.kts` / `settings.gradle` `versionCatalogs { create("<name>") { from(files("<path>")) } }` (if present)
    3. `project.find_files("gradle/*.versions.toml", 16)` for any additional catalogs (`gradle/foo.versions.toml` → alias `"foo"`).

---

## 4. Reference Extraction in Gradle & TOML

### 4.1 Gradle Script Reference Scanner (`extract_catalog_refs`)
- Scans each visible line (skipping `//` line comments and string literals) for identifier chains starting with `<catalog_alias>.`:
  - Matches patterns like `libs.androidx.core.ktx`, `libs.plugins.android.application`, `libs.bundles.compose`, `libs.versions.compileSdk`.
  - Strips trailing Gradle helper suffixes (`.get()`, `.asProvider()`, `.pluginId`) when resolving the target symbol, while anchoring the `InlayHint` right after the symbol span.
- Single-pass character scanner (zero `regex` crate), UTF-16 column accurate.

### 4.2 TOML Reference Scanner
- On a line inside `[libraries]` / `[plugins]`: detects `version.ref = "<key>"` (or `version = { ref = "<key>" }`), returning exact value span for `definition`, `hover`, `inlay_hints`, and `completion`.
- On lines inside `[bundles]`: detects quoted string items `"<lib-key>"` inside `[...]`, linking each to `[libraries]`!

---

## 5. Online Latest-Version Checker (`src/tools/maven_updates.rs`)

### 5.1 Repository Routing & Metadata Parsing
- Given `(group, artifact)`:
  - Path: `group.replace('.', "/") + "/" + artifact + "/maven-metadata.xml"`.
  - If `group` starts with `androidx.` / `com.android.` / `com.google.android.` / `com.google.firebase.` / `com.google.gms.`: query `https://dl.google.com/dl/android/maven2/...` first, falling back to `https://repo1.maven.org/maven2/...` on 404.
  - Otherwise query `https://repo1.maven.org/maven2/...` first (fallback to Google Maven on 404).
- Given Gradle plugin `id`:
  - Query `https://plugins.gradle.org/m2/<id_path>/<id>.gradle.plugin/maven-metadata.xml`, fallback to Google Maven if `id` starts with `com.android.` (`com.android.tools.build:gradle`).
- Parse `<metadata><versioning><versions><version>...</version></versions><release>...</release></versioning></metadata>` with `quick-xml`.
- Cap per-request `timeout_ms = Some(6_000)` and deduplicate coordinates across entries so shared versions/artifacts are fetched only once!

### 5.2 Structured Version Comparator
- Splits version string into numeric segments and optional pre-release qualifier (`alpha`, `beta`, `rc`, `cr`, `m`, `snapshot`, `dev`).
- `is_prerelease(v)` detects pre-release tags case-insensitively.
- `pick_latest_version(current, candidates)`:
  - If `!is_prerelease(current)`, filters out pre-release candidates so stable dependencies aren't spammed by `-alpha01` updates.
  - Picks the highest candidate strictly greater than `current` according to numeric segment + qualifier ordering.

### 5.3 Persistence, Diagnostics & Report
- Persisted under `android.catalog_updates.<fnv1a(project_root)>` in `host::storage` as JSON `{ checked_at_note, updates: HashMap<coordinate, LatestVersionInfo> }`.
- Publishes `Diagnostic { severity: Severity::Hint, range, message: "Newer version available: <current> -> <latest>", source: Some("android-otoolkit") }` on every outdated `[versions]` or inline-versioned line in `*.versions.toml`.
- Opens a clean Markdown summary in `host::open_content_tab` when updates are found (or an info notification when all dependencies are up to date).

---

## 6. Compatibility, Risks & Rollback
- **50ms Edit Budget Safety**: Strictly zero `host::fetch` inside `Providers`/`HoverProvider`/`InlayHints`; all network I/O is confined to the user-triggered `catalog.check-updates` command inside `host::begin_task`.
- **Zero Impact on Non-Android Projects**: Every provider checks `is_gradle_build_file` / `is_version_catalog_file` before doing any work.
- **Rollback**: Self-contained in `src/project/version_catalog.rs`, `src/tools/maven_updates.rs`, trait impls in `src/lib.rs`, and `plugin.toml` declarations.
