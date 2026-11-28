use std::net::Ipv4Addr;

use openidea_plugin::{Error, host};

use crate::adb::{query_android_version, run_adb, run_adb_for_device, run_adb_for_device_raw, run_adb_raw};
use crate::error::{AdbErrorContext, OToolkitError, RecoveryAction, diagnose_adb_output};
use crate::models::{Device, DeviceState, DeviceTransport};
use crate::validation::{validate_pairing_code, validate_serial, validate_wifi_endpoint};

/// Parses the stdout of `adb devices -l` into structured [`Device`] entries.
///
/// Cross-platform guarantees:
/// - Automatically handles `\r\n` (Windows) and `\n` (macOS/Linux) via `.trim()`.
/// - Skips blank lines, `* daemon ...` startup lines, and `List of devices attached`.
/// - Recognizes Linux multi-word `no permissions (...)` lines without losing trailing metadata.
/// - Normalizes `model:` underscores into spaces (e.g. `Pixel_8_Pro` -> `Pixel 8 Pro`).
pub fn parse_adb_devices_l(stdout: &str) -> Vec<Device> {
    let mut devices = Vec::new();

    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        if line.is_empty()
            || line.starts_with("List of devices attached")
            || line.starts_with("* daemon")
        {
            continue;
        }

        let Some((serial, rest)) = split_first_token(line) else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }

        let (state, metadata_str) = parse_state_and_rest(rest);

        let mut model = None;
        let mut product = None;
        let mut device_name = None;
        let mut transport_id = None;

        for token in metadata_str.split_ascii_whitespace() {
            if let Some(val) = token.strip_prefix("model:")
                && !val.is_empty()
            {
                model = Some(val.replace('_', " "));
            } else if let Some(val) = token.strip_prefix("product:")
                && !val.is_empty()
            {
                product = Some(val.to_owned());
            } else if let Some(val) = token.strip_prefix("device:")
                && !val.is_empty()
            {
                device_name = Some(val.to_owned());
            } else if let Some(val) = token.strip_prefix("transport_id:")
                && !val.is_empty()
            {
                transport_id = Some(val.to_owned());
            }
        }

        devices.push(Device {
            serial: serial.to_owned(),
            state,
            transport: infer_transport(serial),
            model,
            product,
            device_name,
            transport_id,
            android_version: None,
        });
    }

    devices
}

/// Extracts a device's LAN IPv4 address from `adb shell ip route` output, with optional fallback
/// to `adb shell ip -f inet addr show wlan0` output.
///
/// Priority order:
/// 1. `ip route` line referencing `wlan0` (or `wlan*`) with a non-loopback `src <ipv4>`.
/// 2. Any `ip route` line with a non-loopback RFC1918 private `src <ipv4>`.
/// 3. Any `ip route` line with a non-loopback, non-link-local `src <ipv4>`.
/// 4. Fallback to `wlan_out` (`inet <ipv4>/<mask>`, non-loopback).
pub fn parse_device_ip(route_out: &str, wlan_out: Option<&str>) -> Option<String> {
    let mut best_private: Option<Ipv4Addr> = None;
    let mut best_other: Option<Ipv4Addr> = None;

    for raw_line in route_out.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let Some(ip) = extract_route_src_ip(line) else {
            continue;
        };
        if ip.is_loopback() {
            continue;
        }

        let is_wlan = line
            .split_ascii_whitespace()
            .any(|tok| tok == "wlan0" || tok.starts_with("wlan"));
        if is_wlan {
            return Some(ip.to_string());
        }

        if ip.is_private() && best_private.is_none() {
            best_private = Some(ip);
        } else if !ip.is_link_local() && best_other.is_none() {
            best_other = Some(ip);
        }
    }

    if let Some(ip) = best_private.or(best_other) {
        return Some(ip.to_string());
    }

    if let Some(wlan) = wlan_out {
        for raw_line in wlan.lines() {
            let line = raw_line.trim();
            let mut tokens = line.split_ascii_whitespace();
            while let Some(tok) = tokens.next() {
                if tok == "inet"
                    && let Some(cidr) = tokens.next()
                {
                    let ip_part = cidr.split('/').next().unwrap_or(cidr);
                    if let Ok(ip) = ip_part.parse::<Ipv4Addr>()
                        && !ip.is_loopback()
                    {
                        return Some(ip.to_string());
                    }
                }
            }
        }
    }

    None
}

fn split_first_token(line: &str) -> Option<(&str, &str)> {
    let idx = line.find(|c: char| c.is_ascii_whitespace())?;
    let first = &line[..idx];
    let rest = line[idx..].trim_start();
    Some((first, rest))
}

fn parse_state_and_rest(rest: &str) -> (DeviceState, &str) {
    if let Some(after_no_perm) = rest.strip_prefix("no permissions")
        && (after_no_perm.is_empty()
            || after_no_perm
                .as_bytes()
                .first()
                .is_some_and(|b| b.is_ascii_whitespace() || matches!(b, b'(' | b';')))
    {
        return (DeviceState::NoPermissions, after_no_perm.trim_start());
    }

    let (state_tok, tail) = match split_first_token(rest) {
        Some((s, t)) => (s, t),
        None => (rest, ""),
    };

    let state = match state_tok {
        "device" => DeviceState::Device,
        "unauthorized" => DeviceState::Unauthorized,
        "offline" => DeviceState::Offline,
        "recovery" => DeviceState::Recovery,
        other => DeviceState::Unknown(other.to_owned()),
    };

    (state, tail)
}

fn infer_transport(serial: &str) -> DeviceTransport {
    if serial.starts_with("emulator-") {
        return DeviceTransport::Emulator;
    }
    if let Some((host, port_str)) = serial.rsplit_once(':')
        && !host.is_empty()
        && let Ok(port) = port_str.parse::<u16>()
        && port > 0
    {
        return DeviceTransport::Wifi {
            host: host.to_owned(),
            port,
        };
    }
    DeviceTransport::Usb
}

fn extract_route_src_ip(line: &str) -> Option<Ipv4Addr> {
    let mut tokens = line.split_ascii_whitespace();
    while let Some(tok) = tokens.next() {
        if tok == "src"
            && let Some(candidate) = tokens.next()
            && let Ok(ip) = candidate.parse::<Ipv4Addr>()
        {
            return Some(ip);
        }
    }
    None
}

/// Queries `adb devices -l` and parses all connected Android devices.
///
/// When `enrich_android_version` is `true`, performs best-effort `ro.build.version.release`
/// lookups for online devices.
pub fn list_devices(enrich_android_version: bool) -> Result<Vec<Device>, OToolkitError> {
    let out = run_adb(&["devices", "-l"], &AdbErrorContext::default())?;
    let mut devices = parse_adb_devices_l(&out.stdout);
    if enrich_android_version {
        for dev in &mut devices {
            if dev.state.is_online() {
                dev.android_version = query_android_version(&dev.serial);
            }
        }
    }
    Ok(devices)
}

/// Switches a USB-connected Android device to ADB over Wi-Fi (`tcpip:5555`) and connects to it.
///
/// Wrapped in `host::begin_task` (60s budget) because `tcpip` + `adb connect` can exceed 5s.
pub fn connect_usb_to_wifi(serial: &str) -> Result<String, OToolkitError> {
    let valid_serial = validate_serial(serial)?;
    let task = host::begin_task("Android OToolkit: Switching USB device to Wi-Fi...", true);
    let ctx = AdbErrorContext {
        serial: Some(valid_serial.to_owned()),
        ..Default::default()
    };

    task.report(20, Some(100), Some("Detecting device WLAN IP address..."));
    let route_out = run_adb_for_device_raw(valid_serial, &["shell", "ip", "route"])?;
    let mut detected_ip = parse_device_ip(&route_out.stdout, None);
    if detected_ip.is_none() {
        let wlan_out = run_adb_for_device_raw(
            valid_serial,
            &["shell", "ip", "-f", "inet", "addr", "show", "wlan0"],
        )?;
        detected_ip = parse_device_ip(&route_out.stdout, Some(&wlan_out.stdout));
    }

    let Some(ip) = detected_ip else {
        return Err(OToolkitError::AdbFailed {
            subcommand: "ip route".into(),
            exit_code: 1,
            stderr: "Could not detect the device's Wi-Fi IPv4 address. Ensure the device is connected to Wi-Fi on the same network.".into(),
            recovery: Some(Box::new(RecoveryAction::PromptWifiReconnect)),
        });
    };

    if task.is_cancelled() {
        return Err(OToolkitError::AdbFailed {
            subcommand: "wifi.connect-usb".into(),
            exit_code: -1,
            stderr: "Operation cancelled by user.".into(),
            recovery: None,
        });
    }

    task.report(55, Some(100), Some("Enabling TCP/IP mode on port 5555..."));
    run_adb_for_device(valid_serial, &["tcpip", "5555"], &ctx)?;

    let endpoint = format!("{ip}:5555");
    task.report(85, Some(100), Some(&format!("Connecting to {endpoint}...")));
    connect_wifi_endpoint_inner(&endpoint)?;

    task.report(100, Some(100), Some(&format!("Connected to {endpoint}")));
    Ok(endpoint)
}

/// Connects ADB to a `host:port` Wi-Fi endpoint inside `host::begin_task`.
pub fn connect_wifi_endpoint(endpoint: &str) -> Result<String, OToolkitError> {
    let trimmed = endpoint.trim();
    validate_wifi_endpoint(trimmed)?;
    let task = host::begin_task(&format!("Android OToolkit: Connecting to {trimmed}..."), true);
    task.report(30, Some(100), Some(&format!("Running adb connect {trimmed}...")));
    connect_wifi_endpoint_inner(trimmed)?;
    task.report(100, Some(100), Some("Connected"));
    Ok(trimmed.to_owned())
}

/// Interactive Android 11+ wireless debugging pairing flow (`adb pair` -> `adb connect`).
pub fn pair_wifi_interactive() -> Result<String, Error> {
    let Some(pair_raw) = host::input(
        "Wireless Debugging Pairing IP:Port (e.g. 192.168.1.23:37123)",
        None,
    )?
    else {
        return Err(Error::Cancelled);
    };
    let pair_trimmed = pair_raw.trim();
    let (pair_host, _) = validate_wifi_endpoint(pair_trimmed).map_err(Error::from)?;

    let Some(code_raw) = host::input("6-digit Wireless Debugging Pairing Code", None)? else {
        return Err(Error::Cancelled);
    };
    let code = validate_pairing_code(&code_raw).map_err(Error::from)?;

    {
        let task = host::begin_task(
            &format!("Android OToolkit: Pairing with {pair_trimmed}..."),
            true,
        );
        task.report(40, Some(100), Some("Running adb pair..."));
        let out = run_adb_raw(&["pair", pair_trimmed, code]).map_err(Error::from)?;
        let combined_lower = format!("{}\n{}", out.stdout, out.stderr).to_ascii_lowercase();
        let failed = out.status != Some(0)
            || combined_lower.contains("failed:")
            || combined_lower.contains("unable to connect")
            || combined_lower.contains("connection refused")
            || combined_lower.contains("error:");
        if failed {
            let diag = diagnose_adb_output(
                "pair",
                out.status.unwrap_or(1),
                &out.stdout,
                &out.stderr,
                &AdbErrorContext {
                    serial: Some(pair_trimmed.to_owned()),
                    ..Default::default()
                },
            );
            return Err(diag.error.into());
        }
        task.report(100, Some(100), Some("Paired"));
    }

    let prefill = format!("{pair_host}:");
    let Some(connect_raw) = host::input(
        "Wireless Debugging Connect IP:Port (from main Wireless debugging screen)",
        Some(&prefill),
    )?
    else {
        return Err(Error::Cancelled);
    };
    let connect_trimmed = connect_raw.trim();
    connect_wifi_endpoint(connect_trimmed).map_err(Error::from)
}

/// Disconnects an ADB Wi-Fi `host:port` device (`adb disconnect <endpoint>`).
pub fn disconnect_wifi(endpoint: &str) -> Result<String, OToolkitError> {
    let trimmed = endpoint.trim();
    validate_wifi_endpoint(trimmed)?;
    let ctx = AdbErrorContext {
        serial: Some(trimmed.to_owned()),
        ..Default::default()
    };
    run_adb(&["disconnect", trimmed], &ctx)?;
    Ok(format!("Disconnected {trimmed}"))
}

fn connect_wifi_endpoint_inner(endpoint: &str) -> Result<(), OToolkitError> {
    let out = run_adb_raw(&["connect", endpoint])?;
    let combined_lower = format!("{}\n{}", out.stdout, out.stderr).to_ascii_lowercase();
    let failed = out.status != Some(0)
        || combined_lower.contains("unable to connect")
        || combined_lower.contains("failed to connect")
        || combined_lower.contains("cannot connect")
        || combined_lower.contains("connection refused");
    if failed {
        let diag = diagnose_adb_output(
            "connect",
            out.status.unwrap_or(1),
            &out.stdout,
            &out.stderr,
            &AdbErrorContext {
                serial: Some(endpoint.to_owned()),
                ..Default::default()
            },
        );
        return Err(diag.error);
    }
    Ok(())
}

#[cfg(test)]
mod host_tests {
    use super::*;
    use openidea_plugin::ProcessOutput;
    use openidea_plugin::mock::MockHost;

    #[test]
    fn connect_usb_to_wifi_falls_back_to_wlan0_and_connects() {
        let mock = MockHost::install().with_capabilities(&["process:adb"]);
        mock.on_process("adb", |args, _| {
            if args.ends_with(&["ip".into(), "route".into()]) {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "127.0.0.0/8 dev lo scope link src 127.0.0.1\n".into(),
                    stderr: String::new(),
                });
            }
            if args.iter().any(|a| a == "wlan0") {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "inet 192.168.1.42/24 brd 192.168.1.255 scope global wlan0\n".into(),
                    stderr: String::new(),
                });
            }
            if args.iter().any(|a| a == "tcpip") {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "restarting in TCP mode port: 5555\n".into(),
                    stderr: String::new(),
                });
            }
            if args.first().map(String::as_str) == Some("connect") {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "connected to 192.168.1.42:5555\n".into(),
                    stderr: String::new(),
                });
            }
            Ok(ProcessOutput::default())
        });

        let endpoint = connect_usb_to_wifi("3A121FDH300012").expect("usb to wifi should succeed");
        assert_eq!(endpoint, "192.168.1.42:5555");
        assert_eq!(mock.tasks().len(), 1);
        assert!(mock.tasks()[0].ended);
    }

    #[test]
    fn connect_wifi_detects_zero_exit_unable_to_connect() {
        let mock = MockHost::install().with_capabilities(&["process:adb"]);
        mock.on_process("adb", |_, _| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "unable to connect to 192.168.1.99:5555: Connection refused\n".into(),
                stderr: String::new(),
            })
        });

        let err = connect_wifi_endpoint("192.168.1.99:5555").expect_err("must detect refused stdout");
        assert!(matches!(
            err,
            OToolkitError::AdbFailed {
                recovery: Some(ref r),
                ..
            } if **r == RecoveryAction::PromptWifiReconnect
        ));
    }

    #[test]
    fn pair_wifi_interactive_pairs_and_connects() {
        let mock = MockHost::install().with_capabilities(&["process:adb"]);
        mock.answer_next_prompt(Some(&["192.168.1.50:37123"]));
        mock.answer_next_prompt(Some(&["123456"]));
        mock.answer_next_prompt(Some(&["192.168.1.50:41234"]));
        mock.on_process("adb", |args, _| match args.first().map(String::as_str) {
            Some("pair") => Ok(ProcessOutput {
                status: Some(0),
                stdout: "Successfully paired to 192.168.1.50:37123\n".into(),
                stderr: String::new(),
            }),
            Some("connect") => Ok(ProcessOutput {
                status: Some(0),
                stdout: "connected to 192.168.1.50:41234\n".into(),
                stderr: String::new(),
            }),
            _ => Ok(ProcessOutput::default()),
        });

        let connected = pair_wifi_interactive().expect("pair flow should succeed");
        assert_eq!(connected, "192.168.1.50:41234");
    }
}
