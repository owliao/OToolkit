use openidea_plugin::host::Project;

use crate::models::AndroidProject;
use crate::project::{
    assemble_android_module, parse_android_manifest, parse_build_gradle, resolve_settings_modules,
};

/// Scans an open OpenIDEA workspace into an [`AndroidProject`] using the Phase 1 pure-Rust
/// Gradle and Manifest parsers.
///
/// Returns `None` when the workspace cannot be read or does not appear to be an Android Gradle
/// project (no settings file, no `gradlew`, and no detected Android application modules).
pub fn scan_workspace_project(project: &Project) -> Option<AndroidProject> {
    let root_path = project.root().ok()?.replace('\\', "/");

    let has_gradlew = project.exists("gradlew").unwrap_or(false)
        || project.exists("gradlew.bat").unwrap_or(false);

    let settings_content = project
        .read_file("settings.gradle.kts")
        .or_else(|_| project.read_file("settings.gradle"))
        .ok();

    let has_app_build = project.exists("app/build.gradle.kts").unwrap_or(false)
        || project.exists("app/build.gradle").unwrap_or(false);

    let discovered = resolve_settings_modules(settings_content.as_deref(), has_app_build);
    let mut modules = Vec::new();

    for (gradle_path, dir_rel) in discovered {
        let dir_clean = dir_rel.trim_matches('/');
        let kts_path = if dir_clean.is_empty() {
            "build.gradle.kts".to_owned()
        } else {
            format!("{dir_clean}/build.gradle.kts")
        };
        let groovy_path = if dir_clean.is_empty() {
            "build.gradle".to_owned()
        } else {
            format!("{dir_clean}/build.gradle")
        };

        let Some(build_src) = project
            .read_file(&kts_path)
            .or_else(|_| project.read_file(&groovy_path))
            .ok()
        else {
            continue;
        };

        let Some(parsed_gradle) = parse_build_gradle(&gradle_path, dir_clean, &build_src) else {
            continue;
        };

        let manifest_path = if dir_clean.is_empty() {
            "src/main/AndroidManifest.xml".to_owned()
        } else {
            format!("{dir_clean}/src/main/AndroidManifest.xml")
        };
        let manifest = project
            .read_file(&manifest_path)
            .ok()
            .and_then(|xml| parse_android_manifest(&xml).ok());

        modules.push(assemble_android_module(parsed_gradle, manifest));
    }

    if modules.is_empty() && settings_content.is_none() && !has_gradlew {
        return None;
    }

    Some(AndroidProject {
        root_path,
        modules,
        has_gradlew,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    #[test]
    fn scans_multi_module_android_project_and_skips_library_modules() {
        let mock = MockHost::install().with_capabilities(&["project.read"]);
        mock.set_project_root(Some("/workspace/demo"));
        mock.add_file("gradlew", "#!/bin/sh");
        mock.add_file(
            "settings.gradle.kts",
            r#"
            rootProject.name = "Demo"
            include(":app", ":core:ui")
            "#,
        );
        mock.add_file(
            "app/build.gradle.kts",
            r#"
            plugins {
                id("com.android.application")
            }
            android {
                namespace = "com.example.demo"
                defaultConfig {
                    applicationId = "com.example.demo"
                }
                buildTypes {
                    getByName("debug") {
                        applicationIdSuffix = ".debug"
                    }
                }
            }
            "#,
        );
        mock.add_file(
            "app/src/main/AndroidManifest.xml",
            r#"
            <manifest xmlns:android="http://schemas.android.com/apk/res/android">
                <uses-permission android:name="android.permission.CAMERA" />
                <application>
                    <activity android:name=".MainActivity">
                        <intent-filter>
                            <action android:name="android.intent.action.MAIN" />
                            <category android:name="android.intent.category.LAUNCHER" />
                        </intent-filter>
                    </activity>
                </application>
            </manifest>
            "#,
        );
        mock.add_file(
            "core/ui/build.gradle.kts",
            r#"
            plugins {
                id("com.android.library")
            }
            android {
                namespace = "com.example.core.ui"
            }
            "#,
        );

        let inv = mock.invocation();
        let proj = inv.project().expect("mock project");
        let parsed = scan_workspace_project(&proj).expect("should detect android project");

        assert_eq!(parsed.root_path, "/workspace/demo");
        assert!(parsed.has_gradlew);
        assert_eq!(parsed.modules.len(), 1);
        let app = &parsed.modules[0];
        assert_eq!(app.gradle_path, ":app");
        assert_eq!(app.launcher_activity.as_deref(), Some("com.example.demo.MainActivity"));
        assert_eq!(app.permissions, vec!["android.permission.CAMERA"]);
        let debug = app
            .variants
            .iter()
            .find(|v| v.name == "debug")
            .expect("debug variant");
        assert_eq!(debug.application_id.as_deref(), Some("com.example.demo.debug"));
    }

    #[test]
    fn returns_none_for_non_android_workspace() {
        let mock = MockHost::install().with_capabilities(&["project.read"]);
        mock.add_file("Cargo.toml", "[package]\nname = \"other\"");
        let inv = mock.invocation();
        let proj = inv.project().expect("mock project");
        assert!(scan_workspace_project(&proj).is_none());
    }
}
