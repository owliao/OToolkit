use openidea_plugin::host;

use crate::error::{OToolkitError, diagnose_host_error};
use crate::models::{Device, ScrcpyOptions};
use crate::validation::{validate_scrcpy_bit_rate, validate_serial};

/// Pure helper that builds validated `scrcpy` CLI arguments from [`ScrcpyOptions`].
pub fn build_scrcpy_args(
    serial: &str,
    model: &str,
    opts: &ScrcpyOptions,
) -> Result<Vec<String>, OToolkitError> {
    let valid_serial = validate_serial(serial)?;
    let title_model = if model.trim().is_empty() {
        valid_serial
    } else {
        model.trim()
    };

    let mut args = vec![
        "-s".to_owned(),
        valid_serial.to_owned(),
        "--window-title".to_owned(),
        format!("Android OToolkit · {title_model}"),
    ];

    if opts.max_size > 0 {
        args.push("-m".to_owned());
        args.push(opts.max_size.to_string());
    }

    let bit_rate = opts.bit_rate.trim();
    if !bit_rate.is_empty() {
        let valid_br = validate_scrcpy_bit_rate(bit_rate)?;
        args.push("-b".to_owned());
        args.push(valid_br.to_owned());
    }

    if opts.stay_awake {
        args.push("--stay-awake".to_owned());
    }
    if opts.turn_screen_off {
        args.push("--turn-screen-off".to_owned());
    }
    if opts.always_on_top {
        args.push("--always-on-top".to_owned());
    }

    Ok(args)
}

/// Detects headless/remote Linux display failures reported by `scrcpy` (`SDL` / `DISPLAY` errors).
pub fn is_headless_display_error(output: &str) -> bool {
    let lower = output.to_ascii_lowercase();
    lower.contains("could not initialize sdl")
        || lower.contains("no available video device")
        || lower.contains("cannot open display")
        || (lower.contains("display") && lower.contains("sdl"))
}

/// Launches `scrcpy` for `device` in a dedicated OpenIDEA Terminal tab so each device gets its
/// own managed session and closing the tab terminates the `scrcpy` process cleanly.
pub fn launch_scrcpy(device: &Device, opts: &ScrcpyOptions) -> Result<String, OToolkitError> {
    let model = device.display_name();
    let args = build_scrcpy_args(&device.serial, model, opts)?;
    let tab_title = format!("Scrcpy · {model}");

    host::open_terminal(&tab_title, "scrcpy", &args).map_err(|err| {
        let raw = err.to_string();
        if is_headless_display_error(&raw) {
            return OToolkitError::AdbFailed {
                subcommand: "scrcpy".into(),
                exit_code: -1,
                stderr: "scrcpy requires a local graphical display (GUI) and cannot open a window on a headless remote openidea-server host.".into(),
                recovery: None,
            };
        }
        diagnose_host_error("scrcpy", &raw)
    })?;

    Ok(format!("Launched {tab_title}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{DeviceState, DeviceTransport};
    use openidea_plugin::mock::MockHost;

    fn sample_device() -> Device {
        Device {
            serial: "192.168.1.23:5555".into(),
            state: DeviceState::Device,
            transport: DeviceTransport::Wifi {
                host: "192.168.1.23".into(),
                port: 5555,
            },
            model: Some("Pixel 8 Pro".into()),
            product: None,
            device_name: None,
            transport_id: None,
            android_version: Some("14".into()),
        }
    }

    #[test]
    fn build_scrcpy_args_handles_defaults_and_custom_flags() {
        let defaults = build_scrcpy_args("3A121F", "Pixel 8", &ScrcpyOptions::default())
            .expect("default opts");
        assert_eq!(
            defaults,
            vec![
                "-s",
                "3A121F",
                "--window-title",
                "Android OToolkit · Pixel 8",
                "-m",
                "1080",
                "-b",
                "8M",
                "--stay-awake",
            ]
        );

        let unlimited = build_scrcpy_args(
            "3A121F",
            "Pixel 8",
            &ScrcpyOptions {
                max_size: 0,
                bit_rate: String::new(),
                turn_screen_off: true,
                always_on_top: true,
                stay_awake: false,
            },
        )
        .expect("custom opts");
        assert_eq!(
            unlimited,
            vec![
                "-s",
                "3A121F",
                "--window-title",
                "Android OToolkit · Pixel 8",
                "--turn-screen-off",
                "--always-on-top",
            ]
        );
    }

    #[test]
    fn build_scrcpy_args_rejects_bad_serial_or_bitrate() {
        assert!(build_scrcpy_args("-s", "Pixel", &ScrcpyOptions::default()).is_err());
        let bad_opts = ScrcpyOptions {
            bit_rate: "8M;rm -rf /".into(),
            ..ScrcpyOptions::default()
        };
        assert!(build_scrcpy_args("3A121F", "Pixel", &bad_opts).is_err());
    }

    #[test]
    fn detects_headless_sdl_display_errors() {
        assert!(is_headless_display_error("ERROR: Could not initialize SDL: No available video device"));
        assert!(is_headless_display_error("cannot open display :0"));
        assert!(!is_headless_display_error("device disconnected"));
    }

    #[test]
    fn launch_scrcpy_opens_terminal_and_degrades_when_denied() {
        let dev = sample_device();

        // Missing process:scrcpy capability degrades cleanly to CapabilityDenied.
        {
            let _mock = MockHost::install().with_capabilities(&["process:adb"]);
            let err = launch_scrcpy(&dev, &ScrcpyOptions::default())
                .expect_err("missing capability must fail gracefully");
            assert!(matches!(
                err,
                OToolkitError::CapabilityDenied { capability } if capability == "process:scrcpy"
            ));
        }

        // Granted capability opens a managed Terminal tab.
        {
            let mock = MockHost::install().with_capabilities(&["process:adb", "process:scrcpy"]);
            let msg = launch_scrcpy(&dev, &ScrcpyOptions::default()).expect("scrcpy launch");
            assert!(msg.contains("Pixel 8 Pro"));
            let terms = mock.terminals();
            assert_eq!(terms.len(), 1);
            assert_eq!(terms[0].title, "Scrcpy · Pixel 8 Pro");
            assert_eq!(terms[0].program, "scrcpy");
            assert!(terms[0].args.contains(&"192.168.1.23:5555".to_owned()));
        }
    }
}
