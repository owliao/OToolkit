use openidea_android_otoolkit::error::OToolkitError;
use openidea_android_otoolkit::validation::{
    shell_escape_posix, validate_activity_name, validate_apk_path, validate_avd_name,
    validate_deep_link, validate_jvm_class_name, validate_package_name, validate_pairing_code,
    validate_permission_name, validate_relative_dir, validate_scrcpy_bit_rate, validate_serial,
    validate_source_file_name, validate_wifi_endpoint,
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

#[test]
fn validate_wifi_endpoint_and_pairing_code_rules() {
    assert_eq!(
        validate_wifi_endpoint("192.168.1.23:5555").unwrap(),
        ("192.168.1.23", 5555)
    );
    assert_eq!(
        validate_wifi_endpoint("  pixel.local:37123 ").unwrap(),
        ("pixel.local", 37123)
    );
    for bad in ["", "192.168.1.23", "192.168.1.23:0", "192.168.1.23:99999", "-flag:5555", "192.168.1.23:5555;id"] {
        assert!(validate_wifi_endpoint(bad).is_err(), "expected '{bad}' rejected");
    }

    assert_eq!(validate_pairing_code("123456").unwrap(), "123456");
    for bad in ["", "abc123", "-12345", "123 456"] {
        assert!(validate_pairing_code(bad).is_err(), "expected '{bad}' rejected");
    }
}

#[test]
fn validate_activity_permission_bitrate_and_relative_dir() {
    assert_eq!(
        validate_activity_name("com.example.MainActivity").unwrap(),
        "com.example.MainActivity"
    );
    assert_eq!(
        validate_activity_name(".ui.MainActivity$Alias").unwrap(),
        ".ui.MainActivity$Alias"
    );
    assert!(validate_activity_name("-n").is_err());
    assert!(validate_activity_name("com.example/Main").is_err());

    assert_eq!(
        validate_permission_name("android.permission.CAMERA").unwrap(),
        "android.permission.CAMERA"
    );
    assert!(validate_permission_name("CAMERA").is_err());
    assert!(validate_permission_name("android.permission.CAMERA;id").is_err());

    assert_eq!(validate_scrcpy_bit_rate("8M").unwrap(), "8M");
    assert_eq!(validate_scrcpy_bit_rate("4000K").unwrap(), "4000K");
    assert!(validate_scrcpy_bit_rate("-b").is_err());
    assert!(validate_scrcpy_bit_rate("8M;id").is_err());

    assert_eq!(
        validate_relative_dir(".android-shots\\sub/").unwrap(),
        ".android-shots/sub"
    );
    for bad in ["", "/abs/path", "../escape", "a/../b", "C:/shots"] {
        assert!(validate_relative_dir(bad).is_err(), "expected '{bad}' rejected");
    }

    assert_eq!(
        validate_apk_path("/tmp/app-debug.apk").unwrap(),
        "/tmp/app-debug.apk"
    );
    assert_eq!(
        validate_apk_path("app/build/outputs/apk/debug/App-Debug.APK").unwrap(),
        "app/build/outputs/apk/debug/App-Debug.APK"
    );
    for bad in ["", "-r.apk", "/tmp/file.zip", "/tmp/a\nb.apk"] {
        assert!(validate_apk_path(bad).is_err(), "expected apk '{bad}' rejected");
    }
}

#[test]
fn validate_avd_name_and_source_frame_validators() {
    assert_eq!(
        validate_avd_name("Medium_Phone_API_37.0").unwrap(),
        "Medium_Phone_API_37.0"
    );
    assert_eq!(
        validate_avd_name("Pixel-8-Pro_35").unwrap(),
        "Pixel-8-Pro_35"
    );
    for bad in ["", "-avd", "bad name", "avd;rm", "../escape", "avd\nline"] {
        assert!(validate_avd_name(bad).is_err(), "expected avd '{bad}' rejected");
    }

    assert_eq!(
        validate_jvm_class_name("com.owliao.m0sample.MainActivity$onCreate$1").unwrap(),
        "com.owliao.m0sample.MainActivity$onCreate$1"
    );
    assert!(validate_jvm_class_name("-bad").is_err());
    assert!(validate_jvm_class_name("com/example/Foo").is_err());

    assert_eq!(
        validate_source_file_name("MainActivity.kt").unwrap(),
        "MainActivity.kt"
    );
    assert_eq!(
        validate_source_file_name("LegacyHelper.java").unwrap(),
        "LegacyHelper.java"
    );
    for bad in ["", "../MainActivity.kt", "sub/MainActivity.kt", "notes.txt", "a\\b.kt"] {
        assert!(
            validate_source_file_name(bad).is_err(),
            "expected source file '{bad}' rejected"
        );
    }
}
