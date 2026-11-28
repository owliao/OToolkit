use std::collections::HashSet;

use openidea_plugin::host::{self, Command};

use crate::error::{OToolkitError, diagnose_host_error};
use crate::validation::validate_avd_name;

/// Pure parser for `emulator -list-avds` stdout.
///
/// Strips CRLF endings, ignores blank lines and Android Emulator diagnostic banners
/// (e.g. `INFO    | ...`, `WARNING | ...`, `ERROR   | ...`), validates each AVD name via
/// [`validate_avd_name`], and deduplicates while preserving order.
pub fn parse_avd_list(stdout: &str) -> Vec<String> {
    let mut avds = Vec::new();
    let mut seen = HashSet::new();

    for raw_line in stdout.lines() {
        let line = raw_line.trim_end_matches('\r').trim();
        if line.is_empty() {
            continue;
        }
        let upper = line.to_ascii_uppercase();
        if upper.starts_with("INFO")
            || upper.starts_with("WARNING")
            || upper.starts_with("ERROR")
            || line.contains('|')
            || line.contains(' ')
        {
            continue;
        }
        if let Ok(valid) = validate_avd_name(line)
            && seen.insert(valid.to_owned())
        {
            avds.push(valid.to_owned());
        }
    }

    avds
}

/// Discovers local Android Virtual Devices via `emulator -list-avds` (`optional:process:emulator`).
pub fn list_avds() -> Result<Vec<String>, OToolkitError> {
    let args = vec!["-list-avds".to_owned()];
    let output = host::run_process("emulator", &args, None)
        .map_err(|err| diagnose_host_error("emulator", &err.to_string()))?;

    let avds = parse_avd_list(&output.stdout);
    if output.status != Some(0) && avds.is_empty() {
        let detail = if !output.stderr.trim().is_empty() {
            output.stderr.trim().to_owned()
        } else {
            output.stdout.trim().to_owned()
        };
        if detail.to_ascii_lowercase().contains("no such file")
            || detail.to_ascii_lowercase().contains("not found")
        {
            return Err(diagnose_host_error("emulator", &detail));
        }
        return Err(OToolkitError::AdbFailed {
            subcommand: "emulator -list-avds".into(),
            exit_code: output.status.unwrap_or(-1),
            stderr: detail,
            recovery: None,
        });
    }

    Ok(avds)
}

/// Launches the specified AVD inside a keyed OpenIDEA Terminal session so:
/// - Re-clicking the same AVD focuses the existing running session instead of double-booting;
/// - Closing the terminal tab terminates the emulator cleanly with zero zombie processes.
pub fn launch_avd(avd_name: &str) -> Result<String, OToolkitError> {
    let valid_avd = validate_avd_name(avd_name)?;
    let key = format!("android-emulator-{}", sanitize_key_part(valid_avd));
    let title = format!("Emulator · {valid_avd}");
    let cmd = Command::new("emulator").args(["-avd", valid_avd]);

    host::open_terminal_session(&key, &title, &cmd)
        .map_err(|err| diagnose_host_error("emulator", &err.to_string()))?;

    Ok(format!("Starting AVD '{valid_avd}' in managed terminal"))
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
    use openidea_plugin::{Error, ProcessOutput};
    use openidea_plugin::mock::MockHost;

    #[test]
    fn parse_avd_list_handles_crlf_noise_and_deduplicates() {
        let stdout = "\
INFO    | Storing crashdata in: /tmp/android-emu\r\n\
WARNING | Please update the emulator one version\r\n\
Medium_Phone_API_37.0\r\n\
Pixel_8_Pro_API_35\n\
Medium_Phone_API_37.0\n\
--bad-flag\n\
bad name with spaces\n\
\n";
        let avds = parse_avd_list(stdout);
        assert_eq!(avds, vec!["Medium_Phone_API_37.0", "Pixel_8_Pro_API_35"]);
    }

    #[test]
    fn list_and_launch_avd_uses_keyed_terminal_session() {
        let mock = MockHost::install().with_capabilities(&["process:emulator"]);
        mock.on_process("emulator", |args, _| {
            assert_eq!(args, &["-list-avds"]);
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "Medium_Phone_API_37.0\nPixel_9_API_36\n".into(),
                stderr: String::new(),
            })
        });

        let avds = list_avds().expect("list avds");
        assert_eq!(avds, vec!["Medium_Phone_API_37.0", "Pixel_9_API_36"]);

        let msg = launch_avd("Medium_Phone_API_37.0").expect("launch avd");
        assert!(msg.contains("Medium_Phone_API_37.0"));
        assert!(
            mock.finish_terminal("android-emulator-medium_phone_api_37.0")
                .is_some()
        );
    }

    #[test]
    fn emulator_degrades_gracefully_when_missing_or_denied() {
        let mock = MockHost::install().with_capabilities(&["process:emulator"]);
        mock.on_process("emulator", |_, _| {
            Err(Error::Denied(
                "permission denied: no program was confirmed for emulator".into(),
            ))
        });

        let err = list_avds().expect_err("should fail cleanly");
        assert!(matches!(
            err,
            OToolkitError::BinaryNotFound {
                program: "emulator",
                ..
            }
        ));

        let invalid = launch_avd("--malicious").expect_err("reject flag injection");
        assert!(matches!(
            invalid,
            OToolkitError::InvalidInput {
                field: "avd_name",
                ..
            }
        ));
    }
}
