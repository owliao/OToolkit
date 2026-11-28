use crate::error::OToolkitError;

/// Maximum permitted length for an ADB device serial number.
const MAX_SERIAL_LEN: usize = 128;
/// Maximum permitted length for a Deep Link URI.
const MAX_DEEP_LINK_LEN: usize = 2048;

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
