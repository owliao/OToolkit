# Step 6.1 Technical Design — Android Resource Navigation & Inline Color Preview

## 1. Architecture Overview

```text
plugin.toml
  activation += ["on-language:java", "on-language:xml"]
  [[contributes.providers]]
    kinds = ["definition", "hover", "inlay-hints", "completion", "code-actions", "code-lenses", "colors"]
    languages = ["kotlin", "java", "xml", "groovy", "toml"]

src/project/android_resources.rs   (pure parser + workspace indexer + reference scanner)
  ├── ResourceType (String, Color, Dimen, Bool, Integer, Style, Array, Plurals, Id, Drawable, Mipmap, Layout, Menu, Xml, Raw, Anim, Animator, Font, Navigation)
  ├── ResourceEntry { res_type, name, qualifier, rel_path, abs_path, span, value, raw_value }
  ├── ResourceWorkspaceIndex { project_root, generation, entries: HashMap<(ResourceType, String), Vec<ResourceEntry>> }
  ├── discover_resources(project, cached_project) -> ResourceWorkspaceIndex
  ├── parse_values_xml(rel_path, abs_path, qualifier, text) -> Vec<ResourceEntry>
  ├── parse_layout_ids(rel_path, abs_path, qualifier, text) -> Vec<ResourceEntry>
  ├── extract_code_resource_refs(text, start_line, end_line) -> Vec<ResourceRef>   // R.<type>.<name>
  ├── extract_xml_resource_refs(text, start_line, end_line) -> Vec<ResourceRef>    // @<type>/<name>
  ├── extract_color_occurrences(doc, index) -> Vec<ColorOccurrence>                // hex + Color(0x...) + @color/ + R.color.
  ├── find_code_resource_completion(text, at) / find_xml_resource_completion(text, at)
  └── parse_android_hex_color(raw) -> Option<RgbaColor> + format_color_presentations(original_slice, color)

src/lib.rs
  ├── AndroidOToolkit.resource_cache: Option<ResourceWorkspaceIndex>
  ├── resources_for_document(&mut self, doc: &Document) -> &ResourceWorkspaceIndex (generation-cached + live XML overlay)
  ├── Providers::{definition, completion}  -> routes Gradle/TOML to version_catalog, Kotlin/Java/XML to android_resources
  ├── HoverProvider::hover                 -> routes Gradle/TOML to version_catalog, Kotlin/Java/XML to android_resources
  ├── InlayHints::inlay_hints              -> routes Gradle/TOML to version_catalog, Kotlin/Java/XML to android_resources
  └── LanguageFeatures::{colors, color_presentations} -> android_resources color swatches & picker formatters
```

## 2. Key Design Decisions & Edge Cases

### 2.1 Fast Short-Circuit & Cache Invalidation (50ms Budget)
- `is_android_code_file(path)`: `.kt` or `.java`, excluding `*.gradle.kts` (so Gradle build scripts stay exclusively on the Version Catalog path with zero overlap).
- `is_android_xml_file(path)`: `.xml` inside a path containing `/res/` or ending with `AndroidManifest.xml`.
- Workspace index is cached in `AndroidOToolkit.resource_cache` keyed by `(normalized_project_root, project.generation())` (OpenIDEA API 1.18).
- Scanning bounds: iterate discovered Android modules (from `self.cached_project` or fallback `app/src/main/res` + top-level `*/src/*/res`), list immediate subdirectories of `res/` matching known resource dir prefixes (`values`, `drawable`, `layout`, `mipmap`, `menu`, `xml`, `raw`, `anim`, `animator`, `font`, `navigation`), skipping `build/` / `.gradle/`.

### 2.2 Exact Line & UTF-16 Column Tracking Without `regex`
- For `values*/*.xml`: scan lines + byte offsets using `quick-xml` (`reader.buffer_position()`) mapped through a precomputed line-start byte offset table (`LineIndex`) to compute exact `(line, utf16_start_col, utf16_end_col)` spans for every `<string>`, `<color>`, `<dimen>`, etc. tag and its `name="..."` attribute.
- For `layout*/*.xml`: scan for `@+id/` tokens using byte scanning (skipping XML comments `<!-- ... -->`) and compute exact `TextSpan` via `LineIndex`.
- For Kotlin/Java `R.<type>.<name>`: single-pass line lexer skipping `//` line comments, `/* ... */` block comments, and string literals `"..."`; validates identifier boundary before `R.` (so `fooR.string.a` is ignored, while `R.string.a` and `com.pkg.R.string.a` are matched).
- For XML `@<type>/<name>`: single-pass line lexer inside attribute quotes (`"..."` / `'...'`) or element text (e.g., `<color name="primary">@color/purple_500</color>`), skipping `<!-- ... -->` comments and ignoring `@android:*` / `?attr/*`.

### 2.3 Color Parsing, Alias Resolution & Safe Color Picker Presentations
- Supports Android hex formats:
  - `#RGB` → `(RR, GG, BB, FF)`
  - `#ARGB` → `(RR, GG, BB, AA)`
  - `#RRGGBB` → `(RR, GG, BB, FF)`
  - `#AARRGGBB` → `(RR, GG, BB, AA)`
  - Kotlin Compose `Color(0xAARRGGBB)` (8 hex digits after `0x` inside `Color(`)
- Recursive `@color/<name>` alias resolution walks up to depth 8 with a visited set to prevent infinite loops on circular definitions.
- `LanguageFeatures::color_presentations(doc, color)`:
  - Reads the exact text slice at `color.range` in `doc.text`.
  - If the slice starts with `#`:
    - When `alpha < 0.999` or original slice had 8/4 hex digits (`#AARRGGBB` / `#ARGB`), returns `[format!("#{a:02X}{r:02X}{g:02X}{b:02X}")]`.
    - Otherwise returns `[format!("#{r:02X}{g:02X}{b:02X}"), format!("#FF{r:02X}{g:02X}{b:02X}")]`.
  - If the slice starts with `0x` or `0X`:
    - Returns `[format!("0x{a:02X}{r:02X}{g:02X}{b:02X}")]`.
  - Otherwise (symbolic `@color/...` or `R.color....`):
    - Returns `Vec::new()` so OpenIDEA renders the gutter preview swatch cleanly without replacing the resource symbol name!

### 2.4 CodeMirror Multi-Segment Completion Alignment
- Consistent with Step 5.2 verified behavior (`src/editor/lsp/completion.ts`):
  - For `R.str`: `replace_range` starts right after `R.`, inserting `string.` (or `string`).
  - For `R.string.app_`: `replace_range` starts right after `R.string.`, inserting `app_name`.
  - For XML `@color/pur`: `replace_range` starts right after `@color/`, inserting `purple_500`.
  - For XML `@co`: `replace_range` starts right after `@`, inserting `color/`.
