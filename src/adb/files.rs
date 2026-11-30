//! Android Device & Debug App Sandbox (`run-as`) file explorer operations over ADB.
//!
//! Pure-Rust `ls -la` parser (toybox/busybox/GNU) and zero-crate Base64 decoder for binary-safe
//! `run-as` transfers; all remote shell arguments are validated and POSIX single-quote escaped.

use std::sync::atomic::{AtomicU64, Ordering};

use openidea_plugin::host;
use serde::{Deserialize, Serialize};

use crate::adb::{run_adb_for_device, run_adb_for_device_raw};
use crate::error::{AdbErrorContext, OToolkitError};
use crate::validation::{
    assert_safe_delete_target, sanitize_local_cache_filename, shell_escape_posix,
    validate_device_path, validate_package_name, validate_remote_entry_name,
    validate_sandbox_rel_path, validate_serial,
};

static TRANSFER_SEQ: AtomicU64 = AtomicU64::new(1);

/// Maximum file size (2 MiB) allowed for automatic pull-and-open preview.
const MAX_SANDBOX_BASE64_BYTES: usize = 8 * 1024 * 1024;

/// Browsing scope: standard device filesystem or Debug App `run-as <package>` sandbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum BrowseMode {
    Device,
    Sandbox { package: String },
}

impl BrowseMode {
    pub fn is_sandbox(&self) -> bool {
        matches!(self, Self::Sandbox { .. })
    }
}

/// Kind of entry returned by `ls -la`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeviceFileKind {
    Dir,
    File,
    Symlink,
}

/// One parsed entry in a remote Android directory listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceFileEntry {
    pub name: String,
    pub path: String,
    pub kind: DeviceFileKind,
    pub size_bytes: Option<u64>,
    pub permissions: String,
    pub modified: String,
    pub link_target: Option<String>,
}

/// Lists entries inside `path` on `serial` using either `ls -la` or `run-as <pkg> ls -la`.
pub fn list_directory(
    serial: &str,
    mode: &BrowseMode,
    raw_path: &str,
) -> Result<(String, Vec<DeviceFileEntry>), OToolkitError> {
    let valid_serial = validate_serial(serial)?;
    let (norm_path, shell_cmd) = match mode {
        BrowseMode::Device => {
            let p = validate_device_path(raw_path)?;
            let escaped = shell_escape_posix(&p);
            // Append trailing '/' when listing symlinks like `/sdcard` so toybox lists contents.
            let list_arg = if p == "/" {
                "'/'".to_owned()
            } else {
                format!("{escaped}/")
            };
            (p, format!("ls -la {list_arg}"))
        }
        BrowseMode::Sandbox { package } => {
            let valid_pkg = validate_package_name(package)?;
            let rel = validate_sandbox_rel_path(raw_path)?;
            let escaped_rel = shell_escape_posix(&rel);
            (rel, format!("run-as {valid_pkg} ls -la {escaped_rel}"))
        }
    };

    let out = run_adb_for_device_raw(valid_serial, &["shell", &shell_cmd])?;
    let combined = format!("{}\n{}", out.stdout, out.stderr);
    if let Some(friendly) = diagnose_file_shell_error(mode, &norm_path, &combined) {
        return Err(OToolkitError::AdbFailed {
            subcommand: "shell ls".into(),
            exit_code: out.status.unwrap_or(1),
            stderr: friendly,
            recovery: None,
        });
    }
    if out.status != Some(0) && out.stdout.trim().is_empty() {
        return Err(OToolkitError::AdbFailed {
            subcommand: "shell ls".into(),
            exit_code: out.status.unwrap_or(1),
            stderr: combined.trim().to_owned(),
            recovery: None,
        });
    }

    let entries = parse_ls_la(&out.stdout, &norm_path, mode.is_sandbox());
    Ok((norm_path, entries))
}

/// Pulls a remote device or sandbox file into the plugin private directory and opens it in OpenIDEA.
pub fn pull_and_open(
    serial: &str,
    mode: &BrowseMode,
    raw_path: &str,
) -> Result<String, OToolkitError> {
    let valid_serial = validate_serial(serial)?;
    let plugin_dir = host::fs::plugin_dir().map_err(|err| OToolkitError::AdbFailed {
        subcommand: "pull".into(),
        exit_code: -1,
        stderr: format!("Unable to resolve plugin private directory: {err}"),
        recovery: None,
    })?;
    let norm_dir = plugin_dir.trim().replace('\\', "/");
    let norm_dir = norm_dir.trim_end_matches('/');

    let (norm_remote, base_name) = normalize_remote_file(mode, raw_path)?;
    let seq = TRANSFER_SEQ.fetch_add(1, Ordering::Relaxed);
    let safe_name = sanitize_local_cache_filename(&base_name);
    let local_path = format!("{norm_dir}/devfile_{seq}_{safe_name}");

    let task = host::begin_task(&format!("Android OToolkit: Pulling {base_name}..."), true);
    let res = match mode {
        BrowseMode::Device => {
            task.report(35, Some(100), Some("Running adb pull..."));
            let ctx = AdbErrorContext {
                serial: Some(valid_serial.to_owned()),
                ..Default::default()
            };
            run_adb_for_device(valid_serial, &["pull", &norm_remote, &local_path], &ctx)?;
            Ok(())
        }
        BrowseMode::Sandbox { package } => {
            let valid_pkg = validate_package_name(package)?;
            task.report(35, Some(100), Some("Reading app sandbox file via run-as..."));
            pull_sandbox_file_to_local(valid_serial, valid_pkg, &norm_remote, &local_path)
        }
    };
    drop(task);
    res?;

    let _ = host::open_location(&local_path, 0, 0);
    Ok(format!("Opened {base_name}"))
}

/// Downloads a remote file directly to a user-chosen local path.
pub fn download_to_local(
    serial: &str,
    mode: &BrowseMode,
    raw_path: &str,
    local_path: &str,
) -> Result<String, OToolkitError> {
    let valid_serial = validate_serial(serial)?;
    let (norm_remote, base_name) = normalize_remote_file(mode, raw_path)?;
    let task = host::begin_task(&format!("Android OToolkit: Downloading {base_name}..."), true);
    let res = match mode {
        BrowseMode::Device => {
            task.report(40, Some(100), Some("Running adb pull..."));
            let ctx = AdbErrorContext {
                serial: Some(valid_serial.to_owned()),
                ..Default::default()
            };
            run_adb_for_device(valid_serial, &["pull", &norm_remote, local_path], &ctx)?;
            Ok(())
        }
        BrowseMode::Sandbox { package } => {
            let valid_pkg = validate_package_name(package)?;
            task.report(40, Some(100), Some("Pulling app sandbox file via run-as..."));
            pull_sandbox_file_to_local(valid_serial, valid_pkg, &norm_remote, local_path)
        }
    };
    drop(task);
    res?;
    Ok(format!("Saved {base_name} to {local_path}"))
}

/// Uploads a local file into `raw_dir` on the device or inside the app sandbox (`run-as`).
pub fn upload_local_file(
    serial: &str,
    mode: &BrowseMode,
    local_path: &str,
    raw_dir: &str,
) -> Result<String, OToolkitError> {
    let valid_serial = validate_serial(serial)?;
    let base_name = local_path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim();
    let valid_name = validate_remote_entry_name(base_name)?;
    let ctx = AdbErrorContext {
        serial: Some(valid_serial.to_owned()),
        ..Default::default()
    };

    let task = host::begin_task(&format!("Android OToolkit: Uploading {valid_name}..."), true);
    let result = match mode {
        BrowseMode::Device => {
            let dir = validate_device_path(raw_dir)?;
            let remote_dest = join_device_path(&dir, valid_name);
            task.report(40, Some(100), Some("Running adb push..."));
            run_adb_for_device(valid_serial, &["push", local_path, &remote_dest], &ctx)?;
            Ok(format!("Uploaded {valid_name} to {dir}"))
        }
        BrowseMode::Sandbox { package } => {
            let valid_pkg = validate_package_name(package)?;
            let rel_dir = validate_sandbox_rel_path(raw_dir)?;
            let remote_dest = join_sandbox_path(&rel_dir, valid_name);
            let seq = TRANSFER_SEQ.fetch_add(1, Ordering::Relaxed);
            let relay_path = format!("/data/local/tmp/oi_push_{seq}");

            let transfer = (|| -> Result<(), OToolkitError> {
                task.report(35, Some(100), Some("Pushing file to device relay..."));
                run_adb_for_device(valid_serial, &["push", local_path, &relay_path], &ctx)?;
                task.report(75, Some(100), Some("Copying into app sandbox via run-as..."));
                let cp_cmd = format!(
                    "run-as {valid_pkg} cp {} {}",
                    shell_escape_posix(&relay_path),
                    shell_escape_posix(&remote_dest)
                );
                let out = run_adb_for_device_raw(valid_serial, &["shell", &cp_cmd])?;
                let combined = format!("{}\n{}", out.stdout, out.stderr);
                if let Some(friendly) = diagnose_file_shell_error(mode, &remote_dest, &combined) {
                    return Err(OToolkitError::AdbFailed {
                        subcommand: "run-as cp".into(),
                        exit_code: out.status.unwrap_or(1),
                        stderr: friendly,
                        recovery: None,
                    });
                }
                if out.status != Some(0) {
                    return Err(OToolkitError::AdbFailed {
                        subcommand: "run-as cp".into(),
                        exit_code: out.status.unwrap_or(1),
                        stderr: combined.trim().to_owned(),
                        recovery: None,
                    });
                }
                Ok(())
            })();

            // Always remove temporary relay file even on failure.
            let rm_cmd = format!("rm -f {}", shell_escape_posix(&relay_path));
            let _ = run_adb_for_device_raw(valid_serial, &["shell", &rm_cmd]);
            transfer?;
            Ok(format!("Uploaded {valid_name} to {valid_pkg}/{remote_dest}"))
        }
    };
    drop(task);
    result
}

/// Creates a new directory inside `raw_parent_dir`.
pub fn create_directory(
    serial: &str,
    mode: &BrowseMode,
    raw_parent_dir: &str,
    folder_name: &str,
) -> Result<String, OToolkitError> {
    let valid_serial = validate_serial(serial)?;
    let valid_name = validate_remote_entry_name(folder_name)?;

    let (target_display, cmd) = match mode {
        BrowseMode::Device => {
            let dir = validate_device_path(raw_parent_dir)?;
            let target = join_device_path(&dir, valid_name);
            let cmd = format!("mkdir -p {}", shell_escape_posix(&target));
            (target, cmd)
        }
        BrowseMode::Sandbox { package } => {
            let valid_pkg = validate_package_name(package)?;
            let rel_dir = validate_sandbox_rel_path(raw_parent_dir)?;
            let target = join_sandbox_path(&rel_dir, valid_name);
            let cmd = format!("run-as {valid_pkg} mkdir -p {}", shell_escape_posix(&target));
            (target, cmd)
        }
    };

    let out = run_adb_for_device_raw(valid_serial, &["shell", &cmd])?;
    let combined = format!("{}\n{}", out.stdout, out.stderr);
    if let Some(friendly) = diagnose_file_shell_error(mode, &target_display, &combined) {
        return Err(OToolkitError::AdbFailed {
            subcommand: "mkdir".into(),
            exit_code: out.status.unwrap_or(1),
            stderr: friendly,
            recovery: None,
        });
    }
    if out.status != Some(0) {
        return Err(OToolkitError::AdbFailed {
            subcommand: "mkdir".into(),
            exit_code: out.status.unwrap_or(1),
            stderr: combined.trim().to_owned(),
            recovery: None,
        });
    }
    Ok(format!("Created folder {target_display}"))
}

/// Deletes a validated non-root file or directory on the device or inside the app sandbox.
pub fn delete_entry(
    serial: &str,
    mode: &BrowseMode,
    raw_path: &str,
) -> Result<String, OToolkitError> {
    let valid_serial = validate_serial(serial)?;
    let (norm_path, cmd) = match mode {
        BrowseMode::Device => {
            let p = validate_device_path(raw_path)?;
            assert_safe_delete_target(false, &p)?;
            let cmd = format!("rm -rf {}", shell_escape_posix(&p));
            (p, cmd)
        }
        BrowseMode::Sandbox { package } => {
            let valid_pkg = validate_package_name(package)?;
            let rel = validate_sandbox_rel_path(raw_path)?;
            assert_safe_delete_target(true, &rel)?;
            let cmd = format!("run-as {valid_pkg} rm -rf {}", shell_escape_posix(&rel));
            (rel, cmd)
        }
    };

    let out = run_adb_for_device_raw(valid_serial, &["shell", &cmd])?;
    let combined = format!("{}\n{}", out.stdout, out.stderr);
    if let Some(friendly) = diagnose_file_shell_error(mode, &norm_path, &combined) {
        return Err(OToolkitError::AdbFailed {
            subcommand: "rm".into(),
            exit_code: out.status.unwrap_or(1),
            stderr: friendly,
            recovery: None,
        });
    }
    if out.status != Some(0) {
        return Err(OToolkitError::AdbFailed {
            subcommand: "rm".into(),
            exit_code: out.status.unwrap_or(1),
            stderr: combined.trim().to_owned(),
            recovery: None,
        });
    }
    Ok(format!("Deleted {norm_path}"))
}

fn pull_sandbox_file_to_local(
    valid_serial: &str,
    valid_pkg: &str,
    norm_remote: &str,
    local_path: &str,
) -> Result<(), OToolkitError> {
    let mode = BrowseMode::Sandbox {
        package: valid_pkg.to_owned(),
    };
    let escaped = shell_escape_posix(norm_remote);
    if is_text_like_filename(norm_remote) {
        let cmd = format!("run-as {valid_pkg} cat {escaped}");
        let out = run_adb_for_device_raw(valid_serial, &["shell", &cmd])?;
        let combined = format!("{}\n{}", out.stdout, out.stderr);
        if let Some(friendly) = diagnose_file_shell_error(&mode, norm_remote, &combined) {
            return Err(OToolkitError::AdbFailed {
                subcommand: "run-as cat".into(),
                exit_code: out.status.unwrap_or(1),
                stderr: friendly,
                recovery: None,
            });
        }
        if out.status != Some(0) {
            return Err(OToolkitError::AdbFailed {
                subcommand: "run-as cat".into(),
                exit_code: out.status.unwrap_or(1),
                stderr: combined.trim().to_owned(),
                recovery: None,
            });
        }
        host::fs::write_file(local_path, &out.stdout).map_err(|err| OToolkitError::AdbFailed {
            subcommand: "write_file".into(),
            exit_code: -1,
            stderr: format!("Failed to save pulled sandbox file '{local_path}': {err}"),
            recovery: None,
        })?;
        return Ok(());
    }

    let cmd = format!("run-as {valid_pkg} base64 {escaped}");
    let out = run_adb_for_device_raw(valid_serial, &["shell", &cmd])?;
    let combined = format!("{}\n{}", out.stdout, out.stderr);
    if let Some(friendly) = diagnose_file_shell_error(&mode, norm_remote, &combined) {
        return Err(OToolkitError::AdbFailed {
            subcommand: "run-as base64".into(),
            exit_code: out.status.unwrap_or(1),
            stderr: friendly,
            recovery: None,
        });
    }
    if out.status != Some(0) {
        return Err(OToolkitError::AdbFailed {
            subcommand: "run-as base64".into(),
            exit_code: out.status.unwrap_or(1),
            stderr: combined.trim().to_owned(),
            recovery: None,
        });
    }
    if out.stdout.len() > MAX_SANDBOX_BASE64_BYTES {
        return Err(OToolkitError::AdbFailed {
            subcommand: "run-as base64".into(),
            exit_code: -1,
            stderr: "Sandbox file is too large for inline transfer (> 6 MiB).".into(),
            recovery: None,
        });
    }
    let bytes = decode_base64(&out.stdout)?;
    host::fs::write_bytes(local_path, &bytes).map_err(|err| OToolkitError::AdbFailed {
        subcommand: "write_bytes".into(),
        exit_code: -1,
        stderr: format!("Failed to save pulled binary file '{local_path}': {err}"),
        recovery: None,
    })?;
    Ok(())
}

fn normalize_remote_file(mode: &BrowseMode, raw_path: &str) -> Result<(String, String), OToolkitError> {
    let norm = match mode {
        BrowseMode::Device => validate_device_path(raw_path)?,
        BrowseMode::Sandbox { .. } => validate_sandbox_rel_path(raw_path)?,
    };
    let base = norm.rsplit('/').next().unwrap_or("").trim();
    if base.is_empty() || base == "." {
        return Err(OToolkitError::InvalidInput {
            field: "file_path",
            reason: "expected a file path, not a root directory".into(),
        });
    }
    Ok((norm.clone(), base.to_owned()))
}

fn diagnose_file_shell_error(mode: &BrowseMode, path: &str, combined: &str) -> Option<String> {
    let lower = combined.to_ascii_lowercase();
    if let BrowseMode::Sandbox { package } = mode {
        if lower.contains("is not debuggable") {
            return Some(format!(
                "Package '{package}' is not debuggable (`run-as` only works on debuggable builds)."
            ));
        }
        if lower.contains("is unknown") || lower.contains("package not found") {
            return Some(format!(
                "Package '{package}' is not installed on this device. Install the Debug APK first."
            ));
        }
    }
    if lower.contains("permission denied") {
        return Some(format!(
            "Permission denied accessing '{path}'. Switch to App Sandbox (`run-as`) or `/sdcard`."
        ));
    }
    if lower.contains("no such file or directory") {
        return Some(format!("Path '{path}' does not exist on device."));
    }
    None
}

fn is_text_like_filename(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    for ext in [
        ".xml",
        ".json",
        ".txt",
        ".log",
        ".properties",
        ".cfg",
        ".ini",
        ".conf",
        ".yaml",
        ".yml",
        ".csv",
        ".html",
        ".md",
        ".sql",
        ".kt",
        ".java",
    ] {
        if lower.ends_with(ext) {
            return true;
        }
    }
    false
}

/// Parses `ls -la` output from Android toybox, busybox, or GNU coreutils.
pub fn parse_ls_la(output: &str, parent_path: &str, is_sandbox: bool) -> Vec<DeviceFileEntry> {
    let mut entries = Vec::new();
    for raw_line in output.lines() {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("total ") {
            continue;
        }
        let Some(entry) = parse_ls_la_line(line, parent_path, is_sandbox) else {
            continue;
        };
        if entry.name == "." || entry.name == ".." {
            continue;
        }
        entries.push(entry);
    }

    entries.sort_by(|a, b| {
        let rank = |k: DeviceFileKind| match k {
            DeviceFileKind::Dir => 0u8,
            DeviceFileKind::Symlink => 1u8,
            DeviceFileKind::File => 2u8,
        };
        rank(a.kind)
            .cmp(&rank(b.kind))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    entries
}

fn parse_ls_la_line(line: &str, parent_path: &str, is_sandbox: bool) -> Option<DeviceFileEntry> {
    // Collect `(start_byte, end_byte, text)` whitespace-delimited tokens.
    let mut tokens: Vec<(usize, usize, &str)> = Vec::new();
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }
        let start = i;
        while i < len && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        tokens.push((start, i, &line[start..i]));
    }
    if tokens.len() < 6 {
        return None;
    }

    let perms = tokens[0].2;
    if perms.len() < 10 {
        return None;
    }
    let kind = match perms.as_bytes()[0] {
        b'd' => DeviceFileKind::Dir,
        b'l' => DeviceFileKind::Symlink,
        b'-' | b'c' | b'b' | b'p' | b's' => DeviceFileKind::File,
        _ => return None,
    };

    // Detect timestamp tokens to locate the exact start of the filename (preserving spaces).
    let mut date_idx: Option<usize> = None;
    let mut name_start_byte: Option<usize> = None;
    let mut modified = String::new();

    for idx in 3..tokens.len().saturating_sub(1) {
        let tok = tokens[idx].2;
        // Format A (Toybox / Android 6+): `YYYY-MM-DD HH:MM`
        if is_iso_date(tok) && idx + 1 < tokens.len() && is_time_hhmm(tokens[idx + 1].2) {
            date_idx = Some(idx);
            modified = format!("{} {}", tok, tokens[idx + 1].2);
            if idx + 2 < tokens.len() {
                name_start_byte = Some(tokens[idx + 2].0);
            }
            break;
        }
        // Format B (Busybox / BSD / GNU): `Mon DD HH:MM` or `Mon DD YYYY`
        if is_month_abbr(tok) && idx + 2 < tokens.len() && tokens[idx + 1].2.parse::<u8>().is_ok() {
            let third = tokens[idx + 2].2;
            if is_time_hhmm(third) || (third.len() == 4 && third.bytes().all(|b| b.is_ascii_digit()))
            {
                date_idx = Some(idx);
                modified = format!("{} {} {}", tok, tokens[idx + 1].2, third);
                if idx + 3 < tokens.len() {
                    name_start_byte = Some(tokens[idx + 3].0);
                }
                break;
            }
        }
    }

    let name_offset = name_start_byte?;
    let raw_name = line.get(name_offset..)?.trim_end();
    if raw_name.is_empty() {
        return None;
    }

    let size_bytes = date_idx
        .and_then(|d| d.checked_sub(1))
        .and_then(|s_idx| tokens.get(s_idx))
        .and_then(|t| t.2.parse::<u64>().ok());

    let (name, link_target) = if kind == DeviceFileKind::Symlink {
        if let Some((n, target)) = raw_name.split_once(" -> ") {
            (n.to_owned(), Some(target.to_owned()))
        } else {
            (raw_name.to_owned(), None)
        }
    } else {
        (raw_name.to_owned(), None)
    };

    let full_path = if is_sandbox {
        join_sandbox_path(parent_path, &name)
    } else {
        join_device_path(parent_path, &name)
    };

    Some(DeviceFileEntry {
        name,
        path: full_path,
        kind,
        size_bytes,
        permissions: perms.to_owned(),
        modified,
        link_target,
    })
}

fn join_device_path(parent: &str, name: &str) -> String {
    if parent == "/" {
        format!("/{name}")
    } else {
        format!("{}/{name}", parent.trim_end_matches('/'))
    }
}

fn join_sandbox_path(parent: &str, name: &str) -> String {
    if parent.is_empty() || parent == "." {
        name.to_owned()
    } else {
        format!("{}/{name}", parent.trim_end_matches('/'))
    }
}

fn is_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b[0..4].iter().all(u8::is_ascii_digit)
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[8..10].iter().all(u8::is_ascii_digit)
}

fn is_time_hhmm(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 5
        && b[2] == b':'
        && b[0..2].iter().all(u8::is_ascii_digit)
        && b[3..5].iter().all(u8::is_ascii_digit)
}

fn is_month_abbr(s: &str) -> bool {
    matches!(
        s,
        "Jan" | "Feb" | "Mar" | "Apr" | "May" | "Jun" | "Jul" | "Aug" | "Sep" | "Oct" | "Nov" | "Dec"
    )
}

/// Zero-crate RFC 4648 Base64 decoder ignoring ASCII whitespace (for `run-as <pkg> base64`).
pub fn decode_base64(input: &str) -> Result<Vec<u8>, OToolkitError> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = [0u8; 4];
    let mut len = 0usize;

    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        buf[len] = b;
        len += 1;
        if len == 4 {
            let v0 = b64_val(buf[0])?;
            let v1 = b64_val(buf[1])?;
            out.push((v0 << 2) | (v1 >> 4));
            if buf[2] != b'=' {
                let v2 = b64_val(buf[2])?;
                out.push((v1 << 4) | (v2 >> 2));
                if buf[3] != b'=' {
                    let v3 = b64_val(buf[3])?;
                    out.push((v2 << 6) | v3);
                }
            }
            len = 0;
        }
    }

    if len != 0 {
        return Err(OToolkitError::AdbFailed {
            subcommand: "base64".into(),
            exit_code: -1,
            stderr: "Truncated base64 stream from device.".into(),
            recovery: None,
        });
    }
    Ok(out)
}

fn b64_val(b: u8) -> Result<u8, OToolkitError> {
    match b {
        b'A'..=b'Z' => Ok(b - b'A'),
        b'a'..=b'z' => Ok(b - b'a' + 26),
        b'0'..=b'9' => Ok(b - b'0' + 52),
        b'+' => Ok(62),
        b'/' => Ok(63),
        _ => Err(OToolkitError::AdbFailed {
            subcommand: "base64".into(),
            exit_code: -1,
            stderr: format!("Unexpected byte 0x{b:02X} in base64 payload."),
            recovery: None,
        }),
    }
}
