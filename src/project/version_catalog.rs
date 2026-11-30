//! Pure-Rust static parser and accessor resolver for Gradle Version Catalogs (`*.versions.toml`).
//!
//! Zero external TOML/regex crates; tracks exact 0-based lines and UTF-16 columns so OpenIDEA
//! `Definition`, `Hover`, `InlayHints`, and `Completion` run well within the 50 ms edit-path budget.

use std::collections::{HashMap, HashSet};

use openidea_plugin::{Position, Project, Range};

/// Single-line half-open span in 0-based line and UTF-16 code-unit columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextSpan {
    pub line: u32,
    pub start_col: u32,
    pub end_col: u32,
}

impl TextSpan {
    pub fn to_range(self) -> Range {
        Range::new(
            Position::new(self.line, self.start_col),
            Position::new(self.line, self.end_col),
        )
    }

    pub fn contains(&self, pos: Position) -> bool {
        pos.line == self.line && pos.character >= self.start_col && pos.character <= self.end_col
    }
}

/// How a library or plugin entry declares its version in `*.versions.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersionSpec {
    Literal(String),
    Ref(String),
    Rich(String),
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionEntry {
    pub key: String,
    pub accessor: String,
    pub value: String,
    pub key_span: TextSpan,
    pub value_span: TextSpan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryEntry {
    pub key: String,
    pub accessor: String,
    pub group: String,
    pub artifact: String,
    pub version: VersionSpec,
    pub key_span: TextSpan,
    pub value_span: TextSpan,
    pub version_ref_span: Option<TextSpan>,
    /// Exact span of the inline version string (when not using `version.ref`), for 1-click edits.
    pub inline_version_span: Option<TextSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginEntry {
    pub key: String,
    pub accessor: String,
    pub id: String,
    pub version: VersionSpec,
    pub key_span: TextSpan,
    pub value_span: TextSpan,
    pub version_ref_span: Option<TextSpan>,
    /// Exact span of the inline version string (when not using `version.ref`), for 1-click edits.
    pub inline_version_span: Option<TextSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleEntry {
    pub key: String,
    pub accessor: String,
    pub members: Vec<(String, TextSpan)>,
    pub key_span: TextSpan,
}

/// Parsed representation of one Gradle Version Catalog file (e.g., `gradle/libs.versions.toml`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionCatalog {
    pub alias: String,
    pub abs_path: String,
    pub rel_path: String,
    pub versions: Vec<VersionEntry>,
    pub libraries: Vec<LibraryEntry>,
    pub plugins: Vec<PluginEntry>,
    pub bundles: Vec<BundleEntry>,
}

impl VersionCatalog {
    pub fn resolve_version<'a>(&'a self, spec: &'a VersionSpec) -> Option<&'a str> {
        match spec {
            VersionSpec::Literal(v) | VersionSpec::Rich(v) => Some(v.as_str()),
            VersionSpec::Ref(key) => self.find_version_by_key(key).map(|e| e.value.as_str()),
            VersionSpec::None => None,
        }
    }

    pub fn find_version_by_key(&self, key: &str) -> Option<&VersionEntry> {
        self.versions.iter().find(|v| v.key == key)
    }

    pub fn find_library_by_key(&self, key: &str) -> Option<&LibraryEntry> {
        self.libraries.iter().find(|l| l.key == key)
    }

    pub fn find_plugin_by_key(&self, key: &str) -> Option<&PluginEntry> {
        self.plugins.iter().find(|p| p.key == key)
    }

    pub fn find_version_by_accessor(&self, accessor: &str) -> Option<&VersionEntry> {
        let needle = normalize_accessor_match_key(accessor);
        self.versions
            .iter()
            .find(|v| normalize_accessor_match_key(&v.key) == needle)
    }

    pub fn find_library_by_accessor(&self, accessor: &str) -> Option<&LibraryEntry> {
        let needle = normalize_accessor_match_key(accessor);
        self.libraries
            .iter()
            .find(|l| normalize_accessor_match_key(&l.key) == needle)
    }

    pub fn find_plugin_by_accessor(&self, accessor: &str) -> Option<&PluginEntry> {
        let needle = normalize_accessor_match_key(accessor);
        self.plugins
            .iter()
            .find(|p| normalize_accessor_match_key(&p.key) == needle)
    }

    pub fn find_bundle_by_accessor(&self, accessor: &str) -> Option<&BundleEntry> {
        let needle = normalize_accessor_match_key(accessor);
        self.bundles
            .iter()
            .find(|b| normalize_accessor_match_key(&b.key) == needle)
    }
}

/// Returns `true` if `path` names a Gradle build or settings script (`*.gradle` / `*.gradle.kts`).
pub fn is_gradle_build_file(path: &str) -> bool {
    let name = basename(path).to_ascii_lowercase();
    name.ends_with(".gradle") || name.ends_with(".gradle.kts")
}

/// Returns `true` if `path` names a Gradle Version Catalog file (`*.versions.toml`).
pub fn is_version_catalog_file(path: &str) -> bool {
    basename(path).to_ascii_lowercase().ends_with(".versions.toml")
}

fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Formats a TOML catalog key (e.g. `androidx-core-ktx`) into its canonical Gradle dot-separated
/// accessor (e.g. `androidx.core.ktx`).
pub fn to_gradle_accessor(key: &str) -> String {
    key.split(['-', '_', '.'])
        .filter(|seg| !seg.is_empty())
        .collect::<Vec<_>>()
        .join(".")
}

/// Normalizes a TOML key or Gradle accessor into a canonical lowercase match key so
/// `androidx-core-ktx`, `androidx_core_ktx`, `androidx.core.ktx`, and `androidx.coreKtx` match.
pub fn normalize_accessor_match_key(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        }
    }
    out
}

fn utf16_len(s: &str) -> u32 {
    s.encode_utf16().count() as u32
}

fn strip_toml_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (i, &b) in bytes.iter().enumerate() {
        if in_double {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_double = false;
            }
        } else if in_single {
            if b == b'\'' {
                in_single = false;
            }
        } else {
            match b {
                b'"' => in_double = true,
                b'\'' => in_single = true,
                b'#' => return &line[..i],
                _ => {}
            }
        }
    }
    line
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CatalogSection {
    None,
    Versions,
    Libraries,
    Plugins,
    Bundles,
    Other,
}

/// Parses a `*.versions.toml` file into a [`VersionCatalog`] with exact 0-based line/UTF-16 spans.
pub fn parse_version_catalog(
    alias: &str,
    abs_path: &str,
    rel_path: &str,
    text: &str,
) -> VersionCatalog {
    let mut catalog = VersionCatalog {
        alias: alias.to_owned(),
        abs_path: abs_path.to_owned(),
        rel_path: rel_path.to_owned(),
        versions: Vec::new(),
        libraries: Vec::new(),
        plugins: Vec::new(),
        bundles: Vec::new(),
    };

    let mut section = CatalogSection::None;
    let mut pending_bundle: Option<BundleEntry> = None;

    for (line_idx, raw_line) in text.lines().enumerate() {
        let line_no = line_idx as u32;
        let code = strip_toml_comment(raw_line);
        let trimmed = code.trim();
        if trimmed.is_empty() {
            continue;
        }

        // Continue multi-line [bundles] array if open.
        if let Some(mut bundle) = pending_bundle.take() {
            collect_quoted_strings_on_line(code, line_no, &mut bundle.members);
            if code.contains(']') {
                catalog.bundles.push(bundle);
            } else {
                pending_bundle = Some(bundle);
            }
            continue;
        }

        // Section header `[versions]`, `[libraries]`, `[plugins]`, `[bundles]`.
        if trimmed.starts_with('[') && trimmed.ends_with(']') && !trimmed.starts_with("[[") {
            let name = trimmed[1..trimmed.len() - 1].trim();
            section = match name {
                "versions" => CatalogSection::Versions,
                "libraries" => CatalogSection::Libraries,
                "plugins" => CatalogSection::Plugins,
                "bundles" => CatalogSection::Bundles,
                _ => CatalogSection::Other,
            };
            continue;
        }

        let Some((key, key_span, rhs_start_byte, rhs)) = split_key_value_line(code, line_no) else {
            continue;
        };
        let rhs_trim = rhs.trim();
        let rhs_lead = rhs.len() - rhs.trim_start().len();
        let val_start_col = utf16_len(&code[..rhs_start_byte + rhs_lead]);
        let val_end_col = val_start_col + utf16_len(rhs_trim);
        let value_span = TextSpan {
            line: line_no,
            start_col: val_start_col,
            end_col: val_end_col,
        };

        match section {
            CatalogSection::Versions => {
                if let Some((val, span)) = extract_version_value(code, rhs_start_byte, line_no) {
                    catalog.versions.push(VersionEntry {
                        accessor: to_gradle_accessor(&key),
                        key,
                        value: val,
                        key_span,
                        value_span: span,
                    });
                }
            }
            CatalogSection::Libraries => {
                if let Some(lib) =
                    parse_library_entry(&key, key_span, value_span, code, rhs_start_byte, line_no)
                {
                    catalog.libraries.push(lib);
                }
            }
            CatalogSection::Plugins => {
                if let Some(plugin) =
                    parse_plugin_entry(&key, key_span, value_span, code, rhs_start_byte, line_no)
                {
                    catalog.plugins.push(plugin);
                }
            }
            CatalogSection::Bundles => {
                if let Some(open_idx) = rhs.find('[') {
                    let array_slice_start = rhs_start_byte + open_idx;
                    let mut bundle = BundleEntry {
                        accessor: to_gradle_accessor(&key),
                        key,
                        members: Vec::new(),
                        key_span,
                    };
                    collect_quoted_strings_in_slice(
                        code,
                        array_slice_start,
                        line_no,
                        &mut bundle.members,
                    );
                    if rhs[open_idx..].contains(']') {
                        catalog.bundles.push(bundle);
                    } else {
                        pending_bundle = Some(bundle);
                    }
                }
            }
            CatalogSection::None | CatalogSection::Other => {}
        }
    }

    if let Some(bundle) = pending_bundle {
        catalog.bundles.push(bundle);
    }
    catalog
}

fn split_key_value_line(code: &str, line_no: u32) -> Option<(String, TextSpan, usize, &str)> {
    let bytes = code.as_bytes();
    let mut in_double = false;
    let mut in_single = false;
    let mut eq_idx = None;
    for (i, &b) in bytes.iter().enumerate() {
        if in_double {
            if b == b'"' {
                in_double = false;
            }
        } else if in_single {
            if b == b'\'' {
                in_single = false;
            }
        } else {
            match b {
                b'"' => in_double = true,
                b'\'' => in_single = true,
                b'=' => {
                    eq_idx = Some(i);
                    break;
                }
                _ => {}
            }
        }
    }
    let eq = eq_idx?;
    let lhs = &code[..eq];
    let lhs_trimmed = lhs.trim();
    if lhs_trimmed.is_empty() {
        return None;
    }
    let lead = lhs.len() - lhs.trim_start().len();
    let key = unquote_toml_str(lhs_trimmed);
    let key_span = TextSpan {
        line: line_no,
        start_col: utf16_len(&code[..lead]),
        end_col: utf16_len(&code[..lead + lhs_trimmed.len()]),
    };
    Some((key, key_span, eq + 1, &code[eq + 1..]))
}

fn unquote_toml_str(s: &str) -> String {
    let t = s.trim();
    if (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
        || (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
    {
        t[1..t.len() - 1].to_owned()
    } else {
        t.to_owned()
    }
}

fn extract_version_value(code: &str, rhs_start: usize, line_no: u32) -> Option<(String, TextSpan)> {
    let rhs = &code[rhs_start..];
    let trimmed = rhs.trim();
    if trimmed.starts_with('{') {
        let fields = parse_inline_table(code, rhs_start, line_no);
        for key in ["strictly", "require", "prefer", "version"] {
            if let Some((val, span)) = fields.get(key) {
                return Some((val.clone(), *span));
            }
        }
        return None;
    }
    let (val, span) = first_quoted_string(code, rhs_start, line_no)?;
    Some((val, span))
}

fn parse_library_entry(
    key: &str,
    key_span: TextSpan,
    value_span: TextSpan,
    code: &str,
    rhs_start: usize,
    line_no: u32,
) -> Option<LibraryEntry> {
    let rhs_trim = code[rhs_start..].trim();
    if rhs_trim.starts_with('"') || rhs_trim.starts_with('\'') {
        let (shorthand, str_span) = first_quoted_string(code, rhs_start, line_no)?;
        let parts: Vec<&str> = shorthand.split(':').collect();
        if parts.len() < 2 {
            return None;
        }
        let (version, inline_version_span) = match parts.get(2).map(|v| v.trim()).filter(|v| !v.is_empty()) {
            Some(v) => {
                let prefix_len = utf16_len(parts[0]) + 1 + utf16_len(parts[1]) + 1;
                let span = TextSpan {
                    line: str_span.line,
                    start_col: str_span.start_col + prefix_len,
                    end_col: str_span.start_col + prefix_len + utf16_len(v),
                };
                (VersionSpec::Literal(v.to_owned()), Some(span))
            }
            None => (VersionSpec::None, None),
        };
        return Some(LibraryEntry {
            accessor: to_gradle_accessor(key),
            key: key.to_owned(),
            group: parts[0].trim().to_owned(),
            artifact: parts[1].trim().to_owned(),
            version,
            key_span,
            value_span,
            version_ref_span: None,
            inline_version_span,
        });
    }

    if rhs_trim.starts_with('{') {
        let fields = parse_inline_table(code, rhs_start, line_no);
        let (group, artifact) = if let Some((module, _)) = fields.get("module") {
            let (g, a) = module.split_once(':')?;
            (g.trim().to_owned(), a.trim().to_owned())
        } else {
            let g = fields.get("group")?.0.clone();
            let a = fields.get("name")?.0.clone();
            (g, a)
        };
        let (version, version_ref_span, inline_version_span) =
            extract_version_spec_from_fields(&fields);
        return Some(LibraryEntry {
            accessor: to_gradle_accessor(key),
            key: key.to_owned(),
            group,
            artifact,
            version,
            key_span,
            value_span,
            version_ref_span,
            inline_version_span,
        });
    }
    None
}

fn parse_plugin_entry(
    key: &str,
    key_span: TextSpan,
    value_span: TextSpan,
    code: &str,
    rhs_start: usize,
    line_no: u32,
) -> Option<PluginEntry> {
    let rhs_trim = code[rhs_start..].trim();
    if rhs_trim.starts_with('"') || rhs_trim.starts_with('\'') {
        let (shorthand, str_span) = first_quoted_string(code, rhs_start, line_no)?;
        let (id, ver, inline_version_span) = match shorthand.split_once(':') {
            Some((i, v)) if !v.trim().is_empty() => {
                let prefix_len = utf16_len(i) + 1;
                let vt = v.trim();
                let span = TextSpan {
                    line: str_span.line,
                    start_col: str_span.start_col + prefix_len,
                    end_col: str_span.start_col + prefix_len + utf16_len(vt),
                };
                (i.trim().to_owned(), VersionSpec::Literal(vt.to_owned()), Some(span))
            }
            Some((i, _)) => (i.trim().to_owned(), VersionSpec::None, None),
            None => (shorthand.trim().to_owned(), VersionSpec::None, None),
        };
        if id.is_empty() {
            return None;
        }
        return Some(PluginEntry {
            accessor: to_gradle_accessor(key),
            key: key.to_owned(),
            id,
            version: ver,
            key_span,
            value_span,
            version_ref_span: None,
            inline_version_span,
        });
    }

    if rhs_trim.starts_with('{') {
        let fields = parse_inline_table(code, rhs_start, line_no);
        let id = fields.get("id")?.0.clone();
        let (version, version_ref_span, inline_version_span) =
            extract_version_spec_from_fields(&fields);
        return Some(PluginEntry {
            accessor: to_gradle_accessor(key),
            key: key.to_owned(),
            id,
            version,
            key_span,
            value_span,
            version_ref_span,
            inline_version_span,
        });
    }
    None
}

fn extract_version_spec_from_fields(
    fields: &HashMap<String, (String, TextSpan)>,
) -> (VersionSpec, Option<TextSpan>, Option<TextSpan>) {
    if let Some((vref, span)) = fields.get("version.ref") {
        return (VersionSpec::Ref(vref.clone()), Some(*span), None);
    }
    if let Some((ver, span)) = fields.get("version") {
        return (VersionSpec::Literal(ver.clone()), None, Some(*span));
    }
    for rich_key in ["version.strictly", "version.require", "version.prefer"] {
        if let Some((ver, span)) = fields.get(rich_key) {
            return (VersionSpec::Rich(ver.clone()), None, Some(*span));
        }
    }
    (VersionSpec::None, None, None)
}

/// Parses TOML inline tables including nested `version = { ref = "..." }` / `{ require = "..." }`.
fn parse_inline_table(
    code: &str,
    rhs_start: usize,
    line_no: u32,
) -> HashMap<String, (String, TextSpan)> {
    let mut map = HashMap::new();
    let Some(open_rel) = code[rhs_start..].find('{') else {
        return map;
    };
    let start = rhs_start + open_rel + 1;
    let end = code[start..]
        .rfind('}')
        .map(|rel| start + rel)
        .unwrap_or(code.len());
    parse_inline_table_body(code, start, end, "", line_no, &mut map);
    map
}

fn parse_inline_table_body(
    code: &str,
    start: usize,
    end: usize,
    prefix: &str,
    line_no: u32,
    out: &mut HashMap<String, (String, TextSpan)>,
) {
    let bytes = code.as_bytes();
    let mut i = start;
    while i < end {
        while i < end && matches!(bytes[i], b' ' | b'\t' | b',') {
            i += 1;
        }
        if i >= end {
            break;
        }
        // Read key up to `=`
        let key_start = i;
        while i < end && bytes[i] != b'=' && bytes[i] != b',' && bytes[i] != b'}' {
            i += 1;
        }
        if i >= end || bytes[i] != b'=' {
            break;
        }
        let raw_key = code[key_start..i].trim();
        let full_key = if prefix.is_empty() {
            raw_key.to_owned()
        } else {
            format!("{prefix}.{raw_key}")
        };
        i += 1; // skip '='
        while i < end && matches!(bytes[i], b' ' | b'\t') {
            i += 1;
        }
        if i >= end {
            break;
        }
        if bytes[i] == b'{' {
            let nested_start = i + 1;
            let mut depth = 1usize;
            i += 1;
            let mut in_q: Option<u8> = None;
            while i < end && depth > 0 {
                let b = bytes[i];
                if let Some(q) = in_q {
                    if b == b'\\' && q == b'"' && i + 1 < end {
                        i += 2;
                        continue;
                    }
                    if b == q {
                        in_q = None;
                    }
                } else if b == b'"' || b == b'\'' {
                    in_q = Some(b);
                } else if b == b'{' {
                    depth += 1;
                } else if b == b'}' {
                    depth -= 1;
                    if depth == 0 {
                        parse_inline_table_body(code, nested_start, i, &full_key, line_no, out);
                    }
                }
                i += 1;
            }
        } else if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            let val_start = i + 1;
            i += 1;
            while i < end {
                if quote == b'"' && bytes[i] == b'\\' && i + 1 < end {
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    break;
                }
                i += 1;
            }
            let val_end = i.min(end);
            let val = code[val_start..val_end].to_owned();
            let span = TextSpan {
                line: line_no,
                start_col: utf16_len(&code[..val_start]),
                end_col: utf16_len(&code[..val_end]),
            };
            out.insert(full_key, (val, span));
            if i < end && bytes[i] == quote {
                i += 1;
            }
        } else {
            while i < end && bytes[i] != b',' && bytes[i] != b'}' {
                i += 1;
            }
        }
    }
}

fn first_quoted_string(code: &str, from: usize, line_no: u32) -> Option<(String, TextSpan)> {
    let bytes = code.as_bytes();
    let mut i = from;
    while i < bytes.len() && bytes[i] != b'"' && bytes[i] != b'\'' {
        i += 1;
    }
    if i >= bytes.len() {
        return None;
    }
    let quote = bytes[i];
    let val_start = i + 1;
    i += 1;
    while i < bytes.len() {
        if quote == b'"' && bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == quote {
            let val = code[val_start..i].to_owned();
            let span = TextSpan {
                line: line_no,
                start_col: utf16_len(&code[..val_start]),
                end_col: utf16_len(&code[..i]),
            };
            return Some((val, span));
        }
        i += 1;
    }
    None
}

fn collect_quoted_strings_on_line(code: &str, line_no: u32, out: &mut Vec<(String, TextSpan)>) {
    collect_quoted_strings_in_slice(code, 0, line_no, out);
}

fn collect_quoted_strings_in_slice(
    code: &str,
    from: usize,
    line_no: u32,
    out: &mut Vec<(String, TextSpan)>,
) {
    let bytes = code.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b']' {
            break;
        }
        if b == b'"' || b == b'\'' {
            let quote = b;
            let val_start = i + 1;
            i += 1;
            while i < bytes.len() {
                if quote == b'"' && bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    let val = code[val_start..i].to_owned();
                    let span = TextSpan {
                        line: line_no,
                        start_col: utf16_len(&code[..val_start]),
                        end_col: utf16_len(&code[..i]),
                    };
                    out.push((val, span));
                    i += 1;
                    break;
                }
                i += 1;
            }
        } else {
            i += 1;
        }
    }
}

// ---------------------------------------------------------------------------
// Workspace catalog discovery
// ---------------------------------------------------------------------------

/// Discovers and parses Gradle Version Catalogs in an open OpenIDEA [`Project`].
pub fn discover_catalogs(project: &Project) -> Vec<VersionCatalog> {
    let Ok(root) = project.root() else {
        return Vec::new();
    };
    let root_norm = root.replace('\\', "/");
    let root_trimmed = root_norm.trim_end_matches('/');

    let mut candidates: Vec<(String, String)> = Vec::new();
    let mut seen_rel: HashSet<String> = HashSet::new();

    // 1. Default gradle/libs.versions.toml
    if project
        .exists("gradle/libs.versions.toml")
        .unwrap_or(false)
    {
        seen_rel.insert("gradle/libs.versions.toml".to_owned());
        candidates.push(("libs".to_owned(), "gradle/libs.versions.toml".to_owned()));
    }

    // 2. Parse custom catalogs from settings.gradle(.kts)
    for settings_name in ["settings.gradle.kts", "settings.gradle"] {
        if let Ok(settings_text) = project.read_file(settings_name) {
            for (alias, rel_path) in parse_settings_version_catalogs(&settings_text) {
                if seen_rel.insert(rel_path.clone()) {
                    candidates.push((alias, rel_path));
                }
            }
        }
    }

    // 3. Any additional gradle/*.versions.toml files
    if let Ok(found) = project.find_files("gradle/*.versions.toml", 16) {
        for abs in found {
            let norm = abs.replace('\\', "/");
            let rel = norm
                .strip_prefix(root_trimmed)
                .map(|r| r.trim_start_matches('/').to_owned())
                .unwrap_or(norm);
            if seen_rel.insert(rel.clone()) {
                let alias = catalog_alias_from_path(&rel);
                candidates.push((alias, rel));
            }
        }
    }

    let mut catalogs = Vec::new();
    for (alias, rel_path) in candidates {
        if let Ok(text) = project.read_file(&rel_path) {
            let abs_path = format!("{root_trimmed}/{rel_path}");
            catalogs.push(parse_version_catalog(&alias, &abs_path, &rel_path, &text));
        }
    }
    catalogs
}

/// Derives a catalog alias from a file path like `gradle/testLibs.versions.toml` -> `"testLibs"`.
pub fn catalog_alias_from_path(path: &str) -> String {
    let base = basename(path);
    if let Some(stem) = base.strip_suffix(".versions.toml")
        && !stem.is_empty()
    {
        return stem.to_owned();
    }
    "libs".to_owned()
}

/// Extracts custom `versionCatalogs { create("<alias>") { from(files("<path>")) } }` mappings.
pub fn parse_settings_version_catalogs(settings_text: &str) -> Vec<(String, String)> {
    let stripped = crate::project::strip_gradle_comments(settings_text);
    let mut out = Vec::new();
    let mut rest = stripped.as_str();
    while let Some(create_idx) = rest.find("create(") {
        let after = &rest[create_idx + "create(".len()..];
        let Some((alias, after_alias)) = parse_first_quoted_substr(after) else {
            rest = after;
            continue;
        };
        let window = &after_alias[..after_alias.len().min(260)];
        if let Some(files_idx) = window.find("files(")
            && let Some((rel_path, _)) = parse_first_quoted_substr(&window[files_idx + "files(".len()..])
        {
            let norm = rel_path.replace('\\', "/").trim_start_matches("./").to_owned();
            if norm.ends_with(".toml") && !alias.is_empty() {
                out.push((alias, norm));
            }
        }
        rest = after_alias;
    }
    out
}

fn parse_first_quoted_substr(s: &str) -> Option<(String, &str)> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i] != b'"' && bytes[i] != b'\'' {
        i += 1;
    }
    if i >= bytes.len() {
        return None;
    }
    let quote = bytes[i];
    let start = i + 1;
    i += 1;
    while i < bytes.len() {
        if bytes[i] == quote {
            return Some((s[start..i].to_owned(), &s[i + 1..]));
        }
        i += 1;
    }
    None
}

// ---------------------------------------------------------------------------
// Reference extraction & resolution (Gradle scripts + TOML catalogs)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogRefSection {
    Library,
    Plugin,
    Bundle,
    Version,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GradleCatalogRef {
    pub catalog_alias: String,
    pub section: CatalogRefSection,
    pub accessor: String,
    pub span: TextSpan,
}

/// Scans lines `[line_start..=line_end]` of a Gradle build script for references like
/// `libs.androidx.core.ktx`, `libs.plugins.android.application`, `libs.bundles.compose`,
/// and `libs.versions.compileSdk`.
pub fn extract_gradle_catalog_refs(
    text: &str,
    aliases: &[&str],
    line_start: u32,
    line_end: u32,
) -> Vec<GradleCatalogRef> {
    if aliases.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = idx as u32;
        if line_no < line_start || line_no > line_end {
            continue;
        }
        let code = strip_gradle_line_comment(raw_line);
        let bytes = code.as_bytes();
        let mut i = 0;
        let mut in_double = false;
        let mut in_single = false;
        while i < bytes.len() {
            let b = bytes[i];
            if in_double {
                if b == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if b == b'"' {
                    in_double = false;
                }
                i += 1;
                continue;
            }
            if in_single {
                if b == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if b == b'\'' {
                    in_single = false;
                }
                i += 1;
                continue;
            }
            if b == b'"' {
                in_double = true;
                i += 1;
                continue;
            }
            if b == b'\'' {
                in_single = true;
                i += 1;
                continue;
            }
            if is_ident_start(b) {
                let start = i;
                while i < bytes.len() && is_ident_or_dot(bytes[i]) {
                    i += 1;
                }
                let raw_chain = &code[start..i];
                if let Some(parsed) = parse_gradle_chain(raw_chain, aliases, code, start, line_no) {
                    out.push(parsed);
                }
                continue;
            }
            i += 1;
        }
    }
    out
}

fn strip_gradle_line_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_double = false;
    let mut in_single = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_double {
            if b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_double = false;
            }
        } else if in_single {
            if b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == b'\'' {
                in_single = false;
            }
        } else if b == b'"' {
            in_double = true;
        } else if b == b'\'' {
            in_single = true;
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            return &line[..i];
        }
        i += 1;
    }
    line
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_or_dot(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'.'
}

fn parse_gradle_chain(
    raw_chain: &str,
    aliases: &[&str],
    full_line: &str,
    start_byte: usize,
    line_no: u32,
) -> Option<GradleCatalogRef> {
    let trimmed = raw_chain.trim_end_matches('.');
    let mut segments: Vec<&str> = trimmed.split('.').filter(|s| !s.is_empty()).collect();
    if segments.len() < 2 {
        return None;
    }
    let catalog_alias = segments[0];
    if !aliases.contains(&catalog_alias) {
        return None;
    }

    // Strip Gradle Provider helper suffixes such as `.get`, `.asProvider`, `.pluginId`, `.toInt`.
    let mut end_trim_bytes = 0usize;
    while segments.len() >= 3
        && matches!(
            segments.last().copied(),
            Some("get" | "asProvider" | "pluginId" | "toInt" | "version" | "module" | "group" | "name")
        )
    {
        if let Some(last) = segments.pop() {
            end_trim_bytes += 1 + last.len();
        }
    }

    let (section, rest_start) = match segments.get(1).copied() {
        Some("plugins") => (CatalogRefSection::Plugin, 2),
        Some("bundles") => (CatalogRefSection::Bundle, 2),
        Some("versions") => (CatalogRefSection::Version, 2),
        _ => (CatalogRefSection::Library, 1),
    };
    if segments.len() <= rest_start {
        return None;
    }
    let accessor = segments[rest_start..].join(".");
    let effective_len = trimmed.len().saturating_sub(end_trim_bytes);
    let start_col = utf16_len(&full_line[..start_byte]);
    let end_col = start_col + utf16_len(&trimmed[..effective_len]);
    Some(GradleCatalogRef {
        catalog_alias: catalog_alias.to_owned(),
        section,
        accessor,
        span: TextSpan {
            line: line_no,
            start_col,
            end_col,
        },
    })
}

/// Target inside a [`VersionCatalog`] resolved from a Gradle script reference.
#[derive(Debug, Clone)]
pub enum ResolvedCatalogEntry<'a> {
    Library(&'a VersionCatalog, &'a LibraryEntry),
    Plugin(&'a VersionCatalog, &'a PluginEntry),
    Bundle(&'a VersionCatalog, &'a BundleEntry),
    Version(&'a VersionCatalog, &'a VersionEntry),
}

pub fn resolve_gradle_ref<'a>(
    catalogs: &'a [VersionCatalog],
    r: &GradleCatalogRef,
) -> Option<ResolvedCatalogEntry<'a>> {
    let cat = catalogs.iter().find(|c| c.alias == r.catalog_alias)?;
    match r.section {
        CatalogRefSection::Library => cat
            .find_library_by_accessor(&r.accessor)
            .map(|e| ResolvedCatalogEntry::Library(cat, e)),
        CatalogRefSection::Plugin => cat
            .find_plugin_by_accessor(&r.accessor)
            .map(|e| ResolvedCatalogEntry::Plugin(cat, e)),
        CatalogRefSection::Bundle => cat
            .find_bundle_by_accessor(&r.accessor)
            .map(|e| ResolvedCatalogEntry::Bundle(cat, e)),
        CatalogRefSection::Version => cat
            .find_version_by_accessor(&r.accessor)
            .map(|e| ResolvedCatalogEntry::Version(cat, e)),
    }
}

/// Reference under cursor inside a `*.versions.toml` file itself.
#[derive(Debug, Clone)]
pub enum TomlCursorHit<'a> {
    VersionRef {
        key: &'a str,
        ref_span: TextSpan,
        target: Option<&'a VersionEntry>,
    },
    BundleMember {
        key: &'a str,
        member_span: TextSpan,
        target: Option<&'a LibraryEntry>,
    },
    VersionDecl(&'a VersionEntry),
    LibraryDecl(&'a LibraryEntry),
    PluginDecl(&'a PluginEntry),
}

/// Locates the catalog symbol or internal reference at `pos` inside a `*.versions.toml` file.
pub fn find_toml_cursor_hit<'a>(
    catalog: &'a VersionCatalog,
    pos: Position,
) -> Option<TomlCursorHit<'a>> {
    for lib in &catalog.libraries {
        if let (VersionSpec::Ref(vref), Some(span)) = (&lib.version, lib.version_ref_span)
            && span.contains(pos)
        {
            return Some(TomlCursorHit::VersionRef {
                key: vref.as_str(),
                ref_span: span,
                target: catalog.find_version_by_key(vref),
            });
        }
        if lib.key_span.contains(pos) || lib.value_span.contains(pos) {
            return Some(TomlCursorHit::LibraryDecl(lib));
        }
    }
    for plugin in &catalog.plugins {
        if let (VersionSpec::Ref(vref), Some(span)) = (&plugin.version, plugin.version_ref_span)
            && span.contains(pos)
        {
            return Some(TomlCursorHit::VersionRef {
                key: vref.as_str(),
                ref_span: span,
                target: catalog.find_version_by_key(vref),
            });
        }
        if plugin.key_span.contains(pos) || plugin.value_span.contains(pos) {
            return Some(TomlCursorHit::PluginDecl(plugin));
        }
    }
    for bundle in &catalog.bundles {
        for (member_key, span) in &bundle.members {
            if span.contains(pos) {
                return Some(TomlCursorHit::BundleMember {
                    key: member_key.as_str(),
                    member_span: *span,
                    target: catalog.find_library_by_key(member_key),
                });
            }
        }
    }
    for ver in &catalog.versions {
        if ver.key_span.contains(pos) || ver.value_span.contains(pos) {
            return Some(TomlCursorHit::VersionDecl(ver));
        }
    }
    None
}

/// Which Gradle DSL block encloses the cursor (used to rank & offer DSL completions).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GradleBlockKind {
    Dependencies,
    Plugins,
    Other,
}

/// Detected completion context in a Gradle script or TOML catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogCompletionContext {
    GradleDslKeyword {
        block: GradleBlockKind,
        typed_prefix: String,
        replace_range: Range,
    },
    GradleAlias {
        typed_prefix: String,
        replace_range: Range,
        inside_plugins_call: bool,
        needs_closing_paren: bool,
    },
    Gradle {
        catalog_alias: String,
        section: Option<CatalogRefSection>,
        /// Full typed accessor after `<alias>.` (or after `<alias>.<section>.`).
        typed_prefix: String,
        /// Portion of `typed_prefix` up to and including the last `.` (empty if no `.` yet).
        dotted_prefix: String,
        /// Portion of `typed_prefix` after the last `.` (matches CodeMirror's word token).
        segment_prefix: String,
        /// Half-open range covering only `segment_prefix` (aligns with CodeMirror `wordFrom`).
        replace_range: Range,
        block: GradleBlockKind,
        needs_closing_paren: bool,
    },
    TomlVersionRef {
        typed_prefix: String,
        replace_range: Range,
    },
    TomlBundleMember {
        typed_prefix: String,
        replace_range: Range,
    },
}

/// Detects whether line `target_line` sits inside a `dependencies { ... }` or `plugins { ... }` block.
pub fn detect_gradle_block_at(text: &str, target_line: u32) -> GradleBlockKind {
    let mut stack: Vec<GradleBlockKind> = Vec::new();
    let mut pending: Option<GradleBlockKind> = None;
    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = idx as u32;
        let code = strip_gradle_line_comment(raw_line);
        if line_no == target_line {
            return stack
                .iter()
                .rev()
                .copied()
                .find(|k| *k != GradleBlockKind::Other)
                .unwrap_or(GradleBlockKind::Other);
        }
        let bytes = code.as_bytes();
        let mut i = 0;
        let mut in_q: Option<u8> = None;
        while i < bytes.len() {
            let b = bytes[i];
            if let Some(q) = in_q {
                if b == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if b == q {
                    in_q = None;
                }
                i += 1;
                continue;
            }
            if b == b'"' || b == b'\'' {
                in_q = Some(b);
                i += 1;
                continue;
            }
            if is_ident_start(b) {
                let s = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &code[s..i];
                pending = match word {
                    "dependencies" => Some(GradleBlockKind::Dependencies),
                    "plugins" => Some(GradleBlockKind::Plugins),
                    _ => pending,
                };
                continue;
            }
            if b == b'{' {
                stack.push(pending.take().unwrap_or(GradleBlockKind::Other));
            } else if b == b'}' {
                stack.pop();
                pending = None;
            } else if !b.is_ascii_whitespace() {
                pending = None;
            }
            i += 1;
        }
    }
    GradleBlockKind::Other
}

fn line_needs_closing_paren(prefix_before_caret: &str, suffix_after_caret: &str) -> bool {
    let mut balance: i32 = 0;
    let mut in_q: Option<u8> = None;
    let bytes = prefix_before_caret.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_q {
            if b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                in_q = None;
            }
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            in_q = Some(b);
        } else if b == b'(' {
            balance += 1;
        } else if b == b')' {
            balance -= 1;
        }
        i += 1;
    }
    if balance <= 0 {
        return false;
    }
    !suffix_after_caret.trim_start().starts_with(')')
}

/// Inspects the line up to `pos` in a Gradle script to detect:
/// 1. `libs.` / `libs.androidx.` / `libs.plugins.` completions (segment-aligned for CodeMirror),
/// 2. partial catalog alias typing (`implementation(lib` / `implementation(`),
/// 3. Gradle DSL statements inside `dependencies { ... }` (`implementation(...)`) & `plugins { ... }` (`alias(...)`).
pub fn find_gradle_completion_context(
    text: &str,
    pos: Position,
    aliases: &[&str],
) -> Option<CatalogCompletionContext> {
    let line = text.lines().nth(pos.line as usize)?;
    let prefix_str = slice_before_utf16_col(line, pos.character);
    let suffix_str = &line[prefix_str.len()..];
    let needs_closing_paren = line_needs_closing_paren(prefix_str, suffix_str);
    let block = detect_gradle_block_at(text, pos.line);

    let bytes = prefix_str.as_bytes();
    let mut start = bytes.len();
    while start > 0 && is_ident_or_dot(bytes[start - 1]) {
        start -= 1;
    }
    let chain = &prefix_str[start..];
    let Some(dot_idx) = chain.find('.') else {
        let typed = chain;
        let typed_lower = typed.to_ascii_lowercase();
        let before = prefix_str[..start].trim_end();
        let in_dep_call = before.ends_with('(')
            && [
                "implementation",
                "api",
                "compileOnly",
                "runtimeOnly",
                "testImplementation",
                "androidTestImplementation",
                "debugImplementation",
                "releaseImplementation",
                "kapt",
                "ksp",
                "annotationProcessor",
                "classpath",
                "platform",
                "alias",
            ]
            .iter()
            .any(|kw| before[..before.len() - 1].trim_end().ends_with(kw));
        let inside_plugins_call = before.ends_with('(')
            && before[..before.len() - 1].trim_end().ends_with("alias");
        let matches_alias = !typed.is_empty()
            && aliases
                .iter()
                .any(|a| a.to_ascii_lowercase().starts_with(&typed_lower));
        let replace_start_col = utf16_len(&prefix_str[..start]);
        let replace_range = Range::new(
            Position::new(pos.line, replace_start_col),
            Position::new(pos.line, pos.character),
        );
        if matches_alias || in_dep_call {
            return Some(CatalogCompletionContext::GradleAlias {
                typed_prefix: typed.to_owned(),
                replace_range,
                inside_plugins_call,
                needs_closing_paren,
            });
        }
        // Statement position inside `dependencies { ... }` or `plugins { ... }` (e.g. typing `imp` or `ali`).
        if before.is_empty() && matches!(block, GradleBlockKind::Dependencies | GradleBlockKind::Plugins)
        {
            return Some(CatalogCompletionContext::GradleDslKeyword {
                block,
                typed_prefix: typed.to_owned(),
                replace_range,
            });
        }
        return None;
    };
    let catalog_alias = &chain[..dot_idx];
    if !aliases.contains(&catalog_alias) {
        return None;
    }
    let after_alias = &chain[dot_idx + 1..];
    let (section, typed_prefix, section_base_byte) =
        if let Some(rest) = after_alias.strip_prefix("plugins.") {
            (
                Some(CatalogRefSection::Plugin),
                rest.to_owned(),
                start + dot_idx + 1 + "plugins.".len(),
            )
        } else if let Some(rest) = after_alias.strip_prefix("bundles.") {
            (
                Some(CatalogRefSection::Bundle),
                rest.to_owned(),
                start + dot_idx + 1 + "bundles.".len(),
            )
        } else if let Some(rest) = after_alias.strip_prefix("versions.") {
            (
                Some(CatalogRefSection::Version),
                rest.to_owned(),
                start + dot_idx + 1 + "versions.".len(),
            )
        } else {
            (None, after_alias.to_owned(), start + dot_idx + 1)
        };

    let (dotted_prefix, segment_prefix, replace_start_byte) = match typed_prefix.rfind('.') {
        Some(rel_dot) => (
            typed_prefix[..=rel_dot].to_owned(),
            typed_prefix[rel_dot + 1..].to_owned(),
            section_base_byte + rel_dot + 1,
        ),
        None => (String::new(), typed_prefix.clone(), section_base_byte),
    };

    let replace_start_col = utf16_len(&prefix_str[..replace_start_byte]);
    Some(CatalogCompletionContext::Gradle {
        catalog_alias: catalog_alias.to_owned(),
        section,
        typed_prefix,
        dotted_prefix,
        segment_prefix,
        replace_range: Range::new(
            Position::new(pos.line, replace_start_col),
            Position::new(pos.line, pos.character),
        ),
        block,
        needs_closing_paren,
    })
}

/// Inspects a `*.versions.toml` file at `pos` for `version.ref = "` or `[bundles]` completions.
pub fn find_toml_completion_context(text: &str, pos: Position) -> Option<CatalogCompletionContext> {
    let mut section = CatalogSection::None;
    for (idx, line) in text.lines().enumerate() {
        let trimmed = strip_toml_comment(line).trim();
        if idx as u32 == pos.line {
            let prefix = slice_before_utf16_col(line, pos.character);
            let quote_idx = prefix.rfind(['"', '\''])?;
            let before_quote = prefix[..quote_idx].trim_end();
            let typed = prefix[quote_idx + 1..].to_owned();
            let replace_start_col = utf16_len(&prefix[..quote_idx + 1]);
            let replace_range = Range::new(
                Position::new(pos.line, replace_start_col),
                Position::new(pos.line, pos.character),
            );
            if matches!(section, CatalogSection::Libraries | CatalogSection::Plugins)
                && (before_quote.ends_with("version.ref =")
                    || before_quote.ends_with("version.ref=")
                    || before_quote.ends_with("ref =")
                    || before_quote.ends_with("ref="))
            {
                return Some(CatalogCompletionContext::TomlVersionRef {
                    typed_prefix: typed,
                    replace_range,
                });
            }
            if section == CatalogSection::Bundles
                && (before_quote.ends_with('[') || before_quote.ends_with(',') || before_quote.is_empty())
            {
                return Some(CatalogCompletionContext::TomlBundleMember {
                    typed_prefix: typed,
                    replace_range,
                });
            }
            return None;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') && !trimmed.starts_with("[[") {
            section = match trimmed[1..trimmed.len() - 1].trim() {
                "versions" => CatalogSection::Versions,
                "libraries" => CatalogSection::Libraries,
                "plugins" => CatalogSection::Plugins,
                "bundles" => CatalogSection::Bundles,
                _ => CatalogSection::Other,
            };
        }
    }
    None
}

fn slice_before_utf16_col(line: &str, target_col: u32) -> &str {
    let mut col = 0u32;
    for (byte_idx, ch) in line.char_indices() {
        if col >= target_col {
            return &line[..byte_idx];
        }
        col += ch.len_utf16() as u32;
    }
    line
}
