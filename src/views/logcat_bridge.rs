use openidea_plugin::details::ProcessLog;
use openidea_plugin::{Error, NotificationLevel, PickItem, host};

use crate::adb::run_adb_for_device_raw;
use crate::error::{OToolkitError, diagnose_host_error};
use crate::models::Device;
use crate::validation::{validate_package_name, validate_serial};

/// M2 native `ProcessLog` Logcat presets (`DEVELOPMENT_PLAN.md` Step 3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogcatPreset {
    /// Filter by current app's PID (`pidof -s <pkg>`); falls back to `All` when not running.
    AppOnly,
    /// Full device Logcat respecting `android.logcat.defaultLevel`.
    All,
    /// Error-level and above only (`*:E`).
    ErrorsOnly,
    /// Dedicated Android crash buffer (`-b crash`).
    CrashBuffer,
}

impl LogcatPreset {
    pub fn key_suffix(self) -> &'static str {
        match self {
            Self::AppOnly => "app",
            Self::All => "all",
            Self::ErrorsOnly => "errors",
            Self::CrashBuffer => "crash",
        }
    }
}

/// Pure helper that constructs validated `adb logcat` arguments for `preset`.
///
/// Always includes `-v threadtime -T 200` (M0 S-04 verified) so historical backlog never floods
/// the ProcessLog buffer on open.
pub fn build_logcat_args(
    serial: &str,
    preset: LogcatPreset,
    pid: Option<&str>,
    default_level: &str,
) -> Result<Vec<String>, OToolkitError> {
    let valid_serial = validate_serial(serial)?;
    let mut args = vec![
        "-s".to_owned(),
        valid_serial.to_owned(),
        "logcat".to_owned(),
        "-v".to_owned(),
        "threadtime".to_owned(),
        "-T".to_owned(),
        "200".to_owned(),
    ];

    let level_spec = normalize_level_filter(default_level);

    match preset {
        LogcatPreset::AppOnly => {
            if let Some(p) = pid.map(str::trim).filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())) {
                args.push(format!("--pid={p}"));
            }
            if let Some(filter) = level_spec {
                args.push(filter);
            }
        }
        LogcatPreset::All => {
            if let Some(filter) = level_spec {
                args.push(filter);
            }
        }
        LogcatPreset::ErrorsOnly => {
            args.push("*:E".to_owned());
        }
        LogcatPreset::CrashBuffer => {
            args.push("-b".to_owned());
            args.push("crash".to_owned());
        }
    }

    Ok(args)
}

/// Opens a native OpenIDEA `ProcessLog` Logcat tab for `device` using the chosen [`LogcatPreset`].
pub fn open_logcat_preset(
    device: &Device,
    preset: LogcatPreset,
    package_name: Option<&str>,
    default_level: &str,
) -> Result<String, OToolkitError> {
    let valid_serial = validate_serial(&device.serial)?;

    let mut effective_preset = preset;
    let mut resolved_pid: Option<String> = None;
    let title_suffix = match preset {
        LogcatPreset::AppOnly => {
            if let Some(pkg) = package_name.map(str::trim).filter(|s| !s.is_empty()) {
                let valid_pkg = validate_package_name(pkg)?;
                match query_app_pid(valid_serial, valid_pkg) {
                    Some(pid) => {
                        let label = format!("{valid_pkg} (PID {pid})");
                        resolved_pid = Some(pid);
                        label
                    }
                    None => {
                        effective_preset = LogcatPreset::All;
                        host::notify(
                            NotificationLevel::Info,
                            "Android OToolkit: Logcat",
                            &format!(
                                "App '{valid_pkg}' is not currently running; showing full device Logcat."
                            ),
                        );
                        "All".to_owned()
                    }
                }
            } else {
                effective_preset = LogcatPreset::All;
                host::notify(
                    NotificationLevel::Info,
                    "Android OToolkit: Logcat",
                    "No target Android package configured; showing full device Logcat.",
                );
                "All".to_owned()
            }
        }
        LogcatPreset::All => {
            let lvl = default_level.trim().to_ascii_uppercase();
            if matches!(lvl.as_str(), "D" | "I" | "W" | "E") {
                format!("All (*:{lvl})")
            } else {
                "All".to_owned()
            }
        }
        LogcatPreset::ErrorsOnly => "Errors Only (*:E)".to_owned(),
        LogcatPreset::CrashBuffer => "Crash Buffer".to_owned(),
    };

    let args = build_logcat_args(
        valid_serial,
        effective_preset,
        resolved_pid.as_deref(),
        default_level,
    )?;
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();

    let mut log = ProcessLog::new("adb", &arg_refs);
    if effective_preset != LogcatPreset::ErrorsOnly {
        log = log.toggle("errors", "Errors Only (*:E)", &["*:E"]);
    }
    if effective_preset != LogcatPreset::CrashBuffer {
        log = log.toggle("crash", "Crash Buffer", &["-b", "crash"]);
    }

    let key = format!("android-logcat-{valid_serial}-{}", preset.key_suffix());
    let title = format!("Logcat · {} ({title_suffix})", device.display_name());
    host::open_log_tab(&key, &title, &log)
        .map_err(|err| diagnose_host_error("adb", &err.to_string()))?;

    Ok(format!("Opened {title}"))
}

/// Interactive preset picker for `device.logcat` and toolbar `btn:logcat`.
pub fn open_logcat_interactive(
    device: &Device,
    package_name: Option<&str>,
    default_level: &str,
) -> Result<String, Error> {
    let app_desc = match package_name {
        Some(pkg) => format!("Filter by running PID of {pkg} (falls back to All if stopped)"),
        None => "No package detected (will show All device logs)".to_owned(),
    };
    let items = [
        PickItem::new("app", "🪵 App Only (Current App PID)").description(&app_desc),
        PickItem::new("all", "🪵 All Device Logs")
            .description(&format!("Full stream (default level: {default_level})")),
        PickItem::new("errors", "🔴 Errors Only (*:E)").description("Show Error & Fatal entries only"),
        PickItem::new("crash", "💥 Crash Buffer (-b crash)").description("Inspect native/Java crash ring buffer"),
    ];

    let Some(choice) = host::pick(&format!("Open Logcat · {}", device.display_name()), &items)? else {
        return Err(Error::Cancelled);
    };

    let preset = match choice.as_str() {
        "app" => LogcatPreset::AppOnly,
        "errors" => LogcatPreset::ErrorsOnly,
        "crash" => LogcatPreset::CrashBuffer,
        _ => LogcatPreset::All,
    };

    open_logcat_preset(device, preset, package_name, default_level).map_err(Error::from)
}

fn normalize_level_filter(level: &str) -> Option<String> {
    match level.trim().to_ascii_uppercase().as_str() {
        "D" => Some("*:D".to_owned()),
        "I" => Some("*:I".to_owned()),
        "W" => Some("*:W".to_owned()),
        "E" => Some("*:E".to_owned()),
        _ => None, // "V" or unknown = unfiltered verbose
    }
}

fn query_app_pid(serial: &str, package: &str) -> Option<String> {
    let out = run_adb_for_device_raw(serial, &["shell", "pidof", "-s", package]).ok()?;
    if out.status != Some(0) {
        return None;
    }
    let pid = out.stdout.trim();
    if !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()) {
        Some(pid.to_owned())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{DeviceState, DeviceTransport};
    use openidea_plugin::ProcessOutput;
    use openidea_plugin::mock::MockHost;

    fn sample_device() -> Device {
        Device {
            serial: "emulator-5554".into(),
            state: DeviceState::Device,
            transport: DeviceTransport::Emulator,
            model: Some("Pixel API 37".into()),
            product: None,
            device_name: None,
            transport_id: None,
            android_version: Some("16".into()),
        }
    }

    #[test]
    fn build_logcat_args_supports_all_presets_and_levels() {
        let app = build_logcat_args("emulator-5554", LogcatPreset::AppOnly, Some("1234"), "D")
            .expect("app args");
        assert!(app.contains(&"-T".to_owned()));
        assert!(app.contains(&"200".to_owned()));
        assert!(app.contains(&"--pid=1234".to_owned()));
        assert!(app.contains(&"*:D".to_owned()));

        let verbose =
            build_logcat_args("emulator-5554", LogcatPreset::All, None, "V").expect("verbose");
        assert!(!verbose.iter().any(|a| a.starts_with("*:")));

        let errs =
            build_logcat_args("emulator-5554", LogcatPreset::ErrorsOnly, None, "D").expect("errs");
        assert_eq!(errs.last().map(String::as_str), Some("*:E"));

        let crash =
            build_logcat_args("emulator-5554", LogcatPreset::CrashBuffer, None, "D").expect("crash");
        assert!(crash.ends_with(&["-b".into(), "crash".into()]));
    }

    #[test]
    fn open_logcat_app_only_uses_pid_or_falls_back_with_notice() {
        let dev = sample_device();

        // Running app -> attaches --pid
        {
            let mock = MockHost::install().with_capabilities(&["process:adb"]);
            mock.on_process("adb", |_, _| {
                Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "4242\n".into(),
                    stderr: String::new(),
                })
            });
            open_logcat_preset(&dev, LogcatPreset::AppOnly, Some("com.example.demo"), "W")
                .expect("app pid logcat");
            let tabs = mock.log_tabs();
            assert_eq!(tabs.len(), 1);
            assert!(tabs[0].log.args.contains(&"--pid=4242".to_owned()));
            assert!(tabs[0].log.args.contains(&"*:W".to_owned()));
        }

        // Stopped app -> falls back to All and notifies user
        {
            let mock = MockHost::install().with_capabilities(&["process:adb"]);
            mock.on_process("adb", |_, _| {
                Ok(ProcessOutput {
                    status: Some(1),
                    stdout: String::new(),
                    stderr: String::new(),
                })
            });
            open_logcat_preset(&dev, LogcatPreset::AppOnly, Some("com.example.demo"), "D")
                .expect("fallback logcat");
            assert_eq!(mock.log_tabs().len(), 1);
            assert!(!mock.log_tabs()[0].log.args.iter().any(|a| a.starts_with("--pid=")));
            assert!(
                mock.notifications()
                    .iter()
                    .any(|n| n.body.contains("not currently running"))
            );
        }
    }
}
