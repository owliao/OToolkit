use openidea_android_otoolkit::error::OToolkitError;
use openidea_android_otoolkit::validation::{
    shell_escape_posix, validate_deep_link, validate_package_name, validate_serial,
};

#[test]
fn validate_serial_accepts_usb_wifi_emulator_and_mdns() {
    assert_eq!(validate_serial("3A121FDH300012").unwrap(), "3A121FDH300012");
    assert_eq!(validate_serial("emulator-5554").unwrap(), "emulator-5554");
    assert_eq!(
        validate_serial("192.168.1.23:5555").unwrap(),
        "192.168.1.23:5555"
    );
    assert_eq!(
        validate_serial("adb-3A121F-abc123._adb-tls-connect._tcp.").unwrap(),
        "adb-3A121F-abc123._adb-tls-connect._tcp."
    );
}

#[test]
fn validate_serial_rejects_flag_injection_and_illegal_chars() {
    for bad in [
        "",
        "-s",
        "--help",
        "-e",
        "192.168.1.23:5555;rm -rf /",
        "serial with spaces",
        "serial\nline2",
        "serial`id`",
        "serial$(whoami)",
        "serial/path",
    ] {
        assert!(
            matches!(
                validate_serial(bad),
                Err(OToolkitError::InvalidInput {
                    field: "serial",
                    ..
                })
            ),
            "expected serial '{bad}' to be rejected"
        );
    }

    let too_long = "a".repeat(129);
    assert!(validate_serial(&too_long).is_err());
    let max_len = "a".repeat(128);
    assert!(validate_serial(&max_len).is_ok());
}

#[test]
fn validate_package_name_accepts_standard_android_packages() {
    assert_eq!(
        validate_package_name("com.example.demo").unwrap(),
        "com.example.demo"
    );
    assert_eq!(
        validate_package_name("com.owliao.m0_sample.debug2").unwrap(),
        "com.owliao.m0_sample.debug2"
    );
    assert_eq!(validate_package_name("_internal.app").unwrap(), "_internal.app");
}

#[test]
fn validate_package_name_rejects_malformed_and_injections() {
    for bad in [
        "",
        "singleword",
        ".leading.dot",
        "trailing.dot.",
        "double..dot",
        "com.123numeric.app",
        "com.bad-hyphen.app",
        "com.example.app;rm -rf /",
        "com.example.app && id",
        "com.example.app/MainActivity",
        "-com.example.app",
    ] {
        assert!(
            matches!(
                validate_package_name(bad),
                Err(OToolkitError::InvalidInput {
                    field: "package",
                    ..
                })
            ),
            "expected package '{bad}' to be rejected"
        );
    }
}

#[test]
fn validate_deep_link_accepts_valid_uris_and_rejects_control_chars() {
    assert_eq!(
        validate_deep_link("myapp://product/10086?ref=home&tab=2").unwrap(),
        "myapp://product/10086?ref=home&tab=2"
    );
    assert_eq!(
        validate_deep_link("https://example.com/a/b?q=1#frag").unwrap(),
        "https://example.com/a/b?q=1#frag"
    );
    assert_eq!(
        validate_deep_link("my-app+v2.0://open/item").unwrap(),
        "my-app+v2.0://open/item"
    );

    // Note: shell metachars without whitespace (like ';', '\'', '`', '$()') are allowed
    // through URI syntax checks if valid in URLs, OR rejected when containing whitespace/control;
    // the second defense line (`shell_escape_posix`) makes all shell metachars inert!
    for bad in [
        "",
        "no-scheme-here",
        "://missing-scheme",
        "123bad://host",
        "myapp://",
        "myapp://x;rm -rf /",
        "myapp://host/path with space",
        "myapp://host/line1\nrm -rf /",
        "myapp://host/tab\tcmd",
        "myapp://host/cr\rcmd",
        "myapp://host/del\x7f",
        "myapp://host/null\0byte",
    ] {
        assert!(
            matches!(
                validate_deep_link(bad),
                Err(OToolkitError::InvalidInput {
                    field: "deep_link",
                    ..
                })
            ),
            "expected deep link '{bad:?}' to be rejected"
        );
    }

    let over_limit = format!("https://example.com/{}", "a".repeat(2040));
    assert!(validate_deep_link(&over_limit).is_err());
}

#[test]
fn shell_escape_posix_neutralizes_quotes_and_injection_metachars() {
    assert_eq!(shell_escape_posix(""), "''");
    assert_eq!(
        shell_escape_posix("myapp://product/10086?a=1&b=2"),
        "'myapp://product/10086?a=1&b=2'"
    );
    assert_eq!(
        shell_escape_posix("myapp://x;rm -rf /"),
        "'myapp://x;rm -rf /'"
    );
    assert_eq!(
        shell_escape_posix("myapp://a'b'c"),
        "'myapp://a'\\''b'\\''c'"
    );
    assert_eq!(
        shell_escape_posix("myapp://$(id)`whoami`|cat /etc/passwd"),
        "'myapp://$(id)`whoami`|cat /etc/passwd'"
    );
    assert_eq!(
        shell_escape_posix("a'\n'b"),
        "'a'\\''\n'\\''b'"
    );
}
