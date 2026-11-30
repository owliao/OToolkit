pub mod actions;
pub mod devices;
pub mod files;

pub use devices::{parse_adb_devices_l, parse_device_ip};

use openidea_plugin::ProcessOutput;
use openidea_plugin::host::{self, Command};

use crate::error::{AdbErrorContext, OToolkitError, diagnose_adb_output, diagnose_host_error};
use crate::validation::validate_serial;

/// Successful stdout/stderr output from an `adb` process invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbOutput {
    pub status: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Returns `true` when `serial` matches a `host:port` Wi-Fi ADB endpoint.
pub fn is_wifi_serial(serial: &str) -> bool {
    let Some((host, port_str)) = serial.rsplit_once(':') else {
        return false;
    };
    !host.is_empty() && port_str.parse::<u16>().is_ok_and(|port| port > 0)
}

/// Executes `adb` with the given `argv` slice and returns raw [`ProcessOutput`],
/// mapping only host-level invocation errors (missing binary, denied capability, untrusted project).
pub fn run_adb_raw(args: &[&str]) -> Result<ProcessOutput, OToolkitError> {
    let cmd = Command::new("adb").args(args.iter().copied());
    host::run_command(&cmd, None, None).map_err(|err| diagnose_host_error("adb", &err.to_string()))
}

/// Executes `adb` with the given `argv` slice, mapping both host errors and non-zero exits
/// through [`crate::error::diagnose_adb_output`].
pub fn run_adb(args: &[&str], ctx: &AdbErrorContext) -> Result<AdbOutput, OToolkitError> {
    let out = run_adb_raw(args)?;
    let status = out.status.unwrap_or(-1);
    if status != 0 {
        let subcommand = subcommand_label(args);
        let diag = diagnose_adb_output(&subcommand, status, &out.stdout, &out.stderr, ctx);
        return Err(diag.error);
    }
    Ok(AdbOutput {
        status,
        stdout: out.stdout,
        stderr: out.stderr,
    })
}

/// Executes `adb -s <serial> <args...>` after validating `serial`, returning raw [`ProcessOutput`].
pub fn run_adb_for_device_raw(serial: &str, args: &[&str]) -> Result<ProcessOutput, OToolkitError> {
    let valid_serial = validate_serial(serial)?;
    let mut full = Vec::with_capacity(args.len() + 2);
    full.push("-s");
    full.push(valid_serial);
    full.extend_from_slice(args);
    run_adb_raw(&full)
}

/// Executes `adb -s <serial> <args...>` after validating `serial`.
///
/// When a Wi-Fi device reports `device offline`, performs one automatic `adb reconnect` +
/// `adb connect <serial>` recovery attempt before retrying the command once.
pub fn run_adb_for_device(
    serial: &str,
    args: &[&str],
    ctx: &AdbErrorContext,
) -> Result<AdbOutput, OToolkitError> {
    let valid_serial = validate_serial(serial)?;
    let mut full = Vec::with_capacity(args.len() + 2);
    full.push("-s");
    full.push(valid_serial);
    full.extend_from_slice(args);

    let mut effective_ctx = ctx.clone();
    if effective_ctx.serial.is_none() {
        effective_ctx.serial = Some(valid_serial.to_owned());
    }

    match run_adb(&full, &effective_ctx) {
        Ok(out) => Ok(out),
        Err(OToolkitError::DeviceOffline { .. }) if is_wifi_serial(valid_serial) => {
            let _ = run_adb_raw(&["reconnect"]);
            let _ = run_adb_raw(&["connect", valid_serial]);
            run_adb(&full, &effective_ctx)
        }
        Err(err) => Err(err),
    }
}

/// Probes `adb version` to verify availability and return the first version line.
pub fn probe_adb_version() -> Result<String, OToolkitError> {
    let out = run_adb(&["version"], &AdbErrorContext::default())?;
    let first = out
        .stdout
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("adb available");
    Ok(first.to_owned())
}

/// Best-effort query of a device's Android OS version (`ro.build.version.release`).
pub fn query_android_version(serial: &str) -> Option<String> {
    let out = run_adb_for_device_raw(serial, &["shell", "getprop", "ro.build.version.release"]).ok()?;
    if out.status != Some(0) {
        return None;
    }
    let version = out.stdout.trim();
    if version.is_empty() {
        None
    } else {
        Some(version.to_owned())
    }
}

fn subcommand_label(args: &[&str]) -> String {
    if args.len() >= 3 && args[0] == "-s" {
        args[2..].iter().take(2).copied().collect::<Vec<_>>().join(" ")
    } else {
        args.iter().take(2).copied().collect::<Vec<_>>().join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn wifi_offline_triggers_single_reconnect_retry() {
        let mock = MockHost::install().with_capabilities(&["process:adb"]);
        let shell_calls = Arc::new(AtomicUsize::new(0));
        let shell_calls_clone = Arc::clone(&shell_calls);

        mock.on_process("adb", move |args, _| {
            if args.iter().any(|a| a == "reconnect") || args.iter().any(|a| a == "connect") {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "connected to 192.168.1.23:5555\n".into(),
                    stderr: String::new(),
                });
            }
            let n = shell_calls_clone.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                Ok(ProcessOutput {
                    status: Some(1),
                    stdout: String::new(),
                    stderr: "error: device offline".into(),
                })
            } else {
                Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "14\n".into(),
                    stderr: String::new(),
                })
            }
        });

        let out = run_adb_for_device(
            "192.168.1.23:5555",
            &["shell", "getprop", "ro.build.version.release"],
            &AdbErrorContext::default(),
        )
        .expect("retry after reconnect should succeed");
        assert_eq!(out.stdout.trim(), "14");
        assert_eq!(shell_calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn rejects_invalid_serial_before_spawning_adb() {
        let mock = MockHost::install().with_capabilities(&["process:adb"]);
        let err = run_adb_for_device("-s", &["shell", "id"], &AdbErrorContext::default())
            .expect_err("flag serial must be rejected");
        assert!(matches!(err, OToolkitError::InvalidInput { field: "serial", .. }));
        assert!(mock.process_runs().is_empty());
    }
}
