use openidea_android_otoolkit::adb::files::{DeviceFileKind, decode_base64, parse_ls_la};
use openidea_android_otoolkit::validation::{
    assert_safe_delete_target, sanitize_local_cache_filename, validate_device_path,
    validate_remote_entry_name, validate_sandbox_rel_path,
};

#[test]
fn parses_toybox_and_busybox_ls_la_including_spaces_symlinks_and_crlf() {
    let toybox = "\
total 24\r\n\
drwxrwx--- 4 u0_a182 u0_a182 3488 2026-11-30 14:22 .\r\n\
drwxrwx--x 6 u0_a182 u0_a182 3488 2026-11-30 14:22 ..\r\n\
drwxrwx--- 2 u0_a182 u0_a182 3488 2026-11-30 14:22 shared_prefs\r\n\
-rw-rw---- 1 u0_a182 u0_a182 1024 2026-11-30 14:25 my settings.xml\r\n\
lrw-r--r-- 1 root    root      21 2026-11-30 10:00 sdcard -> /storage/self/primary\r\n\
-rw-r--r-- 1 root    root     512 Nov 30 09:15 legacy.log\r\n";

    let entries = parse_ls_la(toybox, "/sdcard", false);
    assert_eq!(entries.len(), 4);
    // Sorted: dirs first, then symlinks, then files alphabetically
    assert_eq!(entries[0].kind, DeviceFileKind::Dir);
    assert_eq!(entries[0].name, "shared_prefs");
    assert_eq!(entries[0].path, "/sdcard/shared_prefs");

    assert_eq!(entries[1].kind, DeviceFileKind::Symlink);
    assert_eq!(entries[1].name, "sdcard");
    assert_eq!(
        entries[1].link_target.as_deref(),
        Some("/storage/self/primary")
    );

    assert_eq!(entries[2].kind, DeviceFileKind::File);
    assert_eq!(entries[2].name, "legacy.log");
    assert_eq!(entries[2].size_bytes, Some(512));
    assert_eq!(entries[2].modified, "Nov 30 09:15");

    assert_eq!(entries[3].kind, DeviceFileKind::File);
    assert_eq!(entries[3].name, "my settings.xml");
    assert_eq!(entries[3].path, "/sdcard/my settings.xml");
    assert_eq!(entries[3].size_bytes, Some(1024));

    let sandbox = parse_ls_la(
        "-rw-rw---- 1 u0_a1 u0_a1 88 2026-11-30 12:00 prefs.xml\n",
        ".",
        true,
    );
    assert_eq!(sandbox.len(), 1);
    assert_eq!(sandbox[0].path, "prefs.xml");
}

#[test]
fn validates_device_paths_sandbox_paths_and_blocks_dangerous_deletes() {
    assert_eq!(
        validate_device_path("/sdcard//Download/").expect("valid device path"),
        "/sdcard/Download"
    );
    assert_eq!(validate_device_path("/").expect("root"), "/");
    assert!(validate_device_path("relative/path").is_err());
    assert!(validate_device_path("/sdcard/../etc/passwd").is_err());
    assert!(validate_device_path("/sdcard/bad\npath").is_err());

    assert_eq!(validate_sandbox_rel_path("").expect("empty -> ."), ".");
    assert_eq!(
        validate_sandbox_rel_path("shared_prefs/app.xml").expect("valid sandbox"),
        "shared_prefs/app.xml"
    );
    assert!(validate_sandbox_rel_path("/data/data/foo").is_err());
    assert!(validate_sandbox_rel_path("shared_prefs/../../etc").is_err());

    assert_eq!(
        validate_remote_entry_name("backup_2026").expect("valid name"),
        "backup_2026"
    );
    assert!(validate_remote_entry_name("..").is_err());
    assert!(validate_remote_entry_name("a/b").is_err());

    assert!(assert_safe_delete_target(false, "/").is_err());
    assert!(assert_safe_delete_target(false, "/sdcard").is_err());
    assert!(assert_safe_delete_target(false, "/data").is_err());
    assert!(assert_safe_delete_target(false, "/sdcard/Download/test.txt").is_ok());
    assert!(assert_safe_delete_target(true, ".").is_err());
    assert!(assert_safe_delete_target(true, "shared_prefs/test.xml").is_ok());

    assert_eq!(
        sanitize_local_cache_filename("shared_prefs/my app:1.xml"),
        "my_app_1.xml"
    );
}

#[test]
fn decodes_base64_payloads_with_whitespace_and_padding() {
    assert_eq!(
        decode_base64("SGVsbG8s\nIFdvcmxkIQ==\r\n").expect("valid b64"),
        b"Hello, World!"
    );
    assert_eq!(decode_base64("YQ==").expect("1 byte"), b"a");
    assert_eq!(decode_base64("YWI=").expect("2 bytes"), b"ab");
    assert!(decode_base64("abc").is_err());
    assert!(decode_base64("!!!!").is_err());
}
