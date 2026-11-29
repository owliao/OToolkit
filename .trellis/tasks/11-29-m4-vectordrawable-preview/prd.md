# Step 5.1: VectorDrawable XML Live Preview & SVG Converter — PRD

## Goal & User Value

Enable Android developers to preview Android `VectorDrawable` XML files (`<vector>`) in real time inside OpenIDEA — side by side with XML code — and convert bidirectionally between `VectorDrawable` XML and standard `.svg` files without leaving the IDE or installing external tools.

## Confirmed Technical Facts

1. **OpenIDEA v0.1.55 Custom Editors (`crates/ide-host/src/plugins/ui_points.rs:811-877`, `src/features/plugins/uiPoints.tsx:545-575,689-700`)**:
   - `[[contributes.customEditors]]` `patterns` accepts **filename globs only** (no `/` or `\` directory paths).
   - `priority = "default"` + `layout = "split"` wraps matching files in a native **Editor / Editor and Preview / Preview** split layout with live buffer sharing.
   - `priority = "option"` registers in right-click **Open With** and opens as a dedicated custom editor tab.
   - Multiple custom editors can share one `web = "web/vector/index.html"` entry under distinct `id`s.
2. **Built-in WebView Document & File API (`src/features/plugins/views/frame-bridge.js`)**:
   - `window.openidea.document.get()` returns `{ version, text, readOnly, name }`.
   - `window.openidea.document.onChange(({ version, text }) => ...)` streams live text edits from the adjacent editor without Rust round-trip latency.
   - `window.openidea.document.replace(version, text)` writes directly into the shared CodeMirror buffer with native Undo/Redo/Dirty/Save lifecycle.
   - `window.openidea.openFile({ filters })` and `window.openidea.saveFile({ name, data, filters })` provide native file dialogs inside sandboxed frames.
3. **Capabilities & Repo Red Lines**:
   - Zero new `required` capabilities (`project.read`, `storage`, `process:adb` unchanged); `optional:project.write` is already declared in [plugin.toml](file:///Users/owliao/project/OToolkit/plugin.toml).
   - Zero `regex` crate in Rust; zero npm/Vite/Webpack/CDN in `web/vector/`; zero raw `innerHTML` with untrusted markup; zero `unwrap()`/`expect()` in non-test Rust code.

## Scope & Functional Requirements

### In Scope

1. **FR-5.1.1 Hybrid Custom Editor Attachment (Approved Option A)**:
   - `android.vector-split` (`priority = "default"`, `layout = "split"`, `patterns = ["ic_*.xml", "vd_*.xml", "vec_*.xml"]`, `web = "web/vector/index.html"`): automatic side-by-side live preview when opening standard Android vector icon XMLs.
   - `android.vector-preview` (`priority = "option"`, `layout = "tab"`, `patterns = ["*.xml"]`, `web = "web/vector/index.html"`): on-demand right-click **`Open With → Android VectorDrawable Preview`** for any arbitrarily named `.xml`.
   - Non-`<vector>` XMLs (e.g., `<shape>`, `<selector>`, `<adaptive-icon>`, `AndroidManifest.xml`) render a clean, non-error informational state showing the detected root element plus an **"Import SVG…"** CTA.
2. **FR-5.1.2 Real-Time VectorDrawable XML Preview (`web/vector/`)**:
   - Live sync on initial load (`document.get()`) and every keystroke (`document.onChange()`) with light debounce (`50ms`) so typing never lags.
   - Full core VectorDrawable rendering:
     - `<vector>`: `android:width`, `android:height`, `android:viewportWidth`, `android:viewportHeight`, `android:alpha`, `android:tint`, `android:autoMirrored`.
     - `<group>`: `android:name`, `android:rotation`, `android:pivotX`, `android:pivotY`, `android:scaleX`, `android:scaleY`, `android:translateX`, `android:translateY` (nested groups in Android transform order).
     - `<path>`: `android:name`, `android:pathData`, `android:fillColor`, `android:fillAlpha`, `android:strokeColor`, `android:strokeWidth`, `android:strokeAlpha`, `android:strokeLineCap`, `android:strokeLineJoin`, `android:strokeMiterLimit`, `android:fillType` (`nonZero` / `evenOdd`), `android:trimPathStart` / `trimPathEnd` / `trimPathOffset` (rendered via `pathLength="1"` + `stroke-dasharray`/`stroke-dashoffset`).
     - `<clip-path>`: `android:pathData` applied as `<clipPath>` scoped to enclosing `<group>`.
     - `<aapt:attr name="android:fillColor|strokeColor">` + `<gradient>` (`linear` / `radial`, `startColor`/`centerColor`/`endColor` and `<item android:offset android:color>` stops).
   - Android color parsing: `#RGB`, `#ARGB`, `#RRGGBB`, `#AARRGGBB` → SVG `#RRGGBB` + opacity; `@color/...` / `?attr/...` theme refs rendered with a sensible visible fallback color, flagged in the inspector, and interactively previewable via a live **Theme Color / Tint Override** control.
   - Inspector toolbar & canvas controls:
     - Background switcher: Checkerboard / Light / Dark / IDE Theme;
     - Zoom: Fit, `1:1`, `-`/`+` (`25%`–`800%`), mouse-wheel zoom;
     - Toggle viewport bounds & pixel grid overlay;
     - Live Tint preview color toggle;
     - Metadata & diagnostics bar: dp size, viewport size, path/group count, non-fatal warnings for unsupported tags/attrs or unresolved `@color`/`?attr` refs, and clear XML syntax error callout.
3. **FR-5.1.3 Bidirectional SVG ↔ VectorDrawable Conversion**:
   - **VectorDrawable → SVG**:
     - Generate clean, standalone, standards-compliant SVG XML from the current `<vector>` document.
     - Actions inside WebView: **Copy SVG** (`navigator.clipboard` with textarea fallback) and **Export `.svg`…** (`window.openidea.saveFile`).
   - **SVG → VectorDrawable**:
     - Parse SVG `<svg>` (`viewBox`, `width`, `height`), `<path>`, `<rect>` (including `rx`/`ry`), `<circle>`, `<ellipse>`, `<line>`, `<polyline>`, `<polygon>`, `<g>` (`transform` supporting `translate`, `scale`, `rotate`, `matrix` → decomposed or baked), `fill`, `fill-opacity`, `fill-rule`, `stroke`, `stroke-width`, `stroke-opacity`, `stroke-linecap`, `stroke-linejoin`, `stroke-miterlimit`, `opacity`, inline `style="..."`, CSS named colors & `rgb()`/`rgba()`/`#hex`.
     - Actions inside WebView: **Import `.svg`…** (`window.openidea.openFile`), **Apply to Editor** (`window.openidea.document.replace(version, xml)` with native Undo), **Copy XML**, **Export `.xml`…** (`saveFile`).
   - **Project View & Command Palette Commands (Rust `src/tools/vector.rs`)**:
     - `vector.svg-to-xml` (`Android: Convert SVG to VectorDrawable XML`, also in `projectView.context`): reads selected `.svg` (or picks via `host::pick_file`), converts via pure-Rust `quick-xml` converter, writes sibling `<sanitized_android_name>.xml` (using `optional:project.write`, or opens via `host::open_content_tab` if `project.write` is not granted / outside project), and opens the resulting XML in the editor.
     - `vector.xml-to-svg` (`Android: Convert VectorDrawable XML to SVG`, also in `projectView.context`): reads selected `<vector>` `.xml` (or picks via `host::pick_file`), converts via pure-Rust `quick-xml` converter, and writes sibling `.svg` (or opens read-only/editable content tab if `project.write` is denied).
4. **FR-5.1.4 Safe DOM Construction & Theme Tokens**:
   - `web/vector/` uses OpenIDEA CSS Design Tokens (`--openidea-*`), JetBrains Islands styling, monochrome inline SVG toolbar icons, and ZERO raw `innerHTML` anywhere in `web/vector/`.

### Out of Scope

- AnimatedVectorDrawable (`<animated-vector>`) timeline playback or keyframe editing.
- Full CSS stylesheet cascade (`<style>` selector engine), `<filter>`/`<feGaussianBlur>`, `<text>` glyph outlining, `<image>` raster embedding, or `<use>` external URLs in SVG → VectorDrawable conversion (reported as clear non-fatal warnings instead of silent failure).
- Automatic resolution of Android theme attributes (`?attr/colorControlNormal`) from compiled AAR/Material themes (interactive preview override handles this instead).
- Version bump to `0.4.0` (deferred until the M4 parent task wraps up).

## Acceptance Criteria

1. **Split & On-Demand Custom Editor**:
   - Opening `ic_*.xml`, `vd_*.xml`, or `vec_*.xml` in OpenIDEA automatically displays side-by-side XML editor + live VectorDrawable preview; typing changes updates the rendered graphic immediately without saving.
   - Opening any other `.xml` (e.g., `AndroidManifest.xml`, `strings.xml`, `logo.xml`) does NOT auto-split; right-clicking any `.xml` shows **`Open With → Android VectorDrawable Preview`**; non-`<vector>` XMLs display a clean non-error notice.
2. **Accurate Rendering & Inspector**:
   - Complex `<vector>` samples with `#AARRGGBB` colors, nested `<group>` transforms (`rotation`/`pivot`/`scale`/`translate`), `evenOdd` fillType, `<clip-path>`, `trimPath*`, and `<aapt:attr>` `<gradient>` render accurately under Checkerboard / Light / Dark / Theme backgrounds with working zoom and tint override.
   - Unresolved `@color/...` / `?attr/...` references show a visible placeholder + warning badge and respond to the live override color picker.
3. **Bidirectional Conversion & Native Undo**:
   - Converting a `<vector>` to `.svg` produces valid standalone SVG that renders identically in browsers/OpenIDEA.
   - Importing an `.svg` with `<path>`, `<rect>`, `<circle>`, `<ellipse>`, `<line>`, `<polygon>`, `<polyline>`, `<g transform>` converts cleanly to valid Android `<vector>` XML; clicking **Apply to Editor** updates the XML editor buffer and `Cmd/Ctrl+Z` cleanly undoes it.
   - Right-clicking an `.svg` in Project View → `Android: Convert SVG to VectorDrawable XML` generates a valid `<vector>` XML file (and gracefully falls back to a content tab if `project.write` is denied).
4. **Engineering & Quality Gates**:
   - Pure-Rust unit tests (`cargo test`) cover VectorDrawable ↔ SVG parsing, shape-to-path conversion, `#AARRGGBB` color conversion, transforms, gradients, error/malformed XML handling, and `MockHost` command flows (`vector.svg-to-xml`, `vector.xml-to-svg`).
   - Node.js unit test suite verifies the `web/vector/` JS parser/converter against shared fixtures with 100% pass rate.
   - `cargo clippy --all-targets -- -D warnings`, static audit (0 prod `unwrap`/`expect`, 0 `innerHTML`, 0 `regex`), `openidea-plugin build`, and `openidea-plugin check` all pass with zero warnings.
