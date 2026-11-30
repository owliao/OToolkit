# Step 6.2 Implementation Plan — Device File Explorer

## Ordered File Changes

1. **`plugin.toml`**
   - Add `"on-view:android.files"` to `activation`.
   - Add `[[contributes.views]]` entry: `id = "android.files"`, `title = "Device Files"`, `location = "right"`, `web = "web/files/index.html"`.
   - Add `[[contributes.commands]]` entry: `id = "device.files"`, `title = "Android: Open Device File Explorer"`, `category = "Android"`.
   - Keep `required = ["project.read", "storage", "process:adb"]` strictly unchanged.

2. **`src/validation.rs`**
   - Add `validate_device_path`, `validate_sandbox_rel_path`, `validate_remote_entry_name`, `assert_safe_delete_target`, and `sanitize_local_cache_filename`.

3. **`src/adb/files.rs` & `src/adb/mod.rs`**
   - Implement `BrowseMode`, `DeviceFileKind`, `DeviceFileEntry`, `parse_ls_la`, `decode_base64`, `list_directory`, `pull_and_open`, `download_to_local`, `upload_local_file`, `create_directory`, `delete_entry`.
   - Export `pub mod files;` in `src/adb/mod.rs`.

4. **`src/views/files_bridge.rs`, `src/views/device_tree.rs`, `src/views/mod.rs`**
   - Implement typed JSON protocol (`FilesHostToWebMsg`, `FilesWebToHostMsg`, `VIEW_FILES`, `post_files_message`, `parse_files_web_message`).
   - Add `DeviceActionKind::Files` (`📂 Browse Device Files`) and `AppActionKind::SandboxFiles` (`📂 Browse App Sandbox (run-as)`) in `device_tree.rs`.

5. **`web/files/{index.html,styles.css,app.js}`**
   - Build zero-bundler, OpenIDEA-themed right-panel Device File Explorer UI with breadcrumbs, quick-jump chips (App Sandbox / `/sdcard` / `Download` / `/data/local/tmp`), search filter, directory/file rows, Open / Save As / Upload / New Folder / Delete actions, and zero raw `innerHTML`.

6. **`src/lib.rs`**
   - Track current explorer state (`files_mode`, `files_path`) in `AndroidOToolkit`.
   - Wire `"device.files"` command, `DeviceActionKind::Files` / `AppActionKind::SandboxFiles`, and `VIEW_FILES` `ViewEvent::Message` handler.
   - Add `MockHost` end-to-end integration tests covering standard browse, `run-as` sandbox browse + non-debuggable error, pull/open, push/upload with `/data/local/tmp` cleanup, mkdir, and confirm-gated delete.

7. **`tests/device_files_tests.rs` & Verification Gate**
   - Add unit tests for `parse_ls_la` (toybox ISO date, busybox POSIX date, spaces in names, symlinks, CRLF), `decode_base64`, and path/delete validators.
   - Run static audit (0 prod `unwrap`/`expect`, 0 `innerHTML` in `web/`, 0 `regex`), `cargo test`, `cargo clippy --all-targets -- -D warnings`, `openidea-plugin build`, and `openidea-plugin check`.
