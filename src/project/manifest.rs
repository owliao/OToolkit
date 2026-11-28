use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::error::OToolkitError;

const ACTION_MAIN: &str = "android.intent.action.MAIN";
const CATEGORY_LAUNCHER: &str = "android.intent.category.LAUNCHER";

/// Parsed metadata extracted from an `AndroidManifest.xml` in a single streaming pass.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ManifestInfo {
    /// Legacy AGP `<manifest package="...">` attribute used as `namespace` fallback.
    pub package: Option<String>,
    /// Deduplicated `<uses-permission android:name="..."/>` entries in declaration order.
    pub permissions: Vec<String>,
    /// Raw `android:name` of the first enabled Launcher `<activity>` or `<activity-alias>`.
    pub launcher_activity: Option<String>,
}

/// Parses `AndroidManifest.xml` via `quick-xml` streaming reader.
///
/// Behavior:
/// - Collects `<manifest package="...">` and deduplicates `<uses-permission android:name="..."/>`.
/// - Inspects `<activity>` and `<activity-alias>` blocks, skipping any component marked with
///   `tools:node="remove"` or `android:enabled="false"`.
/// - Records the first component containing an `<intent-filter>` with both
///   `android.intent.action.MAIN` and `android.intent.category.LAUNCHER`.
pub fn parse_android_manifest(xml: &str) -> Result<ManifestInfo, OToolkitError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut info = ManifestInfo::default();
    let mut depth = 0usize;

    let mut active_component: Option<(usize, String)> = None;
    let mut intent_filter_depth: Option<usize> = None;
    let mut has_main = false;
    let mut has_launcher = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                depth += 1;
                let qname = e.name();
                let tag = local_tag_name(qname.as_ref());
                match tag {
                    b"manifest" => {
                        if info.package.is_none() {
                            info.package = attr_value(&e, b"package");
                        }
                    }
                    b"uses-permission" => {
                        if let Some(perm) = attr_value(&e, b"android:name")
                            && !perm.is_empty()
                            && !info.permissions.contains(&perm)
                        {
                            info.permissions.push(perm);
                        }
                    }
                    b"activity" | b"activity-alias" => {
                        if active_component.is_none()
                            && !is_disabled_or_removed(&e)
                            && let Some(name) = attr_value(&e, b"android:name")
                            && !name.is_empty()
                        {
                            active_component = Some((depth, name));
                        }
                    }
                    b"intent-filter" => {
                        if active_component.is_some() && intent_filter_depth.is_none() {
                            intent_filter_depth = Some(depth);
                            has_main = false;
                            has_launcher = false;
                        }
                    }
                    b"action"
                        if intent_filter_depth.is_some()
                            && attr_value(&e, b"android:name").as_deref() == Some(ACTION_MAIN) =>
                    {
                        has_main = true;
                    }
                    b"category"
                        if intent_filter_depth.is_some()
                            && attr_value(&e, b"android:name").as_deref()
                                == Some(CATEGORY_LAUNCHER) =>
                    {
                        has_launcher = true;
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                let qname = e.name();
                let tag = local_tag_name(qname.as_ref());
                match tag {
                    b"manifest" => {
                        if info.package.is_none() {
                            info.package = attr_value(&e, b"package");
                        }
                    }
                    b"uses-permission" => {
                        if let Some(perm) = attr_value(&e, b"android:name")
                            && !perm.is_empty()
                            && !info.permissions.contains(&perm)
                        {
                            info.permissions.push(perm);
                        }
                    }
                    b"action"
                        if intent_filter_depth.is_some()
                            && attr_value(&e, b"android:name").as_deref() == Some(ACTION_MAIN) =>
                    {
                        has_main = true;
                    }
                    b"category"
                        if intent_filter_depth.is_some()
                            && attr_value(&e, b"android:name").as_deref()
                                == Some(CATEGORY_LAUNCHER) =>
                    {
                        has_launcher = true;
                    }
                    _ => {}
                }
            }
            Ok(Event::End(_)) => {
                if intent_filter_depth == Some(depth) {
                    if has_main
                        && has_launcher
                        && info.launcher_activity.is_none()
                        && let Some((_, ref name)) = active_component
                    {
                        info.launcher_activity = Some(name.clone());
                    }
                    intent_filter_depth = None;
                    has_main = false;
                    has_launcher = false;
                }
                if active_component
                    .as_ref()
                    .is_some_and(|(comp_depth, _)| *comp_depth == depth)
                {
                    active_component = None;
                }
                depth = depth.saturating_sub(1);
            }
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(OToolkitError::InvalidInput {
                    field: "manifest",
                    reason: format!("XML parse error: {err}"),
                });
            }
            _ => {}
        }
    }

    Ok(info)
}

/// Normalizes an Android component name relative to a module `namespace`.
///
/// - `.ui.MainActivity` + `com.example` -> `com.example.ui.MainActivity`
/// - `MainActivity` + `com.example` -> `com.example.MainActivity`
/// - `com.other.MainActivity` + `com.example` -> `com.other.MainActivity`
pub fn normalize_activity_name(raw: &str, namespace: &str) -> String {
    let trimmed = raw.trim();
    let ns = namespace.trim().trim_end_matches('.');
    if ns.is_empty() {
        return trimmed.to_owned();
    }
    if trimmed.starts_with('.') {
        format!("{ns}{trimmed}")
    } else if !trimmed.contains('.') {
        format!("{ns}.{trimmed}")
    } else {
        trimmed.to_owned()
    }
}

fn local_tag_name(raw: &[u8]) -> &[u8] {
    match raw.iter().rposition(|&b| b == b':') {
        Some(pos) => &raw[pos + 1..],
        None => raw,
    }
}

fn attr_value(e: &BytesStart<'_>, target: &[u8]) -> Option<String> {
    for attr in e.attributes().flatten() {
        if attr.key.as_ref() == target
            && let Ok(val) = attr.unescape_value()
        {
            return Some(val.into_owned());
        }
    }
    None
}

fn is_disabled_or_removed(e: &BytesStart<'_>) -> bool {
    let removed = attr_value(e, b"tools:node")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("remove"));
    let disabled = attr_value(e, b"android:enabled")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("false"));
    removed || disabled
}
