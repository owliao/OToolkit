use std::fmt;

/// Explicit recovery actions surfaced to the command/UI layer when an ADB or host error occurs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryAction {
    UninstallAndReinstall {
        serial: String,
        package: String,
        apk_path: String,
    },
    DowngradeOrReinstall {
        serial: String,
        package: String,
        apk_path: String,
    },
    AdbReconnect {
        serial: String,
    },
    FallbackMonkeyLaunch {
        serial: String,
        package: String,
    },
    OpenTargetConfig,
    ShowSdkPathGuide,
    OpenPluginPermissions {
        program: &'static str,
    },
    RefreshDevices,
    ShowUdevGuide,
    PromptWifiReconnect,
}

/// Unified domain error type for Android OToolkit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OToolkitError {
    UntrustedProject,
    BinaryNotFound {
        program: &'static str,
        hint: String,
    },
    CapabilityDenied {
        capability: String,
    },
    NoDeviceConnected,
    DeviceUnauthorized {
        serial: String,
    },
    DeviceOffline {
        serial: String,
    },
    PackageNotDetected,
    ApkNotFound {
        searched_dir: String,
    },
    InvalidInput {
        field: &'static str,
        reason: String,
    },
    AdbFailed {
        subcommand: String,
        exit_code: i32,
        stderr: String,
        recovery: Option<Box<RecoveryAction>>,
    },
}

impl fmt::Display for OToolkitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UntrustedProject => write!(
                f,
                "Project is not trusted. Trust this workspace in OpenIDEA before running Android tools."
            ),
            Self::BinaryNotFound { program, hint } => {
                write!(f, "Executable '{program}' is not available. {hint}")
            }
            Self::CapabilityDenied { capability } => {
                write!(
                    f,
                    "Capability '{capability}' was denied. Grant it in Settings > Plugins > Android OToolkit > Permissions."
                )
            }
            Self::NoDeviceConnected => write!(
                f,
                "No online Android device found. Connect via USB, pair over Wi-Fi, or start an emulator."
            ),
            Self::DeviceUnauthorized { serial } => write!(
                f,
                "Device '{serial}' is unauthorized. Accept the USB debugging prompt ('Always allow') on the device, then refresh."
            ),
            Self::DeviceOffline { serial } => write!(
                f,
                "Device '{serial}' is offline. Reconnect Wi-Fi or replug USB, then refresh."
            ),
            Self::PackageNotDetected => write!(
                f,
                "Could not detect Android applicationId automatically. Use 'Android: Configure Target Package / Activity' to set it manually."
            ),
            Self::ApkNotFound { searched_dir } => write!(
                f,
                "No built APK found under '{searched_dir}'. Check Gradle build output or configure a custom APK path."
            ),
            Self::InvalidInput { field, reason } => {
                write!(f, "Invalid {field}: {reason}")
            }
            Self::AdbFailed {
                subcommand,
                exit_code,
                stderr,
                ..
            } => {
                let detail = stderr.trim();
                if detail.is_empty() {
                    write!(f, "adb {subcommand} failed (exit code {exit_code})")
                } else {
                    write!(
                        f,
                        "adb {subcommand} failed (exit code {exit_code}): {detail}"
                    )
                }
            }
        }
    }
}

impl std::error::Error for OToolkitError {}

impl From<OToolkitError> for openidea_plugin::Error {
    fn from(err: OToolkitError) -> Self {
        match err {
            OToolkitError::CapabilityDenied { capability } => {
                openidea_plugin::Error::Denied(capability)
            }
            OToolkitError::InvalidInput { field, reason } => {
                openidea_plugin::Error::Invalid(format!("{field}: {reason}"))
            }
            OToolkitError::BinaryNotFound { .. } | OToolkitError::ApkNotFound { .. } => {
                openidea_plugin::Error::NotFound(err.to_string())
            }
            other => openidea_plugin::Error::Failed(other.to_string()),
        }
    }
}

/// Optional contextual metadata passed to [`diagnose_adb_output`] to populate recovery payloads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AdbErrorContext {
    pub serial: Option<String>,
    pub package: Option<String>,
    pub apk_path: Option<String>,
}

/// Structured diagnosis produced from raw `adb` command output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbDiagnostic {
    pub error: OToolkitError,
    pub user_message: String,
    /// When `true` (e.g., uninstalling a package that is not installed), callers should show
    /// a friendly informational notice rather than treating it as a fatal failure.
    pub non_fatal: bool,
}

impl AdbDiagnostic {
    pub fn recovery(&self) -> Option<&RecoveryAction> {
        match &self.error {
            OToolkitError::AdbFailed { recovery, .. } => recovery.as_deref(),
            OToolkitError::DeviceUnauthorized { .. } => Some(&RecoveryAction::RefreshDevices),
            OToolkitError::BinaryNotFound { .. } => Some(&RecoveryAction::ShowSdkPathGuide),
            _ => None,
        }
    }
}

/// Cross-platform SDK path guidance string for missing executables.
pub fn sdk_path_hint(program: &str) -> String {
    match program {
        "adb" => "Add Android platform-tools to PATH or pick the binary in Settings > Plugins > Android OToolkit > Permissions (macOS: ~/Library/Android/sdk/platform-tools/adb; Windows: %LOCALAPPDATA%\\Android\\Sdk\\platform-tools\\adb.exe; Linux: ~/Android/Sdk/platform-tools/adb).".to_owned(),
        "scrcpy" => "Install scrcpy (e.g. `brew install scrcpy` or package manager) and grant optional `process:scrcpy` permission.".to_owned(),
        "emulator" => "Install Android Emulator via Android SDK Manager (sdk/emulator/emulator) and grant optional `process:emulator` permission.".to_owned(),
        "gradle" => "Install Gradle in PATH or configure the `gradle` binary in Settings > Plugins > Android OToolkit > Permissions.".to_owned(),
        other => format!("Ensure `{other}` is installed in PATH or configured in OpenIDEA plugin permissions."),
    }
}

/// Maps raw OpenIDEA host execution errors (e.g. `Error::Denied` or missing binary) into [`OToolkitError`].
///
/// Covers the M0 S-01 verified `no program was confirmed for <program>` diagnostic where
/// `process:adb` is enabled in plugin permissions but no executable path was bound yet.
pub fn diagnose_host_error(program: &'static str, raw_error: &str) -> OToolkitError {
    let lower = raw_error.to_ascii_lowercase();
    if lower.contains("untrusted") || lower.contains("restricted mode") {
        return OToolkitError::UntrustedProject;
    }

    if lower.contains("no program was confirmed for") {
        return OToolkitError::BinaryNotFound {
            program,
            hint: format!(
                "Open Settings > Plugins > Android OToolkit > Permissions and click 'Choose executable...' to bind `{program}` (or run 'Reload Environment' then 'Reset executable')."
            ),
        };
    }

    if lower.contains("not found")
        || lower.contains("no such file or directory")
        || lower.contains("enoent")
        || lower.contains("cannot find the file")
    {
        return OToolkitError::BinaryNotFound {
            program,
            hint: sdk_path_hint(program),
        };
    }

    if lower.contains("denied") || lower.contains("not granted") || lower.contains("permission") {
        return OToolkitError::CapabilityDenied {
            capability: format!("process:{program}"),
        };
    }

    OToolkitError::AdbFailed {
        subcommand: program.to_owned(),
        exit_code: -1,
        stderr: raw_error.trim().to_owned(),
        recovery: None,
    }
}

/// Returns the recommended [`RecoveryAction`] for a host-level execution error.
pub fn host_error_recovery(program: &'static str, raw_error: &str) -> Option<RecoveryAction> {
    let lower = raw_error.to_ascii_lowercase();
    if lower.contains("no program was confirmed for") {
        return Some(RecoveryAction::OpenPluginPermissions { program });
    }
    if lower.contains("not found")
        || lower.contains("no such file or directory")
        || lower.contains("enoent")
        || lower.contains("cannot find the file")
    {
        return Some(RecoveryAction::ShowSdkPathGuide);
    }
    None
}

/// Central ADB stderr/stdout diagnostic mapper (`.trellis/spec/rust-plugin/error-handling.md`).
///
/// Extracts the conflicting Android package name directly from `adb install` failure output
/// (`INSTALL_FAILED_UPDATE_INCOMPATIBLE` or `INSTALL_FAILED_VERSION_DOWNGRADE`), when present.
///
/// Only inspects the conflict detail segment following the error code (never file paths earlier
/// in the output) and validates the extracted candidate with
/// [`crate::validation::validate_package_name`].
pub fn extract_conflicting_package(adb_output: &str) -> Option<String> {
    let start_idx = adb_output
        .find("INSTALL_FAILED_UPDATE_INCOMPATIBLE")
        .or_else(|| adb_output.find("INSTALL_FAILED_VERSION_DOWNGRADE"))?;
    let after_code = &adb_output[start_idx..];
    let detail = after_code
        .split([']', '\n', '\r'])
        .next()
        .unwrap_or(after_code);
    let lower = detail.to_ascii_lowercase();

    const MARKERS: [&str; 3] = ["existing package ", "package ", "system app:"];
    for marker in MARKERS {
        let mut search_from = 0usize;
        while let Some(rel) = lower[search_from..].find(marker) {
            let abs = search_from + rel;
            let boundary_ok = abs == 0
                || (!lower.as_bytes()[abs - 1].is_ascii_alphanumeric()
                    && lower.as_bytes()[abs - 1] != b'_');
            let after_marker = abs + marker.len();
            if boundary_ok
                && let Some(raw_token) = detail[after_marker..].split_whitespace().next()
            {
                let trimmed = raw_token.trim_matches(|c: char| {
                    matches!(c, '\'' | '"' | '`' | '(' | ')' | '[' | ']' | ',' | ';' | ':')
                });
                if let Ok(valid) = crate::validation::validate_package_name(trimmed) {
                    return Some(valid.to_owned());
                }
            }
            search_from = after_marker;
        }
    }
    None
}

/// Inspects both `stderr` and `stdout` because `adb install`, `adb uninstall`, and `am start`
/// frequently write `Failure [INSTALL_FAILED_*]` or `Unknown package` to `stdout`.
pub fn diagnose_adb_output(
    subcommand: &str,
    exit_code: i32,
    stdout: &str,
    stderr: &str,
    ctx: &AdbErrorContext,
) -> AdbDiagnostic {
    let combined = combine_output(stdout, stderr);
    let lower = combined.to_ascii_lowercase();
    let serial = ctx.serial.clone().unwrap_or_else(|| "unknown".to_owned());

    // 1. Device unauthorized
    if lower.contains("device unauthorized") {
        let error = OToolkitError::DeviceUnauthorized { serial };
        return AdbDiagnostic {
            user_message: "Device is unauthorized for USB debugging. Check 'Always allow' on the device screen and tap OK, then refresh.".to_owned(),
            error,
            non_fatal: false,
        };
    }

    // 2. Device offline
    if lower.contains("device offline") {
        let error = OToolkitError::DeviceOffline {
            serial: serial.clone(),
        };
        return AdbDiagnostic {
            user_message: format!(
                "Device '{serial}' is offline. Try `adb reconnect` for Wi-Fi devices or replug USB."
            ),
            error,
            non_fatal: false,
        };
    }

    // 3. Linux udev no permissions
    if lower.contains("no permissions") || lower.contains("insufficient permissions for device") {
        return AdbDiagnostic {
            user_message: "Insufficient USB permissions for device (Linux udev). Verify `android-udev-rules` and plugdev group membership.".to_owned(),
            error: OToolkitError::AdbFailed {
                subcommand: subcommand.to_owned(),
                exit_code,
                stderr: combined,
                recovery: Some(Box::new(RecoveryAction::ShowUdevGuide)),
            },
            non_fatal: false,
        };
    }

    // 4. Signature mismatch on install
    if combined.contains("INSTALL_FAILED_UPDATE_INCOMPATIBLE") {
        let conflicting_pkg =
            extract_conflicting_package(&combined).or_else(|| ctx.package.clone());
        let recovery = match (&ctx.serial, conflicting_pkg, &ctx.apk_path) {
            (Some(s), Some(p), Some(a)) => Some(Box::new(RecoveryAction::UninstallAndReinstall {
                serial: s.clone(),
                package: p,
                apk_path: a.clone(),
            })),
            _ => None,
        };
        return AdbDiagnostic {
            user_message: "App is already installed with an incompatible signature. Uninstall the existing package and reinstall.".to_owned(),
            error: OToolkitError::AdbFailed {
                subcommand: subcommand.to_owned(),
                exit_code,
                stderr: combined,
                recovery,
            },
            non_fatal: false,
        };
    }

    // 5. Version downgrade conflict
    if combined.contains("INSTALL_FAILED_VERSION_DOWNGRADE") {
        let conflicting_pkg =
            extract_conflicting_package(&combined).or_else(|| ctx.package.clone());
        let recovery = match (&ctx.serial, conflicting_pkg, &ctx.apk_path) {
            (Some(s), Some(p), Some(a)) => Some(Box::new(RecoveryAction::DowngradeOrReinstall {
                serial: s.clone(),
                package: p,
                apk_path: a.clone(),
            })),
            _ => None,
        };
        return AdbDiagnostic {
            user_message: "Target APK versionCode is lower than the installed version. Reinstall with `-d` or uninstall first.".to_owned(),
            error: OToolkitError::AdbFailed {
                subcommand: subcommand.to_owned(),
                exit_code,
                stderr: combined,
                recovery,
            },
            non_fatal: false,
        };
    }

    // 6. testOnly APK
    if combined.contains("INSTALL_FAILED_TEST_ONLY") {
        return AdbDiagnostic {
            user_message: "APK is marked `android:testOnly=\"true\"` and must be installed with `adb install -t`.".to_owned(),
            error: OToolkitError::AdbFailed {
                subcommand: subcommand.to_owned(),
                exit_code,
                stderr: combined,
                recovery: None,
            },
            non_fatal: false,
        };
    }

    // 7. Insufficient storage
    if combined.contains("INSTALL_FAILED_INSUFFICIENT_STORAGE") {
        return AdbDiagnostic {
            user_message: "Insufficient storage space on the Android device. Free up space and retry.".to_owned(),
            error: OToolkitError::AdbFailed {
                subcommand: subcommand.to_owned(),
                exit_code,
                stderr: combined,
                recovery: None,
            },
            non_fatal: false,
        };
    }

    // 8. Activity class does not exist
    if combined.contains("Activity class") && lower.contains("does not exist") {
        let recovery = match (&ctx.serial, &ctx.package) {
            (Some(s), Some(p)) => Some(Box::new(RecoveryAction::FallbackMonkeyLaunch {
                serial: s.clone(),
                package: p.clone(),
            })),
            _ => Some(Box::new(RecoveryAction::OpenTargetConfig)),
        };
        return AdbDiagnostic {
            user_message: "Launcher Activity does not exist on the device (possible `activity-alias` or custom entry). Falling back to monkey launch or configure target manually.".to_owned(),
            error: OToolkitError::AdbFailed {
                subcommand: subcommand.to_owned(),
                exit_code,
                stderr: combined,
                recovery,
            },
            non_fatal: false,
        };
    }

    // 9. Wi-Fi connect / pair refused
    if lower.contains("unable to connect to") || lower.contains("connection refused") {
        return AdbDiagnostic {
            user_message: "Wireless ADB connection refused. Confirm the device and host are on the same LAN and wireless debugging / port 5555 is enabled.".to_owned(),
            error: OToolkitError::AdbFailed {
                subcommand: subcommand.to_owned(),
                exit_code,
                stderr: combined,
                recovery: Some(Box::new(RecoveryAction::PromptWifiReconnect)),
            },
            non_fatal: false,
        };
    }

    // 10. Uninstall when package is not installed (non-fatal)
    if lower.contains("unknown package") {
        return AdbDiagnostic {
            user_message: "The app is not currently installed on this device.".to_owned(),
            error: OToolkitError::AdbFailed {
                subcommand: subcommand.to_owned(),
                exit_code,
                stderr: combined,
                recovery: None,
            },
            non_fatal: true,
        };
    }

    // 11. Generic fallback
    let user_message = if combined.is_empty() {
        format!("adb {subcommand} failed with exit code {exit_code}.")
    } else {
        format!("adb {subcommand} failed: {combined}")
    };
    AdbDiagnostic {
        user_message,
        error: OToolkitError::AdbFailed {
            subcommand: subcommand.to_owned(),
            exit_code,
            stderr: combined,
            recovery: None,
        },
        non_fatal: false,
    }
}

fn combine_output(stdout: &str, stderr: &str) -> String {
    let out = stdout.trim();
    let err = stderr.trim();
    match (err.is_empty(), out.is_empty()) {
        (true, true) => String::new(),
        (false, true) => err.to_owned(),
        (true, false) => out.to_owned(),
        (false, false) => format!("{err}\n{out}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_ctx() -> AdbErrorContext {
        AdbErrorContext {
            serial: Some("3A121FDH300012".into()),
            package: Some("com.example.demo".into()),
            apk_path: Some("/tmp/app-debug.apk".into()),
        }
    }

    #[test]
    fn diagnoses_device_unauthorized() {
        let diag = diagnose_adb_output(
            "shell",
            1,
            "",
            "error: device unauthorized.\nThis adb server's $ADB_VENDOR_KEYS is not set",
            &sample_ctx(),
        );
        assert!(!diag.non_fatal);
        assert_eq!(
            diag.error,
            OToolkitError::DeviceUnauthorized {
                serial: "3A121FDH300012".into()
            }
        );
        assert_eq!(diag.recovery(), Some(&RecoveryAction::RefreshDevices));
    }

    #[test]
    fn diagnoses_device_offline() {
        let diag = diagnose_adb_output("shell", 1, "", "error: device offline", &sample_ctx());
        assert!(!diag.non_fatal);
        assert_eq!(
            diag.error,
            OToolkitError::DeviceOffline {
                serial: "3A121FDH300012".into()
            }
        );
    }

    #[test]
    fn diagnoses_linux_no_permissions() {
        let diag = diagnose_adb_output(
            "shell",
            1,
            "",
            "error: insufficient permissions for device: user in plugdev group; are your udev rules wrong?",
            &sample_ctx(),
        );
        assert_eq!(diag.recovery(), Some(&RecoveryAction::ShowUdevGuide));
        assert!(diag.user_message.contains("android-udev-rules"));
    }

    #[test]
    fn diagnoses_install_signature_conflict_from_stdout() {
        let diag = diagnose_adb_output(
            "install",
            1,
            "Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: Existing package com.example.demo signatures do not match]",
            "",
            &sample_ctx(),
        );
        assert!(!diag.non_fatal);
        assert_eq!(
            diag.recovery(),
            Some(&RecoveryAction::UninstallAndReinstall {
                serial: "3A121FDH300012".into(),
                package: "com.example.demo".into(),
                apk_path: "/tmp/app-debug.apk".into(),
            })
        );
    }

    #[test]
    fn extracts_conflicting_package_from_adb_install_errors() {
        assert_eq!(
            extract_conflicting_package(
                "Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: Existing package com.external.tool signatures do not match newer version; ignoring!]"
            ),
            Some("com.external.tool".into())
        );
        assert_eq!(
            extract_conflicting_package(
                "adb: failed to install /tmp/package/com.wrong.dir/external-tool.apk: Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: Package com.external.tool signatures do not match previously installed version; ignoring!]"
            ),
            Some("com.external.tool".into())
        );
        assert_eq!(
            extract_conflicting_package(
                "Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: Reconcile failed: Package com.external.tool has no signatures that match those in shared user android.uid.shared]"
            ),
            Some("com.external.tool".into())
        );
        assert_eq!(
            extract_conflicting_package(
                "Failure [INSTALL_FAILED_VERSION_DOWNGRADE: System app: com.external.tool cannot be downgraded]"
            ),
            Some("com.external.tool".into())
        );
        assert_eq!(
            extract_conflicting_package("Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE]"),
            None
        );
        assert_eq!(
            extract_conflicting_package(
                "Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: Signatures do not match]"
            ),
            None
        );
        assert_eq!(
            extract_conflicting_package(
                "Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: Package -bad signatures do not match]"
            ),
            None
        );
        assert_eq!(
            extract_conflicting_package(
                "Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: subpackage com.wrong.match]"
            ),
            None
        );

        // diagnose_adb_output must prefer the conflicting package from ADB over ctx.package.
        let diag = diagnose_adb_output(
            "install",
            1,
            "Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: Existing package com.external.tool signatures do not match]",
            "",
            &sample_ctx(),
        );
        assert_eq!(
            diag.recovery(),
            Some(&RecoveryAction::UninstallAndReinstall {
                serial: "3A121FDH300012".into(),
                package: "com.external.tool".into(),
                apk_path: "/tmp/app-debug.apk".into(),
            })
        );
    }

    #[test]
    fn diagnoses_install_version_downgrade() {
        let diag = diagnose_adb_output(
            "install",
            1,
            "Failure [INSTALL_FAILED_VERSION_DOWNGRADE]",
            "",
            &sample_ctx(),
        );
        assert_eq!(
            diag.recovery(),
            Some(&RecoveryAction::DowngradeOrReinstall {
                serial: "3A121FDH300012".into(),
                package: "com.example.demo".into(),
                apk_path: "/tmp/app-debug.apk".into(),
            })
        );
    }

    #[test]
    fn diagnoses_install_test_only_and_storage() {
        let test_only = diagnose_adb_output(
            "install",
            1,
            "Failure [INSTALL_FAILED_TEST_ONLY]",
            "",
            &sample_ctx(),
        );
        assert!(test_only.user_message.contains("-t"));

        let storage = diagnose_adb_output(
            "install",
            1,
            "Failure [INSTALL_FAILED_INSUFFICIENT_STORAGE]",
            "",
            &sample_ctx(),
        );
        assert!(storage.user_message.to_ascii_lowercase().contains("storage"));
    }

    #[test]
    fn diagnoses_missing_activity_class_with_monkey_fallback() {
        let diag = diagnose_adb_output(
            "shell am start",
            0,
            "Error type 3\nError: Activity class {com.example.demo/com.example.demo.MainActivity} does not exist.",
            "",
            &sample_ctx(),
        );
        assert_eq!(
            diag.recovery(),
            Some(&RecoveryAction::FallbackMonkeyLaunch {
                serial: "3A121FDH300012".into(),
                package: "com.example.demo".into(),
            })
        );

        let no_ctx = diagnose_adb_output(
            "shell am start",
            0,
            "Error: Activity class {a/b} does not exist.",
            "",
            &AdbErrorContext::default(),
        );
        assert_eq!(no_ctx.recovery(), Some(&RecoveryAction::OpenTargetConfig));
    }

    #[test]
    fn diagnoses_wifi_connection_refused() {
        let diag1 = diagnose_adb_output(
            "connect",
            1,
            "unable to connect to 192.168.1.23:5555: Connection refused",
            "",
            &AdbErrorContext::default(),
        );
        assert_eq!(
            diag1.recovery(),
            Some(&RecoveryAction::PromptWifiReconnect)
        );
    }

    #[test]
    fn diagnoses_uninstall_unknown_package_as_non_fatal() {
        let diag = diagnose_adb_output(
            "uninstall",
            1,
            "Failure [DELETE_FAILED_INTERNAL_ERROR]\nException occurred while executing 'uninstall': Unknown package: com.example.demo",
            "",
            &sample_ctx(),
        );
        assert!(diag.non_fatal);
        assert!(diag.user_message.contains("not currently installed"));
    }

    #[test]
    fn diagnoses_m0_unconfirmed_adb_host_error() {
        let raw = "permission denied: no program was confirmed for adb";
        let err = diagnose_host_error("adb", raw);
        match err {
            OToolkitError::BinaryNotFound { program, hint } => {
                assert_eq!(program, "adb");
                assert!(hint.contains("Choose executable..."));
                assert!(hint.contains("Reload Environment"));
            }
            other => panic!("unexpected error variant: {other:?}"),
        }
        assert_eq!(
            host_error_recovery("adb", raw),
            Some(RecoveryAction::OpenPluginPermissions { program: "adb" })
        );

        assert_eq!(
            diagnose_host_error("adb", "operation blocked: project is untrusted"),
            OToolkitError::UntrustedProject
        );
    }

    #[test]
    fn converts_errors_into_openidea_plugin_error() {
        let denied: openidea_plugin::Error = OToolkitError::CapabilityDenied {
            capability: "process:scrcpy".into(),
        }
        .into();
        assert!(matches!(denied, openidea_plugin::Error::Denied(c) if c == "process:scrcpy"));

        let invalid: openidea_plugin::Error = OToolkitError::InvalidInput {
            field: "serial",
            reason: "illegal".into(),
        }
        .into();
        assert!(matches!(invalid, openidea_plugin::Error::Invalid(_)));

        let not_found: openidea_plugin::Error = OToolkitError::ApkNotFound {
            searched_dir: "app/build/outputs/apk".into(),
        }
        .into();
        assert!(matches!(not_found, openidea_plugin::Error::NotFound(_)));
    }
}
