# Step 5.1: VectorDrawable XML Live Preview & SVG Converter — Technical Design

## 1. Architecture Overview

Step 5.1 splits cleanly into two complementary layers sharing the exact same conversion specification and fixture suite:

```mermaid
flowchart LR
    subgraph OpenIDEA["OpenIDEA v0.1.55 Host"]
        CE1["customEditor: android.vector-split\n(default, split, ic_*/vd_*/vec_*.xml)"]
        CE2["customEditor: android.vector-preview\n(option, tab, *.xml)"]
        PV["projectView.context / Commands\n(vector.svg-to-xml, vector.xml-to-svg)"]
    end

    subgraph Web["web/vector/ (Zero-Bundler Vanilla)"]
        HTML["index.html + style.css"]
        CONV["converter.js\n(Pure VD <-> SVG parser/serializer)"]
        APP["app.js\n(window.openidea.document bridge +\nsafe createElementNS renderer)"]
    end

    subgraph Rust["src/ (wasm32-wasip2)"]
        VMOD["src/tools/vector.rs\n(quick-xml VD <-> SVG core)"]
        LIB["src/lib.rs\n(command handlers + project.write fallback)"]
    end

    CE1 --> HTML
    CE2 --> HTML
    HTML --> CONV
    HTML --> APP
    PV --> LIB --> VMOD
```

### Why Both JS (`web/vector/converter.js`) and Rust (`src/tools/vector.rs`)?
- **WebView live preview (`web/vector/converter.js`)** runs directly inside the sandboxed frame fed by `window.openidea.document.onChange`, delivering `< 2ms` keystroke-to-pixel updates with zero WASM IPC round-trips and works even when the WASM actor is idle/reclaimed.
- **Rust core (`src/tools/vector.rs`)** powers Project View right-click & Command Palette batch/file conversions (`vector.svg-to-xml`, `vector.xml-to-svg`) without opening a WebView, using `quick-xml` (already in `Cargo.toml`) and zero new crates.
- Separating pure conversion logic into `web/vector/converter.js` (UMD-free ESM/global pattern compatible with both `<script src="converter.js">` in WebView and `node` test runner) allows deterministic cross-language fixture verification.

---

## 2. Manifest Declarations (`plugin.toml`)

```toml
# ---------- Custom Editors (M4 Step 5.1) ----------
[[contributes.customEditors]]
id = "android.vector-split"
title = "VectorDrawable Preview"
patterns = ["ic_*.xml", "vd_*.xml", "vec_*.xml"]
priority = "default"
layout = "split"
web = "web/vector/index.html"

[[contributes.customEditors]]
id = "android.vector-preview"
title = "Android VectorDrawable Preview"
patterns = ["*.xml"]
priority = "option"
layout = "tab"
web = "web/vector/index.html"
```

Commands & Menus:
- `vector.svg-to-xml` (`Android: Convert SVG to VectorDrawable XML`, `category = "Android"`) + `projectView.context` menu entry.
- `vector.xml-to-svg` (`Android: Convert VectorDrawable XML to SVG`, `category = "Android"`) + `projectView.context` menu entry.
- Activation: existing `"on-command:*"` already activates the plugin for commands; `web`-backed custom editors run directly in OpenIDEA's WebView without needing WASM activation unless commands are invoked.
- Capabilities: **zero changes** (`project.read`, `storage`, `process:adb` required; `project.write` already optional).

---

## 3. VectorDrawable ↔ SVG Conversion Specification

### 3.1 Android Color Normalization
| Android Format | Parsed SVG Color | Extracted Alpha |
| :--- | :--- | :---: |
| `#RGB` | `#RRGGBB` | `1.0` |
| `#ARGB` | `#RRGGBB` | `AA / 255` |
| `#RRGGBB` | `#RRGGBB` | `1.0` |
| `#AARRGGBB` | `#RRGGBB` | `AA / 255` |
| `@android:color/white` / `black` / `transparent` | `#FFFFFF` / `#000000` / `none` | `1.0` / `1.0` / `0.0` |
| `@color/...` / `?attr/...` / `?android:attr/...` | Preview fallback (`tintOverride` or `#8899AA`) + warning entry | `1.0` |

When converting SVG → VectorDrawable:
- Accepts `#RGB`, `#RRGGBB`, `#RRGGBBAA` (CSS4), `rgb(r,g,b)`, `rgba(r,g,b,a)`, `none`/`transparent`, and common CSS named colors (`black`, `white`, `red`, `green`, `blue`, `gray`/`grey`, `yellow`, `orange`, `purple`, `cyan`, `magenta`, `silver`, `navy`, `teal`, etc.).
- Combined alpha (`colorAlpha * fillOpacity * elementOpacity`) folds into `android:fillAlpha` / `android:strokeAlpha` or `#AARRGGBB` cleanly (prefer `#RRGGBB` + `android:fillAlpha` when `< 1` for readability, or `#AARRGGBB` when standard).

### 3.2 Dimension Parsing
- Android dp/px/dip/sp values (e.g. `24dp`, `24.0dip`, `48px`, `24`) strip unit suffix for numeric width/height; missing `width`/`height` falls back to `viewportWidth`/`viewportHeight`.
- SVG `viewBox="minX minY w h"`: if `minX != 0 || minY != 0`, wraps root content in `<group android:translateX="-minX" android:translateY="-minY">` so coordinate systems match accurately!

### 3.3 `<group>` Transform Order
Android VectorDrawable applies group transforms in the exact order:
1. `translate(translateX, translateY)`
2. `translate(pivotX, pivotY)`
3. `rotate(rotation)`
4. `scale(scaleX, scaleY)`
5. `translate(-pivotX, -pivotY)`

So in SVG:
```text
transform="translate(tx ty) translate(px py) rotate(rot) scale(sx sy) translate(-px -py)"
```
(omitting identity terms for clean output).

In reverse (SVG `<g transform="...">` → Android `<group>`):
- Parse transform function list (`translate`, `scale`, `rotate(angle [cx cy])`, `matrix(a b c d e f)`).
- Simple single/compatible `translate`/`rotate`/`scale` maps directly to a `<group>`; chained or non-trivial transforms emit nested `<group>` elements (preserving exact visual order); `matrix(a,b,c,d,e,f)` decomposes into `translate` + `rotate` + `scale` (with a warning if skew is present).

### 3.4 SVG Basic Shapes → Android `pathData`
All SVG primitive shapes convert deterministically into standard `M/L/H/V/A/C/Z` path commands:
- `<rect x y width height rx ry>`: sharp rectangle (`M x,y h w v h h -w Z`) or rounded rectangle with elliptic arcs (`A rx,ry 0 0 1 ...`).
- `<circle cx cy r>`: two semicircular arcs (`M cx-r,cy a r,r 0 1,0 2r,0 a r,r 0 1,0 -2r,0 Z`).
- `<ellipse cx cy rx ry>`: two elliptical arcs.
- `<line x1 y1 x2 y2>`: `M x1,y1 L x2,y2` (default `fillColor` omitted if unspecified).
- `<polyline points>`: `M x0,y0 L x1,y1 ...`.
- `<polygon points>`: `M x0,y0 L x1,y1 ... Z`.

### 3.5 Gradients & Clip Paths & Trim Path
- **VectorDrawable → SVG**:
  - `<clip-path android:pathData="..."/>` inside `<group>` generates `<defs><clipPath id="clip_N"><path d="..."/></clipPath></defs>` and attaches `clip-path="url(#clip_N)"` to subsequent siblings in that group.
  - `<aapt:attr name="android:fillColor|strokeColor"><gradient android:type="linear|radial" ...>` generates `<defs><linearGradient|radialGradient id="grad_N" gradientUnits="userSpaceOnUse" ...>` with stops from either `<item android:offset android:color>` or `startColor` / `centerColor` / `endColor`.
  - `trimPathStart` / `trimPathEnd` / `trimPathOffset` on stroked paths renders via `pathLength="1"`, `stroke-dasharray`, and `stroke-dashoffset`.
- **SVG → VectorDrawable**:
  - `<defs><linearGradient>` / `<radialGradient>` referenced by `url(#id)`: emits `<aapt:attr name="android:fillColor"><gradient ...>` when coordinates are numeric (otherwise falls back to first stop color with a warning).
  - `<clipPath>` referenced by `clip-path="url(#id)"`: emits `<clip-path android:pathData="..."/>` inside enclosing `<group>`.

---

## 4. Security & Sandboxed WebView Rendering

- **Zero `innerHTML`**:
  - `web/vector/converter.js` parses XML using the browser's `DOMParser().parseFromString(text, "application/xml")` (which does NOT execute scripts) and builds a structured pure-JS IR (`VectorDoc`: `{ width, height, viewportWidth, viewportHeight, alpha, tint, autoMirrored, warnings, nodes }`).
  - `web/vector/app.js` renders the preview canvas strictly via `document.createElementNS("http://www.w3.org/2000/svg", ...)` using only whitelisted SVG elements (`svg`, `defs`, `g`, `path`, `clipPath`, `linearGradient`, `radialGradient`, `stop`) and validated attributes (never `script`, `foreignObject`, `image`, `on*`, or `href="javascript:..."`).
  - Exported SVG text is serialized from the sanitized IR with XML attribute escaping (`&`, `<`, `>`, `"`, `'`).
- **Rust file naming & path safety**:
  - Output filename for `svg` → Android drawable XML is sanitized to Android resource naming (`[a-z0-9_]`, lowercase, hyphens/spaces → `_`, prefix `ic_` if starting with a digit) and validated through `src/validation.rs` (no `..`, no path traversal).
  - When writing via `project.write`, check if target file already exists and ask `host::confirm` before overwriting; if `project.write` is unavailable/denied or file is outside project root, gracefully open the converted text in `host::open_content_tab` so the user never hits a dead end.

---

## 5. UI Layout & Theme Tokens (`web/vector/`)

Following `.trellis/spec/webview/vanilla-ui-and-tokens.md`:
- Uses OpenIDEA CSS Design Tokens (`--openidea-bg`, `--openidea-surface`, `--openidea-surface-alt`, `--openidea-border`, `--openidea-fg`, `--openidea-fg-muted`, `--openidea-accent`, `--openidea-warning`, `--openidea-error`).
- **Top Toolbar** (compact `32px`, monochrome inline SVG icons):
  - Left: Background switcher (`Checker` / `Light` / `Dark` / `Theme`), Zoom (`-`, percentage pill, `+`, `Fit`, `1:1`), Grid/Bounds toggle, Tint override swatch + toggle.
  - Right: `Import SVG`, `Copy SVG`, `Export SVG`.
- **Main Stage**:
  - Centered responsive SVG preview frame with crisp pixel-art/checkerboard backdrop, optional viewport bounding box + grid lines, wheel-to-zoom & drag-to-pan, and live tint filter.
  - Clean empty/non-`<vector>` state card (e.g., detected `<shape>` or XML syntax error details with line info) + `Import SVG & Replace` button.
- **Import Preview Drawer / Banner** (when importing an SVG inside the WebView):
  - Shows conversion summary + warnings + **`Apply to Editor`** (`document.replace(version, xml)`), **`Copy XML`**, **`Save .xml`**, **`Cancel`**.
- **Bottom Status Bar** (`24px`):
  - File name, `24×24dp`, `viewport 24×24`, path/group count, clickable warnings pill (expands warning details popover).

---

## 6. Compatibility, Risks & Rollback

- **WebKit Cache on WebView Assets**: Per `.trellis/spec/webview/vanilla-ui-and-tokens.md`, after modifying `web/vector/*` during live testing, remind user to Disable → Enable plugin if WebKit serves cached HTML/JS.
- **No Breaking Changes**: Existing views (`android.devices`, `android.logcat`), commands, settings, and capabilities remain 100% unchanged.
- **Rollback**: Isolated to `web/vector/`, `src/tools/vector.rs`, 2 command handlers in `src/lib.rs`, and manifest declarations in `plugin.toml`.
