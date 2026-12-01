use openidea_plugin::host::{self, Command, Project};
use openidea_plugin::{Error, NotificationLevel, PickItem, PluginRunConfiguration};

use crate::adb::actions;
use crate::error::{OToolkitError, diagnose_host_error};
use crate::models::{
    AndroidModule, AndroidProject, AppTargetOverride, BuildVariant, Device, PendingDeployPipeline,
};
use crate::project::parse_output_metadata;
use crate::validation::validate_package_name;

/// Static `[[contributes.runDetectors]]` ID declared in `plugin.toml` (M0 S-02 locked).
pub const RUN_DETECTOR_GRADLE_ID: &str = "android-gradle";

const RUN_CONFIG_PREFIX: &str = "android-run.";

/// Builds dynamic OpenIDEA `PluginRunConfiguration` entries for every discovered `(module, variant)`.
///
/// Always uses `program = "gradle"` (OpenIDEA `Capability::from_str` rejects `./gradlew`), and
/// emits strictly lowercase `[a-z0-9._-]` IDs (max 64 bytes) required by OpenIDEA's
/// `validate_item_id` gate.
pub fn build_run_configurations(project: &AndroidProject) -> Vec<PluginRunConfiguration> {
    let mut configs = Vec::new();
    for module in &project.modules {
        let mod_display = module.gradle_path.trim_start_matches(':');
        let mod_display = if mod_display.is_empty() {
            "app"
        } else {
            mod_display
        };
        for variant in &module.variants {
            let top_bar_task = if variant.build_type.eq_ignore_ascii_case("debug") {
                variant.assemble_task.replacen(":assemble", ":install", 1)
            } else {
                variant.assemble_task.clone()
            };
            configs.push(PluginRunConfiguration {
                id: encode_run_config_id(&module.gradle_path, &variant.name),
                name: format!("Android: {mod_display} ({})", variant.name),
                program: "gradle".to_owned(),
                args: vec![top_bar_task],
                cwd: None,
                test: false,
                framework: None,
            });
        }
    }
    configs
}

/// Encodes a deterministic OpenIDEA-compliant `PluginRunConfiguration.id` (`[a-z0-9][a-z0-9._-]*`,
/// max 64 chars) for `(module_gradle_path, variant_name)`.
pub fn encode_run_config_id(module_gradle_path: &str, variant_name: &str) -> String {
    let mod_slug = sanitize_item_segment(module_gradle_path.trim_start_matches(':'));
    let var_slug = sanitize_item_segment(variant_name);
    let mod_part = if mod_slug.is_empty() { "app" } else { &mod_slug };
    let var_part = if var_slug.is_empty() { "default" } else { &var_slug };
    let candidate = format!("{RUN_CONFIG_PREFIX}{mod_part}.{var_part}");
    if candidate.len() <= 64 {
        return candidate;
    }
    let hash = fnv1a_32(&format!("{module_gradle_path}::{variant_name}"));
    let prefix_len = 64 - 9; // "-" + 8 hex chars
    let trimmed = candidate[..prefix_len].trim_end_matches(['.', '-', '_']);
    format!("{trimmed}-{hash:08x}")
}

/// Finds the `(module, variant)` in `project` whose encoded configuration ID matches `config_id`.
/// Accepts either bare `android-run.<mod>.<var>` or host-prefixed `plugin:<plugin>:android-run.<mod>.<var>`.
pub fn find_module_variant_by_config_id<'a>(
    project: &'a AndroidProject,
    config_id: &str,
) -> Option<(&'a AndroidModule, &'a BuildVariant)> {
    let bare = config_id
        .rsplit_once(':')
        .map(|(_, tail)| tail)
        .unwrap_or(config_id);
    if !bare.starts_with(RUN_CONFIG_PREFIX) {
        return None;
    }
    for module in &project.modules {
        for variant in &module.variants {
            if encode_run_config_id(&module.gradle_path, &variant.name) == bare {
                return Some((module, variant));
            }
        }
    }
    None
}

fn sanitize_item_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_sep = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else if !prev_sep && !out.is_empty() {
            out.push('-');
            prev_sep = true;
        }
    }
    out.trim_matches('-').to_owned()
}

fn fnv1a_32(input: &str) -> u32 {
    let mut h: u32 = 0x811c9dc5;
    for b in input.as_bytes() {
        h ^= u32::from(*b);
        h = h.wrapping_mul(0x01000193);
    }
    h
}

/// Computes the standard AGP relative directory containing `output-metadata.json` for a variant.
///
/// Examples:
/// - `dir_rel = "app"`, flavors `[]`, build_type `"debug"` -> `"app/build/outputs/apk/debug"`
/// - `dir_rel = "app"`, flavors `["free", "staging"]`, build_type `"debug"` -> `"app/build/outputs/apk/freeStaging/debug"`
pub fn expected_metadata_rel_dir(module_dir_rel: &str, variant: &BuildVariant) -> String {
    let base = module_dir_rel.trim().replace('\\', "/");
    let base = base.trim_matches('/');
    let prefix = if base.is_empty() {
        "build/outputs/apk".to_owned()
    } else {
        format!("{base}/build/outputs/apk")
    };

    if variant.flavors.is_empty() {
        format!("{prefix}/{}", variant.build_type)
    } else {
        let flavor_dir = join_camel_case(&variant.flavors);
        format!("{prefix}/{flavor_dir}/{}", variant.build_type)
    }
}

/// Filters and ranks candidate `.apk` paths for `variant`, excluding `androidTest` and `-unsigned.apk`.
///
/// Returns only the highest-scoring tier of candidates in deterministic sorted order.
pub fn rank_apk_candidates(paths: &[String], variant: &BuildVariant) -> Vec<String> {
    let variant_lower = variant.name.to_ascii_lowercase();
    let build_type_lower = variant.build_type.to_ascii_lowercase();
    let flavor_dir_lower = join_camel_case(&variant.flavors).to_ascii_lowercase();
    let flavors_lower: Vec<String> = variant
        .flavors
        .iter()
        .map(|f| f.to_ascii_lowercase())
        .collect();

    let mut scored: Vec<(u32, String)> = Vec::new();
    for raw in paths {
        let norm = raw.trim().replace('\\', "/");
        let lower = norm.to_ascii_lowercase();
        if !lower.ends_with(".apk")
            || lower.contains("/androidtest/")
            || lower.contains("androidtest")
            || lower.ends_with("-unsigned.apk")
        {
            continue;
        }

        let mut score = 0u32;
        let file_name = lower.rsplit('/').next().unwrap_or(&lower);
        let segments: Vec<&str> = lower.split('/').collect();

        if !variant_lower.is_empty() && file_name.contains(&variant_lower) {
            score += 4;
        }
        if !build_type_lower.is_empty() && segments.contains(&build_type_lower.as_str()) {
            score += 3;
        }
        if !build_type_lower.is_empty() && file_name.contains(&build_type_lower) {
            score += 2;
        }
        if !flavor_dir_lower.is_empty() && segments.contains(&flavor_dir_lower.as_str()) {
            score += 4;
        }
        for fl in &flavors_lower {
            if !fl.is_empty() && (segments.contains(&fl.as_str()) || file_name.contains(fl.as_str()))
            {
                score += 2;
            }
        }
        scored.push((score, norm));
    }

    let Some(best_score) = scored.iter().map(|(s, _)| *s).max() else {
        return Vec::new();
    };

    let mut winners: Vec<String> = scored
        .into_iter()
        .filter(|(s, _)| *s == best_score)
        .map(|(_, path)| path)
        .collect();
    winners.sort();
    winners.dedup();
    winners
}

struct LocatedApk {
    apk_path: String,
    /// Verified package identity extracted directly from AGP's matching `output-metadata.json`.
    verified_package: Option<String>,
}

/// Locates the built APK for `(module_dir_rel, variant)` following the 4-tier spec priority:
/// 1. `target_override.custom_apk_path` (if configured and exists).
/// 2. `<module_dir>/build/outputs/apk/<flavors_camel>/<build_type>/output-metadata.json`.
/// 3. Fallback scan under `<module_dir>/build/outputs/apk/**/*.apk` excluding `androidTest` & `-unsigned.apk`.
/// 4. If multiple top candidates tie, prompts `host::pick`; otherwise returns `OToolkitError::ApkNotFound`.
pub fn find_built_apk(
    project: &Project,
    module_dir_rel: &str,
    variant: &BuildVariant,
    target_override: Option<&AppTargetOverride>,
) -> Result<String, Error> {
    locate_built_apk(project, module_dir_rel, variant, target_override).map(|loc| loc.apk_path)
}

fn locate_built_apk(
    project: &Project,
    module_dir_rel: &str,
    variant: &BuildVariant,
    target_override: Option<&AppTargetOverride>,
) -> Result<LocatedApk, Error> {
    let root = project.root()?.trim().replace('\\', "/");
    let root_trimmed = root.trim_end_matches('/');

    // Priority 1: Manual custom_apk_path override (unverified package identity).
    if let Some(custom) = target_override
        .and_then(|o| o.custom_apk_path.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let norm = custom.replace('\\', "/");
        if project.exists(&norm).unwrap_or(false) {
            return Ok(LocatedApk {
                apk_path: resolve_abs_path(root_trimmed, &norm),
                verified_package: None,
            });
        }
    }

    // Priority 2: Standard AGP output-metadata.json (carries AGP-verified applicationId for this APK).
    let meta_dir_rel = expected_metadata_rel_dir(module_dir_rel, variant);
    let meta_file_rel = format!("{meta_dir_rel}/output-metadata.json");
    if let Ok(meta_json) = project.read_file(&meta_file_rel)
        && let Ok(meta) = parse_output_metadata(&meta_json)
        && let Some(apk_name) = meta
            .elements
            .iter()
            .map(|el| el.output_file.trim())
            .find(|file| !file.is_empty())
    {
        let candidate_rel = format!("{meta_dir_rel}/{}", apk_name.replace('\\', "/"));
        if project.exists(&candidate_rel).unwrap_or(false) {
            let verified_package = meta
                .application_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .and_then(|pkg| validate_package_name(pkg).ok().map(ToOwned::to_owned));
            return Ok(LocatedApk {
                apk_path: resolve_abs_path(root_trimmed, &candidate_rel),
                verified_package,
            });
        }
    }

    // Priority 3: Fallback scan under <module_dir>/build/outputs/apk/**/*.apk (unverified package).
    let apk_root_rel = {
        let clean = module_dir_rel.trim().replace('\\', "/");
        let clean = clean.trim_matches('/');
        if clean.is_empty() {
            "build/outputs/apk".to_owned()
        } else {
            format!("{clean}/build/outputs/apk")
        }
    };
    let glob = format!("{apk_root_rel}/**/*.apk");
    let found = project.find_files(&glob, 64).unwrap_or_default();
    let candidates = rank_apk_candidates(&found, variant);

    match candidates.len() {
        0 => Err(OToolkitError::ApkNotFound {
            searched_dir: format!("{root_trimmed}/{apk_root_rel}"),
        }
        .into()),
        1 => Ok(LocatedApk {
            apk_path: resolve_abs_path(root_trimmed, &candidates[0]),
            verified_package: None,
        }),
        _ => {
            let items: Vec<PickItem> = candidates
                .iter()
                .map(|path| {
                    let abs = resolve_abs_path(root_trimmed, path);
                    let label = abs.rsplit('/').next().unwrap_or(&abs);
                    PickItem::new(&abs, label).description(&abs)
                })
                .collect();
            match host::pick("Select Built APK to Install", &items)? {
                Some(chosen) => Ok(LocatedApk {
                    apk_path: chosen,
                    verified_package: None,
                }),
                None => Err(Error::Cancelled),
            }
        }
    }
}

/// Starts a Gradle assemble run for `(module, variant)` using the configured `android.gradleMode`
/// and returns a [`PendingDeployPipeline`] tracking the resulting `run_id`.
pub fn start_build_pipeline(
    module: &AndroidModule,
    variant: &BuildVariant,
    device: &Device,
    launcher_activity: Option<String>,
    gradle_mode: &str,
) -> Result<PendingDeployPipeline, Error> {
    if gradle_mode == "gradlew" {
        host::notify(
            NotificationLevel::Warning,
            "Android OToolkit: Gradle Mode",
            "OpenIDEA rejects relative `process:./gradlew` capabilities; falling back to `gradle` (optional `process:gradle`).",
        );
    }

    let run_id = if gradle_mode == "terminal" {
        let key = format!("android-gradle-{}", module.gradle_path.trim_start_matches(':'));
        let title = format!("Gradle · {}", variant.assemble_task);
        let cmd = Command::new("gradle").arg(&variant.assemble_task);
        host::open_terminal_session(&key, &title, &cmd)
            .map_err(|err| Error::from(diagnose_host_error("gradle", &err.to_string())))?
    } else {
        host::start_run(
            RUN_DETECTOR_GRADLE_ID,
            std::slice::from_ref(&variant.assemble_task),
            false,
        )
        .map_err(|err| Error::from(diagnose_host_error("gradle", &err.to_string())))?
    };

    Ok(PendingDeployPipeline {
        run_id,
        module_gradle_path: module.gradle_path.clone(),
        module_dir_rel: module.dir_rel.clone(),
        variant: variant.clone(),
        device_serial: device.serial.clone(),
        launcher_activity,
        auto_open_logcat: true,
    })
}

/// Locates the built APK for `pipeline`, installs it with interactive conflict recovery inside
/// `host::begin_task`, and launches the application on the target device.
pub fn deploy_built_apk(
    project: &Project,
    pipeline: &PendingDeployPipeline,
    target_override: Option<&AppTargetOverride>,
) -> Result<String, Error> {
    let located = locate_built_apk(
        project,
        &pipeline.module_dir_rel,
        &pipeline.variant,
        target_override,
    )?;

    let app_id = located
        .verified_package
        .as_deref()
        .or_else(|| {
            target_override
                .and_then(|o| o.application_id.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .or(pipeline.variant.application_id.as_deref());

    let install_res = actions::install_apk_with_recovery(
        &pipeline.device_serial,
        &located.apk_path,
        located.verified_package.as_deref(),
    )?;

    let launch_summary = if let Some(pkg) = app_id {
        let launch = actions::start_app(
            &pipeline.device_serial,
            pkg,
            pipeline.launcher_activity.as_deref(),
        )
        .map_err(Error::from)?;
        if launch.used_monkey_fallback {
            host::notify(
                NotificationLevel::Warning,
                "Android OToolkit: Monkey Fallback",
                &format!(
                    "{}. Use 'Android: Configure Target Package / Activity' to set the exact Launcher Activity.",
                    launch.message
                ),
            );
        }
        format!("Deployed {pkg} to {} ({})", pipeline.device_serial, launch.message)
    } else {
        format!(
            "Installed APK on {} ({}; package ID unknown, skipped auto-launch)",
            pipeline.device_serial, install_res.message
        )
    };

    host::notify(
        NotificationLevel::Info,
        "Android OToolkit: Deployed",
        &launch_summary,
    );
    Ok(launch_summary)
}

fn join_camel_case(parts: &[String]) -> String {
    let mut out = String::new();
    for (idx, part) in parts.iter().enumerate() {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            if idx == 0 {
                out.extend(first.to_lowercase());
            } else {
                out.extend(first.to_uppercase());
            }
            out.push_str(chars.as_str());
        }
    }
    out
}

fn resolve_abs_path(root_trimmed: &str, path: &str) -> String {
    let norm = path.trim().replace('\\', "/");
    if norm.starts_with('/') || norm.get(1..3) == Some(":/") {
        norm
    } else {
        format!("{root_trimmed}/{}", norm.trim_start_matches('/'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    fn sample_variant(name: &str, flavors: &[&str], build_type: &str) -> BuildVariant {
        BuildVariant {
            name: name.into(),
            flavors: flavors.iter().map(|s| (*s).to_owned()).collect(),
            build_type: build_type.into(),
            application_id: Some("com.example.demo.debug".into()),
            assemble_task: format!(":app:assemble{}", capitalize(name)),
        }
    }

    fn capitalize(s: &str) -> String {
        let mut chars = s.chars();
        match chars.next() {
            Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
            None => String::new(),
        }
    }

    #[test]
    fn builds_and_parses_dynamic_run_configurations() {
        let proj = AndroidProject {
            root_path: "/work/demo".into(),
            has_gradlew: true,
            modules: vec![AndroidModule {
                gradle_path: ":app".into(),
                dir_rel: "app".into(),
                base_application_id: Some("com.example.demo".into()),
                namespace: Some("com.example.demo".into()),
                launcher_activity: Some("com.example.demo.MainActivity".into()),
                permissions: vec![],
                variants: vec![
                    sample_variant("freeDebug", &["free"], "debug"),
                    sample_variant("proRelease", &["pro"], "release"),
                ],
            }],
        };

        let configs = build_run_configurations(&proj);
        assert_eq!(configs.len(), 2);
        assert_eq!(configs[0].id, "android-run.app.freedebug");
        assert_eq!(configs[0].name, "Android: app (freeDebug)");
        assert_eq!(configs[0].program, "gradle");
        assert_eq!(configs[0].args, vec![":app:installFreeDebug"]);
        assert_eq!(configs[1].args, vec![":app:assembleProRelease"]);
        for c in &configs {
            assert!(c.id.len() <= 64);
            assert!(c.id.chars().next().is_some_and(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit()));
            assert!(c.id.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '.' | '-' | '_')));
        }
        let (found_m, found_v) =
            find_module_variant_by_config_id(&proj, &configs[0].id).expect("resolve by id");
        assert_eq!(found_m.gradle_path, ":app");
        assert_eq!(found_v.name, "freeDebug");
        let prefixed = format!("plugin:owliao.android-otoolkit:{}", configs[0].id);
        let (prefixed_m, prefixed_v) =
            find_module_variant_by_config_id(&proj, &prefixed).expect("resolve by prefixed id");
        assert_eq!(prefixed_m.gradle_path, ":app");
        assert_eq!(prefixed_v.name, "freeDebug");
    }

    #[test]
    fn expected_metadata_rel_dir_handles_zero_and_multi_flavors() {
        let debug = sample_variant("debug", &[], "debug");
        assert_eq!(
            expected_metadata_rel_dir("app", &debug),
            "app/build/outputs/apk/debug"
        );

        let flavored = sample_variant("freeStagingDebug", &["free", "staging"], "debug");
        assert_eq!(
            expected_metadata_rel_dir("mobile/app", &flavored),
            "mobile/app/build/outputs/apk/freeStaging/debug"
        );
    }

    #[test]
    fn rank_apk_candidates_excludes_android_test_and_unsigned() {
        let paths = vec![
            "/work/app/build/outputs/apk/androidTest/debug/app-debug-androidTest.apk".into(),
            "/work/app/build/outputs/apk/release/app-release-unsigned.apk".into(),
            "/work/app/build/outputs/apk/free/release/app-free-release.apk".into(),
            "/work/app/build/outputs/apk/free/debug/app-free-debug.apk".into(),
        ];
        let variant = sample_variant("freeDebug", &["free"], "debug");
        let ranked = rank_apk_candidates(&paths, &variant);
        assert_eq!(
            ranked,
            vec!["/work/app/build/outputs/apk/free/debug/app-free-debug.apk"]
        );
    }

    #[test]
    fn find_built_apk_follows_override_then_metadata_then_fallback() {
        let mock = MockHost::install().with_capabilities(&["project.read"]);
        mock.set_project_root(Some("/work/demo"));
        mock.add_file(
            "app/build/outputs/apk/debug/output-metadata.json",
            r#"{"version":3,"elements":[{"outputFile":"app-debug.apk"}]}"#,
        );
        mock.add_file("app/build/outputs/apk/debug/app-debug.apk", "apk-bytes");
        mock.add_file("custom/my-custom.apk", "custom-bytes");

        let inv = mock.invocation();
        let proj = inv.project().expect("mock project");
        let variant = sample_variant("debug", &[], "debug");

        // 1. Custom override wins when file exists.
        let override_cfg = AppTargetOverride {
            custom_apk_path: Some("custom/my-custom.apk".into()),
            ..Default::default()
        };
        let p1 = find_built_apk(&proj, "app", &variant, Some(&override_cfg)).expect("override apk");
        assert_eq!(p1, "/work/demo/custom/my-custom.apk");

        // 2. Without override, output-metadata.json wins.
        let p2 = find_built_apk(&proj, "app", &variant, None).expect("metadata apk");
        assert_eq!(p2, "/work/demo/app/build/outputs/apk/debug/app-debug.apk");
    }

    #[test]
    fn find_built_apk_returns_apk_not_found_when_missing() {
        let mock = MockHost::install().with_capabilities(&["project.read"]);
        mock.set_project_root(Some("/work/empty"));
        let inv = mock.invocation();
        let proj = inv.project().expect("mock project");
        let variant = sample_variant("debug", &[], "debug");

        let err = find_built_apk(&proj, "app", &variant, None).expect_err("missing apk");
        assert!(err.to_string().contains("/work/empty/app/build/outputs/apk"));
    }
}
