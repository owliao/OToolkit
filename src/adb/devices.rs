use std::net::Ipv4Addr;

use crate::models::{Device, DeviceState, DeviceTransport};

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
