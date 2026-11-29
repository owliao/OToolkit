# Step 5.1: VectorDrawable XML Live Preview & SVG Converter — Implementation Plan

## Ordered Implementation Checklist

### 1. Pure Rust VectorDrawable ↔ SVG Core (`src/tools/`)
- [ ] Create `src/tools/mod.rs` and `src/tools/vector.rs` (wired into `src/lib.rs`).
- [ ] Implement pure-Rust `quick-xml` parser & serializer (zero `regex`, zero prod `unwrap`/`expect`):
  - `parse_vector_drawable(xml: &str) -> Result<VectorDocument, VectorError>`
  - `vector_to_svg(doc: &VectorDocument) -> String`
  - `parse_svg(svg: &str) -> Result<VectorDocument, VectorError>` (handles `<path>`, `<rect>`, `<circle>`, `<ellipse>`, `<line>`, `<polyline>`, `<polygon>`, `<g transform>`, `viewBox`, `style="..."`, CSS colors, linear/radial gradients, clipPath)
  - `vector_to_android_xml(doc: &VectorDocument) -> String`
  - `sanitize_android_drawable_name(stem: &str) -> String`
- [ ] Add unit & fixture tests in `tests/vector_converter_tests.rs`:
  - Basic `<vector>` → SVG roundtrip
  - `#RGB`, `#ARGB`, `#RRGGBB`, `#AARRGGBB`, `@color/...`, `?attr/...` color handling
  - Nested `<group>` transforms, `evenOdd` fillType, `<clip-path>`, `trimPath*`, `<aapt:attr>` `<gradient>`
  - SVG `<rect>` (sharp & rounded), `<circle>`, `<ellipse>`, `<line>`, `<polyline>`, `<polygon>`, `<g transform="translate/rotate/scale/matrix">` → Android `<vector>`
  - Non-`<vector>` XML (`<shape>`, `<selector>`, malformed XML) returns typed non-panicking diagnostics
  - Android drawable filename sanitization (`My-Icon (2).svg` → `my_icon_2.xml`, `24px.svg` → `ic_24px.xml`)

### 2. Plugin Manifest & Command Wiring (`plugin.toml`, `src/lib.rs`)
- [ ] Add `[[contributes.customEditors]]` entries (`android.vector-split` & `android.vector-preview`) pointing to `web/vector/index.html`.
- [ ] Add `vector.svg-to-xml` and `vector.xml-to-svg` commands in `plugin.toml` + `projectView.context` menu entries.
- [ ] Implement `cmd_svg_to_vector_xml` and `cmd_vector_xml_to_svg` in `src/lib.rs`:
  - Resolve source file from `ctx.selected_paths()` (matching `.svg` / `.xml`) or fallback to `host::pick_file`.
  - Read via `Project::read_text` (or error clearly if outside project / unreadable).
  - Convert via `src/tools/vector.rs`, write sibling file if `project.write` is granted & confirmed on overwrite, else open converted result via `host::open_content_tab`.
- [ ] Add `MockHost` integration tests in `src/lib.rs` covering both commands (including `project.write` granted vs denied fallback).

### 3. Zero-Bundler Vanilla WebView (`web/vector/`)
- [ ] Create `web/vector/converter.js`:
  - Pure XML/SVG parser, IR builder, Android color normalizer, SVG shape-to-path converter, transform parser, safe SVG DOM builder (`createElementNS`), and clean XML/SVG serializers.
  - Export helpers cleanly for Node.js unit testing when `typeof module !== "undefined"`.
- [ ] Create `web/vector/index.html` and `web/vector/style.css`:
  - OpenIDEA CSS Design Tokens (`--openidea-*`), compact JetBrains Islands toolbar, centered pan/zoom canvas, checkerboard/light/dark/theme backdrops, grid/bounds overlay, live tint override, import confirmation bar, status & warnings drawer.
  - Strictly ZERO `innerHTML` anywhere in `web/vector/`.
- [ ] Create `web/vector/app.js`:
  - Connect to `window.openidea.document.{get, onChange, replace}`, `openFile`, `saveFile`, `onThemeChange`.
  - Debounced (`50ms`) live re-render on document edits; preserve zoom/pan/background/tint state across edits; handle stale version retry gracefully on `document.replace`.

### 4. Verification, Specs & Review Gate
- [ ] Write Node.js test harness (in scratch dir) testing `web/vector/converter.js` across all VectorDrawable & SVG fixtures.
- [ ] Run static red-line audit: 0 prod `unwrap`/`expect`, 0 `innerHTML` in `web/`, 0 `regex` in `Cargo.toml`.
- [ ] Run `cargo test`, `cargo clippy --all-targets -- -D warnings`, `openidea-plugin build`, `openidea-plugin check`.
- [ ] Update `.trellis/spec/webview/` and `.trellis/spec/rust-plugin/` with verified Custom Editor `window.openidea.document` & `file_patterns` findings.
- [ ] Live verification in OpenIDEA v0.1.55 with sample `ic_*.xml` & `.svg` files in `m0-android-sample`.

## Validation Commands

```bash
# 1. JS converter tests (sandboxed)
node /Users/owliao/.gemini/antigravity/brain/e4452e3f-7bc6-44f5-b4e4-18b8ab15454f/scratch/test_vector_js.js

# 2. Static red-line audit (sandboxed)
python3 -c '...'

# 3. Rust tests, clippy, WASM build, manifest check (BypassSandbox for cargo/openidea-plugin)
cargo test && cargo clippy --all-targets -- -D warnings && openidea-plugin build && openidea-plugin check
```

## Rollback Points
- Every layer (`src/tools/vector.rs`, `src/lib.rs` + `plugin.toml`, `web/vector/`) is modular and can be reverted cleanly without affecting M1–M3 features.
