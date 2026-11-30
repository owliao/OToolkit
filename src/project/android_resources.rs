//! Pure-Rust Android resource indexer, reference scanner, completion context detector, and
//! inline color provider for Kotlin, Java, and Android XML files.
//!
//! Zero `regex` crate, zero `unwrap()`/`expect()` in non-test code; uses existing `quick-xml`
//! and tracks exact 0-based lines and UTF-16 columns to stay well within OpenIDEA's 50 ms
//! editor provider budget.

use std::collections::{HashMap, HashSet};

use openidea_plugin::language_features::ColorInfo;
use openidea_plugin::{Position, Project, Range};
use quick_xml::Reader;
use quick_xml::events::Event as XmlEvent;

use crate::project::version_catalog::TextSpan;

/// Supported Android resource types (`R.<type>.<name>` / `@<type>/<name>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ResourceType {
    String,
    Color,
    Dimen,
    Bool,
    Integer,
    Style,
    Array,
    Plurals,
    Id,
    Drawable,
    Mipmap,
    Layout,
    Menu,
    Xml,
    Raw,
    Anim,
    Animator,
    Font,
    Navigation,
}

impl ResourceType {
    pub const ALL: &'static [Self] = &[
        Self::String,
        Self::Color,
        Self::Dimen,
        Self::Bool,
        Self::Integer,
        Self::Style,
        Self::Array,
        Self::Plurals,
        Self::Id,
        Self::Drawable,
        Self::Mipmap,
        Self::Layout,
        Self::Menu,
        Self::Xml,
        Self::Raw,
        Self::Anim,
        Self::Animator,
        Self::Font,
        Self::Navigation,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Color => "color",
            Self::Dimen => "dimen",
            Self::Bool => "bool",
            Self::Integer => "integer",
            Self::Style => "style",
            Self::Array => "array",
            Self::Plurals => "plurals",
            Self::Id => "id",
            Self::Drawable => "drawable",
            Self::Mipmap => "mipmap",
            Self::Layout => "layout",
            Self::Menu => "menu",
            Self::Xml => "xml",
            Self::Raw => "raw",
            Self::Anim => "anim",
            Self::Animator => "animator",
            Self::Font => "font",
            Self::Navigation => "navigation",
        }
    }

    pub fn from_code_or_xml(s: &str) -> Option<Self> {
        match s {
            "string" => Some(Self::String),
            "color" => Some(Self::Color),
            "dimen" => Some(Self::Dimen),
            "bool" => Some(Self::Bool),
            "integer" => Some(Self::Integer),
            "style" => Some(Self::Style),
            "array" | "string-array" | "integer-array" => Some(Self::Array),
            "plurals" => Some(Self::Plurals),
            "id" => Some(Self::Id),
            "drawable" => Some(Self::Drawable),
            "mipmap" => Some(Self::Mipmap),
            "layout" => Some(Self::Layout),
            "menu" => Some(Self::Menu),
            "xml" => Some(Self::Xml),
            "raw" => Some(Self::Raw),
            "anim" => Some(Self::Anim),
            "animator" => Some(Self::Animator),
            "font" => Some(Self::Font),
            "navigation" => Some(Self::Navigation),
            _ => None,
        }
    }

    pub fn from_res_dir_base(base: &str) -> Option<Self> {
        match base {
            "drawable" => Some(Self::Drawable),
            "mipmap" => Some(Self::Mipmap),
            "layout" => Some(Self::Layout),
            "menu" => Some(Self::Menu),
            "xml" => Some(Self::Xml),
            "raw" => Some(Self::Raw),
            "anim" => Some(Self::Anim),
            "animator" => Some(Self::Animator),
            "font" => Some(Self::Font),
            "navigation" => Some(Self::Navigation),
            _ => None,
        }
    }
}

/// One indexed Android resource declaration (value tag, layout `@+id`, or file resource).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceEntry {
    pub res_type: ResourceType,
    pub name: String,
    /// Qualifier suffix after `-`, e.g. `""` for `values/`, `"zh-rCN"` for `values-zh-rCN/`.
    pub qualifier: String,
    pub rel_path: String,
    pub abs_path: String,
    pub span: TextSpan,
    /// Preview value for value resources (`string`, `color`, `dimen`, `bool`, `integer`, etc.).
    pub value: Option<String>,
}

/// A resource reference occurrence inside Kotlin/Java (`R.<type>.<name>`) or XML (`@<type>/<name>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceRef {
    pub res_type: ResourceType,
    pub name: String,
    pub span: TextSpan,
}

/// Completion context detected at cursor inside Kotlin/Java or XML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResourceCompletionContext {
    CodeType {
        typed_prefix: String,
        replace_range: Range,
    },
    CodeName {
        res_type: ResourceType,
        typed_prefix: String,
        replace_range: Range,
    },
    XmlType {
        typed_prefix: String,
        replace_range: Range,
    },
    XmlName {
        res_type: ResourceType,
        typed_prefix: String,
        replace_range: Range,
    },
}

/// Normalized RGBA color in `0.0..=1.0` matching OpenIDEA `ColorInfo`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RgbaColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl RgbaColor {
    pub fn to_color_info(self, range: Range) -> ColorInfo {
        ColorInfo {
            range,
            red: self.r,
            green: self.g,
            blue: self.b,
            alpha: self.a,
        }
    }

    pub fn to_hex(self) -> String {
        let a = clamp_u8(self.a);
        let r = clamp_u8(self.r);
        let g = clamp_u8(self.g);
        let b = clamp_u8(self.b);
        if a < 255 {
            format!("#{a:02X}{r:02X}{g:02X}{b:02X}")
        } else {
            format!("#{r:02X}{g:02X}{b:02X}")
        }
    }
}

/// Cached Android resource index for one workspace generation.
#[derive(Debug, Clone, Default)]
pub struct ResourceWorkspaceIndex {
    pub project_root: String,
    pub generation: u64,
    pub entries: HashMap<(ResourceType, String), Vec<ResourceEntry>>,
}

impl ResourceWorkspaceIndex {
    pub fn lookup(&self, res_type: ResourceType, name: &str) -> &[ResourceEntry] {
        self.entries
            .get(&(res_type, name.to_owned()))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Returns all indexed names for `res_type` paired with their primary (default-first) entry.
    pub fn all_of_type(&self, res_type: ResourceType) -> Vec<(&str, &ResourceEntry)> {
        let mut out: Vec<(&str, &ResourceEntry)> = self
            .entries
            .iter()
            .filter_map(|((rt, name), list)| {
                if *rt == res_type {
                    list.first().map(|e| (name.as_str(), e))
                } else {
                    None
                }
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(b.0));
        out
    }

    /// Resolves a `color` resource name to `(RgbaColor, alias_chain)` following `@color/...`
    /// references up to depth 8 with cycle protection.
    pub fn resolve_color(&self, name: &str) -> Option<(RgbaColor, Vec<String>)> {
        let mut visited: HashSet<String> = HashSet::new();
        let mut chain: Vec<String> = Vec::new();
        let mut current = name.to_owned();

        for _ in 0..8 {
            if !visited.insert(current.clone()) {
                return None;
            }
            let entry = self.lookup(ResourceType::Color, &current).first()?;
            let raw = entry.value.as_deref()?.trim();
            if let Some(rgba) = parse_android_hex_color(raw) {
                chain.push(raw.to_owned());
                return Some((rgba, chain));
            }
            let target = raw.strip_prefix("@color/")?;
            let target_clean = target.trim();
            chain.push(format!("@color/{target_clean}"));
            current = target_clean.to_owned();
        }
        None
    }

    /// Replaces indexed entries belonging to `abs_path` with live unsaved XML document content.
    pub fn overlay_xml_document(&mut self, abs_path: &str, rel_path: &str, text: &str) {
        let target_norm = abs_path.replace('\\', "/");
        for list in self.entries.values_mut() {
            list.retain(|e| e.abs_path.replace('\\', "/") != target_norm);
        }
        self.entries.retain(|_, list| !list.is_empty());

        let Some((base_dir, qualifier, _file_name)) = parse_res_subpath(rel_path) else {
            return;
        };
        let mut fresh = Vec::new();
        if base_dir == "values" {
            fresh.extend(parse_values_xml(rel_path, abs_path, &qualifier, text));
        } else if base_dir == "layout" {
            if let Some(file_entry) = make_file_resource_entry(rel_path, abs_path) {
                fresh.push(file_entry);
            }
            fresh.extend(parse_layout_ids(rel_path, abs_path, &qualifier, text));
        } else if let Some(file_entry) = make_file_resource_entry(rel_path, abs_path) {
            fresh.push(file_entry);
        }

        for entry in fresh {
            self.insert_entry(entry);
        }
        self.sort_entries();
    }

    fn insert_entry(&mut self, entry: ResourceEntry) {
        let key = (entry.res_type, entry.name.clone());
        self.entries.entry(key).or_default().push(entry);
    }

    fn sort_entries(&mut self) {
        for list in self.entries.values_mut() {
            list.sort_by(|a, b| {
                a.qualifier
                    .is_empty()
                    .cmp(&b.qualifier.is_empty())
                    .reverse()
                    .then_with(|| a.qualifier.cmp(&b.qualifier))
                    .then_with(|| a.rel_path.cmp(&b.rel_path))
                    .then_with(|| a.span.line.cmp(&b.span.line))
            });
        }
    }
}

/// Returns `true` for Kotlin/Java source files (excluding Gradle Kotlin build scripts).
pub fn is_android_code_file(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".gradle.kts") {
        return false;
    }
    lower.ends_with(".kt") || lower.ends_with(".java")
}

/// Returns `true` for Android resource XML files (`.../res/.../*.xml`) or `AndroidManifest.xml`.
pub fn is_android_xml_file(path: &str) -> bool {
    let norm = path.replace('\\', "/").to_ascii_lowercase();
    if !norm.ends_with(".xml") {
        return false;
    }
    norm.contains("/res/")
        || norm.starts_with("res/")
        || norm.ends_with("/androidmanifest.xml")
        || norm == "androidmanifest.xml"
}

/// Precomputed line-start byte offsets for fast `O(log N)` byte-offset → `(line, utf16_col)` mapping.
pub struct LineIndex<'a> {
    text: &'a str,
    starts: Vec<usize>,
}

impl<'a> LineIndex<'a> {
    pub fn new(text: &'a str) -> Self {
        let mut starts = vec![0usize];
        for (idx, b) in text.bytes().enumerate() {
            if b == b'\n' {
                starts.push(idx + 1);
            }
        }
        Self { text, starts }
    }

    pub fn offset_to_position(&self, byte_offset: usize) -> Position {
        let clamped = byte_offset.min(self.text.len());
        let line_idx = self
            .starts
            .partition_point(|&start| start <= clamped)
            .saturating_sub(1);
        let line_start = self.starts.get(line_idx).copied().unwrap_or(0);
        let slice = self.text.get(line_start..clamped).unwrap_or("");
        let utf16_col = slice.encode_utf16().count() as u32;
        Position::new(line_idx as u32, utf16_col)
    }

    pub fn byte_span_to_text_span(&self, start_byte: usize, end_byte: usize) -> TextSpan {
        let start = self.offset_to_position(start_byte);
        let end = self.offset_to_position(end_byte);
        TextSpan {
            line: start.line,
            start_col: start.character,
            end_col: if end.line == start.line {
                end.character
            } else {
                start.character
            },
        }
    }
}

/// Extracts the text slice covered by `range` (0-based lines, UTF-16 columns) from `text`.
pub fn slice_text_range(text: &str, range: Range) -> Option<&str> {
    if range.start.line != range.end.line || range.start.character > range.end.character {
        return None;
    }
    let line = text.lines().nth(range.start.line as usize)?;
    let start_b = utf16_col_to_byte(line, range.start.character)?;
    let end_b = utf16_col_to_byte(line, range.end.character)?;
    line.get(start_b..end_b)
}

/// Discovers and indexes all Android resources across the open workspace.
pub fn discover_resources(project: &Project) -> ResourceWorkspaceIndex {
    let Ok(raw_root) = project.root() else {
        return ResourceWorkspaceIndex::default();
    };
    let root_norm = raw_root.trim_end_matches(['/', '\\']).replace('\\', "/");
    let generation = project.generation().unwrap_or(0);

    let mut index = ResourceWorkspaceIndex {
        project_root: root_norm.clone(),
        generation,
        entries: HashMap::new(),
    };

    let mut seen_paths: HashSet<String> = HashSet::new();
    let mut candidate_paths: Vec<String> = Vec::new();
    for glob in ["**/src/*/res/**", "src/*/res/**"] {
        if let Ok(found) = project.find_files(glob, 2000) {
            for p in found {
                let norm = p.replace('\\', "/");
                let rel = norm
                    .strip_prefix(&root_norm)
                    .map(|s| s.trim_start_matches('/').to_owned())
                    .unwrap_or(norm);
                if is_ignored_build_path(&rel) {
                    continue;
                }
                if seen_paths.insert(rel.clone()) {
                    candidate_paths.push(rel);
                }
            }
        }
    }

    for rel_path in candidate_paths {
        let Some((base_dir, qualifier, file_name)) = parse_res_subpath(&rel_path) else {
            continue;
        };
        let abs_path = format!("{root_norm}/{rel_path}");
        let is_xml = file_name.to_ascii_lowercase().ends_with(".xml");

        if base_dir == "values" {
            if !is_xml {
                continue;
            }
            if let Ok(text) = project.read_file(&rel_path) {
                for entry in parse_values_xml(&rel_path, &abs_path, &qualifier, &text) {
                    index.insert_entry(entry);
                }
            }
        } else if base_dir == "layout" {
            if let Some(file_entry) = make_file_resource_entry(&rel_path, &abs_path) {
                index.insert_entry(file_entry);
            }
            if is_xml && let Ok(text) = project.read_file(&rel_path) {
                for entry in parse_layout_ids(&rel_path, &abs_path, &qualifier, &text) {
                    index.insert_entry(entry);
                }
            }
        } else if let Some(file_entry) = make_file_resource_entry(&rel_path, &abs_path) {
            index.insert_entry(file_entry);
        }
    }

    index.sort_entries();
    index
}

fn is_ignored_build_path(rel: &str) -> bool {
    rel.starts_with("build/")
        || rel.contains("/build/")
        || rel.starts_with(".gradle/")
        || rel.contains("/.gradle/")
        || rel.starts_with("target/")
}

/// Parses `.../res/<dir>/<file>` into `(base_dir, qualifier, file_name)`.
pub fn parse_res_subpath(rel_path: &str) -> Option<(String, String, String)> {
    let norm = rel_path.replace('\\', "/");
    let after_res = if let Some((_, rest)) = norm.rsplit_once("/res/") {
        rest
    } else {
        norm.strip_prefix("res/")?
    };
    let (dir, file_name) = after_res.split_once('/')?;
    // Ignore nested subdirectories inside res/<dir>/
    if file_name.is_empty() || file_name.contains('/') {
        return None;
    }
    let (base, qualifier) = match dir.split_once('-') {
        Some((b, q)) => (b.to_owned(), q.to_owned()),
        None => (dir.to_owned(), String::new()),
    };
    Some((base, qualifier, file_name.to_owned()))
}

fn make_file_resource_entry(rel_path: &str, abs_path: &str) -> Option<ResourceEntry> {
    let (base_dir, qualifier, file_name) = parse_res_subpath(rel_path)?;
    let res_type = ResourceType::from_res_dir_base(&base_dir)?;
    let stem = strip_android_res_extension(&file_name)?;
    Some(ResourceEntry {
        res_type,
        name: stem.to_owned(),
        qualifier,
        rel_path: rel_path.to_owned(),
        abs_path: abs_path.to_owned(),
        span: TextSpan {
            line: 0,
            start_col: 0,
            end_col: 0,
        },
        value: None,
    })
}

fn strip_android_res_extension(file_name: &str) -> Option<&str> {
    let stem = if let Some(s) = file_name.strip_suffix(".9.png") {
        s
    } else if let Some((s, _)) = file_name.rsplit_once('.') {
        s
    } else {
        file_name
    };
    if stem.is_empty() || stem.starts_with('.') {
        None
    } else {
        Some(stem)
    }
}

/// Parses an Android `res/values*/*.xml` file into indexed [`ResourceEntry`] declarations.
pub fn parse_values_xml(
    rel_path: &str,
    abs_path: &str,
    qualifier: &str,
    text: &str,
) -> Vec<ResourceEntry> {
    let line_index = LineIndex::new(text);
    let mut reader = Reader::from_str(text);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut entries = Vec::new();

    struct OpenRes {
        res_type: ResourceType,
        name: String,
        span: TextSpan,
        depth: usize,
        value_buf: String,
        item_count: usize,
        parent: Option<String>,
        is_container: bool,
    }

    let mut depth: usize = 0;
    let mut active: Option<OpenRes> = None;

    loop {
        let start_pos = reader.buffer_position() as usize;
        match reader.read_event_into(&mut buf) {
            Ok(XmlEvent::Start(ref e)) => {
                let end_pos = reader.buffer_position() as usize;
                depth += 1;
                let qname = e.name();
                let tag = String::from_utf8_lossy(qname.as_ref()).into_owned();

                if let Some(ref mut cur) = active {
                    if tag == "item" {
                        cur.item_count += 1;
                    }
                    buf.clear();
                    continue;
                }

                if depth == 2
                    && let Some((res_type, name, parent)) = parse_value_tag_header(&tag, e)
                {
                    let span = find_name_attr_span(text, start_pos, end_pos, &name, &line_index);
                    let is_container = matches!(
                        res_type,
                        ResourceType::Style | ResourceType::Array | ResourceType::Plurals
                    );
                    active = Some(OpenRes {
                        res_type,
                        name,
                        span,
                        depth,
                        value_buf: String::new(),
                        item_count: 0,
                        parent,
                        is_container,
                    });
                }
            }
            Ok(XmlEvent::Empty(ref e)) => {
                let end_pos = reader.buffer_position() as usize;
                let qname = e.name();
                let tag = String::from_utf8_lossy(qname.as_ref()).into_owned();
                if let Some(ref mut cur) = active {
                    if tag == "item" {
                        cur.item_count += 1;
                    }
                } else if depth == 1
                    && let Some((res_type, name, parent)) = parse_value_tag_header(&tag, e)
                {
                    let span = find_name_attr_span(text, start_pos, end_pos, &name, &line_index);
                    let value = parent.map(|p| format!("parent=\"{p}\""));
                    entries.push(ResourceEntry {
                        res_type,
                        name,
                        qualifier: qualifier.to_owned(),
                        rel_path: rel_path.to_owned(),
                        abs_path: abs_path.to_owned(),
                        span,
                        value,
                    });
                }
            }
            Ok(XmlEvent::Text(ref e)) => {
                if let Some(ref mut cur) = active
                    && !cur.is_container
                    && let Ok(t) = e.unescape()
                {
                    cur.value_buf.push_str(&t);
                }
            }
            Ok(XmlEvent::CData(ref e)) => {
                if let Some(ref mut cur) = active
                    && !cur.is_container
                {
                    cur.value_buf
                        .push_str(&String::from_utf8_lossy(e.as_ref()));
                }
            }
            Ok(XmlEvent::End(_)) => {
                if let Some(cur) = active.as_ref()
                    && cur.depth == depth
                    && let Some(finished) = active.take()
                {
                    let value = if finished.is_container {
                        match finished.res_type {
                            ResourceType::Style => match finished.parent {
                                Some(p) => {
                                    Some(format!("parent=\"{p}\" ({} items)", finished.item_count))
                                }
                                None => Some(format!("{} items", finished.item_count)),
                            },
                            _ => Some(format!("{} items", finished.item_count)),
                        }
                    } else {
                        let trimmed = finished.value_buf.trim();
                        if trimmed.is_empty() {
                            None
                        } else {
                            Some(trimmed.to_owned())
                        }
                    };
                    entries.push(ResourceEntry {
                        res_type: finished.res_type,
                        name: finished.name,
                        qualifier: qualifier.to_owned(),
                        rel_path: rel_path.to_owned(),
                        abs_path: abs_path.to_owned(),
                        span: finished.span,
                        value,
                    });
                }
                depth = depth.saturating_sub(1);
            }
            Ok(XmlEvent::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    entries
}

fn parse_value_tag_header(
    tag: &str,
    e: &quick_xml::events::BytesStart<'_>,
) -> Option<(ResourceType, String, Option<String>)> {
    let mut name: Option<String> = None;
    let mut item_type: Option<String> = None;
    let mut parent: Option<String> = None;

    for attr in e.attributes().flatten() {
        let key = String::from_utf8_lossy(attr.key.as_ref());
        let val = attr
            .unescape_value()
            .map(|c| c.into_owned())
            .unwrap_or_else(|_| String::from_utf8_lossy(attr.value.as_ref()).into_owned());
        match key.as_ref() {
            "name" => name = Some(val),
            "type" => item_type = Some(val),
            "parent" => parent = Some(val),
            _ => {}
        }
    }

    let res_name = name.filter(|s| !s.is_empty())?;
    let res_type = if tag == "item" {
        ResourceType::from_code_or_xml(item_type.as_deref()?)?
    } else {
        match tag {
            "string" => ResourceType::String,
            "color" => ResourceType::Color,
            "dimen" => ResourceType::Dimen,
            "bool" => ResourceType::Bool,
            "integer" => ResourceType::Integer,
            "style" => ResourceType::Style,
            "string-array" | "integer-array" | "array" => ResourceType::Array,
            "plurals" => ResourceType::Plurals,
            _ => return None,
        }
    };
    Some((res_type, res_name, parent))
}

fn find_name_attr_span(
    text: &str,
    start_pos: usize,
    end_pos: usize,
    name: &str,
    line_index: &LineIndex<'_>,
) -> TextSpan {
    let slice = text.get(start_pos..end_pos.min(text.len())).unwrap_or("");
    let double_pat = format!("\"{name}\"");
    if let Some(rel) = slice.find(&double_pat) {
        let s = start_pos + rel + 1;
        let e = s + name.len();
        return line_index.byte_span_to_text_span(s, e);
    }
    let single_pat = format!("'{name}'");
    if let Some(rel) = slice.find(&single_pat) {
        let s = start_pos + rel + 1;
        let e = s + name.len();
        return line_index.byte_span_to_text_span(s, e);
    }
    line_index.byte_span_to_text_span(start_pos, end_pos.min(text.len()))
}

/// Scans an Android layout XML file for `android:id="@+id/<name>"` declarations.
pub fn parse_layout_ids(
    rel_path: &str,
    abs_path: &str,
    qualifier: &str,
    text: &str,
) -> Vec<ResourceEntry> {
    let line_index = LineIndex::new(text);
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut entries = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    while i < len {
        // Skip XML comments <!-- ... -->
        if bytes.get(i..i + 4) == Some(b"<!--") {
            i += 4;
            while i + 2 < len && bytes.get(i..i + 3) != Some(b"-->") {
                i += 1;
            }
            i = (i + 3).min(len);
            continue;
        }
        if bytes.get(i..i + 5) == Some(b"@+id/") {
            let name_start = i + 5;
            let mut name_end = name_start;
            while name_end < len && is_res_name_byte(bytes[name_end]) {
                name_end += 1;
            }
            if name_end > name_start {
                let name = &text[name_start..name_end];
                if seen.insert(name.to_owned()) {
                    let span = line_index.byte_span_to_text_span(name_start, name_end);
                    entries.push(ResourceEntry {
                        res_type: ResourceType::Id,
                        name: name.to_owned(),
                        qualifier: qualifier.to_owned(),
                        rel_path: rel_path.to_owned(),
                        abs_path: abs_path.to_owned(),
                        span,
                        value: None,
                    });
                }
            }
            i = name_end;
            continue;
        }
        i += 1;
    }

    entries
}

/// Extracts `R.<type>.<name>` references from Kotlin/Java code across `start_line..=end_line`.
pub fn extract_code_resource_refs(
    text: &str,
    start_line: u32,
    end_line: u32,
) -> Vec<ResourceRef> {
    let mut out = Vec::new();
    let mut in_block_comment = false;

    for (line_idx, line) in text.lines().enumerate() {
        let line_no = line_idx as u32;
        let bytes = line.as_bytes();
        let len = bytes.len();
        let mut i = 0;
        let mut in_string = false;
        let mut in_char = false;

        while i < len {
            if in_block_comment {
                if bytes.get(i..i + 2) == Some(b"*/") {
                    in_block_comment = false;
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            }
            if in_string {
                if bytes[i] == b'\\' {
                    i += 2;
                } else if bytes[i] == b'"' {
                    in_string = false;
                    i += 1;
                } else {
                    i += 1;
                }
                continue;
            }
            if in_char {
                if bytes[i] == b'\\' {
                    i += 2;
                } else if bytes[i] == b'\'' {
                    in_char = false;
                    i += 1;
                } else {
                    i += 1;
                }
                continue;
            }

            if bytes.get(i..i + 2) == Some(b"//") {
                break;
            }
            if bytes.get(i..i + 2) == Some(b"/*") {
                in_block_comment = true;
                i += 2;
                continue;
            }
            if bytes[i] == b'"' {
                in_string = true;
                i += 1;
                continue;
            }
            if bytes[i] == b'\'' {
                in_char = true;
                i += 1;
                continue;
            }

            if line_no >= start_line && line_no <= end_line && bytes[i] == b'R' {
                let prev_ok = i == 0 || !is_ident_byte(bytes[i - 1]);
                if prev_ok && bytes.get(i + 1) == Some(&b'.') {
                    // Reject `android.R.<type>.<name>` (framework resources)
                    let is_android_framework = i >= 8 && &line[i - 8..i] == "android.";
                    if !is_android_framework {
                        let type_start = i + 2;
                        let mut type_end = type_start;
                        while type_end < len && is_ident_byte(bytes[type_end]) {
                            type_end += 1;
                        }
                        if type_end > type_start
                            && bytes.get(type_end) == Some(&b'.')
                            && let Some(res_type) =
                                ResourceType::from_code_or_xml(&line[type_start..type_end])
                        {
                            let name_start = type_end + 1;
                            let mut name_end = name_start;
                            while name_end < len && is_res_name_byte(bytes[name_end]) {
                                name_end += 1;
                            }
                            if name_end > name_start {
                                let start_col = byte_to_utf16_col(line, i);
                                let end_col = byte_to_utf16_col(line, name_end);
                                out.push(ResourceRef {
                                    res_type,
                                    name: line[name_start..name_end].to_owned(),
                                    span: TextSpan {
                                        line: line_no,
                                        start_col,
                                        end_col,
                                    },
                                });
                                i = name_end;
                                continue;
                            }
                        }
                    }
                }
            }
            i += 1;
        }
        if line_no > end_line {
            break;
        }
    }

    out
}

/// Extracts `@<type>/<name>` (and `@+<type>/<name>`) references from Android XML files across
/// `start_line..=end_line`. Ignores `@android:` framework references and XML comments.
pub fn extract_xml_resource_refs(
    text: &str,
    start_line: u32,
    end_line: u32,
) -> Vec<ResourceRef> {
    let mut out = Vec::new();
    let mut in_comment = false;

    for (line_idx, line) in text.lines().enumerate() {
        let line_no = line_idx as u32;
        let bytes = line.as_bytes();
        let len = bytes.len();
        let mut i = 0;

        while i < len {
            if in_comment {
                if bytes.get(i..i + 3) == Some(b"-->") {
                    in_comment = false;
                    i += 3;
                } else {
                    i += 1;
                }
                continue;
            }
            if bytes.get(i..i + 4) == Some(b"<!--") {
                in_comment = true;
                i += 4;
                continue;
            }

            if line_no >= start_line && line_no <= end_line && bytes[i] == b'@' {
                let mut cur = i + 1;
                if bytes.get(cur) == Some(&b'+') {
                    cur += 1;
                }
                let type_start = cur;
                let mut type_end = type_start;
                while type_end < len && (bytes[type_end].is_ascii_alphanumeric() || bytes[type_end] == b'-') {
                    type_end += 1;
                }
                // Ignore `@android:color/...` (has `:` instead of `/`)
                if type_end > type_start
                    && bytes.get(type_end) == Some(&b'/')
                    && let Some(res_type) =
                        ResourceType::from_code_or_xml(&line[type_start..type_end])
                {
                    let name_start = type_end + 1;
                    let mut name_end = name_start;
                    while name_end < len && is_xml_res_name_byte(bytes[name_end]) {
                        name_end += 1;
                    }
                    if name_end > name_start {
                        let start_col = byte_to_utf16_col(line, i);
                        let end_col = byte_to_utf16_col(line, name_end);
                        out.push(ResourceRef {
                            res_type,
                            name: line[name_start..name_end].to_owned(),
                            span: TextSpan {
                                line: line_no,
                                start_col,
                                end_col,
                            },
                        });
                        i = name_end;
                        continue;
                    }
                }
            }
            i += 1;
        }
        if line_no > end_line {
            break;
        }
    }

    out
}

/// Detects Kotlin/Java completion context for `R.<type>` and `R.<type>.<name>`.
pub fn find_code_resource_completion(
    text: &str,
    at: Position,
) -> Option<ResourceCompletionContext> {
    let line = text.lines().nth(at.line as usize)?;
    let byte_col = utf16_col_to_byte(line, at.character)?;
    let prefix = &line[..byte_col];
    let bytes = prefix.as_bytes();

    // Walk backward across `[A-Za-z0-9_.]`
    let mut start = byte_col;
    while start > 0 && (is_ident_byte(bytes[start - 1]) || bytes[start - 1] == b'.') {
        start -= 1;
    }
    let chain = &prefix[start..];

    // Match either `R.<tail>` or `<pkg>.R.<tail>` (but reject `android.R.`)
    let after_r = if let Some(rest) = chain.strip_prefix("R.") {
        rest
    } else {
        let idx = chain.rfind(".R.")?;
        if chain[..idx].ends_with("android") {
            return None;
        }
        &chain[idx + 3..]
    };

    if let Some((type_part, name_part)) = after_r.split_once('.') {
        if name_part.contains('.') {
            return None;
        }
        let res_type = ResourceType::from_code_or_xml(type_part)?;
        let replace_start_byte = byte_col - name_part.len();
        let replace_start_col = byte_to_utf16_col(line, replace_start_byte);
        return Some(ResourceCompletionContext::CodeName {
            res_type,
            typed_prefix: name_part.to_owned(),
            replace_range: Range::new(Position::new(at.line, replace_start_col), at),
        });
    }

    let replace_start_byte = byte_col - after_r.len();
    let replace_start_col = byte_to_utf16_col(line, replace_start_byte);
    Some(ResourceCompletionContext::CodeType {
        typed_prefix: after_r.to_owned(),
        replace_range: Range::new(Position::new(at.line, replace_start_col), at),
    })
}

/// Detects Android XML completion context for `@<type>` and `@<type>/<name>`.
pub fn find_xml_resource_completion(
    text: &str,
    at: Position,
) -> Option<ResourceCompletionContext> {
    let line = text.lines().nth(at.line as usize)?;
    let byte_col = utf16_col_to_byte(line, at.character)?;
    let prefix = &line[..byte_col];
    let bytes = prefix.as_bytes();

    // Walk backward until `@` or delimiter
    let mut start = byte_col;
    while start > 0 {
        let b = bytes[start - 1];
        if b == b'@' {
            start -= 1;
            break;
        }
        if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'/' | b'+' | b'.') {
            start -= 1;
        } else {
            return None;
        }
    }
    if bytes.get(start) != Some(&b'@') {
        return None;
    }

    let after_at = &prefix[start + 1..];
    if after_at.contains(':') {
        return None;
    }
    let clean = after_at.strip_prefix('+').unwrap_or(after_at);
    if let Some((type_part, name_part)) = clean.split_once('/') {
        if name_part.contains('/') {
            return None;
        }
        let res_type = ResourceType::from_code_or_xml(type_part)?;
        let replace_start_byte = byte_col - name_part.len();
        let replace_start_col = byte_to_utf16_col(line, replace_start_byte);
        return Some(ResourceCompletionContext::XmlName {
            res_type,
            typed_prefix: name_part.to_owned(),
            replace_range: Range::new(Position::new(at.line, replace_start_col), at),
        });
    }

    let replace_start_byte = byte_col - clean.len();
    let replace_start_col = byte_to_utf16_col(line, replace_start_byte);
    Some(ResourceCompletionContext::XmlType {
        typed_prefix: clean.to_owned(),
        replace_range: Range::new(Position::new(at.line, replace_start_col), at),
    })
}

/// Parses `#RGB`, `#ARGB`, `#RRGGBB`, `#AARRGGBB`, or `0xAARRGGBB` / `0xRRGGBB` into [`RgbaColor`].
pub fn parse_android_hex_color(raw: &str) -> Option<RgbaColor> {
    let trimmed = raw.trim();
    if let Some(hex) = trimmed.strip_prefix('#') {
        return parse_hex_digits(hex, true);
    }
    if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        let clean = hex.trim_end_matches(['L', 'l', 'U', 'u']);
        if clean.len() == 8 || clean.len() == 6 {
            return parse_hex_digits(clean, false);
        }
    }
    None
}

fn parse_hex_digits(hex: &str, allow_short: bool) -> Option<RgbaColor> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let (a, r, g, b) = match hex.len() {
        3 if allow_short => {
            let r = parse_hex_nibble(hex.as_bytes()[0])? * 17;
            let g = parse_hex_nibble(hex.as_bytes()[1])? * 17;
            let b = parse_hex_nibble(hex.as_bytes()[2])? * 17;
            (255u8, r, g, b)
        }
        4 if allow_short => {
            let a = parse_hex_nibble(hex.as_bytes()[0])? * 17;
            let r = parse_hex_nibble(hex.as_bytes()[1])? * 17;
            let g = parse_hex_nibble(hex.as_bytes()[2])? * 17;
            let b = parse_hex_nibble(hex.as_bytes()[3])? * 17;
            (a, r, g, b)
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            (255u8, r, g, b)
        }
        8 => {
            let a = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let r = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let g = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let b = u8::from_str_radix(&hex[6..8], 16).ok()?;
            (a, r, g, b)
        }
        _ => return None,
    };

    Some(RgbaColor {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: f32::from(a) / 255.0,
    })
}

fn parse_hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Extracts OpenIDEA gutter [`ColorInfo`] entries for an Android XML or Kotlin/Java file.
pub fn extract_color_infos(
    path: &str,
    text: &str,
    index: Option<&ResourceWorkspaceIndex>,
) -> Vec<ColorInfo> {
    let mut out = Vec::new();
    let mut seen_ranges: HashSet<(u32, u32, u32)> = HashSet::new();

    if is_android_xml_file(path) {
        let mut in_comment = false;
        for (line_idx, line) in text.lines().enumerate() {
            let line_no = line_idx as u32;
            let bytes = line.as_bytes();
            let len = bytes.len();
            let mut i = 0;

            while i < len {
                if in_comment {
                    if bytes.get(i..i + 3) == Some(b"-->") {
                        in_comment = false;
                        i += 3;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if bytes.get(i..i + 4) == Some(b"<!--") {
                    in_comment = true;
                    i += 4;
                    continue;
                }

                // Hex color literal (`#RGB`, `#ARGB`, `#RRGGBB`, `#AARRGGBB`) — skip XML `&#...;`
                if bytes[i] == b'#' && (i == 0 || bytes[i - 1] != b'&') {
                    let mut end = i + 1;
                    while end < len && bytes[end].is_ascii_hexdigit() {
                        end += 1;
                    }
                    let boundary_ok = end == len || !bytes[end].is_ascii_alphanumeric();
                    if boundary_ok && let Some(rgba) = parse_android_hex_color(&line[i..end]) {
                        let start_col = byte_to_utf16_col(line, i);
                        let end_col = byte_to_utf16_col(line, end);
                        if seen_ranges.insert((line_no, start_col, end_col)) {
                            out.push(rgba.to_color_info(Range::new(
                                Position::new(line_no, start_col),
                                Position::new(line_no, end_col),
                            )));
                        }
                        i = end;
                        continue;
                    }
                }
                i += 1;
            }
        }

        if let Some(idx) = index {
            for r in extract_xml_resource_refs(text, 0, u32::MAX) {
                if r.res_type == ResourceType::Color
                    && let Some((rgba, _)) = idx.resolve_color(&r.name)
                    && seen_ranges.insert((r.span.line, r.span.start_col, r.span.end_col))
                {
                    out.push(rgba.to_color_info(r.span.to_range()));
                }
            }
        }
        return out;
    }

    if is_android_code_file(path) {
        // 1. Symbolic `R.color.<name>` preview swatches
        if let Some(idx) = index {
            for r in extract_code_resource_refs(text, 0, u32::MAX) {
                if r.res_type == ResourceType::Color
                    && let Some((rgba, _)) = idx.resolve_color(&r.name)
                    && seen_ranges.insert((r.span.line, r.span.start_col, r.span.end_col))
                {
                    out.push(rgba.to_color_info(r.span.to_range()));
                }
            }
        }

        // 2. Compose / Android `Color(0xAARRGGBB)` literals (editable via color picker!)
        let mut in_block_comment = false;
        for (line_idx, line) in text.lines().enumerate() {
            let line_no = line_idx as u32;
            let bytes = line.as_bytes();
            let len = bytes.len();
            let mut i = 0;

            while i < len {
                if in_block_comment {
                    if bytes.get(i..i + 2) == Some(b"*/") {
                        in_block_comment = false;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if bytes.get(i..i + 2) == Some(b"//") {
                    break;
                }
                if bytes.get(i..i + 2) == Some(b"/*") {
                    in_block_comment = true;
                    i += 2;
                    continue;
                }
                if bytes.get(i..i + 6) == Some(b"Color(") {
                    let prev_ok = i == 0 || !is_ident_byte(bytes[i - 1]);
                    if prev_ok {
                        let mut cur = i + 6;
                        while cur < len && bytes[cur].is_ascii_whitespace() {
                            cur += 1;
                        }
                        if bytes.get(cur..cur + 2) == Some(b"0x")
                            || bytes.get(cur..cur + 2) == Some(b"0X")
                        {
                            let lit_start = cur;
                            let mut lit_end = cur + 2;
                            while lit_end < len && bytes[lit_end].is_ascii_hexdigit() {
                                lit_end += 1;
                            }
                            let hex_len = lit_end - (cur + 2);
                            if hex_len == 8
                                && let Some(rgba) = parse_android_hex_color(&line[lit_start..lit_end])
                            {
                                let start_col = byte_to_utf16_col(line, lit_start);
                                let end_col = byte_to_utf16_col(line, lit_end);
                                if seen_ranges.insert((line_no, start_col, end_col)) {
                                    out.push(rgba.to_color_info(Range::new(
                                        Position::new(line_no, start_col),
                                        Position::new(line_no, end_col),
                                    )));
                                }
                                i = lit_end;
                                continue;
                            }
                        }
                    }
                }
                i += 1;
            }
        }
    }

    out
}

/// Formats replacement strings for OpenIDEA's Color Picker.
///
/// Returns an empty `Vec` for symbolic references (`@color/...`, `R.color.*`) so the picker
/// never overwrites resource identifiers with raw hex literals.
pub fn format_color_presentations(original_slice: &str, color: &ColorInfo) -> Vec<String> {
    let trimmed = original_slice.trim();
    let a = clamp_u8(color.alpha);
    let r = clamp_u8(color.red);
    let g = clamp_u8(color.green);
    let b = clamp_u8(color.blue);

    if let Some(hex) = trimmed.strip_prefix('#') {
        let preserve_alpha = a < 255 || hex.len() == 8 || hex.len() == 4;
        if preserve_alpha {
            return vec![format!("#{a:02X}{r:02X}{g:02X}{b:02X}")];
        }
        return vec![
            format!("#{r:02X}{g:02X}{b:02X}"),
            format!("#{a:02X}{r:02X}{g:02X}{b:02X}"),
        ];
    }

    if trimmed.starts_with("0x") || trimmed.starts_with("0X") {
        return vec![format!("0x{a:02X}{r:02X}{g:02X}{b:02X}")];
    }

    Vec::new()
}

/// Truncates a string value cleanly on char boundaries for compact inline hints.
pub fn truncate_preview(raw: &str, max_chars: usize) -> String {
    let single_line = raw.replace(['\r', '\n'], " ");
    let mut chars = single_line.chars();
    let mut out = String::new();
    for _ in 0..max_chars {
        match chars.next() {
            Some(c) => out.push(c),
            None => return out,
        }
    }
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

fn clamp_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_res_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_xml_res_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'.'
}

fn byte_to_utf16_col(line: &str, byte_idx: usize) -> u32 {
    let clamped = byte_idx.min(line.len());
    line.get(..clamped)
        .map(|s| s.encode_utf16().count() as u32)
        .unwrap_or(0)
}

fn utf16_col_to_byte(line: &str, target_col: u32) -> Option<usize> {
    let mut col = 0u32;
    for (byte_idx, ch) in line.char_indices() {
        if col == target_col {
            return Some(byte_idx);
        }
        col += ch.len_utf16() as u32;
    }
    if col == target_col {
        Some(line.len())
    } else {
        None
    }
}
