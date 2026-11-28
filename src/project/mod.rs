pub mod gradle;
pub mod manifest;
pub mod scanner;

pub use gradle::{
    ParsedGradleModule, parse_build_gradle, parse_settings_gradle, resolve_settings_modules,
    strip_gradle_comments,
};
pub use manifest::{ManifestInfo, normalize_activity_name, parse_android_manifest};
pub use scanner::scan_workspace_project;

use crate::models::{AndroidModule, OutputMetadata};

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
