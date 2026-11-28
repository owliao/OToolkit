use crate::error::OToolkitError;

/// Maximum permitted length for an ADB device serial number.
const MAX_SERIAL_LEN: usize = 128;
/// Maximum permitted length for a Deep Link URI.
const MAX_DEEP_LINK_LEN: usize = 2048;
/// Maximum permitted length for an Android component/activity or permission name.
const MAX_IDENTIFIER_LEN: usize = 256;
/// Maximum permitted length for a Scrcpy bit-rate value (e.g. `8M`, `4000K`).
const MAX_BIT_RATE_LEN: usize = 32;

/// Validates an ADB device serial before passing it to `adb -s <serial>`.
///
/// Rejects empty values, leading `-` (prevents flag injection), lengths > 128,
/// and any byte outside ASCII alphanumeric plus `.`, `_`, `:`, `-`.
pub fn validate_serial(s: &str) -> Result<&str, OToolkitError> {
    if s.is_empty() || s.starts_with('-') || s.len() > MAX_SERIAL_LEN {
        return Err(OToolkitError::InvalidInput {
            field: "serial",
            reason: "invalid serial format".into(),
        });
    }
    if !s
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
    {
        return Err(OToolkitError::InvalidInput {
            field: "serial",
            reason: "illegal characters".into(),
        });
    }
    Ok(s)
}

/// Validates an Android applicationId / package name (Java package identifier rules).
///
/// Requires at least two dot-separated segments where each segment begins with an
/// ASCII letter or `_` and continues with ASCII alphanumeric or `_`.
pub fn validate_package_name(pkg: &str) -> Result<&str, OToolkitError> {
    let mut count = 0usize;
    for part in pkg.split('.') {
        count += 1;
        let mut bytes = part.bytes();
        match bytes.next() {
            Some(first) if first.is_ascii_alphabetic() || first == b'_' => {}
            _ => {
                return Err(OToolkitError::InvalidInput {
                    field: "package",
                    reason: "invalid identifier".into(),
                });
            }
        }
        if !bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err(OToolkitError::InvalidInput {
                field: "package",
                reason: "invalid identifier".into(),
            });
        }
    }
    if count < 2 {
        return Err(OToolkitError::InvalidInput {
            field: "package",
            reason: "must contain at least one dot".into(),
        });
    }
    Ok(pkg)
}

/// Validates a Deep Link / Intent URI before passing it through [`shell_escape_posix`]
/// to `adb shell am start -a android.intent.action.VIEW -d <escaped>`.
///
/// Rejects empty URIs, lengths > 2048, missing or empty scheme (`scheme://...`),
/// whitespace, and ASCII control characters (`<= 0x20` or `0x7F`).
pub fn validate_deep_link(uri: &str) -> Result<&str, OToolkitError> {
    if uri.is_empty() || uri.len() > MAX_DEEP_LINK_LEN {
        return Err(OToolkitError::InvalidInput {
            field: "deep_link",
            reason: "expected non-empty URI up to 2048 bytes".into(),
        });
    }
    let Some((scheme, rest)) = uri.split_once("://") else {
        return Err(OToolkitError::InvalidInput {
            field: "deep_link",
            reason: "expected scheme://...".into(),
        });
    };
    if scheme.is_empty()
        || !scheme
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic())
        || !scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        || rest.is_empty()
    {
        return Err(OToolkitError::InvalidInput {
            field: "deep_link",
            reason: "expected valid scheme://...".into(),
        });
    }
    if uri.bytes().any(|b| b <= 0x20 || b == 0x7F) {
        return Err(OToolkitError::InvalidInput {
            field: "deep_link",
            reason: "whitespace/control chars not allowed".into(),
        });
    }
    Ok(uri)
}

/// Escapes an arbitrary string into a safe POSIX `/system/bin/sh` single-quoted literal.
///
/// Every embedded single quote `'` is replaced with `'\''`. All other shell metacharacters
/// (`;`, `|`, `&`, `$`, `` ` ``, `*`, `?`, `\`, `"`, newlines) remain completely inert inside
/// POSIX single quotes.
pub fn shell_escape_posix(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('\'');
    for ch in raw.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

/// Validates a Wi-Fi ADB `host:port` endpoint (e.g. `192.168.1.23:5555` or `[::1]:5555`).
///
/// Returns `(host, port)` where `port > 0`, rejecting leading `-`, whitespace/control chars,
/// and characters outside hostname/IP literals.
pub fn validate_wifi_endpoint(raw: &str) -> Result<(&str, u16), OToolkitError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_SERIAL_LEN || trimmed.starts_with('-') {
        return Err(OToolkitError::InvalidInput {
            field: "wifi_endpoint",
            reason: "expected host:port (e.g. 192.168.1.23:5555)".into(),
        });
    }
    if trimmed.bytes().any(|b| b <= 0x20 || b == 0x7F) {
        return Err(OToolkitError::InvalidInput {
            field: "wifi_endpoint",
            reason: "whitespace/control chars not allowed".into(),
        });
    }
    let Some((host, port_str)) = trimmed.rsplit_once(':') else {
        return Err(OToolkitError::InvalidInput {
            field: "wifi_endpoint",
            reason: "missing :port".into(),
        });
    };
    if host.is_empty()
        || host.starts_with('-')
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'))
    {
        return Err(OToolkitError::InvalidInput {
            field: "wifi_endpoint",
            reason: "invalid host".into(),
        });
    }
    let port = port_str.parse::<u16>().map_err(|_| OToolkitError::InvalidInput {
        field: "wifi_endpoint",
        reason: "port must be 1..=65535".into(),
    })?;
    if port == 0 {
        return Err(OToolkitError::InvalidInput {
            field: "wifi_endpoint",
            reason: "port must be 1..=65535".into(),
        });
    }
    Ok((host, port))
}

/// Validates a 6-digit (or numeric) Android 11+ wireless debugging pairing code.
pub fn validate_pairing_code(raw: &str) -> Result<&str, OToolkitError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 16 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err(OToolkitError::InvalidInput {
            field: "pairing_code",
            reason: "expected numeric pairing code".into(),
        });
    }
    Ok(trimmed)
}

/// Validates an Android Activity / `<activity-alias>` class name passed to `am start -n`.
pub fn validate_activity_name(raw: &str) -> Result<&str, OToolkitError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.len() > MAX_IDENTIFIER_LEN {
        return Err(OToolkitError::InvalidInput {
            field: "activity",
            reason: "invalid activity name".into(),
        });
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'$'))
    {
        return Err(OToolkitError::InvalidInput {
            field: "activity",
            reason: "illegal characters in activity name".into(),
        });
    }
    Ok(trimmed)
}

/// Validates an Android runtime permission name (e.g. `android.permission.CAMERA`).
pub fn validate_permission_name(raw: &str) -> Result<&str, OToolkitError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.len() > MAX_IDENTIFIER_LEN
        || !trimmed.contains('.')
    {
        return Err(OToolkitError::InvalidInput {
            field: "permission",
            reason: "expected qualified permission name (e.g. android.permission.CAMERA)".into(),
        });
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_'))
    {
        return Err(OToolkitError::InvalidInput {
            field: "permission",
            reason: "illegal characters in permission name".into(),
        });
    }
    Ok(trimmed)
}

/// Validates a Scrcpy `-b` video bit-rate token (e.g. `8M`, `4000K`, `8000000`).
pub fn validate_scrcpy_bit_rate(raw: &str) -> Result<&str, OToolkitError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.len() > MAX_BIT_RATE_LEN
        || !trimmed.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return Err(OToolkitError::InvalidInput {
            field: "scrcpy_bit_rate",
            reason: "expected alphanumeric bit rate (e.g. 8M, 4000K)".into(),
        });
    }
    Ok(trimmed)
}

/// Validates a project-relative directory path (such as `android.screenshotDir`), normalizing
/// Windows backslashes to `/` and rejecting absolute paths or `..` traversal segments.
pub fn validate_relative_dir(raw: &str) -> Result<String, OToolkitError> {
    let normalized = raw.trim().replace('\\', "/");
    let trimmed = normalized.trim_end_matches('/');
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.contains(':')
        || trimmed.bytes().any(|b| b < 0x20 || b == 0x7F)
    {
        return Err(OToolkitError::InvalidInput {
            field: "screenshot_dir",
            reason: "expected a safe project-relative directory path".into(),
        });
    }
    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(OToolkitError::InvalidInput {
                field: "screenshot_dir",
                reason: "path traversal segments are not allowed".into(),
            });
        }
    }
    Ok(trimmed.to_owned())
}

/// Validates a local `.apk` file path before passing it to `adb install`.
///
/// Rejects empty paths, leading `-` (prevents flag injection), control characters,
/// and paths that do not end with `.apk` (case-insensitive).
pub fn validate_apk_path(raw: &str) -> Result<&str, OToolkitError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.len() > MAX_DEEP_LINK_LEN {
        return Err(OToolkitError::InvalidInput {
            field: "apk_path",
            reason: "invalid APK path".into(),
        });
    }
    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return Err(OToolkitError::InvalidInput {
            field: "apk_path",
            reason: "control characters are not allowed in APK path".into(),
        });
    }
    if !trimmed.to_ascii_lowercase().ends_with(".apk") {
        return Err(OToolkitError::InvalidInput {
            field: "apk_path",
            reason: "expected a .apk file path".into(),
        });
    }
    Ok(trimmed)
}

/// Validates an Android Virtual Device (AVD) name before passing it to `emulator -avd <name>`.
///
/// Rejects empty strings, leading `-` (prevents flag injection), lengths > 128, and any
/// characters outside ASCII alphanumeric plus `.`, `_`, `-`.
pub fn validate_avd_name(raw: &str) -> Result<&str, OToolkitError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.len() > MAX_SERIAL_LEN {
        return Err(OToolkitError::InvalidInput {
            field: "avd_name",
            reason: "invalid AVD name".into(),
        });
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(OToolkitError::InvalidInput {
            field: "avd_name",
            reason: "illegal characters in AVD name".into(),
        });
    }
    Ok(trimmed)
}

/// Validates a JVM class name extracted from a stacktrace frame (e.g. `com.example.ui.MainActivity$1`).
pub fn validate_jvm_class_name(raw: &str) -> Result<&str, OToolkitError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.len() > MAX_IDENTIFIER_LEN {
        return Err(OToolkitError::InvalidInput {
            field: "class_name",
            reason: "invalid JVM class name".into(),
        });
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'$'))
    {
        return Err(OToolkitError::InvalidInput {
            field: "class_name",
            reason: "illegal characters in JVM class name".into(),
        });
    }
    Ok(trimmed)
}

/// Validates a single Java/Kotlin source file basename extracted from a stacktrace frame
/// (e.g. `MainActivity.kt` or `MainActivity.java`), preventing directory traversal.
pub fn validate_source_file_name(raw: &str) -> Result<&str, OToolkitError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_IDENTIFIER_LEN
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(OToolkitError::InvalidInput {
            field: "file_name",
            reason: "invalid source file name".into(),
        });
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.ends_with(".kt") || lower.ends_with(".java")) {
        return Err(OToolkitError::InvalidInput {
            field: "file_name",
            reason: "expected a .kt or .java file name".into(),
        });
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'$'))
    {
        return Err(OToolkitError::InvalidInput {
            field: "file_name",
            reason: "illegal characters in source file name".into(),
        });
    }
    Ok(trimmed)
}
