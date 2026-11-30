use std::cmp::Ordering;

use openidea_android_otoolkit::project::version_catalog::{
    CatalogCompletionContext, CatalogRefSection, TomlCursorHit, VersionSpec,
    extract_gradle_catalog_refs, find_gradle_completion_context, find_toml_completion_context,
    find_toml_cursor_hit, is_gradle_build_file, is_version_catalog_file,
    normalize_accessor_match_key, parse_settings_version_catalogs, parse_version_catalog,
    resolve_gradle_ref, to_gradle_accessor,
};
use openidea_android_otoolkit::tools::maven_updates::{
    compare_versions, is_prerelease, maven_metadata_urls_for_artifact,
    maven_metadata_urls_for_plugin, parse_maven_metadata_versions, pick_latest_version,
};
use openidea_plugin::Position;

const SAMPLE_TOML: &str = r#"
[versions]
agp = "8.7.2"
kotlin = "2.0.21"
coreKtx = "1.13.1"
retrofit = { require = "2.11.0" } # inline rich version

[libraries]
androidx-core-ktx = { group = "androidx.core", name = "core-ktx", version.ref = "coreKtx" }
okhttp = { module = "com.squareup.okhttp3:okhttp", version = "4.12.0" }
gson = "com.google.code.gson:gson:2.11.0"

[plugins]
android-application = { id = "com.android.application", version.ref = "agp" }
kotlin-android = { id = "org.jetbrains.kotlin.android", version = { ref = "kotlin" } }

[bundles]
networking = [
    "okhttp",
    "gson",
]
"#;

#[test]
fn parses_versions_libraries_plugins_and_multiline_bundles() {
    let cat = parse_version_catalog(
        "libs",
        "/work/demo/gradle/libs.versions.toml",
        "gradle/libs.versions.toml",
        SAMPLE_TOML,
    );

    assert_eq!(cat.versions.len(), 4);
    assert_eq!(cat.libraries.len(), 3);
    assert_eq!(cat.plugins.len(), 2);
    assert_eq!(cat.bundles.len(), 1);

    let core = cat
        .find_library_by_accessor("androidx.core.ktx")
        .expect("find core-ktx");
    assert_eq!(core.group, "androidx.core");
    assert_eq!(core.artifact, "core-ktx");
    assert_eq!(core.version, VersionSpec::Ref("coreKtx".into()));
    assert_eq!(cat.resolve_version(&core.version), Some("1.13.1"));

    let gson = cat.find_library_by_accessor("gson").expect("gson");
    assert_eq!(gson.group, "com.google.code.gson");
    assert_eq!(cat.resolve_version(&gson.version), Some("2.11.0"));

    let agp_plugin = cat
        .find_plugin_by_accessor("android.application")
        .expect("android-application");
    assert_eq!(agp_plugin.id, "com.android.application");
    assert_eq!(cat.resolve_version(&agp_plugin.version), Some("8.7.2"));

    let kotlin_plugin = cat
        .find_plugin_by_accessor("kotlin.android")
        .expect("kotlin-android");
    assert_eq!(kotlin_plugin.version, VersionSpec::Ref("kotlin".into()));
    assert_eq!(cat.resolve_version(&kotlin_plugin.version), Some("2.0.21"));

    let bundle = cat
        .find_bundle_by_accessor("networking")
        .expect("networking bundle");
    assert_eq!(bundle.members.len(), 2);
    assert_eq!(bundle.members[0].0, "okhttp");
    assert_eq!(bundle.members[1].0, "gson");
}

#[test]
fn extracts_and_resolves_gradle_references_and_toml_internal_hits() {
    let cat = parse_version_catalog(
        "libs",
        "/work/demo/gradle/libs.versions.toml",
        "gradle/libs.versions.toml",
        SAMPLE_TOML,
    );

    let gradle_kts = r#"
plugins {
    alias(libs.plugins.android.application)
}
dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.bundles.networking)
    // libs.gson should be ignored in comment
}
val ver = libs.versions.coreKtx.get()
"#;

    let refs = extract_gradle_catalog_refs(gradle_kts, &["libs"], 0, 20);
    assert_eq!(refs.len(), 4);
    assert_eq!(refs[0].section, CatalogRefSection::Plugin);
    assert_eq!(refs[0].accessor, "android.application");
    assert_eq!(refs[1].section, CatalogRefSection::Library);
    assert_eq!(refs[1].accessor, "androidx.core.ktx");
    assert_eq!(refs[2].section, CatalogRefSection::Bundle);
    assert_eq!(refs[2].accessor, "networking");
    assert_eq!(refs[3].section, CatalogRefSection::Version);
    assert_eq!(refs[3].accessor, "coreKtx");

    for r in &refs {
        assert!(resolve_gradle_ref(std::slice::from_ref(&cat), r).is_some());
    }

    // Internal TOML cursor hit on version.ref = "coreKtx"
    let core = cat.find_library_by_key("androidx-core-ktx").expect("core");
    let ref_span = core.version_ref_span.expect("version_ref_span");
    let hit = find_toml_cursor_hit(&cat, Position::new(ref_span.line, ref_span.start_col + 1));
    assert!(matches!(
        hit,
        Some(TomlCursorHit::VersionRef {
            key: "coreKtx",
            target: Some(_),
            ..
        })
    ));

    // Completion contexts
    let gradle_comp = find_gradle_completion_context(
        "implementation(libs.androidx.)",
        Position::new(0, 29),
        &["libs"],
    );
    assert!(matches!(
        gradle_comp,
        Some(CatalogCompletionContext::Gradle {
            section: None,
            ref typed_prefix,
            ..
        }) if typed_prefix == "androidx."
    ));

    let gradle_pre_dot = find_gradle_completion_context(
        "implementation(lib",
        Position::new(0, 18),
        &["libs"],
    );
    assert!(matches!(
        gradle_pre_dot,
        Some(CatalogCompletionContext::GradleAlias {
            ref typed_prefix,
            inside_plugins_call: false,
            needs_closing_paren: true,
            ..
        }) if typed_prefix == "lib"
    ));

    let gradle_dsl = find_gradle_completion_context(
        "dependencies {\n    imp\n}",
        Position::new(1, 7),
        &["libs"],
    );
    assert!(matches!(
        gradle_dsl,
        Some(CatalogCompletionContext::GradleDslKeyword {
            ref typed_prefix,
            ..
        }) if typed_prefix == "imp"
    ));

    let toml_comp = find_toml_completion_context(
        "[libraries]\nfoo = { module = \"a:b\", version.ref = \"cor\" }",
        Position::new(1, 42),
    );
    assert!(matches!(
        toml_comp,
        Some(CatalogCompletionContext::TomlVersionRef { ref typed_prefix, .. }) if typed_prefix == "cor"
    ));

    assert!(is_gradle_build_file("/work/app/build.gradle.kts"));
    assert!(is_gradle_build_file("/work/app/build.gradle"));
    assert!(!is_gradle_build_file("/work/app/MainActivity.kt"));
    assert!(is_version_catalog_file("/work/gradle/libs.versions.toml"));
    assert!(!is_version_catalog_file("/work/Cargo.toml"));
    assert_eq!(to_gradle_accessor("androidx-core_ktx"), "androidx.core.ktx");
    assert_eq!(
        normalize_accessor_match_key("androidx-core-ktx"),
        normalize_accessor_match_key("androidx.coreKtx")
    );
}

#[test]
fn parses_settings_custom_catalogs_and_maven_metadata_versions() {
    let settings = r#"
    dependencyResolutionManagement {
        versionCatalogs {
            create("testLibs") {
                from(files("gradle/testLibs.versions.toml"))
            }
        }
    }
    "#;
    let custom = parse_settings_version_catalogs(settings);
    assert_eq!(
        custom,
        vec![("testLibs".into(), "gradle/testLibs.versions.toml".into())]
    );

    let metadata_xml = r#"
    <metadata>
      <groupId>androidx.core</groupId>
      <artifactId>core-ktx</artifactId>
      <versioning>
        <latest>1.16.0-alpha02</latest>
        <release>1.15.0</release>
        <versions>
          <version>1.13.1</version>
          <version>1.14.0-beta01</version>
          <version>1.15.0</version>
          <version>1.16.0-alpha02</version>
        </versions>
      </versioning>
    </metadata>
    "#;
    let versions = parse_maven_metadata_versions(metadata_xml);
    assert_eq!(versions.len(), 4);
    assert!(is_prerelease("1.16.0-alpha02"));
    assert!(!is_prerelease("1.15.0"));
    assert_eq!(compare_versions("1.15.0", "1.13.1"), Ordering::Greater);
    assert_eq!(
        compare_versions("1.15.0", "1.15.0-rc01"),
        Ordering::Greater
    );

    // Stable current ignores alpha02 and picks 1.15.0
    assert_eq!(
        pick_latest_version("1.13.1", &versions).as_deref(),
        Some("1.15.0")
    );
    // Pre-release current may advance to 1.16.0-alpha02
    assert_eq!(
        pick_latest_version("1.14.0-beta01", &versions).as_deref(),
        Some("1.16.0-alpha02")
    );

    let google_urls = maven_metadata_urls_for_artifact("androidx.core", "core-ktx");
    assert_eq!(google_urls[0].0, "Google Maven");
    let central_urls = maven_metadata_urls_for_artifact("com.squareup.okhttp3", "okhttp");
    assert_eq!(central_urls[0].0, "Maven Central");
    let plugin_urls = maven_metadata_urls_for_plugin("com.android.application");
    assert_eq!(plugin_urls[0].0, "Google Maven");
    assert_eq!(plugin_urls[1].0, "Gradle Plugin Portal");
}
