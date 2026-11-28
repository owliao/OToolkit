use openidea_plugin::host::{self, Command};
use openidea_plugin::{Error, NotificationLevel, PickItem};

use crate::adb::{actions, run_adb_for_device_raw};
use crate::error::{OToolkitError, diagnose_host_error};
use crate::models::Device;
use crate::validation::{validate_package_name, validate_serial};

/// M2 Logcat presets (`DEVELOPMENT_PLAN.md` Step 3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogcatPreset {
    /// Filter by current app's PID (`pidof -s <pkg>`).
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
/// Uses `-v color,threadtime -T 200` so OpenIDEA's Terminal renderer displays ANSI level colors
/// (Verbose / Debug blue / Info green / Warn yellow / Error & Fatal red) without historical flood.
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
        "color,threadtime".to_owned(),
        "-T".to_owned(),
        "200".to_owned(),
    ];

    let level_spec = normalize_level_filter(default_level);

    match preset {
        LogcatPreset::AppOnly => {
            if let Some(p) = pid
                .map(str::trim)
                .filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            {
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

/// Opens a color-coded Logcat tab via `host::open_terminal_session` (native ANSI V/D/I/W/E/F
/// color levels, keyed tab reuse, and guaranteed `adb` process cleanup on tab close).
///
/// When `preset == LogcatPreset::AppOnly` and the target app is not running yet, offers to
/// launch the app and immediately attach its PID or fall back to unfiltered device logs.
pub fn open_logcat_preset(
    device: &Device,
    preset: LogcatPreset,
    package_name: Option<&str>,
    launcher_activity: Option<&str>,
    default_level: &str,
) -> Result<String, Error> {
    let valid_serial = validate_serial(&device.serial).map_err(Error::from)?;

    let mut effective_preset = preset;
    let mut resolved_pid: Option<String> = None;
    let title_suffix = match preset {
        LogcatPreset::AppOnly => {
            if let Some(pkg) = package_name.map(str::trim).filter(|s| !s.is_empty()) {
                let valid_pkg = validate_package_name(pkg).map_err(Error::from)?;
                if let Some(pid) = query_app_pid(valid_serial, valid_pkg) {
                    let label = format!("{valid_pkg} (PID {pid})");
                    resolved_pid = Some(pid);
                    label
                } else {
                    let choices = [
                        PickItem::new("start_and_attach", &format!("▶ Start {valid_pkg} & Attach Logcat"))
                            .description("Launch the app first so Logcat filters strictly by its PID"),
                        PickItem::new("all", "🪵 Show All Device Logs (Unfiltered)")
                            .description("Open full device Logcat without PID filter"),
                    ];
                    let Some(choice) = host::pick(
                        &format!("{valid_pkg} is not running on {}", device.display_name()),
                        &choices,
                    )?
                    else {
                        return Err(Error::Cancelled);
                    };

                    if choice == "start_and_attach" {
                        let _ = actions::start_app(valid_serial, valid_pkg, launcher_activity)
                            .map_err(Error::from)?;
                        if let Some(pid) = poll_app_pid(valid_serial, valid_pkg, 6) {
                            let label = format!("{valid_pkg} (PID {pid})");
                            resolved_pid = Some(pid);
                            label
                        } else {
                            effective_preset = LogcatPreset::All;
                            host::notify(
                                NotificationLevel::Warning,
                                "Android OToolkit: Logcat",
                                &format!(
                                    "Started '{valid_pkg}' but PID was not ready yet; showing full device Logcat."
                                ),
                            );
                            "All".to_owned()
                        }
                    } else {
                        effective_preset = LogcatPreset::All;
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
    )
    .map_err(Error::from)?;

    let cmd = Command::new("adb").args(args.iter().map(String::as_str));
    let key = format!(
        "android-logcat-{}-{}",
        sanitize_key_part(valid_serial),
        effective_preset.key_suffix()
    );
    let title = format!("Logcat · {} ({title_suffix})", device.display_name());
    host::open_terminal_session(&key, &title, &cmd)
        .map_err(|err| Error::from(diagnose_host_error("adb", &err.to_string())))?;

    Ok(format!("Opened {title}"))
}

/// Interactive preset picker for choosing among App Only / All / Errors Only / Crash Buffer.
pub fn open_logcat_interactive(
    device: &Device,
    package_name: Option<&str>,
    launcher_activity: Option<&str>,
    default_level: &str,
) -> Result<String, Error> {
    let app_desc = match package_name {
        Some(pkg) => format!("Filter by running PID of {pkg} (can auto-launch if stopped)"),
        None => "No package detected (will show All device logs)".to_owned(),
    };
    let items = [
        PickItem::new("app", "🪵 App Only (Current App PID)").description(&app_desc),
        PickItem::new("all", "🪵 All Device Logs")
            .description(&format!("Full ANSI-colored stream (default level: {default_level})")),
        PickItem::new("errors", "🔴 Errors Only (*:E)")
            .description("Show Error & Fatal entries only"),
        PickItem::new("crash", "💥 Crash Buffer (-b crash)")
            .description("Inspect native/Java crash ring buffer"),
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

    open_logcat_preset(device, preset, package_name, launcher_activity, default_level)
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

fn poll_app_pid(serial: &str, package: &str, attempts: usize) -> Option<String> {
    for _ in 0..attempts {
        if let Some(pid) = query_app_pid(serial, package) {
            return Some(pid);
        }
    }
    None
}

fn sanitize_key_part(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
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
    fn build_logcat_args_uses_ansi_color_and_supports_all_presets() {
        let app = build_logcat_args("emulator-5554", LogcatPreset::AppOnly, Some("1234"), "D")
            .expect("app args");
        assert!(app.contains(&"color,threadtime".to_owned()));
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
    fn open_logcat_app_only_attaches_running_pid_or_launches_app_when_stopped() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let dev = sample_device();

        // 1. Running app -> attaches --pid directly with zero prompts
        {
            let mock = MockHost::install().with_capabilities(&["process:adb"]);
            mock.on_process("adb", |_, _| {
                Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "4242\n".into(),
                    stderr: String::new(),
                })
            });
            let msg = open_logcat_preset(
                &dev,
                LogcatPreset::AppOnly,
                Some("com.example.demo"),
                Some("com.example.demo.MainActivity"),
                "W",
            )
            .expect("app pid logcat");
            assert!(msg.contains("PID 4242"));
            assert!(mock.finish_terminal("android-logcat-emulator-5554-app").is_some());
        }

        // 2. Stopped app -> user picks start_and_attach -> starts app and attaches PID
        {
            let mock = MockHost::install().with_capabilities(&["process:adb"]);
            mock.answer_next_prompt(Some(&["start_and_attach"]));
            let started = Arc::new(AtomicBool::new(false));
            let started_clone = Arc::clone(&started);
            mock.on_process("adb", move |args, _| {
                if args.iter().any(|a| a == "am") {
                    started_clone.store(true, Ordering::SeqCst);
                    return Ok(ProcessOutput {
                        status: Some(0),
                        stdout: "Starting: Intent\n".into(),
                        stderr: String::new(),
                    });
                }
                if args.iter().any(|a| a == "pidof") {
                    if started_clone.load(Ordering::SeqCst) {
                        return Ok(ProcessOutput {
                            status: Some(0),
                            stdout: "9876\n".into(),
                            stderr: String::new(),
                        });
                    }
                    return Ok(ProcessOutput {
                        status: Some(1),
                        stdout: String::new(),
                        stderr: String::new(),
                    });
                }
                Ok(ProcessOutput::default())
            });

            let msg = open_logcat_preset(
                &dev,
                LogcatPreset::AppOnly,
                Some("com.example.demo"),
                Some("com.example.demo.MainActivity"),
                "D",
            )
            .expect("start and attach logcat");
            assert!(msg.contains("PID 9876"));
            assert!(mock.finish_terminal("android-logcat-emulator-5554-app").is_some());
        }
    }
}
