use openidea_android_otoolkit::project::{
    assemble_android_module, extract_primary_apk_filename, normalize_activity_name,
    parse_android_manifest, parse_build_gradle, parse_output_metadata, parse_settings_gradle,
    resolve_settings_modules, strip_gradle_comments,
};

const SETTINGS_GROOVY: &str = include_str!("fixtures/project/settings_groovy_multiline.gradle");
const SETTINGS_KTS: &str = include_str!("fixtures/project/settings_kts_multi_module.gradle.kts");
const BUILD_GROOVY: &str = include_str!("fixtures/project/build_groovy_single.gradle");
const BUILD_KTS_FLAVORS: &str = include_str!("fixtures/project/build_kts_flavors.gradle.kts");
const BUILD_KTS_LIB: &str = include_str!("fixtures/project/build_kts_library.gradle.kts");
const MANIFEST_STANDARD: &str = include_str!("fixtures/project/manifest_standard.xml");
const MANIFEST_ALIAS: &str = include_str!("fixtures/project/manifest_alias_and_disabled.xml");
const OUTPUT_METADATA: &str = include_str!("fixtures/project/output_metadata_debug.json");

#[test]
fn strip_gradle_comments_preserves_urls_and_quoted_strings() {
    let input = r#"
        // full line comment
        val url = "https://api.example.com/v1" // trailing comment
        val single = 'https://cdn.example.com/*not-a-comment*/'
        /* block comment
           applicationId = "com.fake"
        */
        val triple = """https://multi.example.com // keep"""
        val escaped = "quote \" // still inside string"
    "#;
    let stripped = strip_gradle_comments(input);
    assert!(stripped.contains("https://api.example.com/v1"));
    assert!(stripped.contains("https://cdn.example.com/*not-a-comment*/"));
    assert!(stripped.contains("https://multi.example.com // keep"));
    assert!(stripped.contains(r#"quote \" // still inside string"#));
    assert!(!stripped.contains("full line comment"));
    assert!(!stripped.contains("trailing comment"));
    assert!(!stripped.contains("com.fake"));
}

#[test]
fn parses_groovy_multiline_settings_with_project_dir_override() {
    let modules = parse_settings_gradle(SETTINGS_GROOVY);
    assert_eq!(
        modules,
        vec![
            (":app".into(), "app".into()),
            (":core:network".into(), "core/network".into()),
            (":feature:home".into(), "modules/home-feature".into()),
        ]
    );
}

#[test]
fn parses_kts_multi_module_settings_ignoring_include_build() {
    let crlf = SETTINGS_KTS.replace('\n', "\r\n");
    let modules = parse_settings_gradle(&crlf);
    assert_eq!(
        modules,
        vec![
            (":app".into(), "app".into()),
            (":core:ui".into(), "core/ui".into()),
            (":samples:demo".into(), "custom/demo-app".into()),
        ]
    );
}

#[test]
fn resolve_settings_modules_falls_back_to_app_when_empty() {
    assert_eq!(
        resolve_settings_modules(None, true),
        vec![(":app".into(), "app".into())]
    );
    assert_eq!(
        resolve_settings_modules(Some("rootProject.name = \"Empty\""), true),
        vec![(":app".into(), "app".into())]
    );
    assert!(resolve_settings_modules(None, false).is_empty());
}

#[test]
fn parses_single_module_groovy_with_comments_url_and_default_release() {
    let parsed = parse_build_gradle(":app", "app", BUILD_GROOVY).expect("application module");
    assert_eq!(parsed.gradle_path, ":app");
    assert_eq!(parsed.dir_rel, "app");
    assert_eq!(parsed.namespace.as_deref(), Some("com.example.groovy"));
    assert_eq!(
        parsed.base_application_id.as_deref(),
        Some("com.example.groovy.app")
    );

    assert_eq!(parsed.variants.len(), 2);
    assert_eq!(parsed.variants[0].name, "debug");
    assert_eq!(
        parsed.variants[0].application_id.as_deref(),
        Some("com.example.groovy.app.debug")
    );
    assert_eq!(parsed.variants[0].assemble_task, ":app:assembleDebug");

    assert_eq!(parsed.variants[1].name, "release");
    assert_eq!(
        parsed.variants[1].application_id.as_deref(),
        Some("com.example.groovy.app")
    );
    assert_eq!(parsed.variants[1].assemble_task, ":app:assembleRelease");
}

#[test]
fn parses_kts_multi_dimension_flavors_cartesian_variants_and_suffixes() {
    let parsed =
        parse_build_gradle(":app", "app", BUILD_KTS_FLAVORS).expect("kts application module");
    assert_eq!(parsed.namespace.as_deref(), Some("com.example.kts"));
    assert_eq!(
        parsed.base_application_id.as_deref(),
        Some("com.example.kts.app")
    );

    // 2 tier (free, pro) × 2 env (staging, prod) × 3 buildTypes (debug, release, qa) = 12
    assert_eq!(parsed.variants.len(), 12);

    let free_staging_debug = parsed
        .variants
        .iter()
        .find(|v| v.name == "freeStagingDebug")
        .expect("freeStagingDebug variant");
    assert_eq!(free_staging_debug.flavors, vec!["free", "staging"]);
    assert_eq!(free_staging_debug.build_type, "debug");
    assert_eq!(
        free_staging_debug.application_id.as_deref(),
        Some("com.example.kts.app.free.staging.debug")
    );
    assert_eq!(
        free_staging_debug.assemble_task,
        ":app:assembleFreeStagingDebug"
    );

    let pro_staging_qa = parsed
        .variants
        .iter()
        .find(|v| v.name == "proStagingQa")
        .expect("proStagingQa variant");
    assert_eq!(
        pro_staging_qa.application_id.as_deref(),
        Some("com.example.kts.pro.staging.qa")
    );
    assert_eq!(pro_staging_qa.assemble_task, ":app:assembleProStagingQa");

    let pro_prod_release = parsed
        .variants
        .iter()
        .find(|v| v.name == "proProdRelease")
        .expect("proProdRelease variant");
    assert_eq!(
        pro_prod_release.application_id.as_deref(),
        Some("com.example.kts.pro")
    );
}

#[test]
fn ignores_android_library_modules() {
    assert!(parse_build_gradle(":core:ui", "core/ui", BUILD_KTS_LIB).is_none());
}

#[test]
fn parses_standard_manifest_permissions_and_relative_activity() {
    let manifest = parse_android_manifest(MANIFEST_STANDARD).expect("valid manifest");
    assert_eq!(manifest.package.as_deref(), Some("com.example.legacy"));
    assert_eq!(
        manifest.permissions,
        vec![
            "android.permission.INTERNET".to_owned(),
            "android.permission.CAMERA".to_owned(),
        ]
    );
    assert_eq!(
        manifest.launcher_activity.as_deref(),
        Some(".ui.MainActivity")
    );
}

#[test]
fn parses_activity_alias_and_skips_disabled_removed_and_split_filters() {
    let manifest = parse_android_manifest(MANIFEST_ALIAS).expect("valid alias manifest");
    assert_eq!(manifest.package, None);
    assert_eq!(
        manifest.permissions,
        vec!["android.permission.POST_NOTIFICATIONS".to_owned()]
    );
    assert_eq!(
        manifest.launcher_activity.as_deref(),
        Some(".LauncherAlias")
    );
}

#[test]
fn normalize_activity_name_handles_relative_bare_and_fqcn() {
    assert_eq!(
        normalize_activity_name(".ui.MainActivity", "com.example.demo"),
        "com.example.demo.ui.MainActivity"
    );
    assert_eq!(
        normalize_activity_name("MainActivity", "com.example.demo"),
        "com.example.demo.MainActivity"
    );
    assert_eq!(
        normalize_activity_name("org.other.SplashActivity", "com.example.demo"),
        "org.other.SplashActivity"
    );
    assert_eq!(normalize_activity_name(".MainActivity", ""), ".MainActivity");
}

#[test]
fn assemble_android_module_merges_manifest_fallback_and_normalizes_launcher() {
    let minimal_gradle = r#"
        plugins { id("com.android.application") }
        android {
            defaultConfig { minSdk = 24 }
        }
    "#;
    let gradle = parse_build_gradle(":app", "app", minimal_gradle).expect("minimal app module");
    let manifest = parse_android_manifest(MANIFEST_STANDARD).expect("standard manifest");

    let module = assemble_android_module(gradle, Some(manifest));
    assert_eq!(module.namespace.as_deref(), Some("com.example.legacy"));
    assert_eq!(
        module.launcher_activity.as_deref(),
        Some("com.example.legacy.ui.MainActivity")
    );
    assert_eq!(module.permissions.len(), 2);
    assert_eq!(
        module.variants[0].application_id.as_deref(),
        Some("com.example.legacy")
    );
}

#[test]
fn parses_output_metadata_json_fixture() {
    let meta = parse_output_metadata(OUTPUT_METADATA).expect("valid AGP output-metadata.json");
    assert_eq!(meta.version, Some(3));
    assert_eq!(
        meta.application_id.as_deref(),
        Some("com.owliao.m0sample.debug")
    );
    assert_eq!(meta.variant_name.as_deref(), Some("debug"));
    assert_eq!(meta.elements.len(), 1);
    assert_eq!(meta.elements[0].output_file, "app-debug.apk");

    assert_eq!(
        extract_primary_apk_filename(OUTPUT_METADATA).as_deref(),
        Some("app-debug.apk")
    );
}

#[test]
fn gradle_run_helpers_generate_configs_metadata_dirs_and_apk_ranking() {
    use openidea_android_otoolkit::models::AndroidProject;
    use openidea_android_otoolkit::runner::{
        build_run_configurations, expected_metadata_rel_dir, find_module_variant_by_config_id,
        rank_apk_candidates,
    };

    let gradle = parse_build_gradle(":app", "app", BUILD_KTS_FLAVORS).expect("flavors module");
    let manifest = parse_android_manifest(MANIFEST_STANDARD).expect("manifest");
    let module = assemble_android_module(gradle, Some(manifest));
    let project = AndroidProject {
        root_path: "/work/shop".into(),
        modules: vec![module],
        has_gradlew: true,
    };

    let configs = build_run_configurations(&project);
    assert_eq!(configs.len(), 12);
    assert_eq!(configs.len(), project.modules[0].variants.len());
    assert!(configs.iter().all(|c| c.program == "gradle"));
    // Verify OpenIDEA validate_item_id compliance (lowercase [a-z0-9._-], max 64)
    assert!(configs.iter().all(|c| {
        !c.id.is_empty()
            && c.id.len() <= 64
            && c.id.chars().next().is_some_and(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit())
            && c.id.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '.' | '-' | '_'))
    }));
    assert!(
        configs
            .iter()
            .any(|c| c.name == "Android: app (freeStagingDebug)"
                && c.args == vec![":app:assembleFreeStagingDebug"]
                && find_module_variant_by_config_id(&project, &c.id)
                    .is_some_and(|(m, v)| m.gradle_path == ":app" && v.name == "freeStagingDebug"))
    );

    let free_staging_debug = project.modules[0]
        .variants
        .iter()
        .find(|v| v.name == "freeStagingDebug")
        .expect("freeStagingDebug variant");
    assert_eq!(
        expected_metadata_rel_dir("app", free_staging_debug),
        "app/build/outputs/apk/freeStaging/debug"
    );

    let ranked = rank_apk_candidates(
        &[
            "app/build/outputs/apk/androidTest/freeStaging/debug/app-androidTest.apk".into(),
            "app/build/outputs/apk/freeStaging/release/app-freeStaging-release-unsigned.apk".into(),
            "app/build/outputs/apk/freeStaging/debug/app-freeStaging-debug.apk".into(),
        ],
        free_staging_debug,
    );
    assert_eq!(
        ranked,
        vec!["app/build/outputs/apk/freeStaging/debug/app-freeStaging-debug.apk"]
    );
}
