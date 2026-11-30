//! On-demand Maven Central / Google Maven / Gradle Plugin Portal version update checker
//! for Gradle Version Catalogs (`*.versions.toml`).
//!
//! All network calls run strictly inside user-initiated commands (`catalog.check-updates`) via
//! `host::fetch` using optional `net:*` capabilities — never on the 50 ms editor provider path.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use openidea_plugin::{
    ContentTab, Diagnostic, Error, HttpRequest, NotificationLevel, Severity, host,
};
use quick_xml::Reader;
use quick_xml::events::Event;
use serde::{Deserialize, Serialize};

use crate::project::version_catalog::{
    self, ResolvedCatalogEntry, TextSpan, VersionCatalog, VersionSpec,
};
use crate::state;

/// Cached remote version lookup for one Maven artifact or Gradle plugin coordinate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedVersionUpdate {
    pub coordinate: String,
    pub current: String,
    pub latest: String,
    pub repository: String,
}

/// Persisted per-project cache of checked Version Catalog updates.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogUpdateCache {
    #[serde(default)]
    pub updates: HashMap<String, CachedVersionUpdate>,
    #[serde(default)]
    pub version_key_updates: HashMap<String, CachedVersionUpdate>,
}

/// Summary returned by [`check_catalogs_online`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateCheckSummary {
    pub checked_count: usize,
    pub outdated_count: usize,
    pub denied_hosts: Vec<String>,
    pub cache: CatalogUpdateCache,
}

/// Parses `<versions><version>...</version></versions>` and `<release>` from `maven-metadata.xml`.
pub fn parse_maven_metadata_versions(xml: &str) -> Vec<String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut in_version = false;
    let mut versions = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let qname = e.name();
                let name = String::from_utf8_lossy(qname.as_ref());
                in_version = name == "version" || name == "release";
            }
            Ok(Event::Text(ref e)) if in_version => {
                if let Ok(text) = e.unescape() {
                    let v = text.trim();
                    if !v.is_empty() && !versions.iter().any(|existing| existing == v) {
                        versions.push(v.to_owned());
                    }
                }
            }
            Ok(Event::End(_)) => {
                in_version = false;
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    versions
}

/// Returns `true` if a Maven/Gradle version string contains a pre-release qualifier.
pub fn is_prerelease(version: &str) -> bool {
    let lower = version.to_ascii_lowercase();
    for marker in [
        "-alpha",
        ".alpha",
        "-beta",
        ".beta",
        "-rc",
        ".rc",
        "-cr",
        "-m",
        ".m",
        "-snapshot",
        "-dev",
        "-eap",
        "-preview",
    ] {
        if lower.contains(marker) {
            return true;
        }
    }
    false
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedVersion {
    nums: Vec<u64>,
    /// 4 = stable, 3 = rc/cr, 2 = beta, 1 = alpha/m/preview, 0 = snapshot/dev/other
    stability: u8,
    pre_nums: Vec<u64>,
    raw: String,
}

fn parse_version(v: &str) -> ParsedVersion {
    let trimmed = v.trim().trim_start_matches('v');
    let (core, qual) = match trimmed.find(['-', '+']) {
        Some(idx) => (&trimmed[..idx], Some(&trimmed[idx + 1..])),
        None => (trimmed, None),
    };
    let nums: Vec<u64> = core
        .split('.')
        .filter_map(|part| part.parse::<u64>().ok())
        .collect();

    let (stability, pre_nums) = match qual {
        None => (4, Vec::new()),
        Some(q) => {
            let ql = q.to_ascii_lowercase();
            let stab = if ql.starts_with("rc") || ql.starts_with("cr") {
                3
            } else if ql.starts_with("beta") {
                2
            } else if ql.starts_with("alpha") || ql.starts_with("preview") || ql.starts_with('m') {
                1
            } else if ql.contains("snapshot") || ql.contains("dev") || ql.contains("eap") {
                0
            } else {
                2
            };
            let mut pnums = Vec::new();
            let mut cur: Option<u64> = None;
            for b in ql.bytes() {
                if b.is_ascii_digit() {
                    let digit = u64::from(b - b'0');
                    cur = Some(cur.unwrap_or(0).saturating_mul(10).saturating_add(digit));
                } else if let Some(n) = cur.take() {
                    pnums.push(n);
                }
            }
            if let Some(n) = cur {
                pnums.push(n);
            }
            (stab, pnums)
        }
    };

    ParsedVersion {
        nums,
        stability,
        pre_nums,
        raw: trimmed.to_owned(),
    }
}

/// Compares two Maven/Gradle version strings using numeric segments + stability rank.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let pa = parse_version(a);
    let pb = parse_version(b);
    let max_len = pa.nums.len().max(pb.nums.len());
    for i in 0..max_len {
        let na = pa.nums.get(i).copied().unwrap_or(0);
        let nb = pb.nums.get(i).copied().unwrap_or(0);
        match na.cmp(&nb) {
            Ordering::Equal => {}
            other => return other,
        }
    }
    match pa.stability.cmp(&pb.stability) {
        Ordering::Equal => {}
        other => return other,
    }
    let max_pre = pa.pre_nums.len().max(pb.pre_nums.len());
    for i in 0..max_pre {
        let na = pa.pre_nums.get(i).copied().unwrap_or(0);
        let nb = pb.pre_nums.get(i).copied().unwrap_or(0);
        match na.cmp(&nb) {
            Ordering::Equal => {}
            other => return other,
        }
    }
    pa.raw.cmp(&pb.raw)
}

/// Picks the highest candidate strictly newer than `current`, ignoring pre-releases when
/// `current` is a stable release.
pub fn pick_latest_version(current: &str, candidates: &[String]) -> Option<String> {
    let allow_pre = is_prerelease(current);
    let mut best: Option<&str> = None;
    for cand in candidates {
        let c = cand.trim();
        if c.is_empty() {
            continue;
        }
        if !allow_pre && is_prerelease(c) {
            continue;
        }
        if compare_versions(c, current) == Ordering::Greater {
            match best {
                Some(b) if compare_versions(c, b) != Ordering::Greater => {}
                _ => best = Some(c),
            }
        }
    }
    best.map(str::to_owned)
}

/// Returns candidate `(repo_label, metadata_url)` endpoints for a Maven artifact.
pub fn maven_metadata_urls_for_artifact(group: &str, artifact: &str) -> Vec<(&'static str, String)> {
    let group_path = group.replace('.', "/");
    let google = (
        "Google Maven",
        format!("https://dl.google.com/dl/android/maven2/{group_path}/{artifact}/maven-metadata.xml"),
    );
    let central = (
        "Maven Central",
        format!("https://repo1.maven.org/maven2/{group_path}/{artifact}/maven-metadata.xml"),
    );
    if is_google_android_group(group) {
        vec![google, central]
    } else {
        vec![central, google]
    }
}

/// Returns candidate `(repo_label, metadata_url)` endpoints for a Gradle plugin ID.
pub fn maven_metadata_urls_for_plugin(plugin_id: &str) -> Vec<(&'static str, String)> {
    let mut urls = Vec::new();
    if plugin_id.starts_with("com.android.") {
        urls.push((
            "Google Maven",
            "https://dl.google.com/dl/android/maven2/com/android/tools/build/gradle/maven-metadata.xml"
                .to_owned(),
        ));
    }
    let id_path = plugin_id.replace('.', "/");
    urls.push((
        "Gradle Plugin Portal",
        format!("https://plugins.gradle.org/m2/{id_path}/{plugin_id}.gradle.plugin/maven-metadata.xml"),
    ));
    urls
}

fn is_google_android_group(group: &str) -> bool {
    group.starts_with("androidx.")
        || group.starts_with("com.android.")
        || group.starts_with("com.google.android.")
        || group.starts_with("com.google.firebase")
        || group.starts_with("com.google.gms")
}

#[derive(Debug, Clone)]
struct CheckItem {
    coordinate: String,
    current_version: String,
    version_key: Option<String>,
    urls: Vec<(&'static str, String)>,
}

/// Queries remote Maven repositories for all versioned libraries and plugins across `catalogs`,
/// persists results in `host::storage`, publishes `Hint` diagnostics on outdated lines, and
/// optionally opens a Markdown report when `interactive` is true.
pub fn check_catalogs_online(
    catalogs: &[VersionCatalog],
    project_root: Option<&str>,
) -> Result<UpdateCheckSummary, Error> {
    check_catalogs_internal(catalogs, project_root, true)
}

/// Silent background version check triggered automatically on opening/saving `*.versions.toml`
/// or `build.gradle(.kts)`: updates cache + diagnostics with zero popups or report tabs.
pub fn check_catalogs_silent(
    catalogs: &[VersionCatalog],
    project_root: Option<&str>,
) -> Result<UpdateCheckSummary, Error> {
    check_catalogs_internal(catalogs, project_root, false)
}

/// Replaces a single UTF-16 `TextSpan` inside `source` with `replacement`.
pub fn apply_text_span_replace(
    source: &str,
    span: TextSpan,
    replacement: &str,
) -> Option<String> {
    let mut out = String::with_capacity(source.len() + replacement.len());
    let mut replaced = false;
    for (idx, line) in source.split_inclusive('\n').enumerate() {
        if idx as u32 == span.line {
            let (content, ending) = if let Some(stripped) = line.strip_suffix("\r\n") {
                (stripped, "\r\n")
            } else if let Some(stripped) = line.strip_suffix('\n') {
                (stripped, "\n")
            } else {
                (line, "")
            };
            let start_byte = utf16_col_to_byte(content, span.start_col)?;
            let end_byte = utf16_col_to_byte(content, span.end_col)?;
            if start_byte > end_byte || end_byte > content.len() {
                return None;
            }
            out.push_str(&content[..start_byte]);
            out.push_str(replacement);
            out.push_str(&content[end_byte..]);
            out.push_str(ending);
            replaced = true;
        } else {
            out.push_str(line);
        }
    }
    replaced.then_some(out)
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

fn check_catalogs_internal(
    catalogs: &[VersionCatalog],
    project_root: Option<&str>,
    interactive: bool,
) -> Result<UpdateCheckSummary, Error> {
    let mut items: Vec<CheckItem> = Vec::new();
    let mut seen_coords: BTreeMap<String, usize> = BTreeMap::new();

    for cat in catalogs {
        for lib in &cat.libraries {
            let Some(current) = cat.resolve_version(&lib.version) else {
                continue;
            };
            let coord = format!("{}:{}", lib.group, lib.artifact);
            if seen_coords.contains_key(&coord) {
                continue;
            }
            seen_coords.insert(coord.clone(), items.len());
            let version_key = match &lib.version {
                VersionSpec::Ref(k) => Some(k.clone()),
                _ => None,
            };
            items.push(CheckItem {
                coordinate: coord,
                current_version: current.to_owned(),
                version_key,
                urls: maven_metadata_urls_for_artifact(&lib.group, &lib.artifact),
            });
        }
        for plugin in &cat.plugins {
            let Some(current) = cat.resolve_version(&plugin.version) else {
                continue;
            };
            let coord = format!("plugin:{}", plugin.id);
            if seen_coords.contains_key(&coord) {
                continue;
            }
            seen_coords.insert(coord.clone(), items.len());
            let version_key = match &plugin.version {
                VersionSpec::Ref(k) => Some(k.clone()),
                _ => None,
            };
            items.push(CheckItem {
                coordinate: coord,
                current_version: current.to_owned(),
                version_key,
                urls: maven_metadata_urls_for_plugin(&plugin.id),
            });
        }
    }

    let total = items.len();
    let task = if interactive {
        Some(host::begin_task(
            &format!("Checking {total} Version Catalog dependencies…"),
            true,
        ))
    } else {
        None
    };

    let mut cache = CatalogUpdateCache::default();
    let mut denied_hosts: Vec<String> = Vec::new();

    for (idx, item) in items.iter().enumerate() {
        if let Some(ref t) = task {
            if t.is_cancelled() {
                drop(task);
                return Err(Error::Cancelled);
            }
            t.report(
                (idx + 1) as u32,
                Some(total.max(1) as u32),
                Some(&format!("{}/{} {}", idx + 1, total, item.coordinate)),
            );
        }

        let mut latest_found: Option<(String, String)> = None;
        for (repo_label, url) in &item.urls {
            let mut req = HttpRequest::get(url).header("Accept", "application/xml, text/xml");
            req.timeout_ms = Some(6_000);
            match host::fetch(&req) {
                Ok(resp) if (200..300).contains(&resp.status) => {
                    let body = resp.text();
                    let versions = parse_maven_metadata_versions(&body);
                    if let Some(latest) = pick_latest_version(&item.current_version, &versions) {
                        latest_found = Some((latest, (*repo_label).to_owned()));
                    }
                    break;
                }
                Ok(_) => continue,
                Err(Error::Denied(_)) => {
                    if let Some(h) = extract_host(url)
                        && !denied_hosts.iter().any(|existing| existing == h)
                    {
                        denied_hosts.push(h.to_owned());
                    }
                }
                Err(_) => continue,
            }
        }

        if let Some((latest, repo)) = latest_found {
            let upd = CachedVersionUpdate {
                coordinate: item.coordinate.clone(),
                current: item.current_version.clone(),
                latest,
                repository: repo,
            };
            if let Some(ref vkey) = item.version_key {
                cache.version_key_updates.insert(vkey.clone(), upd.clone());
            }
            cache.updates.insert(item.coordinate.clone(), upd);
        }
    }
    drop(task);

    state::save_catalog_updates(project_root, &cache);
    publish_catalog_diagnostics(catalogs, &cache);

    let outdated_count = cache.updates.len();
    if interactive {
        if outdated_count > 0 {
            let report = format_updates_report(catalogs, &cache, &denied_hosts);
            let _ = host::open_content_tab(&ContentTab {
                key: "android-version-catalog-updates".into(),
                title: "Version Catalog Updates".into(),
                file_name: Some("version-catalog-updates.md".into()),
                language: Some("markdown".into()),
                content: report,
                read_only: true,
                actions: Vec::new(),
            });
        }

        let summary_msg = if !denied_hosts.is_empty() && outdated_count == 0 {
            format!(
                "Network permission denied for {}. Grant optional net:* permissions in Plugins settings to check remote Maven versions.",
                denied_hosts.join(", ")
            )
        } else if outdated_count == 0 {
            format!("Checked {total} Version Catalog entries — all versions are up to date.")
        } else {
            format!(
                "Checked {total} Version Catalog entries — found {outdated_count} available update(s)."
            )
        };
        host::notify(
            if !denied_hosts.is_empty() && outdated_count == 0 {
                NotificationLevel::Warning
            } else {
                NotificationLevel::Info
            },
            "Android OToolkit: Version Catalog",
            &summary_msg,
        );
    }

    Ok(UpdateCheckSummary {
        checked_count: total,
        outdated_count,
        denied_hosts,
        cache,
    })
}

pub fn publish_catalog_diagnostics(catalogs: &[VersionCatalog], cache: &CatalogUpdateCache) {
    for cat in catalogs {
        let mut diags = Vec::new();
        for ver in &cat.versions {
            if let Some(upd) = cache.version_key_updates.get(&ver.key) {
                let mut d = Diagnostic::new(
                    ver.value_span.to_range(),
                    Severity::Info,
                    format!(
                        "Newer version available for {}: {} -> {} ({})",
                        upd.coordinate, upd.current, upd.latest, upd.repository
                    ),
                );
                d.source = Some("android-otoolkit".into());
                diags.push(d);
            }
        }
        for lib in &cat.libraries {
            let coord = format!("{}:{}", lib.group, lib.artifact);
            if let Some(upd) = cache.updates.get(&coord) {
                let target_span = match &lib.version {
                    VersionSpec::Ref(_) => lib.version_ref_span.unwrap_or(lib.value_span),
                    _ => lib.inline_version_span.unwrap_or(lib.value_span),
                };
                let mut d = Diagnostic::new(
                    target_span.to_range(),
                    Severity::Info,
                    format!(
                        "Newer version available for {coord}: {} -> {} ({})",
                        upd.current, upd.latest, upd.repository
                    ),
                );
                d.source = Some("android-otoolkit".into());
                diags.push(d);
            }
        }
        for plugin in &cat.plugins {
            let coord = format!("plugin:{}", plugin.id);
            if let Some(upd) = cache.updates.get(&coord) {
                let target_span = match &plugin.version {
                    VersionSpec::Ref(_) => plugin.version_ref_span.unwrap_or(plugin.value_span),
                    _ => plugin.inline_version_span.unwrap_or(plugin.value_span),
                };
                let mut d = Diagnostic::new(
                    target_span.to_range(),
                    Severity::Info,
                    format!(
                        "Newer version available for plugin {}: {} -> {} ({})",
                        plugin.id, upd.current, upd.latest, upd.repository
                    ),
                );
                d.source = Some("android-otoolkit".into());
                diags.push(d);
            }
        }
        let _ = host::publish_diagnostics(&cat.abs_path, &diags);
    }
}

/// Publishes `Severity::Info` diagnostics on outdated `libs.*` / `libs.plugins.*` references
/// inside a Gradle build script so OpenIDEA's hover tooltip automatically offers a clickable
/// Quick Fix link right on the dependency line.
pub fn publish_gradle_diagnostics(
    path: &str,
    text: &str,
    catalogs: &[VersionCatalog],
    cache: &CatalogUpdateCache,
) {
    if catalogs.is_empty() {
        let _ = host::publish_diagnostics(path, &[]);
        return;
    }
    let aliases: Vec<&str> = catalogs.iter().map(|c| c.alias.as_str()).collect();
    let refs = version_catalog::extract_gradle_catalog_refs(text, &aliases, 0, u32::MAX);
    let mut diags = Vec::new();
    for r in refs {
        let Some(resolved) = version_catalog::resolve_gradle_ref(catalogs, &r) else {
            continue;
        };
        let upd = match resolved {
            ResolvedCatalogEntry::Library(_, lib) => {
                let coord = format!("{}:{}", lib.group, lib.artifact);
                cache.updates.get(&coord)
            }
            ResolvedCatalogEntry::Plugin(_, p) => {
                let coord = format!("plugin:{}", p.id);
                cache.updates.get(&coord)
            }
            ResolvedCatalogEntry::Version(_, v) => cache.version_key_updates.get(&v.key),
            ResolvedCatalogEntry::Bundle(_, _) => None,
        };
        if let Some(upd) = upd {
            let mut d = Diagnostic::new(
                r.span.to_range(),
                Severity::Info,
                format!(
                    "Newer version available for {}: {} -> {} ({})",
                    upd.coordinate, upd.current, upd.latest, upd.repository
                ),
            );
            d.source = Some("android-otoolkit".into());
            diags.push(d);
        }
    }
    let _ = host::publish_diagnostics(path, &diags);
}

fn format_updates_report(
    catalogs: &[VersionCatalog],
    cache: &CatalogUpdateCache,
    denied_hosts: &[String],
) -> String {
    let mut md = String::new();
    md.push_str("# Gradle Version Catalog Updates\n\n");
    if !catalogs.is_empty() {
        let files: Vec<&str> = catalogs.iter().map(|c| c.rel_path.as_str()).collect();
        let _ = writeln!(md, "Checked catalogs: `{}`\n", files.join("`, `"));
    }
    if !denied_hosts.is_empty() {
        let _ = writeln!(
            md,
            "> **Note:** Network permission was not granted for `{}` — some dependencies may have been skipped.\n",
            denied_hosts.join("`, `")
        );
    }
    md.push_str("| Coordinate | Current | Latest | Repository |\n");
    md.push_str("| :--- | :---: | :---: | :--- |\n");
    let mut sorted: Vec<&CachedVersionUpdate> = cache.updates.values().collect();
    sorted.sort_by(|a, b| a.coordinate.cmp(&b.coordinate));
    for u in sorted {
        let _ = writeln!(
            md,
            "| `{}` | `{}` | **`{}`** | {} |",
            u.coordinate, u.current, u.latest, u.repository
        );
    }
    md
}

fn extract_host(url: &str) -> Option<&str> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    rest.split('/').next()
}
