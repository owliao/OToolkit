pub mod android_resources;
pub mod gradle;
pub mod manifest;
pub mod scanner;
pub mod version_catalog;

pub use gradle::{
    ParsedGradleModule, parse_build_gradle, parse_settings_gradle, resolve_settings_modules,
    strip_gradle_comments,
};
pub use manifest::{ManifestInfo, normalize_activity_name, parse_android_manifest};
pub use scanner::scan_workspace_project;

use std::collections::HashSet;

use openidea_plugin::Project;

use crate::models::{AndroidModule, AndroidProject, OutputMetadata};
use crate::validation::{validate_jvm_class_name, validate_source_file_name};

/// Combines parsed Gradle metadata with optional `AndroidManifest.xml` metadata into a complete
/// [`AndroidModule`].
///
/// - Falls back `namespace` to `<manifest package="...">` for older AGP projects.
/// - Normalizes `launcher_activity` against `namespace` (or `base_application_id`).
/// - Backfills `variant.application_id` when Gradle omitted both `applicationId` and `namespace`
///   but the manifest declared `package`.
pub fn assemble_android_module(
    gradle: ParsedGradleModule,
    manifest: Option<ManifestInfo>,
) -> AndroidModule {
    let manifest_pkg = manifest.as_ref().and_then(|m| m.package.clone());
    let namespace = gradle.namespace.or(manifest_pkg);
    let base_application_id = gradle.base_application_id;

    let activity_ns = namespace
        .as_deref()
        .or(base_application_id.as_deref())
        .unwrap_or("");
    let launcher_activity = manifest
        .as_ref()
        .and_then(|m| m.launcher_activity.as_deref())
        .map(|raw| normalize_activity_name(raw, activity_ns));

    let permissions = manifest.map(|m| m.permissions).unwrap_or_default();

    let mut variants = gradle.variants;
    if let Some(fallback_id) = base_application_id.as_deref().or(namespace.as_deref()) {
        for v in &mut variants {
            if v.application_id.is_none() {
                v.application_id = Some(fallback_id.to_owned());
            }
        }
    }

    AndroidModule {
        gradle_path: gradle.gradle_path,
        dir_rel: gradle.dir_rel,
        base_application_id,
        namespace,
        launcher_activity,
        permissions,
        variants,
    }
}

/// Parses AGP `output-metadata.json` text into [`OutputMetadata`].
pub fn parse_output_metadata(json: &str) -> Result<OutputMetadata, serde_json::Error> {
    serde_json::from_str(json)
}

/// Extracts the primary APK filename (`elements[0].outputFile`) from AGP `output-metadata.json`.
pub fn extract_primary_apk_filename(json: &str) -> Option<String> {
    let meta = parse_output_metadata(json).ok()?;
    meta.elements
        .into_iter()
        .map(|el| el.output_file)
        .find(|file| !file.trim().is_empty())
}

/// Strips JVM inner-class / Kotlin Lambda / Companion suffixes (`$...`) from a qualified class name.
///
/// Examples:
/// - `com.example.ui.MainActivity$onCreate$1` -> `com.example.ui.MainActivity`
/// - `com.example.ui.MainActivity$Companion` -> `com.example.ui.MainActivity`
pub fn strip_inner_class_suffix(class_name: &str) -> &str {
    class_name
        .split_once('$')
        .map(|(outer, _)| outer)
        .unwrap_or(class_name)
}

/// Generates ordered project-relative candidate paths for a Kotlin/Java stacktrace frame
/// `(class_name, file_name)` across all discovered modules and their `main`/flavor/buildType
/// source sets.
pub fn candidate_source_paths(
    android_project: Option<&AndroidProject>,
    class_name: &str,
    file_name: &str,
) -> Vec<String> {
    let Ok(valid_class) = validate_jvm_class_name(class_name) else {
        return Vec::new();
    };
    let Ok(valid_file) = validate_source_file_name(file_name) else {
        return Vec::new();
    };

    let outer = strip_inner_class_suffix(valid_class);
    let pkg_dir = outer
        .rsplit_once('.')
        .map(|(pkg, _)| pkg.replace('.', "/"))
        .unwrap_or_default();

    let lang_order: [&str; 2] = if valid_file.to_ascii_lowercase().ends_with(".kt") {
        ["kotlin", "java"]
    } else {
        ["java", "kotlin"]
    };

    let mut module_dirs: Vec<(String, Vec<String>)> = Vec::new();
    if let Some(proj) = android_project {
        for m in &proj.modules {
            let mut source_sets = vec!["main".to_owned()];
            let mut seen_sets = HashSet::new();
            seen_sets.insert("main".to_owned());
            for v in &m.variants {
                for fl in &v.flavors {
                    if !fl.is_empty() && seen_sets.insert(fl.clone()) {
                        source_sets.push(fl.clone());
                    }
                }
                if !v.build_type.is_empty() && seen_sets.insert(v.build_type.clone()) {
                    source_sets.push(v.build_type.clone());
                }
                if !v.name.is_empty() && seen_sets.insert(v.name.clone()) {
                    source_sets.push(v.name.clone());
                }
            }
            module_dirs.push((m.dir_rel.trim_matches('/').to_owned(), source_sets));
        }
    }
    if module_dirs.is_empty() {
        module_dirs.push((
            "app".to_owned(),
            vec!["main".to_owned(), "debug".to_owned(), "release".to_owned()],
        ));
        module_dirs.push((String::new(), vec!["main".to_owned()]));
    }

    let mut candidates = Vec::new();
    let mut seen_paths = HashSet::new();
    for (dir_rel, source_sets) in &module_dirs {
        for set in source_sets {
            for lang in lang_order {
                let rel = match (dir_rel.is_empty(), pkg_dir.is_empty()) {
                    (false, false) => format!("{dir_rel}/src/{set}/{lang}/{pkg_dir}/{valid_file}"),
                    (false, true) => format!("{dir_rel}/src/{set}/{lang}/{valid_file}"),
                    (true, false) => format!("src/{set}/{lang}/{pkg_dir}/{valid_file}"),
                    (true, true) => format!("src/{set}/{lang}/{valid_file}"),
                };
                if seen_paths.insert(rel.clone()) {
                    candidates.push(rel);
                }
            }
        }
    }
    candidates
}

/// Resolves a stacktrace frame `(class_name, file_name)` to an existing project-relative path
/// inside the open OpenIDEA workspace (`project.read` sandbox).
pub fn resolve_source_location(
    project: &Project,
    android_project: Option<&AndroidProject>,
    class_name: &str,
    file_name: &str,
) -> Option<String> {
    candidate_source_paths(android_project, class_name, file_name)
        .into_iter()
        .find(|candidate| project.exists(candidate).unwrap_or(false))
}
