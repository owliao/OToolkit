//! Pure-Rust bidirectional converter between Android `VectorDrawable` XML and SVG.
//!
//! Uses `quick-xml` (zero `regex` crate, zero production `unwrap`/`expect`).

use std::collections::HashMap;
use std::fmt::{self, Write as _};

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

/// Errors produced when parsing Android VectorDrawable XML or SVG documents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VectorError {
    EmptyInput,
    MalformedXml(String),
    NotVectorDrawable { root_tag: String },
    NotSvg { root_tag: String },
}

impl fmt::Display for VectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "input XML is empty"),
            Self::MalformedXml(msg) => write!(f, "malformed XML: {msg}"),
            Self::NotVectorDrawable { root_tag } => {
                write!(f, "not an Android <vector> drawable (found <{root_tag}>)")
            }
            Self::NotSvg { root_tag } => write!(f, "not an SVG document (found <{root_tag}>)"),
        }
    }
}

impl std::error::Error for VectorError {}

/// Intermediate representation shared by VectorDrawable and SVG conversion.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorDocument {
    pub width: f64,
    pub height: f64,
    pub viewport_width: f64,
    pub viewport_height: f64,
    pub alpha: f64,
    pub tint: Option<String>,
    pub auto_mirrored: bool,
    pub nodes: Vec<VectorNode>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum VectorNode {
    Group(VectorGroup),
    Path(Box<VectorPath>),
    ClipPath(VectorClipPath),
}

#[derive(Debug, Clone, PartialEq)]
pub struct VectorGroup {
    pub name: Option<String>,
    pub rotation: f64,
    pub pivot_x: f64,
    pub pivot_y: f64,
    pub scale_x: f64,
    pub scale_y: f64,
    pub translate_x: f64,
    pub translate_y: f64,
    pub children: Vec<VectorNode>,
}

impl Default for VectorGroup {
    fn default() -> Self {
        Self {
            name: None,
            rotation: 0.0,
            pivot_x: 0.0,
            pivot_y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            translate_x: 0.0,
            translate_y: 0.0,
            children: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct VectorClipPath {
    pub name: Option<String>,
    pub path_data: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VectorPath {
    pub name: Option<String>,
    pub path_data: String,
    pub fill_color: Option<String>,
    pub fill_gradient: Option<VectorGradient>,
    pub fill_alpha: f64,
    pub stroke_color: Option<String>,
    pub stroke_gradient: Option<VectorGradient>,
    pub stroke_width: f64,
    pub stroke_alpha: f64,
    pub stroke_line_cap: Option<String>,
    pub stroke_line_join: Option<String>,
    pub stroke_miter_limit: Option<f64>,
    pub fill_type: Option<String>,
    pub trim_path_start: f64,
    pub trim_path_end: f64,
    pub trim_path_offset: f64,
}

impl Default for VectorPath {
    fn default() -> Self {
        Self {
            name: None,
            path_data: String::new(),
            fill_color: None,
            fill_gradient: None,
            fill_alpha: 1.0,
            stroke_color: None,
            stroke_gradient: None,
            stroke_width: 0.0,
            stroke_alpha: 1.0,
            stroke_line_cap: None,
            stroke_line_join: None,
            stroke_miter_limit: None,
            fill_type: None,
            trim_path_start: 0.0,
            trim_path_end: 1.0,
            trim_path_offset: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum GradientKind {
    Linear {
        start_x: f64,
        start_y: f64,
        end_x: f64,
        end_y: f64,
    },
    Radial {
        center_x: f64,
        center_y: f64,
        radius: f64,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct GradientStop {
    pub offset: f64,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VectorGradient {
    pub kind: GradientKind,
    pub stops: Vec<GradientStop>,
}

/// Parsed color normalized to `#RRGGBB` + alpha `[0.0, 1.0]`.
#[derive(Debug, Clone, PartialEq)]
pub struct NormalizedColor {
    pub hex_rgb: String,
    pub alpha: f64,
    pub is_none: bool,
    pub unresolved_ref: Option<String>,
}

/// Converts a file stem (e.g. `My-Icon (2)`) into a valid lowercase Android drawable resource name.
pub fn sanitize_android_drawable_name(stem: &str) -> String {
    let mut out = String::new();
    let mut prev_underscore = false;
    for ch in stem.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_underscore = false;
        } else if !prev_underscore && !out.is_empty() {
            out.push('_');
            prev_underscore = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        return "ic_vector".to_owned();
    }
    if out.as_bytes()[0].is_ascii_digit() {
        format!("ic_{out}")
    } else {
        out
    }
}

/// Parses an Android color token (`#RGB`, `#ARGB`, `#RRGGBB`, `#AARRGGBB`, `@android:color/*`,
/// `@color/*`, `?attr/*`).
pub fn parse_android_color(raw: &str) -> NormalizedColor {
    let s = raw.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("none") || s == "@null" {
        return NormalizedColor {
            hex_rgb: String::new(),
            alpha: 0.0,
            is_none: true,
            unresolved_ref: None,
        };
    }
    if s.eq_ignore_ascii_case("@android:color/transparent") {
        return NormalizedColor {
            hex_rgb: "#000000".into(),
            alpha: 0.0,
            is_none: true,
            unresolved_ref: None,
        };
    }
    if s.eq_ignore_ascii_case("@android:color/white") {
        return NormalizedColor {
            hex_rgb: "#FFFFFF".into(),
            alpha: 1.0,
            is_none: false,
            unresolved_ref: None,
        };
    }
    if s.eq_ignore_ascii_case("@android:color/black") {
        return NormalizedColor {
            hex_rgb: "#000000".into(),
            alpha: 1.0,
            is_none: false,
            unresolved_ref: None,
        };
    }
    if s.starts_with('@') || s.starts_with('?') {
        return NormalizedColor {
            hex_rgb: "#8899AA".into(),
            alpha: 1.0,
            is_none: false,
            unresolved_ref: Some(s.to_owned()),
        };
    }
    if let Some(hex) = s.strip_prefix('#')
        && let Some(parsed) = parse_android_hex(hex) {
            return parsed;
        }
    if let Some(named) = css_named_color(s) {
        return NormalizedColor {
            hex_rgb: named.to_owned(),
            alpha: 1.0,
            is_none: false,
            unresolved_ref: None,
        };
    }
    NormalizedColor {
        hex_rgb: "#8899AA".into(),
        alpha: 1.0,
        is_none: false,
        unresolved_ref: Some(s.to_owned()),
    }
}

fn parse_android_hex(hex: &str) -> Option<NormalizedColor> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 => {
            let b = hex.as_bytes();
            let r = b[0] as char;
            let g = b[1] as char;
            let bl = b[2] as char;
            Some(NormalizedColor {
                hex_rgb: format!("#{r}{r}{g}{g}{bl}{bl}").to_ascii_uppercase(),
                alpha: 1.0,
                is_none: false,
                unresolved_ref: None,
            })
        }
        4 => {
            let b = hex.as_bytes();
            let a_ch = b[0] as char;
            let a_byte = u8::from_str_radix(&format!("{a_ch}{a_ch}"), 16).ok()?;
            let r = b[1] as char;
            let g = b[2] as char;
            let bl = b[3] as char;
            Some(NormalizedColor {
                hex_rgb: format!("#{r}{r}{g}{g}{bl}{bl}").to_ascii_uppercase(),
                alpha: f64::from(a_byte) / 255.0,
                is_none: false,
                unresolved_ref: None,
            })
        }
        6 => Some(NormalizedColor {
            hex_rgb: format!("#{}", hex.to_ascii_uppercase()),
            alpha: 1.0,
            is_none: false,
            unresolved_ref: None,
        }),
        8 => {
            let a_byte = u8::from_str_radix(&hex[0..2], 16).ok()?;
            Some(NormalizedColor {
                hex_rgb: format!("#{}", hex[2..8].to_ascii_uppercase()),
                alpha: f64::from(a_byte) / 255.0,
                is_none: false,
                unresolved_ref: None,
            })
        }
        _ => None,
    }
}

/// Parses CSS/SVG colors (`#RGB`, `#RRGGBB`, `#RRGGBBAA`, `rgb(...)`, `rgba(...)`, named colors).
pub fn parse_svg_color(raw: &str) -> NormalizedColor {
    let s = raw.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("none") || s.eq_ignore_ascii_case("transparent") {
        return NormalizedColor {
            hex_rgb: String::new(),
            alpha: 0.0,
            is_none: true,
            unresolved_ref: None,
        };
    }
    if s.eq_ignore_ascii_case("currentcolor") {
        return NormalizedColor {
            hex_rgb: "#000000".into(),
            alpha: 1.0,
            is_none: false,
            unresolved_ref: None,
        };
    }
    if let Some(hex) = s.strip_prefix('#')
        && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            match hex.len() {
                3 => {
                    let b = hex.as_bytes();
                    let (r, g, bl) = (b[0] as char, b[1] as char, b[2] as char);
                    return NormalizedColor {
                        hex_rgb: format!("#{r}{r}{g}{g}{bl}{bl}").to_ascii_uppercase(),
                        alpha: 1.0,
                        is_none: false,
                        unresolved_ref: None,
                    };
                }
                4 => {
                    let b = hex.as_bytes();
                    let (r, g, bl, a) = (b[0] as char, b[1] as char, b[2] as char, b[3] as char);
                    let a_byte = u8::from_str_radix(&format!("{a}{a}"), 16).unwrap_or(255);
                    return NormalizedColor {
                        hex_rgb: format!("#{r}{r}{g}{g}{bl}{bl}").to_ascii_uppercase(),
                        alpha: f64::from(a_byte) / 255.0,
                        is_none: false,
                        unresolved_ref: None,
                    };
                }
                6 => {
                    return NormalizedColor {
                        hex_rgb: format!("#{}", hex.to_ascii_uppercase()),
                        alpha: 1.0,
                        is_none: false,
                        unresolved_ref: None,
                    };
                }
                8 => {
                    let a_byte = u8::from_str_radix(&hex[6..8], 16).unwrap_or(255);
                    return NormalizedColor {
                        hex_rgb: format!("#{}", hex[0..6].to_ascii_uppercase()),
                        alpha: f64::from(a_byte) / 255.0,
                        is_none: false,
                        unresolved_ref: None,
                    };
                }
                _ => {}
            }
        }
    if let Some(inner) = strip_func_call(s, "rgb").or_else(|| strip_func_call(s, "rgba")) {
        let parts: Vec<&str> = inner
            .split([',', '/', ' '])
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect();
        if parts.len() >= 3 {
            let r = parse_rgb_channel(parts[0]).unwrap_or(0);
            let g = parse_rgb_channel(parts[1]).unwrap_or(0);
            let b = parse_rgb_channel(parts[2]).unwrap_or(0);
            let alpha = parts
                .get(3)
                .and_then(|v| parse_alpha_value(v))
                .unwrap_or(1.0);
            return NormalizedColor {
                hex_rgb: format!("#{r:02X}{g:02X}{b:02X}"),
                alpha,
                is_none: false,
                unresolved_ref: None,
            };
        }
    }
    if let Some(named) = css_named_color(s) {
        return NormalizedColor {
            hex_rgb: named.to_owned(),
            alpha: 1.0,
            is_none: false,
            unresolved_ref: None,
        };
    }
    NormalizedColor {
        hex_rgb: "#000000".into(),
        alpha: 1.0,
        is_none: false,
        unresolved_ref: Some(s.to_owned()),
    }
}

fn strip_func_call<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let lower = s.to_ascii_lowercase();
    let prefix = format!("{name}(");
    if lower.starts_with(&prefix) && s.ends_with(')') {
        Some(&s[prefix.len()..s.len() - 1])
    } else {
        None
    }
}

fn parse_rgb_channel(token: &str) -> Option<u8> {
    if let Some(pct) = token.strip_suffix('%') {
        let v: f64 = pct.trim().parse().ok()?;
        Some(((v.clamp(0.0, 100.0) / 100.0) * 255.0).round() as u8)
    } else {
        let v: f64 = token.trim().parse().ok()?;
        Some(v.clamp(0.0, 255.0).round() as u8)
    }
}

fn parse_alpha_value(token: &str) -> Option<f64> {
    if let Some(pct) = token.strip_suffix('%') {
        let v: f64 = pct.trim().parse().ok()?;
        Some((v / 100.0).clamp(0.0, 1.0))
    } else {
        let v: f64 = token.trim().parse().ok()?;
        Some(v.clamp(0.0, 1.0))
    }
}

fn css_named_color(name: &str) -> Option<&'static str> {
    match name.to_ascii_lowercase().as_str() {
        "black" => Some("#000000"),
        "white" => Some("#FFFFFF"),
        "red" => Some("#FF0000"),
        "green" => Some("#008000"),
        "lime" => Some("#00FF00"),
        "blue" => Some("#0000FF"),
        "yellow" => Some("#FFFF00"),
        "cyan" | "aqua" => Some("#00FFFF"),
        "magenta" | "fuchsia" => Some("#FF00FF"),
        "silver" => Some("#C0C0C0"),
        "gray" | "grey" => Some("#808080"),
        "maroon" => Some("#800000"),
        "olive" => Some("#808000"),
        "purple" => Some("#800080"),
        "teal" => Some("#008080"),
        "navy" => Some("#000080"),
        "orange" => Some("#FFA500"),
        "pink" => Some("#FFC0CB"),
        "brown" => Some("#A52A2A"),
        "coral" => Some("#FF7F50"),
        "gold" => Some("#FFD700"),
        "indigo" => Some("#4B0082"),
        "violet" => Some("#EE82EE"),
        "darkgray" | "darkgrey" => Some("#A9A9A9"),
        "lightgray" | "lightgrey" => Some("#D3D3D3"),
        _ => None,
    }
}

fn to_android_argb(hex_rgb: &str, alpha: f64) -> String {
    let clamped = alpha.clamp(0.0, 1.0);
    let clean = hex_rgb.trim().trim_start_matches('#').to_ascii_uppercase();
    if clean.len() != 6 {
        return format!("#{clean}");
    }
    if (clamped - 1.0).abs() < 0.002 {
        format!("#{clean}")
    } else {
        let a = (clamped * 255.0).round() as u8;
        format!("#{a:02X}{clean}")
    }
}

fn parse_dimension(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let stripped = s
        .strip_suffix("dip")
        .or_else(|| s.strip_suffix("dp"))
        .or_else(|| s.strip_suffix("px"))
        .or_else(|| s.strip_suffix("sp"))
        .or_else(|| s.strip_suffix("pt"))
        .or_else(|| s.strip_suffix("mm"))
        .or_else(|| s.strip_suffix("cm"))
        .or_else(|| s.strip_suffix("in"))
        .unwrap_or(s);
    stripped.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

fn fmt_num(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let rounded = (v * 10000.0).round() / 10000.0;
    let fixed = if rounded.abs() < 1e-9 { 0.0 } else { rounded };
    if (fixed - fixed.round()).abs() < 1e-6 {
        format!("{}", fixed.round() as i64)
    } else {
        let mut s = format!("{fixed:.4}");
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
        s
    }
}

fn escape_xml_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

fn read_attrs(e: &BytesStart<'_>) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for attr in e.attributes().flatten() {
        let key_bytes = attr.key.as_ref();
        let key = String::from_utf8_lossy(key_bytes).into_owned();
        if let Ok(val) = attr.unescape_value() {
            let v = val.into_owned();
            if let Some((_, local)) = key.split_once(':') {
                map.entry(local.to_owned()).or_insert_with(|| v.clone());
            }
            map.insert(key, v);
        }
    }
    map
}

fn attr_android<'a>(attrs: &'a HashMap<String, String>, name: &str) -> Option<&'a str> {
    let prefixed = format!("android:{name}");
    attrs
        .get(&prefixed)
        .or_else(|| attrs.get(name))
        .map(String::as_str)
}

fn local_tag_name(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw);
    s.rsplit_once(':')
        .map(|(_, local)| local.to_owned())
        .unwrap_or_else(|| s.into_owned())
}

// ---------------------------------------------------------------------------
// 1. Android VectorDrawable XML -> VectorDocument -> SVG
// ---------------------------------------------------------------------------

enum VdContainer {
    Root,
    Group(VectorGroup),
    Path(VectorPath),
    AaptAttr {
        target: String,
    },
    Gradient {
        target: String,
        kind: GradientKind,
        start_color: Option<String>,
        center_color: Option<String>,
        end_color: Option<String>,
        stops: Vec<GradientStop>,
    },
    Unknown,
}

/// Parses an Android `<vector>` XML string into a structured [`VectorDocument`].
pub fn parse_vector_drawable(xml: &str) -> Result<VectorDocument, VectorError> {
    let trimmed = xml.trim();
    if trimmed.is_empty() {
        return Err(VectorError::EmptyInput);
    }

    let mut reader = Reader::from_str(trimmed);
    reader.config_mut().trim_text(true);

    let mut doc: Option<VectorDocument> = None;
    let mut stack: Vec<VdContainer> = Vec::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                handle_vd_open(e, false, &mut doc, &mut stack)?;
            }
            Ok(Event::Empty(ref e)) => {
                handle_vd_open(e, true, &mut doc, &mut stack)?;
            }
            Ok(Event::End(_)) => {
                if let Some(popped) = stack.pop() {
                    finalize_vd_container(popped, &mut doc, &mut stack);
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => return Err(VectorError::MalformedXml(err.to_string())),
            _ => {}
        }
        buf.clear();
    }

    doc.ok_or(VectorError::EmptyInput)
}

fn handle_vd_open(
    e: &BytesStart<'_>,
    empty: bool,
    doc: &mut Option<VectorDocument>,
    stack: &mut Vec<VdContainer>,
) -> Result<(), VectorError> {
    let tag = local_tag_name(e.name().as_ref());
    let attrs = read_attrs(e);

    if doc.is_none() {
        if tag != "vector" {
            return Err(VectorError::NotVectorDrawable { root_tag: tag });
        }
        let mut warnings = Vec::new();
        let viewport_width = attr_android(&attrs, "viewportWidth")
            .and_then(parse_dimension)
            .filter(|v| *v > 0.0)
            .unwrap_or(24.0);
        let viewport_height = attr_android(&attrs, "viewportHeight")
            .and_then(parse_dimension)
            .filter(|v| *v > 0.0)
            .unwrap_or(24.0);
        let width = attr_android(&attrs, "width")
            .and_then(parse_dimension)
            .filter(|v| *v > 0.0)
            .unwrap_or(viewport_width);
        let height = attr_android(&attrs, "height")
            .and_then(parse_dimension)
            .filter(|v| *v > 0.0)
            .unwrap_or(viewport_height);
        let alpha = attr_android(&attrs, "alpha")
            .and_then(|s| s.trim().parse::<f64>().ok())
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        let tint = attr_android(&attrs, "tint").map(str::to_owned);
        if let Some(ref t) = tint {
            let c = parse_android_color(t);
            if let Some(uref) = c.unresolved_ref {
                warnings.push(format!("Unresolved tint reference: {uref}"));
            }
        }
        let auto_mirrored = attr_android(&attrs, "autoMirrored")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));

        *doc = Some(VectorDocument {
            width,
            height,
            viewport_width,
            viewport_height,
            alpha,
            tint,
            auto_mirrored,
            nodes: Vec::new(),
            warnings,
        });
        if !empty {
            stack.push(VdContainer::Root);
        }
        return Ok(());
    }

    match tag.as_str() {
        "group" => {
            let group = VectorGroup {
                name: attr_android(&attrs, "name").map(str::to_owned),
                rotation: attr_android(&attrs, "rotation")
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(0.0),
                pivot_x: attr_android(&attrs, "pivotX")
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(0.0),
                pivot_y: attr_android(&attrs, "pivotY")
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(0.0),
                scale_x: attr_android(&attrs, "scaleX")
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(1.0),
                scale_y: attr_android(&attrs, "scaleY")
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(1.0),
                translate_x: attr_android(&attrs, "translateX")
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(0.0),
                translate_y: attr_android(&attrs, "translateY")
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(0.0),
                children: Vec::new(),
            };
            if empty {
                push_vd_node(VectorNode::Group(group), doc, stack);
            } else {
                stack.push(VdContainer::Group(group));
            }
        }
        "path" => {
            let path = VectorPath {
                name: attr_android(&attrs, "name").map(str::to_owned),
                path_data: attr_android(&attrs, "pathData")
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                fill_color: attr_android(&attrs, "fillColor").map(str::to_owned),
                fill_alpha: attr_android(&attrs, "fillAlpha")
                    .and_then(|s| s.trim().parse::<f64>().ok())
                    .unwrap_or(1.0)
                    .clamp(0.0, 1.0),
                stroke_color: attr_android(&attrs, "strokeColor").map(str::to_owned),
                stroke_width: attr_android(&attrs, "strokeWidth")
                    .and_then(parse_dimension)
                    .unwrap_or(0.0),
                stroke_alpha: attr_android(&attrs, "strokeAlpha")
                    .and_then(|s| s.trim().parse::<f64>().ok())
                    .unwrap_or(1.0)
                    .clamp(0.0, 1.0),
                stroke_line_cap: attr_android(&attrs, "strokeLineCap").map(str::to_owned),
                stroke_line_join: attr_android(&attrs, "strokeLineJoin").map(str::to_owned),
                stroke_miter_limit: attr_android(&attrs, "strokeMiterLimit")
                    .and_then(|s| s.trim().parse().ok()),
                fill_type: attr_android(&attrs, "fillType").map(str::to_owned),
                trim_path_start: attr_android(&attrs, "trimPathStart")
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(0.0),
                trim_path_end: attr_android(&attrs, "trimPathEnd")
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(1.0),
                trim_path_offset: attr_android(&attrs, "trimPathOffset")
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(0.0),
                ..VectorPath::default()
            };
            if let Some(d) = doc.as_mut() {
                if let Some(ref fc) = path.fill_color
                    && let Some(uref) = parse_android_color(fc).unresolved_ref {
                        d.warnings
                            .push(format!("Unresolved fillColor reference: {uref}"));
                    }
                if let Some(ref sc) = path.stroke_color
                    && let Some(uref) = parse_android_color(sc).unresolved_ref {
                        d.warnings
                            .push(format!("Unresolved strokeColor reference: {uref}"));
                    }
            }
            if path.path_data.is_empty()
                && let Some(d) = doc.as_mut() {
                    d.warnings.push("<path> missing android:pathData".into());
                }
            if empty {
                push_vd_node(VectorNode::Path(Box::new(path)), doc, stack);
            } else {
                stack.push(VdContainer::Path(path));
            }
        }
        "clip-path" => {
            let clip = VectorClipPath {
                name: attr_android(&attrs, "name").map(str::to_owned),
                path_data: attr_android(&attrs, "pathData")
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
            };
            push_vd_node(VectorNode::ClipPath(clip), doc, stack);
            if !empty {
                stack.push(VdContainer::Unknown);
            }
        }
        "attr" => {
            let target = attrs.get("name").cloned().unwrap_or_default();
            if !empty {
                stack.push(VdContainer::AaptAttr { target });
            }
        }
        "gradient" => {
            let target = match stack.last() {
                Some(VdContainer::AaptAttr { target }) => target.clone(),
                _ => "android:fillColor".into(),
            };
            let gtype = attr_android(&attrs, "type").unwrap_or("linear");
            let kind = if gtype.eq_ignore_ascii_case("radial") {
                GradientKind::Radial {
                    center_x: attr_android(&attrs, "centerX")
                        .and_then(|s| s.trim().parse().ok())
                        .unwrap_or(0.0),
                    center_y: attr_android(&attrs, "centerY")
                        .and_then(|s| s.trim().parse().ok())
                        .unwrap_or(0.0),
                    radius: attr_android(&attrs, "gradientRadius")
                        .and_then(|s| s.trim().parse().ok())
                        .unwrap_or(12.0),
                }
            } else {
                if gtype.eq_ignore_ascii_case("sweep")
                    && let Some(d) = doc.as_mut() {
                        d.warnings.push(
                            "Sweep gradients are approximated as linear gradients in SVG".into(),
                        );
                    }
                GradientKind::Linear {
                    start_x: attr_android(&attrs, "startX")
                        .and_then(|s| s.trim().parse().ok())
                        .unwrap_or(0.0),
                    start_y: attr_android(&attrs, "startY")
                        .and_then(|s| s.trim().parse().ok())
                        .unwrap_or(0.0),
                    end_x: attr_android(&attrs, "endX")
                        .and_then(|s| s.trim().parse().ok())
                        .unwrap_or(24.0),
                    end_y: attr_android(&attrs, "endY")
                        .and_then(|s| s.trim().parse().ok())
                        .unwrap_or(24.0),
                }
            };
            let grad = VdContainer::Gradient {
                target,
                kind,
                start_color: attr_android(&attrs, "startColor").map(str::to_owned),
                center_color: attr_android(&attrs, "centerColor").map(str::to_owned),
                end_color: attr_android(&attrs, "endColor").map(str::to_owned),
                stops: Vec::new(),
            };
            if empty {
                finalize_vd_container(grad, doc, stack);
            } else {
                stack.push(grad);
            }
        }
        "item" => {
            if let Some(VdContainer::Gradient { stops, .. }) = stack.last_mut()
                && let Some(color) = attr_android(&attrs, "color") {
                    let offset = attr_android(&attrs, "offset")
                        .and_then(|s| s.trim().parse::<f64>().ok())
                        .unwrap_or(0.0)
                        .clamp(0.0, 1.0);
                    stops.push(GradientStop {
                        offset,
                        color: color.to_owned(),
                    });
                }
            if !empty {
                stack.push(VdContainer::Unknown);
            }
        }
        other => {
            if let Some(d) = doc.as_mut() {
                d.warnings.push(format!("Ignored unsupported tag <{other}>"));
            }
            if !empty {
                stack.push(VdContainer::Unknown);
            }
        }
    }
    Ok(())
}

fn finalize_vd_container(
    container: VdContainer,
    doc: &mut Option<VectorDocument>,
    stack: &mut [VdContainer],
) {
    match container {
        VdContainer::Group(group) => push_vd_node(VectorNode::Group(group), doc, stack),
        VdContainer::Path(path) => push_vd_node(VectorNode::Path(Box::new(path)), doc, stack),
        VdContainer::Gradient {
            target,
            kind,
            start_color,
            center_color,
            end_color,
            mut stops,
        } => {
            if stops.is_empty() {
                if let Some(sc) = start_color {
                    stops.push(GradientStop {
                        offset: 0.0,
                        color: sc,
                    });
                }
                if let Some(cc) = center_color {
                    stops.push(GradientStop {
                        offset: 0.5,
                        color: cc,
                    });
                }
                if let Some(ec) = end_color {
                    stops.push(GradientStop {
                        offset: 1.0,
                        color: ec,
                    });
                }
            }
            let gradient = VectorGradient { kind, stops };
            for parent in stack.iter_mut().rev() {
                if let VdContainer::Path(path) = parent {
                    if target.ends_with("strokeColor") {
                        path.stroke_gradient = Some(gradient);
                    } else {
                        path.fill_gradient = Some(gradient);
                    }
                    break;
                }
            }
        }
        VdContainer::Root | VdContainer::AaptAttr { .. } | VdContainer::Unknown => {}
    }
}

fn push_vd_node(node: VectorNode, doc: &mut Option<VectorDocument>, stack: &mut [VdContainer]) {
    for parent in stack.iter_mut().rev() {
        if let VdContainer::Group(group) = parent {
            group.children.push(node);
            return;
        }
    }
    if let Some(d) = doc.as_mut() {
        d.nodes.push(node);
    }
}

/// Serializes a [`VectorDocument`] into standalone, standards-compliant SVG XML.
pub fn vector_to_svg(doc: &VectorDocument) -> String {
    let mut defs = String::new();
    let mut body = String::new();
    let mut id_counter: usize = 0;

    render_svg_nodes(&doc.nodes, 1, &mut defs, &mut body, &mut id_counter);

    let mut out = String::new();
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\"{}>",
        fmt_num(doc.width),
        fmt_num(doc.height),
        fmt_num(doc.viewport_width),
        fmt_num(doc.viewport_height),
        if (doc.alpha - 1.0).abs() > 0.001 {
            format!(" opacity=\"{}\"", fmt_num(doc.alpha))
        } else {
            String::new()
        }
    );
    if !defs.is_empty() {
        out.push_str("  <defs>\n");
        out.push_str(&defs);
        out.push_str("  </defs>\n");
    }
    out.push_str(&body);
    out.push_str("</svg>\n");
    out
}

fn render_svg_nodes(
    nodes: &[VectorNode],
    depth: usize,
    defs: &mut String,
    body: &mut String,
    id_counter: &mut usize,
) {
    let indent = "  ".repeat(depth);
    let mut active_clip_id: Option<String> = None;

    for node in nodes {
        match node {
            VectorNode::ClipPath(clip) => {
                if !clip.path_data.is_empty() {
                    *id_counter += 1;
                    let clip_id = format!("clip_{id_counter}");
                    let _ = writeln!(
                        defs,
                        "    <clipPath id=\"{clip_id}\"><path d=\"{}\"/></clipPath>",
                        escape_xml_attr(&clip.path_data)
                    );
                    active_clip_id = Some(clip_id);
                }
            }
            VectorNode::Group(group) => {
                let mut attrs = String::new();
                if let Some(ref name) = group.name {
                    let _ = write!(attrs, " id=\"{}\"", escape_xml_attr(name));
                }
                let transform = build_svg_group_transform(group);
                if !transform.is_empty() {
                    let _ = write!(attrs, " transform=\"{transform}\"");
                }
                if let Some(ref clip_id) = active_clip_id {
                    let _ = write!(attrs, " clip-path=\"url(#{clip_id})\"");
                }
                let _ = writeln!(body, "{indent}<g{attrs}>");
                render_svg_nodes(&group.children, depth + 1, defs, body, id_counter);
                let _ = writeln!(body, "{indent}</g>");
            }
            VectorNode::Path(path) => {
                let mut attrs = String::new();
                if let Some(ref name) = path.name {
                    let _ = write!(attrs, " id=\"{}\"", escape_xml_attr(name));
                }
                let _ = write!(attrs, " d=\"{}\"", escape_xml_attr(&path.path_data));

                if let Some(ref grad) = path.fill_gradient {
                    *id_counter += 1;
                    let gid = format!("grad_{id_counter}");
                    write_svg_gradient(&gid, grad, defs);
                    let _ = write!(attrs, " fill=\"url(#{gid})\"");
                    if (path.fill_alpha - 1.0).abs() > 0.001 {
                        let _ = write!(attrs, " fill-opacity=\"{}\"", fmt_num(path.fill_alpha));
                    }
                } else if let Some(ref fc) = path.fill_color {
                    let c = parse_android_color(fc);
                    if c.is_none {
                        attrs.push_str(" fill=\"none\"");
                    } else {
                        let _ = write!(attrs, " fill=\"{}\"", c.hex_rgb);
                        let combined = (c.alpha * path.fill_alpha).clamp(0.0, 1.0);
                        if (combined - 1.0).abs() > 0.001 {
                            let _ = write!(attrs, " fill-opacity=\"{}\"", fmt_num(combined));
                        }
                    }
                } else {
                    attrs.push_str(" fill=\"none\"");
                }

                if let Some(ref ft) = path.fill_type
                    && ft.eq_ignore_ascii_case("evenOdd") {
                        attrs.push_str(" fill-rule=\"evenodd\"");
                    }

                if let Some(ref grad) = path.stroke_gradient {
                    *id_counter += 1;
                    let gid = format!("grad_{id_counter}");
                    write_svg_gradient(&gid, grad, defs);
                    let _ = write!(attrs, " stroke=\"url(#{gid})\"");
                } else if let Some(ref sc) = path.stroke_color {
                    let c = parse_android_color(sc);
                    if !c.is_none {
                        let _ = write!(attrs, " stroke=\"{}\"", c.hex_rgb);
                        let combined = (c.alpha * path.stroke_alpha).clamp(0.0, 1.0);
                        if (combined - 1.0).abs() > 0.001 {
                            let _ = write!(attrs, " stroke-opacity=\"{}\"", fmt_num(combined));
                        }
                    }
                }
                if path.stroke_width > 0.0 {
                    let _ = write!(attrs, " stroke-width=\"{}\"", fmt_num(path.stroke_width));
                }
                if let Some(ref cap) = path.stroke_line_cap {
                    let _ = write!(attrs, " stroke-linecap=\"{}\"", escape_xml_attr(cap));
                }
                if let Some(ref join) = path.stroke_line_join {
                    let _ = write!(attrs, " stroke-linejoin=\"{}\"", escape_xml_attr(join));
                }
                if let Some(miter) = path.stroke_miter_limit {
                    let _ = write!(attrs, " stroke-miterlimit=\"{}\"", fmt_num(miter));
                }

                let has_trim = path.trim_path_start.abs() > 1e-6
                    || (path.trim_path_end - 1.0).abs() > 1e-6
                    || path.trim_path_offset.abs() > 1e-6;
                if has_trim {
                    let len = (path.trim_path_end - path.trim_path_start).abs().min(1.0);
                    let gap = (1.0 - len).max(0.0);
                    let offset = -((path.trim_path_start + path.trim_path_offset).rem_euclid(1.0));
                    let _ = write!(
                        attrs,
                        " pathLength=\"1\" stroke-dasharray=\"{} {}\" stroke-dashoffset=\"{}\"",
                        fmt_num(len),
                        fmt_num(gap),
                        fmt_num(offset)
                    );
                }

                if let Some(ref clip_id) = active_clip_id {
                    let _ = write!(attrs, " clip-path=\"url(#{clip_id})\"");
                }

                let _ = writeln!(body, "{indent}<path{attrs}/>");
            }
        }
    }
}

fn build_svg_group_transform(g: &VectorGroup) -> String {
    let mut parts = Vec::new();
    if g.translate_x.abs() > 1e-6 || g.translate_y.abs() > 1e-6 {
        parts.push(format!(
            "translate({} {})",
            fmt_num(g.translate_x),
            fmt_num(g.translate_y)
        ));
    }
    let has_pivot = g.pivot_x.abs() > 1e-6 || g.pivot_y.abs() > 1e-6;
    let has_rot = g.rotation.abs() > 1e-6;
    let has_scale = (g.scale_x - 1.0).abs() > 1e-6 || (g.scale_y - 1.0).abs() > 1e-6;

    if has_pivot && (has_rot || has_scale) {
        parts.push(format!(
            "translate({} {})",
            fmt_num(g.pivot_x),
            fmt_num(g.pivot_y)
        ));
    }
    if has_rot {
        parts.push(format!("rotate({})", fmt_num(g.rotation)));
    }
    if has_scale {
        parts.push(format!("scale({} {})", fmt_num(g.scale_x), fmt_num(g.scale_y)));
    }
    if has_pivot && (has_rot || has_scale) {
        parts.push(format!(
            "translate({} {})",
            fmt_num(-g.pivot_x),
            fmt_num(-g.pivot_y)
        ));
    }
    parts.join(" ")
}

fn write_svg_gradient(id: &str, grad: &VectorGradient, defs: &mut String) {
    match grad.kind {
        GradientKind::Linear {
            start_x,
            start_y,
            end_x,
            end_y,
        } => {
            let _ = writeln!(
                defs,
                "    <linearGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\">",
                fmt_num(start_x),
                fmt_num(start_y),
                fmt_num(end_x),
                fmt_num(end_y)
            );
            write_svg_stops(&grad.stops, defs);
            defs.push_str("    </linearGradient>\n");
        }
        GradientKind::Radial {
            center_x,
            center_y,
            radius,
        } => {
            let _ = writeln!(
                defs,
                "    <radialGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" cx=\"{}\" cy=\"{}\" r=\"{}\">",
                fmt_num(center_x),
                fmt_num(center_y),
                fmt_num(radius)
            );
            write_svg_stops(&grad.stops, defs);
            defs.push_str("    </radialGradient>\n");
        }
    }
}

fn write_svg_stops(stops: &[GradientStop], defs: &mut String) {
    for stop in stops {
        let c = parse_android_color(&stop.color);
        let color_hex = if c.is_none {
            "#000000".to_owned()
        } else {
            c.hex_rgb
        };
        let opacity_attr = if (c.alpha - 1.0).abs() > 0.001 {
            format!(" stop-opacity=\"{}\"", fmt_num(c.alpha))
        } else {
            String::new()
        };
        let _ = writeln!(
            defs,
            "      <stop offset=\"{}\" stop-color=\"{color_hex}\"{opacity_attr}/>",
            fmt_num(stop.offset)
        );
    }
}

// ---------------------------------------------------------------------------
// 2. SVG -> VectorDocument -> Android VectorDrawable XML
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct SvgPaintState {
    fill: Option<String>,
    fill_opacity: f64,
    fill_rule: Option<String>,
    stroke: Option<String>,
    stroke_width: f64,
    stroke_opacity: f64,
    stroke_linecap: Option<String>,
    stroke_linejoin: Option<String>,
    stroke_miterlimit: Option<f64>,
    opacity: f64,
}

impl Default for SvgPaintState {
    fn default() -> Self {
        Self {
            fill: Some("#000000".into()),
            fill_opacity: 1.0,
            fill_rule: None,
            stroke: None,
            stroke_width: 1.0,
            stroke_opacity: 1.0,
            stroke_linecap: None,
            stroke_linejoin: None,
            stroke_miterlimit: None,
            opacity: 1.0,
        }
    }
}

enum SvgFrame {
    Root {
        paint: SvgPaintState,
    },
    Group {
        paint: SvgPaintState,
        /// Nested transform groups (outermost first); popped in reverse on close.
        groups: Vec<VectorGroup>,
        nodes: Vec<VectorNode>,
    },
    Defs,
    LinearGradient {
        id: String,
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        stops: Vec<GradientStop>,
    },
    RadialGradient {
        id: String,
        cx: f64,
        cy: f64,
        r: f64,
        stops: Vec<GradientStop>,
    },
    ClipPath {
        id: String,
        path_data: Option<String>,
    },
    Skip,
}

/// Parses a standard SVG XML string into a [`VectorDocument`].
pub fn parse_svg(svg: &str) -> Result<VectorDocument, VectorError> {
    let trimmed = svg.trim();
    if trimmed.is_empty() {
        return Err(VectorError::EmptyInput);
    }

    let mut reader = Reader::from_str(trimmed);
    reader.config_mut().trim_text(true);

    let mut doc: Option<VectorDocument> = None;
    let mut viewbox_offset: Option<(f64, f64)> = None;
    let mut stack: Vec<SvgFrame> = Vec::new();
    let mut gradients: HashMap<String, VectorGradient> = HashMap::new();
    let mut clip_paths: HashMap<String, String> = HashMap::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                handle_svg_open(
                    e,
                    false,
                    &mut doc,
                    &mut viewbox_offset,
                    &mut stack,
                    &mut gradients,
                    &mut clip_paths,
                )?;
            }
            Ok(Event::Empty(ref e)) => {
                handle_svg_open(
                    e,
                    true,
                    &mut doc,
                    &mut viewbox_offset,
                    &mut stack,
                    &mut gradients,
                    &mut clip_paths,
                )?;
            }
            Ok(Event::End(_)) => {
                if let Some(frame) = stack.pop() {
                    finalize_svg_frame(frame, &mut doc, &mut stack, &mut gradients, &mut clip_paths);
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => return Err(VectorError::MalformedXml(err.to_string())),
            _ => {}
        }
        buf.clear();
    }

    let mut result = doc.ok_or(VectorError::EmptyInput)?;
    if let Some((min_x, min_y)) = viewbox_offset
        && (min_x.abs() > 1e-6 || min_y.abs() > 1e-6) {
            let old_nodes = std::mem::take(&mut result.nodes);
            result.nodes.push(VectorNode::Group(VectorGroup {
                translate_x: -min_x,
                translate_y: -min_y,
                children: old_nodes,
                ..VectorGroup::default()
            }));
        }
    Ok(result)
}

fn handle_svg_open(
    e: &BytesStart<'_>,
    empty: bool,
    doc: &mut Option<VectorDocument>,
    viewbox_offset: &mut Option<(f64, f64)>,
    stack: &mut Vec<SvgFrame>,
    gradients: &mut HashMap<String, VectorGradient>,
    clip_paths: &mut HashMap<String, String>,
) -> Result<(), VectorError> {
    let tag = local_tag_name(e.name().as_ref());
    let mut attrs = read_attrs(e);
    if let Some(style) = attrs.get("style").cloned() {
        merge_inline_style(&style, &mut attrs);
    }

    if doc.is_none() {
        if !tag.eq_ignore_ascii_case("svg") {
            return Err(VectorError::NotSvg { root_tag: tag });
        }
        let vb = attrs.get("viewBox").and_then(|s| parse_viewbox(s));
        let attr_w = attrs.get("width").and_then(|s| parse_dimension(s));
        let attr_h = attrs.get("height").and_then(|s| parse_dimension(s));
        let (min_x, min_y, vb_w, vb_h) = match vb {
            Some((x, y, w, h)) if w > 0.0 && h > 0.0 => (x, y, w, h),
            _ => (0.0, 0.0, attr_w.unwrap_or(24.0), attr_h.unwrap_or(24.0)),
        };
        *viewbox_offset = Some((min_x, min_y));
        let width = attr_w.filter(|v| *v > 0.0).unwrap_or(vb_w);
        let height = attr_h.filter(|v| *v > 0.0).unwrap_or(vb_h);
        let alpha = attrs
            .get("opacity")
            .and_then(|s| parse_alpha_value(s))
            .unwrap_or(1.0);

        let root_paint = apply_svg_paint(&SvgPaintState::default(), &attrs);
        *doc = Some(VectorDocument {
            width,
            height,
            viewport_width: vb_w,
            viewport_height: vb_h,
            alpha,
            tint: None,
            auto_mirrored: false,
            nodes: Vec::new(),
            warnings: Vec::new(),
        });
        if !empty {
            stack.push(SvgFrame::Root { paint: root_paint });
        }
        return Ok(());
    }

    if matches!(stack.last(), Some(SvgFrame::Skip)) {
        if !empty {
            stack.push(SvgFrame::Skip);
        }
        return Ok(());
    }

    // Inside <defs> / <linearGradient> / <radialGradient> / <clipPath>
    match stack.last_mut() {
        Some(SvgFrame::LinearGradient { stops, .. })
        | Some(SvgFrame::RadialGradient { stops, .. }) => {
            if tag.eq_ignore_ascii_case("stop") {
                let offset = attrs
                    .get("offset")
                    .and_then(|s| parse_alpha_value(s))
                    .unwrap_or(0.0);
                let stop_color = attrs
                    .get("stop-color")
                    .map(|s| parse_svg_color(s))
                    .unwrap_or(NormalizedColor {
                        hex_rgb: "#000000".into(),
                        alpha: 1.0,
                        is_none: false,
                        unresolved_ref: None,
                    });
                let stop_opacity = attrs
                    .get("stop-opacity")
                    .and_then(|s| parse_alpha_value(s))
                    .unwrap_or(1.0);
                let combined_alpha = (stop_color.alpha * stop_opacity).clamp(0.0, 1.0);
                let hex = if stop_color.is_none {
                    "#000000".into()
                } else {
                    stop_color.hex_rgb
                };
                stops.push(GradientStop {
                    offset,
                    color: to_android_argb(&hex, combined_alpha),
                });
            }
            if !empty {
                stack.push(SvgFrame::Skip);
            }
            return Ok(());
        }
        Some(SvgFrame::ClipPath { path_data, .. }) => {
            if path_data.is_none()
                && let Some(d) = svg_shape_to_path(&tag, &attrs) {
                    *path_data = Some(d);
                }
            if !empty {
                stack.push(SvgFrame::Skip);
            }
            return Ok(());
        }
        Some(SvgFrame::Defs) => {
            let vw = doc.as_ref().map(|d| d.viewport_width).unwrap_or(24.0);
            let vh = doc.as_ref().map(|d| d.viewport_height).unwrap_or(24.0);
            if tag.eq_ignore_ascii_case("linearGradient") {
                let id = attrs.get("id").cloned().unwrap_or_default();
                let x1 = parse_grad_coord(attrs.get("x1"), vw, 0.0);
                let y1 = parse_grad_coord(attrs.get("y1"), vh, 0.0);
                let x2 = parse_grad_coord(attrs.get("x2"), vw, vw);
                let y2 = parse_grad_coord(attrs.get("y2"), vh, 0.0);
                let frame = SvgFrame::LinearGradient {
                    id,
                    x1,
                    y1,
                    x2,
                    y2,
                    stops: Vec::new(),
                };
                if empty {
                    finalize_svg_frame(frame, doc, stack, gradients, clip_paths);
                } else {
                    stack.push(frame);
                }
            } else if tag.eq_ignore_ascii_case("radialGradient") {
                let id = attrs.get("id").cloned().unwrap_or_default();
                let cx = parse_grad_coord(attrs.get("cx"), vw, vw * 0.5);
                let cy = parse_grad_coord(attrs.get("cy"), vh, vh * 0.5);
                let r = parse_grad_coord(attrs.get("r"), vw.max(vh), vw.max(vh) * 0.5);
                let frame = SvgFrame::RadialGradient {
                    id,
                    cx,
                    cy,
                    r,
                    stops: Vec::new(),
                };
                if empty {
                    finalize_svg_frame(frame, doc, stack, gradients, clip_paths);
                } else {
                    stack.push(frame);
                }
            } else if tag.eq_ignore_ascii_case("clipPath") {
                let id = attrs.get("id").cloned().unwrap_or_default();
                if !empty {
                    stack.push(SvgFrame::ClipPath {
                        id,
                        path_data: None,
                    });
                }
            } else if !empty {
                stack.push(SvgFrame::Skip);
            }
            return Ok(());
        }
        _ => {}
    }

    let parent_paint = current_svg_paint(stack);
    match tag.to_ascii_lowercase().as_str() {
        "defs" => {
            if !empty {
                stack.push(SvgFrame::Defs);
            }
        }
        "g" => {
            let paint = apply_svg_paint(&parent_paint, &attrs);
            let mut warnings_local = Vec::new();
            let mut groups = attrs
                .get("transform")
                .map(|t| parse_svg_transforms(t, &mut warnings_local))
                .unwrap_or_default();
            if let Some(d) = doc.as_mut() {
                d.warnings.extend(warnings_local);
            }
            if let Some(id) = attrs.get("id") {
                if let Some(first) = groups.first_mut() {
                    first.name = Some(id.clone());
                } else {
                    groups.push(VectorGroup {
                        name: Some(id.clone()),
                        ..VectorGroup::default()
                    });
                }
            }
            let mut nodes = Vec::new();
            if let Some(clip_id) = attrs.get("clip-path").and_then(|v| extract_url_id(v))
                && let Some(pd) = clip_paths.get(clip_id) {
                    if groups.is_empty() {
                        groups.push(VectorGroup::default());
                    }
                    nodes.push(VectorNode::ClipPath(VectorClipPath {
                        name: Some(clip_id.to_owned()),
                        path_data: pd.clone(),
                    }));
                }
            if empty {
                finalize_svg_frame(
                    SvgFrame::Group {
                        paint,
                        groups,
                        nodes,
                    },
                    doc,
                    stack,
                    gradients,
                    clip_paths,
                );
            } else {
                stack.push(SvgFrame::Group {
                    paint,
                    groups,
                    nodes,
                });
            }
        }
        "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" => {
            let paint = apply_svg_paint(&parent_paint, &attrs);
            if let Some(path_data) = svg_shape_to_path(&tag, &attrs) {
                let is_line = tag.eq_ignore_ascii_case("line");
                let vpath = build_vector_path_from_svg(
                    &path_data,
                    attrs.get("id").cloned(),
                    &paint,
                    is_line,
                    gradients,
                    doc.as_mut(),
                );
                let mut tw = Vec::new();
                let elem_groups = attrs
                    .get("transform")
                    .map(|t| parse_svg_transforms(t, &mut tw))
                    .unwrap_or_default();
                if let Some(d) = doc.as_mut() {
                    d.warnings.extend(tw);
                }

                let clip_node = attrs
                    .get("clip-path")
                    .and_then(|v| extract_url_id(v))
                    .and_then(|cid| clip_paths.get(cid).map(|pd| (cid.to_owned(), pd.clone())));

                let mut wrapped: VectorNode = VectorNode::Path(Box::new(vpath));
                if let Some((cid, pd)) = clip_node {
                    wrapped = VectorNode::Group(VectorGroup {
                        children: vec![
                            VectorNode::ClipPath(VectorClipPath {
                                name: Some(cid),
                                path_data: pd,
                            }),
                            wrapped,
                        ],
                        ..VectorGroup::default()
                    });
                }
                for mut g in elem_groups.into_iter().rev() {
                    g.children.push(wrapped);
                    wrapped = VectorNode::Group(g);
                }
                push_svg_node(wrapped, doc, stack);
            }
            if !empty {
                stack.push(SvgFrame::Skip);
            }
        }
        "title" | "desc" | "metadata" => {
            if !empty {
                stack.push(SvgFrame::Skip);
            }
        }
        "style" | "text" | "filter" | "image" | "use" | "mask" => {
            if let Some(d) = doc.as_mut() {
                d.warnings.push(format!(
                    "SVG <{tag}> is not supported by Android VectorDrawable and was skipped"
                ));
            }
            if !empty {
                stack.push(SvgFrame::Skip);
            }
        }
        other => {
            if let Some(d) = doc.as_mut() {
                d.warnings
                    .push(format!("Ignored unsupported SVG element <{other}>"));
            }
            if !empty {
                stack.push(SvgFrame::Skip);
            }
        }
    }

    Ok(())
}

fn finalize_svg_frame(
    frame: SvgFrame,
    doc: &mut Option<VectorDocument>,
    stack: &mut [SvgFrame],
    gradients: &mut HashMap<String, VectorGradient>,
    clip_paths: &mut HashMap<String, String>,
) {
    match frame {
        SvgFrame::Group { groups, nodes, .. } => {
            if groups.is_empty() {
                for n in nodes {
                    push_svg_node(n, doc, stack);
                }
            } else {
                let mut current_children = nodes;
                for mut g in groups.into_iter().rev() {
                    g.children = current_children;
                    current_children = vec![VectorNode::Group(g)];
                }
                for n in current_children {
                    push_svg_node(n, doc, stack);
                }
            }
        }
        SvgFrame::LinearGradient {
            id,
            x1,
            y1,
            x2,
            y2,
            stops,
        } => {
            if !id.is_empty() && !stops.is_empty() {
                gradients.insert(
                    id,
                    VectorGradient {
                        kind: GradientKind::Linear {
                            start_x: x1,
                            start_y: y1,
                            end_x: x2,
                            end_y: y2,
                        },
                        stops,
                    },
                );
            }
        }
        SvgFrame::RadialGradient {
            id,
            cx,
            cy,
            r,
            stops,
        } => {
            if !id.is_empty() && !stops.is_empty() {
                gradients.insert(
                    id,
                    VectorGradient {
                        kind: GradientKind::Radial {
                            center_x: cx,
                            center_y: cy,
                            radius: r,
                        },
                        stops,
                    },
                );
            }
        }
        SvgFrame::ClipPath { id, path_data } => {
            if !id.is_empty()
                && let Some(pd) = path_data {
                    clip_paths.insert(id, pd);
                }
        }
        SvgFrame::Root { .. } | SvgFrame::Defs | SvgFrame::Skip => {}
    }
}

fn current_svg_paint(stack: &[SvgFrame]) -> SvgPaintState {
    for frame in stack.iter().rev() {
        match frame {
            SvgFrame::Group { paint, .. } | SvgFrame::Root { paint } => return paint.clone(),
            _ => {}
        }
    }
    SvgPaintState::default()
}

fn push_svg_node(node: VectorNode, doc: &mut Option<VectorDocument>, stack: &mut [SvgFrame]) {
    for frame in stack.iter_mut().rev() {
        if let SvgFrame::Group { nodes, .. } = frame {
            nodes.push(node);
            return;
        }
    }
    if let Some(d) = doc.as_mut() {
        d.nodes.push(node);
    }
}

fn merge_inline_style(style: &str, attrs: &mut HashMap<String, String>) {
    for decl in style.split(';') {
        if let Some((k, v)) = decl.split_once(':') {
            let key = k.trim();
            let val = v.trim();
            if !key.is_empty() && !val.is_empty() {
                attrs.insert(key.to_owned(), val.to_owned());
            }
        }
    }
}

fn apply_svg_paint(parent: &SvgPaintState, attrs: &HashMap<String, String>) -> SvgPaintState {
    let mut next = parent.clone();
    if let Some(fill) = attrs.get("fill") {
        next.fill = Some(fill.clone());
    }
    if let Some(fo) = attrs.get("fill-opacity").and_then(|s| parse_alpha_value(s)) {
        next.fill_opacity = fo;
    }
    if let Some(fr) = attrs.get("fill-rule") {
        next.fill_rule = Some(fr.clone());
    }
    if let Some(stroke) = attrs.get("stroke") {
        next.stroke = Some(stroke.clone());
    }
    if let Some(sw) = attrs.get("stroke-width").and_then(|s| parse_dimension(s)) {
        next.stroke_width = sw;
    }
    if let Some(so) = attrs
        .get("stroke-opacity")
        .and_then(|s| parse_alpha_value(s))
    {
        next.stroke_opacity = so;
    }
    if let Some(cap) = attrs.get("stroke-linecap") {
        next.stroke_linecap = Some(cap.clone());
    }
    if let Some(join) = attrs.get("stroke-linejoin") {
        next.stroke_linejoin = Some(join.clone());
    }
    if let Some(ml) = attrs
        .get("stroke-miterlimit")
        .and_then(|s| s.trim().parse::<f64>().ok())
    {
        next.stroke_miterlimit = Some(ml);
    }
    if let Some(op) = attrs.get("opacity").and_then(|s| parse_alpha_value(s)) {
        next.opacity = (next.opacity * op).clamp(0.0, 1.0);
    }
    next
}

fn build_vector_path_from_svg(
    path_data: &str,
    name: Option<String>,
    paint: &SvgPaintState,
    is_line: bool,
    gradients: &HashMap<String, VectorGradient>,
    doc: Option<&mut VectorDocument>,
) -> VectorPath {
    let mut path = VectorPath {
        name,
        path_data: path_data.to_owned(),
        ..VectorPath::default()
    };
    let mut warnings = Vec::new();

    if !is_line
        && let Some(ref fill_raw) = paint.fill {
            if let Some(url_id) = extract_url_id(fill_raw) {
                if let Some(grad) = gradients.get(url_id) {
                    path.fill_gradient = Some(grad.clone());
                    path.fill_alpha = (paint.fill_opacity * paint.opacity).clamp(0.0, 1.0);
                } else {
                    warnings.push(format!("Unresolved SVG fill gradient url(#{url_id})"));
                }
            } else {
                let c = parse_svg_color(fill_raw);
                if !c.is_none {
                    let combined_alpha = (c.alpha * paint.fill_opacity * paint.opacity).clamp(0.0, 1.0);
                    path.fill_color = Some(c.hex_rgb);
                    path.fill_alpha = combined_alpha;
                }
            }
        }

    if let Some(ref fr) = paint.fill_rule
        && fr.trim().eq_ignore_ascii_case("evenodd") {
            path.fill_type = Some("evenOdd".into());
        }

    if let Some(ref stroke_raw) = paint.stroke {
        if let Some(url_id) = extract_url_id(stroke_raw) {
            if let Some(grad) = gradients.get(url_id) {
                path.stroke_gradient = Some(grad.clone());
                path.stroke_width = paint.stroke_width;
                path.stroke_alpha = (paint.stroke_opacity * paint.opacity).clamp(0.0, 1.0);
            } else {
                warnings.push(format!("Unresolved SVG stroke gradient url(#{url_id})"));
            }
        } else {
            let c = parse_svg_color(stroke_raw);
            if !c.is_none {
                let combined_alpha =
                    (c.alpha * paint.stroke_opacity * paint.opacity).clamp(0.0, 1.0);
                path.stroke_color = Some(c.hex_rgb);
                path.stroke_width = paint.stroke_width;
                path.stroke_alpha = combined_alpha;
            }
        }
    }

    if path.stroke_color.is_some() || path.stroke_gradient.is_some() {
        path.stroke_line_cap = paint
            .stroke_linecap
            .as_deref()
            .filter(|v| matches!(v.to_ascii_lowercase().as_str(), "butt" | "round" | "square"))
            .map(str::to_ascii_lowercase);
        path.stroke_line_join = paint
            .stroke_linejoin
            .as_deref()
            .filter(|v| matches!(v.to_ascii_lowercase().as_str(), "miter" | "round" | "bevel"))
            .map(str::to_ascii_lowercase);
        path.stroke_miter_limit = paint.stroke_miterlimit;
    }

    if let Some(d) = doc {
        d.warnings.extend(warnings);
    }
    path
}

fn extract_url_id(raw: &str) -> Option<&str> {
    let s = raw.trim();
    let lower = s.to_ascii_lowercase();
    if !lower.starts_with("url(") || !s.ends_with(')') {
        return None;
    }
    let inner = s[4..s.len() - 1]
        .trim()
        .trim_matches(['"', '\''])
        .trim();
    inner.strip_prefix('#')
}

fn parse_viewbox(raw: &str) -> Option<(f64, f64, f64, f64)> {
    let nums = parse_number_list(raw);
    if nums.len() >= 4 {
        Some((nums[0], nums[1], nums[2], nums[3]))
    } else {
        None
    }
}

fn parse_grad_coord(raw: Option<&String>, axis_len: f64, default_val: f64) -> f64 {
    let Some(s) = raw.map(|v| v.trim()) else {
        return default_val;
    };
    if let Some(pct) = s.strip_suffix('%') {
        pct.trim()
            .parse::<f64>()
            .ok()
            .map(|p| (p / 100.0) * axis_len)
            .unwrap_or(default_val)
    } else {
        parse_dimension(s).unwrap_or(default_val)
    }
}

fn parse_number_list(raw: &str) -> Vec<f64> {
    raw.split([',', ' ', '\t', '\n', '\r'])
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<f64>().ok().filter(|v| v.is_finite()))
        .collect()
}

fn svg_shape_to_path(tag: &str, attrs: &HashMap<String, String>) -> Option<String> {
    match tag.to_ascii_lowercase().as_str() {
        "path" => attrs
            .get("d")
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()),
        "rect" => {
            let x = attrs.get("x").and_then(|s| parse_dimension(s)).unwrap_or(0.0);
            let y = attrs.get("y").and_then(|s| parse_dimension(s)).unwrap_or(0.0);
            let w = attrs.get("width").and_then(|s| parse_dimension(s)).unwrap_or(0.0);
            let h = attrs.get("height").and_then(|s| parse_dimension(s)).unwrap_or(0.0);
            if w <= 0.0 || h <= 0.0 {
                return None;
            }
            let rx_opt = attrs.get("rx").and_then(|s| parse_dimension(s));
            let ry_opt = attrs.get("ry").and_then(|s| parse_dimension(s));
            let rx = rx_opt.or(ry_opt).unwrap_or(0.0).clamp(0.0, w * 0.5);
            let ry = ry_opt.or(rx_opt).unwrap_or(0.0).clamp(0.0, h * 0.5);
            if rx <= 1e-6 || ry <= 1e-6 {
                Some(format!(
                    "M{},{}h{}v{}h{}Z",
                    fmt_num(x),
                    fmt_num(y),
                    fmt_num(w),
                    fmt_num(h),
                    fmt_num(-w)
                ))
            } else {
                Some(format!(
                    "M{},{}h{}a{},{} 0 0 1 {},{}v{}a{},{} 0 0 1 {},{}h{}a{},{} 0 0 1 {},{}v{}a{},{} 0 0 1 {},{}Z",
                    fmt_num(x + rx),
                    fmt_num(y),
                    fmt_num(w - 2.0 * rx),
                    fmt_num(rx),
                    fmt_num(ry),
                    fmt_num(rx),
                    fmt_num(ry),
                    fmt_num(h - 2.0 * ry),
                    fmt_num(rx),
                    fmt_num(ry),
                    fmt_num(-rx),
                    fmt_num(ry),
                    fmt_num(-(w - 2.0 * rx)),
                    fmt_num(rx),
                    fmt_num(ry),
                    fmt_num(-rx),
                    fmt_num(-ry),
                    fmt_num(-(h - 2.0 * ry)),
                    fmt_num(rx),
                    fmt_num(ry),
                    fmt_num(rx),
                    fmt_num(-ry),
                ))
            }
        }
        "circle" => {
            let cx = attrs.get("cx").and_then(|s| parse_dimension(s)).unwrap_or(0.0);
            let cy = attrs.get("cy").and_then(|s| parse_dimension(s)).unwrap_or(0.0);
            let r = attrs.get("r").and_then(|s| parse_dimension(s)).unwrap_or(0.0);
            if r <= 0.0 {
                return None;
            }
            Some(format!(
                "M{},{}a{},{} 0 1,0 {},0a{},{} 0 1,0 {},0Z",
                fmt_num(cx - r),
                fmt_num(cy),
                fmt_num(r),
                fmt_num(r),
                fmt_num(2.0 * r),
                fmt_num(r),
                fmt_num(r),
                fmt_num(-2.0 * r)
            ))
        }
        "ellipse" => {
            let cx = attrs.get("cx").and_then(|s| parse_dimension(s)).unwrap_or(0.0);
            let cy = attrs.get("cy").and_then(|s| parse_dimension(s)).unwrap_or(0.0);
            let rx = attrs.get("rx").and_then(|s| parse_dimension(s)).unwrap_or(0.0);
            let ry = attrs.get("ry").and_then(|s| parse_dimension(s)).unwrap_or(0.0);
            if rx <= 0.0 || ry <= 0.0 {
                return None;
            }
            Some(format!(
                "M{},{}a{},{} 0 1,0 {},0a{},{} 0 1,0 {},0Z",
                fmt_num(cx - rx),
                fmt_num(cy),
                fmt_num(rx),
                fmt_num(ry),
                fmt_num(2.0 * rx),
                fmt_num(rx),
                fmt_num(ry),
                fmt_num(-2.0 * rx)
            ))
        }
        "line" => {
            let x1 = attrs.get("x1").and_then(|s| parse_dimension(s)).unwrap_or(0.0);
            let y1 = attrs.get("y1").and_then(|s| parse_dimension(s)).unwrap_or(0.0);
            let x2 = attrs.get("x2").and_then(|s| parse_dimension(s)).unwrap_or(0.0);
            let y2 = attrs.get("y2").and_then(|s| parse_dimension(s)).unwrap_or(0.0);
            Some(format!(
                "M{},{}L{},{}",
                fmt_num(x1),
                fmt_num(y1),
                fmt_num(x2),
                fmt_num(y2)
            ))
        }
        "polyline" | "polygon" => {
            let nums = attrs
                .get("points")
                .map(|s| parse_number_list(s))
                .unwrap_or_default();
            if nums.len() < 4 {
                return None;
            }
            let mut d = format!("M{},{}", fmt_num(nums[0]), fmt_num(nums[1]));
            let mut idx = 2;
            while idx + 1 < nums.len() {
                let _ = write!(d, "L{},{}", fmt_num(nums[idx]), fmt_num(nums[idx + 1]));
                idx += 2;
            }
            if tag.eq_ignore_ascii_case("polygon") {
                d.push('Z');
            }
            Some(d)
        }
        _ => None,
    }
}

fn parse_svg_transforms(raw: &str, warnings: &mut Vec<String>) -> Vec<VectorGroup> {
    let mut groups = Vec::new();
    let mut rest = raw.trim();
    while !rest.is_empty() {
        let Some(open) = rest.find('(') else {
            break;
        };
        let fn_name = rest[..open].trim().trim_start_matches(',').trim();
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find(')') else {
            break;
        };
        let args = parse_number_list(&after_open[..close]);
        rest = after_open[close + 1..].trim();

        match fn_name.to_ascii_lowercase().as_str() {
            "translate" => {
                if !args.is_empty() {
                    groups.push(VectorGroup {
                        translate_x: args[0],
                        translate_y: args.get(1).copied().unwrap_or(0.0),
                        ..VectorGroup::default()
                    });
                }
            }
            "scale" => {
                if !args.is_empty() {
                    let sx = args[0];
                    let sy = args.get(1).copied().unwrap_or(sx);
                    groups.push(VectorGroup {
                        scale_x: sx,
                        scale_y: sy,
                        ..VectorGroup::default()
                    });
                }
            }
            "rotate" => {
                if !args.is_empty() {
                    groups.push(VectorGroup {
                        rotation: args[0],
                        pivot_x: args.get(1).copied().unwrap_or(0.0),
                        pivot_y: args.get(2).copied().unwrap_or(0.0),
                        ..VectorGroup::default()
                    });
                }
            }
            "matrix" => {
                if args.len() >= 6 {
                    let (a, b, c, d, e, f) = (args[0], args[1], args[2], args[3], args[4], args[5]);
                    let scale_x = a.hypot(b);
                    let det = a * d - b * c;
                    let scale_y = if det < 0.0 { -c.hypot(d) } else { c.hypot(d) };
                    let rotation = b.atan2(a).to_degrees();
                    let skew_check = (a * c + b * d).abs();
                    if skew_check > 1e-2 {
                        warnings.push(
                            "SVG matrix() contains skew which Android <group> cannot represent natively"
                                .into(),
                        );
                    }
                    groups.push(VectorGroup {
                        translate_x: e,
                        translate_y: f,
                        rotation,
                        scale_x: if scale_x > 1e-6 { scale_x } else { 1.0 },
                        scale_y: if scale_y.abs() > 1e-6 { scale_y } else { 1.0 },
                        ..VectorGroup::default()
                    });
                }
            }
            other if !other.is_empty() => {
                warnings.push(format!(
                    "SVG transform {other}() is not natively supported by Android <group>"
                ));
            }
            _ => {}
        }
    }
    groups
}

/// Serializes a [`VectorDocument`] into clean Android `<vector>` XML.
pub fn vector_to_android_xml(doc: &VectorDocument) -> String {
    let uses_aapt = nodes_use_gradient(&doc.nodes);
    let mut out = String::new();
    out.push_str("<vector xmlns:android=\"http://schemas.android.com/apk/res/android\"\n");
    if uses_aapt {
        out.push_str("    xmlns:aapt=\"http://schemas.android.com/aapt\"\n");
    }
    let _ = writeln!(out, "    android:width=\"{}dp\"", fmt_num(doc.width));
    let _ = writeln!(out, "    android:height=\"{}dp\"", fmt_num(doc.height));
    let _ = writeln!(
        out,
        "    android:viewportWidth=\"{}\"",
        fmt_num(doc.viewport_width)
    );
    let _ = write!(
        out,
        "    android:viewportHeight=\"{}\"",
        fmt_num(doc.viewport_height)
    );
    if (doc.alpha - 1.0).abs() > 0.001 {
        let _ = write!(out, "\n    android:alpha=\"{}\"", fmt_num(doc.alpha));
    }
    if let Some(ref tint) = doc.tint {
        let _ = write!(out, "\n    android:tint=\"{}\"", escape_xml_attr(tint));
    }
    if doc.auto_mirrored {
        out.push_str("\n    android:autoMirrored=\"true\"");
    }
    out.push_str(">\n");
    write_android_nodes(&doc.nodes, 1, &mut out);
    out.push_str("</vector>\n");
    out
}

fn nodes_use_gradient(nodes: &[VectorNode]) -> bool {
    nodes.iter().any(|n| match n {
        VectorNode::Path(p) => p.fill_gradient.is_some() || p.stroke_gradient.is_some(),
        VectorNode::Group(g) => nodes_use_gradient(&g.children),
        VectorNode::ClipPath(_) => false,
    })
}

fn write_android_nodes(nodes: &[VectorNode], depth: usize, out: &mut String) {
    let indent = "    ".repeat(depth);
    for node in nodes {
        match node {
            VectorNode::ClipPath(clip) => {
                let _ = writeln!(out, "{indent}<clip-path");
                if let Some(ref name) = clip.name {
                    let _ = writeln!(out, "{indent}    android:name=\"{}\"", escape_xml_attr(name));
                }
                let _ = writeln!(
                    out,
                    "{indent}    android:pathData=\"{}\" />",
                    escape_xml_attr(&clip.path_data)
                );
            }
            VectorNode::Group(group) => {
                let mut attrs = Vec::new();
                if let Some(ref name) = group.name {
                    attrs.push(format!("android:name=\"{}\"", escape_xml_attr(name)));
                }
                if group.rotation.abs() > 1e-6 {
                    attrs.push(format!("android:rotation=\"{}\"", fmt_num(group.rotation)));
                }
                if group.pivot_x.abs() > 1e-6 {
                    attrs.push(format!("android:pivotX=\"{}\"", fmt_num(group.pivot_x)));
                }
                if group.pivot_y.abs() > 1e-6 {
                    attrs.push(format!("android:pivotY=\"{}\"", fmt_num(group.pivot_y)));
                }
                if (group.scale_x - 1.0).abs() > 1e-6 {
                    attrs.push(format!("android:scaleX=\"{}\"", fmt_num(group.scale_x)));
                }
                if (group.scale_y - 1.0).abs() > 1e-6 {
                    attrs.push(format!("android:scaleY=\"{}\"", fmt_num(group.scale_y)));
                }
                if group.translate_x.abs() > 1e-6 {
                    attrs.push(format!(
                        "android:translateX=\"{}\"",
                        fmt_num(group.translate_x)
                    ));
                }
                if group.translate_y.abs() > 1e-6 {
                    attrs.push(format!(
                        "android:translateY=\"{}\"",
                        fmt_num(group.translate_y)
                    ));
                }

                if attrs.is_empty() {
                    let _ = writeln!(out, "{indent}<group>");
                } else {
                    let _ = writeln!(out, "{indent}<group");
                    for (idx, a) in attrs.iter().enumerate() {
                        let end = if idx + 1 == attrs.len() { ">" } else { "" };
                        let _ = writeln!(out, "{indent}    {a}{end}");
                    }
                }
                write_android_nodes(&group.children, depth + 1, out);
                let _ = writeln!(out, "{indent}</group>");
            }
            VectorNode::Path(path) => {
                let mut attrs = Vec::new();
                if let Some(ref name) = path.name {
                    attrs.push(format!("android:name=\"{}\"", escape_xml_attr(name)));
                }
                attrs.push(format!(
                    "android:pathData=\"{}\"",
                    escape_xml_attr(&path.path_data)
                ));
                if path.fill_gradient.is_none()
                    && let Some(ref fc) = path.fill_color {
                        attrs.push(format!("android:fillColor=\"{}\"", escape_xml_attr(fc)));
                    }
                if (path.fill_alpha - 1.0).abs() > 0.001
                    && (path.fill_color.is_some() || path.fill_gradient.is_some())
                {
                    attrs.push(format!("android:fillAlpha=\"{}\"", fmt_num(path.fill_alpha)));
                }
                if let Some(ref ft) = path.fill_type {
                    attrs.push(format!("android:fillType=\"{}\"", escape_xml_attr(ft)));
                }
                if path.stroke_gradient.is_none()
                    && let Some(ref sc) = path.stroke_color {
                        attrs.push(format!("android:strokeColor=\"{}\"", escape_xml_attr(sc)));
                    }
                if path.stroke_width > 0.0
                    && (path.stroke_color.is_some() || path.stroke_gradient.is_some())
                {
                    attrs.push(format!(
                        "android:strokeWidth=\"{}\"",
                        fmt_num(path.stroke_width)
                    ));
                }
                if (path.stroke_alpha - 1.0).abs() > 0.001
                    && (path.stroke_color.is_some() || path.stroke_gradient.is_some())
                {
                    attrs.push(format!(
                        "android:strokeAlpha=\"{}\"",
                        fmt_num(path.stroke_alpha)
                    ));
                }
                if let Some(ref cap) = path.stroke_line_cap {
                    attrs.push(format!(
                        "android:strokeLineCap=\"{}\"",
                        escape_xml_attr(cap)
                    ));
                }
                if let Some(ref join) = path.stroke_line_join {
                    attrs.push(format!(
                        "android:strokeLineJoin=\"{}\"",
                        escape_xml_attr(join)
                    ));
                }
                if let Some(ml) = path.stroke_miter_limit {
                    attrs.push(format!("android:strokeMiterLimit=\"{}\"", fmt_num(ml)));
                }
                if path.trim_path_start.abs() > 1e-6 {
                    attrs.push(format!(
                        "android:trimPathStart=\"{}\"",
                        fmt_num(path.trim_path_start)
                    ));
                }
                if (path.trim_path_end - 1.0).abs() > 1e-6 {
                    attrs.push(format!(
                        "android:trimPathEnd=\"{}\"",
                        fmt_num(path.trim_path_end)
                    ));
                }
                if path.trim_path_offset.abs() > 1e-6 {
                    attrs.push(format!(
                        "android:trimPathOffset=\"{}\"",
                        fmt_num(path.trim_path_offset)
                    ));
                }

                let has_children =
                    path.fill_gradient.is_some() || path.stroke_gradient.is_some();
                let _ = writeln!(out, "{indent}<path");
                for (idx, a) in attrs.iter().enumerate() {
                    let end = if idx + 1 == attrs.len() {
                        if has_children { ">" } else { " />" }
                    } else {
                        ""
                    };
                    let _ = writeln!(out, "{indent}    {a}{end}");
                }
                if let Some(ref grad) = path.fill_gradient {
                    write_android_aapt_gradient("android:fillColor", grad, depth + 1, out);
                }
                if let Some(ref grad) = path.stroke_gradient {
                    write_android_aapt_gradient("android:strokeColor", grad, depth + 1, out);
                }
                if has_children {
                    let _ = writeln!(out, "{indent}</path>");
                }
            }
        }
    }
}

fn write_android_aapt_gradient(
    attr_name: &str,
    grad: &VectorGradient,
    depth: usize,
    out: &mut String,
) {
    let indent = "    ".repeat(depth);
    let _ = writeln!(out, "{indent}<aapt:attr name=\"{attr_name}\">");
    match grad.kind {
        GradientKind::Linear {
            start_x,
            start_y,
            end_x,
            end_y,
        } => {
            let _ = writeln!(out, "{indent}    <gradient");
            let _ = writeln!(out, "{indent}        android:type=\"linear\"");
            let _ = writeln!(out, "{indent}        android:startX=\"{}\"", fmt_num(start_x));
            let _ = writeln!(out, "{indent}        android:startY=\"{}\"", fmt_num(start_y));
            let _ = writeln!(out, "{indent}        android:endX=\"{}\"", fmt_num(end_x));
            let _ = writeln!(out, "{indent}        android:endY=\"{}\">", fmt_num(end_y));
        }
        GradientKind::Radial {
            center_x,
            center_y,
            radius,
        } => {
            let _ = writeln!(out, "{indent}    <gradient");
            let _ = writeln!(out, "{indent}        android:type=\"radial\"");
            let _ = writeln!(
                out,
                "{indent}        android:centerX=\"{}\"",
                fmt_num(center_x)
            );
            let _ = writeln!(
                out,
                "{indent}        android:centerY=\"{}\"",
                fmt_num(center_y)
            );
            let _ = writeln!(
                out,
                "{indent}        android:gradientRadius=\"{}\">",
                fmt_num(radius)
            );
        }
    }
    for stop in &grad.stops {
        let _ = writeln!(
            out,
            "{indent}        <item android:offset=\"{}\" android:color=\"{}\" />",
            fmt_num(stop.offset),
            escape_xml_attr(&stop.color)
        );
    }
    let _ = writeln!(out, "{indent}    </gradient>");
    let _ = writeln!(out, "{indent}</aapt:attr>");
}
