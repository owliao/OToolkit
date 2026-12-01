# Release Notes & Marketplace Checklist — `v0.5.0`

- **Plugin ID**: `owliao.android-otoolkit`
- **Version**: `0.5.0`
- **Target Runtime**: OpenIDEA `^1.16` (verified on OpenIDEA `v0.1.55`, Plugin API `1.18`)
- **Required Capabilities (Minimal)**: `project.read`, `storage`, `process:adb` (zero shell capabilities)

---

## Highlights (`v0.5.0`)

### 1. Android Resource Navigation & Inline Color Picker (`R.*` / `@res` + `colors.xml`)
- Workspace-wide Android resource indexing across `res/values*/*.xml`, `res/layout*/*.xml` (`@+id`), and file resources (`drawable`, `mipmap`, `layout`, `menu`, `xml`, `raw`, `anim`, `animator`, `font`, `navigation`), cached per `project.generation()`.
- **Go to Definition**, **Multi-locale Hover**, **Inlay Hints**, and **Segment-Aligned Completion** for Kotlin/Java `R.<type>.<name>` and XML `@<type>/<name>`.
- **Native Gutter Color Swatches & Color Picker** (`LanguageFeatures::colors`) for XML hex literals (`#RGB`/`#ARGB`/`#RRGGBB`/`#AARRGGBB`), Compose `Color(0xAARRGGBB)`, `@color/*`, and `R.color.*` (with read-only protection for symbolic references).

### 2. Device File Explorer (`android.files`)
- Zero-bundler right-sidebar WebView (`web/files/`) for connected USB / Wi-Fi / Emulator devices.
- Browse both standard device storage (`/sdcard`, `/sdcard/Download`, `/data/local/tmp`) and **Debug App Private Sandboxes (`run-as <package>`: `shared_prefs/`, `files/`, `databases/`, `cache/`)**.
- 1-click Pull & Open in OpenIDEA, Save As, Upload (with guaranteed `/data/local/tmp` cleanup), New Folder, and confirmation-gated Delete with protected root-path guards.

### 3. Binary APK Analyzer Custom Editor (`android.apk-analyzer`)
- Clicking any `*.apk` opens a zero-bundler visual analyzer tab powered by OpenIDEA's chunked `binary = true` `readRange` API (`O(Central Directory)` memory).
- Displays APK vs uncompressed size breakdown (**DEX**, **Native `lib/<abi>` per ABI**, **Resources**, **Assets**, **META-INF**), **v1 / v2 / v3 / v3.1** signature detection (`APK Sig Block 42`), searchable/sortable file list, pure-JS binary `AndroidManifest.xml` (`AXML`) decoder, and **1-click Install on Device**.

### 4. M4 Ecosystem Extensions (Included)
- **Gradle Version Catalog (`libs.versions.toml`)**: Go to Definition, Hover, Inlay Hints, Gradle DSL + multi-dot completion, silent background update checks on open/save, and 1-click **CodeLens / Hover Quick Fix** version upgrades.
- **`VectorDrawable` Live Preview & Bidirectional SVG Converter**: real-time split preview for `ic_*.xml`/`vd_*.xml`/`vec_*.xml` and SVG ↔ VectorDrawable conversion.

---

## Packaging & Marketplace Submission Checklist

### Local Build & Signed `.oiplugin` Generation
```bash
# 1. Full quality gate
cargo test
cargo clippy --all-targets -- -D warnings
node tests/apk_parser_test.mjs

# 2. Build optimized wasm32-wasip2 bundle
openidea-plugin build

# 3. Generate publisher signing key ONCE (keep publisher.key secret & out of Git!)
openidea-plugin keygen publisher.key

# 4. Pack & sign release archive
openidea-plugin pack . --key publisher.key --publisher owliao

# 5. Validate the signed archive exactly as OpenIDEA installs it
openidea-plugin check owliao.android-otoolkit-0.5.0.oiplugin
```

### GitHub Release & OpenIDEA Marketplace Steps
1. **Back up `publisher.key` securely** (e.g. password manager) — future plugin updates must be signed with the same key (or endorsed via `openidea-plugin endorse` / `index --previous-key`). Never commit `publisher.key` or `*.oiplugin` to Git.
2. **Create GitHub Release `v0.5.0`** on `https://github.com/owliao/OToolkit` and attach `owliao.android-otoolkit-0.5.0.oiplugin`.
3. **Register / update Marketplace index** (for `l0ng-ai/openidea-plugins` or a custom plugin catalog):
   ```bash
   openidea-plugin index . \
     --publisher owliao \
     --name "owliao" \
     --key publisher.key \
     --download-base "https://github.com/owliao/OToolkit/releases/download/v0.5.0" \
     --out index.json
   ```
4. **Policy Self-Check**:
   - Minimal required capabilities (`project.read`, `storage`, `process:adb`); all extended capabilities (`scrcpy`, `gradle`, `emulator`, `project.write`, `editor.*`, `events`, `net:*`) strictly optional.
   - Zero shell capabilities (`process:sh`/`bash`/`cmd`/`powershell`), strict input validation + `shell_escape_posix`, zero raw `innerHTML` in `web/`.
