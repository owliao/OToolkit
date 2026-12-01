use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use openidea_plugin::{Error, PickItem, host};

use crate::adb::{run_adb_for_device, run_adb_for_device_raw};
use crate::error::{
    AdbErrorContext, OToolkitError, RecoveryAction, diagnose_adb_output, diagnose_host_error,
    extract_conflicting_package,
};
use crate::models::Device;
use crate::validation::{
    shell_escape_posix, validate_activity_name, validate_apk_path, validate_deep_link,
    validate_package_name, validate_permission_name, validate_relative_dir, validate_serial,
};

/// Temporary PNG path on the Android device for binary-safe screenshots.
pub const REMOTE_SCREENSHOT_PATH: &str = "/data/local/tmp/openidea_cap.png";

static SCREENSHOT_SEQ: AtomicU64 = AtomicU64::new(0);

/// Outcome of starting an Android application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchResult {
    pub message: String,
    pub used_monkey_fallback: bool,
}

/// Outcome of uninstalling an Android application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallResult {
    pub message: String,
    pub was_not_installed: bool,
}

/// Outcome of capturing and pulling a device screenshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenshotResult {
    pub local_path: String,
    pub fallback_notice: Option<String>,
}

/// Outcome of installing an APK (with optional interactive conflict recovery).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallResult {
    pub message: String,
    pub recovered_via: Option<&'static str>,
}

/// Installs an `.apk` onto `serial` with `adb install -r -t` inside `host::begin_task` (60s budget).
///
/// Automatically offers interactive recovery when encountering:
/// - `INSTALL_FAILED_UPDATE_INCOMPATIBLE`: uninstall the verified conflicting package and reinstall.
/// - `INSTALL_FAILED_VERSION_DOWNGRADE`: install with `-d` (allow downgrade) or uninstall & reinstall.
///
/// # Safety
/// Callers MUST only supply `verified_apk_package` when the package identity is verified directly
/// from the selected APK (e.g. its decoded `AndroidManifest.xml` or matching AGP
/// `output-metadata.json`) — NEVER the active project's unrelated `applicationId`. When ADB's
/// conflict output names a conflicting package, that identity takes precedence. If no verified
/// package identity is available, destructive uninstall requires explicitly entering and confirming
/// the exact package name and its data-deletion consequence.
pub fn install_apk_with_recovery(
    serial: &str,
    apk_path: &str,
    verified_apk_package: Option<&str>,
) -> Result<InstallResult, Error> {
    let valid_serial = validate_serial(serial).map_err(Error::from)?;
    let valid_apk = validate_apk_path(apk_path).map_err(Error::from)?;
    let apk_name = valid_apk.rsplit('/').next().unwrap_or(valid_apk);

    let task = host::begin_task(
        &format!("Android OToolkit: Installing {apk_name}..."),
        true,
    );
    task.report(25, Some(100), Some("Running adb install -r -t..."));

    let out = run_adb_for_device_raw(valid_serial, &["install", "-r", "-t", valid_apk])
        .map_err(Error::from)?;
    let status = out.status.unwrap_or(-1);
    let succeeded =
        status == 0 && out.stdout.contains("Success") && !out.stdout.contains("Failure");
    if succeeded {
        task.report(100, Some(100), Some("Installed"));
        return Ok(InstallResult {
            message: format!("Installed {apk_name} on {valid_serial}"),
            recovered_via: None,
        });
    }

    let combined = format!("{}\n{}", out.stdout, out.stderr);
    let verified_pkg = extract_conflicting_package(&combined).or_else(|| {
        verified_apk_package
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|pkg| validate_package_name(pkg).ok().map(ToOwned::to_owned))
    });

    let ctx = AdbErrorContext {
        serial: Some(valid_serial.to_owned()),
        package: verified_pkg.clone(),
        apk_path: Some(valid_apk.to_owned()),
    };
    let diag = diagnose_adb_output("install", status, &out.stdout, &out.stderr, &ctx);

    // 1. Signature mismatch recovery (INSTALL_FAILED_UPDATE_INCOMPATIBLE)
    if combined.contains("INSTALL_FAILED_UPDATE_INCOMPATIBLE") {
        let (title, uninstall_item) = match verified_pkg.as_deref() {
            Some(pkg) => (
                format!("Signature Conflict for {pkg} (INSTALL_FAILED_UPDATE_INCOMPATIBLE)"),
                PickItem::new(
                    "uninstall_reinstall",
                    &format!("Uninstall '{pkg}' (deletes app data) & reinstall"),
                )
                .description(&format!(
                    "Runs `adb uninstall {pkg}` — permanently deletes its local app data — then retries installing {apk_name}"
                )),
            ),
            None => (
                "Signature Conflict (INSTALL_FAILED_UPDATE_INCOMPATIBLE)".to_owned(),
                PickItem::new(
                    "uninstall_reinstall",
                    "Enter conflicting package to uninstall (deletes app data) & reinstall",
                )
                .description(
                    "Conflicting package ID could not be verified automatically; you will enter and confirm the exact package before uninstalling (permanently deleting its app data)",
                ),
            ),
        };
        let items = [
            uninstall_item,
            PickItem::new("cancel", "Cancel")
                .description("Abort installation and keep existing app & data"),
        ];
        let Some(choice) = host::pick(&title, &items)? else {
            return Err(Error::Cancelled);
        };
        if choice != "uninstall_reinstall" {
            return Err(Error::Cancelled);
        }

        let pkg = match verified_pkg {
            Some(pkg) => pkg,
            None => obtain_and_confirm_package_for_uninstall(valid_serial, apk_name)?,
        };
        task.report(55, Some(100), Some(&format!("Uninstalling {pkg}...")));
        uninstall_for_reinstall(valid_serial, &pkg, &ctx)?;

        task.report(80, Some(100), Some("Reinstalling APK..."));
        retry_install_or_err(valid_serial, &["install", "-r", "-t", valid_apk], &ctx)?;
        task.report(100, Some(100), Some("Reinstalled"));
        return Ok(InstallResult {
            message: format!("Uninstalled {pkg} and reinstalled {apk_name} on {valid_serial}"),
            recovered_via: Some("uninstall_and_reinstall"),
        });
    }

    // 2. Version downgrade recovery (INSTALL_FAILED_VERSION_DOWNGRADE)
    if combined.contains("INSTALL_FAILED_VERSION_DOWNGRADE") {
        let (title, uninstall_item) = match verified_pkg.as_deref() {
            Some(pkg) => (
                format!("Version Downgrade Conflict for {pkg} (INSTALL_FAILED_VERSION_DOWNGRADE)"),
                PickItem::new(
                    "uninstall_reinstall",
                    &format!("Uninstall '{pkg}' (deletes app data) & reinstall"),
                )
                .description(&format!(
                    "Runs `adb uninstall {pkg}` — permanently deletes its local app data — then retries installing {apk_name}"
                )),
            ),
            None => (
                "Version Downgrade Conflict (INSTALL_FAILED_VERSION_DOWNGRADE)".to_owned(),
                PickItem::new(
                    "uninstall_reinstall",
                    "Enter conflicting package to uninstall (deletes app data) & reinstall",
                )
                .description(
                    "Conflicting package ID could not be verified automatically; you will enter and confirm the exact package before uninstalling (permanently deleting its app data)",
                ),
            ),
        };
        let items = [
            PickItem::new("downgrade", "Install with -d (allow version downgrade)")
                .description("Retries adb install -r -t -d without clearing app data"),
            uninstall_item,
            PickItem::new("cancel", "Cancel")
                .description("Abort installation and keep existing app & data"),
        ];
        let Some(choice) = host::pick(&title, &items)? else {
            return Err(Error::Cancelled);
        };

        match choice.as_str() {
            "downgrade" => {
                task.report(75, Some(100), Some("Retrying adb install -r -t -d..."));
                retry_install_or_err(valid_serial, &["install", "-r", "-t", "-d", valid_apk], &ctx)?;
                task.report(100, Some(100), Some("Installed with downgrade"));
                return Ok(InstallResult {
                    message: format!("Installed {apk_name} with -d downgrade on {valid_serial}"),
                    recovered_via: Some("downgrade_flag"),
                });
            }
            "uninstall_reinstall" => {
                let pkg = match verified_pkg {
                    Some(pkg) => pkg,
                    None => obtain_and_confirm_package_for_uninstall(valid_serial, apk_name)?,
                };
                task.report(55, Some(100), Some(&format!("Uninstalling {pkg}...")));
                uninstall_for_reinstall(valid_serial, &pkg, &ctx)?;
                task.report(80, Some(100), Some("Reinstalling APK..."));
                retry_install_or_err(valid_serial, &["install", "-r", "-t", valid_apk], &ctx)?;
                task.report(100, Some(100), Some("Reinstalled"));
                return Ok(InstallResult {
                    message: format!("Uninstalled {pkg} and reinstalled {apk_name} on {valid_serial}"),
                    recovered_via: Some("uninstall_and_reinstall"),
                });
            }
            _ => return Err(Error::Cancelled),
        }
    }

    Err(diag.error.into())
}

fn obtain_and_confirm_package_for_uninstall(
    serial: &str,
    apk_name: &str,
) -> Result<String, Error> {
    let Some(entered) = host::input(
        "Exact conflicting package name to uninstall (WARNING: permanently deletes all app data, e.g. com.example.app)",
        None,
    )?
    else {
        return Err(Error::Cancelled);
    };
    let pkg = validate_package_name(entered.trim())
        .map_err(Error::from)?
        .to_owned();
    let confirmed = host::confirm(
        &format!("Uninstall {pkg} & Delete App Data?"),
        &format!(
            "This will run `adb -s {serial} uninstall {pkg}`, permanently deleting {pkg} and all of its local app data on the device, then retry installing {apk_name}."
        ),
    )?;
    if !confirmed {
        return Err(Error::Cancelled);
    }
    Ok(pkg)
}

fn uninstall_for_reinstall(
    serial: &str,
    package: &str,
    ctx: &AdbErrorContext,
) -> Result<(), Error> {
    let out = run_adb_for_device_raw(serial, &["uninstall", package]).map_err(Error::from)?;
    let status = out.status.unwrap_or(-1);
    let combined = format!("{}\n{}", out.stdout, out.stderr);
    if status != 0 || combined.contains("Failure") {
        let mut uninstall_ctx = ctx.clone();
        uninstall_ctx.package = Some(package.to_owned());
        let diag =
            diagnose_adb_output("uninstall", status, &out.stdout, &out.stderr, &uninstall_ctx);
        if !diag.non_fatal {
            return Err(diag.error.into());
        }
    }
    Ok(())
}

fn retry_install_or_err(
    serial: &str,
    args: &[&str],
    ctx: &AdbErrorContext,
) -> Result<(), Error> {
    let retry = run_adb_for_device_raw(serial, args).map_err(Error::from)?;
    let status = retry.status.unwrap_or(-1);
    if status == 0 && retry.stdout.contains("Success") && !retry.stdout.contains("Failure") {
        return Ok(());
    }
    let diag = diagnose_adb_output("install", status, &retry.stdout, &retry.stderr, ctx);
    Err(diag.error.into())
}

/// Launches an Android app via `am start -n <pkg>/<activity>`, automatically falling back
/// to `monkey -p <pkg> -c android.intent.category.LAUNCHER 1` when no activity is provided
/// or the device reports `Activity class {...} does not exist`.
pub fn start_app(
    serial: &str,
    package: &str,
    activity: Option<&str>,
) -> Result<LaunchResult, OToolkitError> {
    let valid_serial = validate_serial(serial)?;
    let valid_pkg = validate_package_name(package)?;

    let ctx = AdbErrorContext {
        serial: Some(valid_serial.to_owned()),
        package: Some(valid_pkg.to_owned()),
        apk_path: None,
    };

    if let Some(raw_activity) = activity.map(str::trim).filter(|s| !s.is_empty()) {
        let valid_act = validate_activity_name(raw_activity)?;
        let component = format!("{valid_pkg}/{valid_act}");
        let out = run_adb_for_device_raw(valid_serial, &["shell", "am", "start", "-n", &component])?;
        let combined = format!("{}\n{}", out.stdout, out.stderr);
        let lower = combined.to_ascii_lowercase();
        let failed = out.status != Some(0)
            || combined.contains("Error:")
            || combined.contains("Exception")
            || lower.contains("does not exist");
        if !failed {
            return Ok(LaunchResult {
                message: format!("Started {component}"),
                used_monkey_fallback: false,
            });
        }

        let diag = diagnose_adb_output(
            "shell am start",
            out.status.unwrap_or(1),
            &out.stdout,
            &out.stderr,
            &ctx,
        );
        if matches!(
            diag.recovery(),
            Some(RecoveryAction::FallbackMonkeyLaunch { .. })
        ) {
            return launch_with_monkey(valid_serial, valid_pkg, true);
        }
        return Err(diag.error);
    }

    launch_with_monkey(valid_serial, valid_pkg, false)
}

fn launch_with_monkey(
    serial: &str,
    package: &str,
    as_fallback: bool,
) -> Result<LaunchResult, OToolkitError> {
    let ctx = AdbErrorContext {
        serial: Some(serial.to_owned()),
        package: Some(package.to_owned()),
        apk_path: None,
    };
    let out = run_adb_for_device(
        serial,
        &[
            "shell",
            "monkey",
            "-p",
            package,
            "-c",
            "android.intent.category.LAUNCHER",
            "1",
        ],
        &ctx,
    )?;
    if out.stdout.contains("No activities found to run") {
        return Err(OToolkitError::AdbFailed {
            subcommand: "shell monkey".into(),
            exit_code: 1,
            stderr: format!("No launchable activity found for '{package}'."),
            recovery: Some(Box::new(RecoveryAction::OpenTargetConfig)),
        });
    }
    let message = if as_fallback {
        format!("Launcher activity missing; started {package} via monkey fallback")
    } else {
        format!("Started {package} via monkey launcher")
    };
    Ok(LaunchResult {
        message,
        used_monkey_fallback: as_fallback,
    })
}

/// Force-stops the target application (`am force-stop <pkg>`).
pub fn kill_app(serial: &str, package: &str) -> Result<String, OToolkitError> {
    let valid_serial = validate_serial(serial)?;
    let valid_pkg = validate_package_name(package)?;
    let ctx = AdbErrorContext {
        serial: Some(valid_serial.to_owned()),
        package: Some(valid_pkg.to_owned()),
        apk_path: None,
    };
    run_adb_for_device(valid_serial, &["shell", "am", "force-stop", valid_pkg], &ctx)?;
    Ok(format!("Force-stopped {valid_pkg}"))
}

/// Force-stops and relaunches the target application.
pub fn restart_app(
    serial: &str,
    package: &str,
    activity: Option<&str>,
) -> Result<LaunchResult, OToolkitError> {
    kill_app(serial, package)?;
    start_app(serial, package, activity)
}

/// Clears all application data (`pm clear <pkg>`), verifying `Success` in stdout.
pub fn clear_app_data(serial: &str, package: &str) -> Result<String, OToolkitError> {
    let valid_serial = validate_serial(serial)?;
    let valid_pkg = validate_package_name(package)?;
    let ctx = AdbErrorContext {
        serial: Some(valid_serial.to_owned()),
        package: Some(valid_pkg.to_owned()),
        apk_path: None,
    };
    let out = run_adb_for_device_raw(valid_serial, &["shell", "pm", "clear", valid_pkg])?;
    let status = out.status.unwrap_or(-1);
    if status != 0 || !out.stdout.contains("Success") {
        let diag = diagnose_adb_output("shell pm clear", status, &out.stdout, &out.stderr, &ctx);
        return Err(diag.error);
    }
    Ok(format!("Cleared data for {valid_pkg}"))
}

/// Clears application data and immediately restarts the app.
pub fn clear_and_restart_app(
    serial: &str,
    package: &str,
    activity: Option<&str>,
) -> Result<LaunchResult, OToolkitError> {
    clear_app_data(serial, package)?;
    start_app(serial, package, activity)
}

/// Uninstalls the target application inside `host::begin_task`.
///
/// Treats `Unknown package` as a friendly non-fatal notice rather than an error.
pub fn uninstall_app(serial: &str, package: &str) -> Result<UninstallResult, OToolkitError> {
    let valid_serial = validate_serial(serial)?;
    let valid_pkg = validate_package_name(package)?;
    let ctx = AdbErrorContext {
        serial: Some(valid_serial.to_owned()),
        package: Some(valid_pkg.to_owned()),
        apk_path: None,
    };

    let task = host::begin_task(&format!("Android OToolkit: Uninstalling {valid_pkg}..."), true);
    task.report(30, Some(100), Some("Running adb uninstall..."));
    let out = run_adb_for_device_raw(valid_serial, &["uninstall", valid_pkg])?;
    let status = out.status.unwrap_or(-1);
    let failed = status != 0 || out.stdout.contains("Failure") || !out.stdout.contains("Success");
    if failed {
        let diag = diagnose_adb_output("uninstall", status, &out.stdout, &out.stderr, &ctx);
        if diag.non_fatal {
            task.report(100, Some(100), Some("Not installed"));
            return Ok(UninstallResult {
                message: diag.user_message,
                was_not_installed: true,
            });
        }
        return Err(diag.error);
    }
    task.report(100, Some(100), Some("Uninstalled"));
    Ok(UninstallResult {
        message: format!("Uninstalled {valid_pkg}"),
        was_not_installed: false,
    })
}

/// Interactive runtime permission manager: chooses a permission (from Manifest or manual input),
/// picks `Grant` or `Revoke`, and runs `pm grant/revoke <pkg> <perm>`.
pub fn manage_permissions_interactive(
    serial: &str,
    package: &str,
    manifest_permissions: &[String],
) -> Result<String, Error> {
    let valid_serial = validate_serial(serial).map_err(Error::from)?;
    let valid_pkg = validate_package_name(package).map_err(Error::from)?;

    let chosen_permission = if manifest_permissions.is_empty() {
        let Some(input) = host::input(
            "Android Runtime Permission (e.g. android.permission.CAMERA)",
            Some("android.permission."),
        )?
        else {
            return Err(Error::Cancelled);
        };
        input
    } else {
        let mut items: Vec<PickItem> = manifest_permissions
            .iter()
            .map(|p| PickItem::new(p, p).description("Declared in AndroidManifest.xml"))
            .collect();
        items.push(
            PickItem::new("__custom__", "Enter custom permission…")
                .description("Manually type a permission name"),
        );
        let Some(picked) = host::pick("Select Runtime Permission", &items)? else {
            return Err(Error::Cancelled);
        };
        if picked == "__custom__" {
            let Some(input) = host::input(
                "Android Runtime Permission (e.g. android.permission.CAMERA)",
                Some("android.permission."),
            )?
            else {
                return Err(Error::Cancelled);
            };
            input
        } else {
            picked
        }
    };

    let valid_perm = validate_permission_name(&chosen_permission).map_err(Error::from)?;
    let action_items = [
        PickItem::new("grant", "Grant Permission").description(&format!("pm grant {valid_pkg} {valid_perm}")),
        PickItem::new("revoke", "Revoke Permission").description(&format!("pm revoke {valid_pkg} {valid_perm}")),
    ];
    let Some(op) = host::pick(&format!("Permission: {valid_perm}"), &action_items)? else {
        return Err(Error::Cancelled);
    };

    let verb = if op == "revoke" { "revoke" } else { "grant" };
    let ctx = AdbErrorContext {
        serial: Some(valid_serial.to_owned()),
        package: Some(valid_pkg.to_owned()),
        apk_path: None,
    };
    run_adb_for_device(valid_serial, &["shell", "pm", verb, valid_pkg, valid_perm], &ctx)
        .map_err(Error::from)?;

    Ok(format!(
        "{} {valid_perm} for {valid_pkg}",
        if verb == "grant" { "Granted" } else { "Revoked" }
    ))
}

/// Sends a validated & POSIX-escaped Deep Link / Intent URI to the device.
pub fn send_deep_link(serial: &str, uri: &str) -> Result<String, OToolkitError> {
    let valid_serial = validate_serial(serial)?;
    let valid_uri = validate_deep_link(uri)?;
    let escaped_uri = shell_escape_posix(valid_uri);
    let ctx = AdbErrorContext {
        serial: Some(valid_serial.to_owned()),
        package: None,
        apk_path: None,
    };

    let out = run_adb_for_device_raw(
        valid_serial,
        &[
            "shell",
            "am",
            "start",
            "-a",
            "android.intent.action.VIEW",
            "-d",
            &escaped_uri,
        ],
    )?;
    let combined = format!("{}\n{}", out.stdout, out.stderr);
    if out.status != Some(0) || combined.contains("Error:") || combined.contains("Exception") {
        let diag = diagnose_adb_output(
            "shell am start (deep link)",
            out.status.unwrap_or(1),
            &out.stdout,
            &out.stderr,
            &ctx,
        );
        return Err(diag.error);
    }

    Ok(format!("Sent deep link {valid_uri}"))
}

/// Toggles Android debug layout bounds (`debug.layout`) and immediately flushes system properties
/// via `service call activity 1599295570` (`SYSPROPS_TRANSACTION`).
pub fn toggle_layout_bounds(serial: &str) -> Result<bool, OToolkitError> {
    let valid_serial = validate_serial(serial)?;
    let ctx = AdbErrorContext {
        serial: Some(valid_serial.to_owned()),
        ..Default::default()
    };

    let current = run_adb_for_device(valid_serial, &["shell", "getprop", "debug.layout"], &ctx)?;
    let next_enabled = current.stdout.trim() != "true";
    let next_str = if next_enabled { "true" } else { "false" };

    run_adb_for_device(
        valid_serial,
        &["shell", "setprop", "debug.layout", next_str],
        &ctx,
    )?;
    // SYSPROPS_TRANSACTION forces active views to reload debug.layout immediately.
    run_adb_for_device(
        valid_serial,
        &["shell", "service", "call", "activity", "1599295570"],
        &ctx,
    )?;

    Ok(next_enabled)
}

/// Opens an interactive `adb -s <serial> shell` terminal tab managed by OpenIDEA.
pub fn open_adb_shell(device: &Device) -> Result<String, OToolkitError> {
    let valid_serial = validate_serial(&device.serial)?;
    let title = format!("ADB Shell · {}", device.display_name());
    let args = vec!["-s".to_owned(), valid_serial.to_owned(), "shell".to_owned()];
    host::open_terminal(&title, "adb", &args)
        .map_err(|err| diagnose_host_error("adb", &err.to_string()))?;
    Ok(format!("Opened {title}"))
}

/// Captures a binary-safe PNG screenshot using the device relay method:
/// `screencap -p /data/local/tmp/openidea_cap.png` -> `pull` -> unconditional `rm -f`.
pub fn take_screenshot(
    serial: &str,
    project: Option<&host::Project>,
    screenshot_dir_setting: &str,
    has_project_write: bool,
) -> Result<ScreenshotResult, OToolkitError> {
    let valid_serial = validate_serial(serial)?;
    let ctx = AdbErrorContext {
        serial: Some(valid_serial.to_owned()),
        ..Default::default()
    };

    let (local_path, fallback_notice) =
        resolve_screenshot_path(project, screenshot_dir_setting, has_project_write)?;

    let task = host::begin_task("Android OToolkit: Taking Screenshot...", true);

    let capture_res = (|| -> Result<(), OToolkitError> {
        task.report(25, Some(100), Some("Capturing screen on device..."));
        run_adb_for_device(
            valid_serial,
            &["shell", "screencap", "-p", REMOTE_SCREENSHOT_PATH],
            &ctx,
        )?;

        task.report(65, Some(100), Some("Pulling PNG to local machine..."));
        run_adb_for_device(valid_serial, &["pull", REMOTE_SCREENSHOT_PATH, &local_path], &ctx)?;
        Ok(())
    })();

    // Always attempt device cleanup even if screencap or pull failed.
    let _ = run_adb_for_device_raw(valid_serial, &["shell", "rm", "-f", REMOTE_SCREENSHOT_PATH]);

    capture_res?;
    task.report(100, Some(100), Some("Opening screenshot preview..."));
    let _ = host::open_location(&local_path, 0, 0);

    Ok(ScreenshotResult {
        local_path,
        fallback_notice,
    })
}

fn resolve_screenshot_path(
    project: Option<&host::Project>,
    screenshot_dir_setting: &str,
    has_project_write: bool,
) -> Result<(String, Option<String>), OToolkitError> {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let seq = SCREENSHOT_SEQ.fetch_add(1, Ordering::Relaxed);
    let filename = format!("screenshot_{ts}_{seq}.png");

    let mut fallback_notice = None;
    if !screenshot_dir_setting.trim().is_empty() {
        match validate_relative_dir(screenshot_dir_setting) {
            Ok(rel_dir) if has_project_write => {
                if let Some(proj) = project
                    && let Ok(root) = proj.root()
                {
                    let norm_root = root.trim().replace('\\', "/");
                    let norm_root = norm_root.trim_end_matches('/');
                    if proj.exists(&rel_dir).unwrap_or(false) {
                        return Ok((format!("{norm_root}/{rel_dir}/{filename}"), None));
                    }
                    fallback_notice = Some(format!(
                        "Configured screenshot directory '{rel_dir}' does not exist yet; saved to plugin private directory instead."
                    ));
                }
            }
            Ok(_) => {
                fallback_notice = Some(
                    "Optional capability `project.write` is not granted; saved screenshot to plugin private directory instead.".into(),
                );
            }
            Err(_) => {
                fallback_notice = Some(
                    "Invalid `android.screenshotDir` setting; saved screenshot to plugin private directory instead.".into(),
                );
            }
        }
    }

    let plugin_dir = host::fs::plugin_dir().map_err(|err| OToolkitError::AdbFailed {
        subcommand: "screenshot".into(),
        exit_code: -1,
        stderr: format!("Unable to resolve plugin private directory: {err}"),
        recovery: None,
    })?;
    let norm_dir = plugin_dir.trim().replace('\\', "/");
    let norm_dir = norm_dir.trim_end_matches('/');
    Ok((format!("{norm_dir}/{filename}"), fallback_notice))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{DeviceState, DeviceTransport};
    use openidea_plugin::ProcessOutput;
    use openidea_plugin::mock::MockHost;

    fn sample_device() -> Device {
        Device {
            serial: "3A121FDH300012".into(),
            state: DeviceState::Device,
            transport: DeviceTransport::Usb,
            model: Some("Pixel 8 Pro".into()),
            product: None,
            device_name: None,
            transport_id: None,
            android_version: Some("14".into()),
        }
    }

    #[test]
    fn start_app_falls_back_to_monkey_when_activity_missing() {
        let mock = MockHost::install().with_capabilities(&["process:adb"]);
        mock.on_process("adb", |args, _| {
            if args.iter().any(|a| a == "am") {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "Error type 3\nError: Activity class {com.example.demo/com.example.demo.OldActivity} does not exist.\n".into(),
                    stderr: String::new(),
                });
            }
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "Events injected: 1\n".into(),
                stderr: String::new(),
            })
        });

        let res = start_app(
            "3A121FDH300012",
            "com.example.demo",
            Some("com.example.demo.OldActivity"),
        )
        .expect("monkey fallback should succeed");
        assert!(res.used_monkey_fallback);
        assert_eq!(mock.process_runs().len(), 2);
        assert!(mock.process_runs()[1].args.contains(&"monkey".to_owned()));
    }

    #[test]
    fn uninstall_unknown_package_is_non_fatal() {
        let mock = MockHost::install().with_capabilities(&["process:adb"]);
        mock.on_process("adb", |_, _| {
            Ok(ProcessOutput {
                status: Some(1),
                stdout: "Failure [DELETE_FAILED_INTERNAL_ERROR]\nUnknown package: com.example.demo".into(),
                stderr: String::new(),
            })
        });

        let res = uninstall_app("3A121FDH300012", "com.example.demo")
            .expect("unknown package must be non-fatal");
        assert!(res.was_not_installed);
        assert_eq!(mock.tasks().len(), 1);
    }

    #[test]
    fn deep_link_escapes_posix_single_quotes() {
        let mock = MockHost::install().with_capabilities(&["process:adb"]);
        mock.on_process("adb", |_, _| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "Starting: Intent { act=android.intent.action.VIEW }\n".into(),
                stderr: String::new(),
            })
        });

        send_deep_link("3A121FDH300012", "myapp://item/a'b?x=1&y=2")
            .expect("deep link should succeed");
        let runs = mock.process_runs();
        assert_eq!(runs.len(), 1);
        assert_eq!(
            runs[0].args.last().map(String::as_str),
            Some("'myapp://item/a'\\''b?x=1&y=2'")
        );
    }

    #[test]
    fn toggle_layout_bounds_inverts_and_calls_sysprops_transaction() {
        let mock = MockHost::install().with_capabilities(&["process:adb"]);
        mock.on_process("adb", |args, _| {
            if args.iter().any(|a| a == "getprop") {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "false\n".into(),
                    stderr: String::new(),
                });
            }
            Ok(ProcessOutput {
                status: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            })
        });

        let enabled = toggle_layout_bounds("3A121FDH300012").expect("toggle should succeed");
        assert!(enabled);
        let runs = mock.process_runs();
        assert_eq!(runs.len(), 3);
        assert!(runs[1].args.ends_with(&["setprop".into(), "debug.layout".into(), "true".into()]));
        assert!(runs[2].args.ends_with(&[
            "service".into(),
            "call".into(),
            "activity".into(),
            "1599295570".into()
        ]));
    }

    #[test]
    fn screenshot_always_cleans_up_remote_file_even_when_pull_fails() {
        let mock = MockHost::install().with_capabilities(&["process:adb"]);
        mock.on_process("adb", |args, _| {
            if args.iter().any(|a| a == "pull") {
                return Ok(ProcessOutput {
                    status: Some(1),
                    stdout: String::new(),
                    stderr: "adb: error: failed to copy".into(),
                });
            }
            Ok(ProcessOutput {
                status: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            })
        });

        let err = take_screenshot("3A121FDH300012", None, "", false)
            .expect_err("pull failure should return Err");
        assert!(matches!(err, OToolkitError::AdbFailed { .. }));

        let runs = mock.process_runs();
        assert_eq!(runs.len(), 3);
        assert!(runs[2].args.ends_with(&[
            "rm".into(),
            "-f".into(),
            REMOTE_SCREENSHOT_PATH.into()
        ]));
    }

    #[test]
    fn open_adb_shell_delegates_to_host_terminal() {
        let mock = MockHost::install().with_capabilities(&["process:adb"]);
        let dev = sample_device();
        open_adb_shell(&dev).expect("open_adb_shell");
        assert_eq!(mock.terminals().len(), 1);
        assert_eq!(mock.terminals()[0].program, "adb");
        assert_eq!(mock.terminals()[0].args, vec!["-s", "3A121FDH300012", "shell"]);
    }

    #[test]
    fn install_apk_recovers_from_signature_conflict_and_downgrade() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

        // 1. INSTALL_FAILED_UPDATE_INCOMPATIBLE -> uninstall & reinstall
        {
            let mock = MockHost::install().with_capabilities(&["process:adb"]);
            mock.answer_next_prompt(Some(&["uninstall_reinstall"]));
            let installs = Arc::new(AtomicUsize::new(0));
            let installs_clone = Arc::clone(&installs);
            mock.on_process("adb", move |args, _| {
                if args.iter().any(|a| a == "uninstall") {
                    return Ok(ProcessOutput {
                        status: Some(0),
                        stdout: "Success\n".into(),
                        stderr: String::new(),
                    });
                }
                let n = installs_clone.fetch_add(1, AtomicOrdering::SeqCst);
                if n == 0 {
                    Ok(ProcessOutput {
                        status: Some(1),
                        stdout: "Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE]".into(),
                        stderr: String::new(),
                    })
                } else {
                    Ok(ProcessOutput {
                        status: Some(0),
                        stdout: "Success\n".into(),
                        stderr: String::new(),
                    })
                }
            });

            let res = install_apk_with_recovery(
                "3A121FDH300012",
                "/tmp/app-debug.apk",
                Some("com.example.demo"),
            )
            .expect("signature recovery should succeed");
            assert_eq!(res.recovered_via, Some("uninstall_and_reinstall"));
            assert_eq!(mock.tasks().len(), 1);
            assert!(mock.tasks()[0].ended);
        }

        // 2. INSTALL_FAILED_VERSION_DOWNGRADE -> -d retry
        {
            let mock = MockHost::install().with_capabilities(&["process:adb"]);
            mock.answer_next_prompt(Some(&["downgrade"]));
            mock.on_process("adb", |args, _| {
                if args.iter().any(|a| a == "-d") {
                    Ok(ProcessOutput {
                        status: Some(0),
                        stdout: "Success\n".into(),
                        stderr: String::new(),
                    })
                } else {
                    Ok(ProcessOutput {
                        status: Some(1),
                        stdout: "Failure [INSTALL_FAILED_VERSION_DOWNGRADE]".into(),
                        stderr: String::new(),
                    })
                }
            });

            let res = install_apk_with_recovery(
                "3A121FDH300012",
                "/tmp/app-debug.apk",
                Some("com.example.demo"),
            )
            .expect("downgrade recovery should succeed");
            assert_eq!(res.recovered_via, Some("downgrade_flag"));
        }

        // 3. Unverified package conflict requires explicit input + confirmation before uninstall.
        {
            let mock = MockHost::install().with_capabilities(&["process:adb"]);
            mock.answer_next_prompt(Some(&["uninstall_reinstall"]));
            mock.answer_next_prompt(Some(&["com.external.tool"]));
            mock.answer_next_prompt(None); // decline host::confirm
            mock.on_process("adb", |_, _| {
                Ok(ProcessOutput {
                    status: Some(1),
                    stdout: "Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE]".into(),
                    stderr: String::new(),
                })
            });

            let err = install_apk_with_recovery("3A121FDH300012", "/tmp/external-tool.apk", None)
                .expect_err("declining data-deletion confirmation must cancel");
            assert!(matches!(err, Error::Cancelled));
            assert!(
                !mock
                    .process_runs()
                    .iter()
                    .any(|r| r.args.iter().any(|a| a == "uninstall")),
                "declining confirmation must not execute adb uninstall"
            );
        }

        // 4. Unverified package conflict succeeds after explicit input + yes confirmation.
        {
            let mock = MockHost::install().with_capabilities(&["process:adb"]);
            mock.answer_next_prompt(Some(&["uninstall_reinstall"]));
            mock.answer_next_prompt(Some(&["com.external.tool"]));
            mock.answer_next_prompt(Some(&["yes"]));
            let installs = Arc::new(AtomicUsize::new(0));
            let installs_clone = Arc::clone(&installs);
            mock.on_process("adb", move |args, _| {
                if args.iter().any(|a| a == "uninstall") {
                    return Ok(ProcessOutput {
                        status: Some(0),
                        stdout: "Success\n".into(),
                        stderr: String::new(),
                    });
                }
                let n = installs_clone.fetch_add(1, AtomicOrdering::SeqCst);
                if n == 0 {
                    Ok(ProcessOutput {
                        status: Some(1),
                        stdout: "Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE]".into(),
                        stderr: String::new(),
                    })
                } else {
                    Ok(ProcessOutput {
                        status: Some(0),
                        stdout: "Success\n".into(),
                        stderr: String::new(),
                    })
                }
            });

            let res = install_apk_with_recovery("3A121FDH300012", "/tmp/external-tool.apk", None)
                .expect("explicit input + confirm should uninstall and reinstall");
            assert_eq!(res.recovered_via, Some("uninstall_and_reinstall"));
            assert!(mock.process_runs().iter().any(|r| {
                r.args == ["-s", "3A121FDH300012", "uninstall", "com.external.tool"]
            }));
        }

        // 5. ADB conflict output package takes precedence over verified_apk_package.
        {
            let mock = MockHost::install().with_capabilities(&["process:adb"]);
            mock.answer_next_prompt(Some(&["uninstall_reinstall"]));
            let installs = Arc::new(AtomicUsize::new(0));
            let installs_clone = Arc::clone(&installs);
            mock.on_process("adb", move |args, _| {
                if args.iter().any(|a| a == "uninstall") {
                    return Ok(ProcessOutput {
                        status: Some(0),
                        stdout: "Success\n".into(),
                        stderr: String::new(),
                    });
                }
                let n = installs_clone.fetch_add(1, AtomicOrdering::SeqCst);
                if n == 0 {
                    Ok(ProcessOutput {
                        status: Some(1),
                        stdout: "Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: Existing package com.external.tool signatures do not match newer version; ignoring!]".into(),
                        stderr: String::new(),
                    })
                } else {
                    Ok(ProcessOutput {
                        status: Some(0),
                        stdout: "Success\n".into(),
                        stderr: String::new(),
                    })
                }
            });

            let res = install_apk_with_recovery(
                "3A121FDH300012",
                "/tmp/external-tool.apk",
                Some("com.stale.metadata"),
            )
            .expect("ADB conflict package should take precedence");
            assert_eq!(res.recovered_via, Some("uninstall_and_reinstall"));
            assert!(mock.process_runs().iter().any(|r| {
                r.args == ["-s", "3A121FDH300012", "uninstall", "com.external.tool"]
            }));
            assert!(!mock.process_runs().iter().any(|r| {
                r.args.iter().any(|a| a == "com.stale.metadata")
            }));
        }
    }
}
