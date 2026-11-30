# Step 6.2: Device File Explorer (`android.files`)

## Goal

Provide an Android Studio Device Explorer-style interactive file browser inside OpenIDEA for connected Android devices (USB / Wi-Fi / Emulator), supporting both standard device paths (`/sdcard`, `/sdcard/Download`, `/data/local/tmp`, etc.) and Debug App private sandboxes (`run-as <package>`: `shared_prefs/`, `files/`, `databases/`, `cache/`).

## Requirements

1. **Dedicated Zero-Bundler WebView Tool Window (`web/files/`)**
   - Declared in `plugin.toml` under `[[contributes.views]]` (`id = "android.files"`, `title = "Device Files"`, `location = "right"`, `web = "web/files/index.html"`), bound to OpenIDEA CSS Design Tokens (dark/light theme adaptive), zero bundler/CDN, zero raw `innerHTML`.
   - Entry points: right sidebar tab **Device Files**, Command Palette (`device.files`: `"Android: Open Device File Explorer"`), per-device action in `android.devices` tree (`Browse Device Files`), and App section action (`Browse App Sandbox (run-as)`).
   - Header controls: device selector, mode quick-jump chips (**App Sandbox**, **`/sdcard`**, **`Download`**, **`/data/local/tmp`**), interactive clickable breadcrumb path bar, filter input, **Refresh**, **Upload**, and **New Folder** buttons.
   - File list table: directories sorted first, icons, name (click directory to enter; click file to pull & open in OpenIDEA), symlink target indicator, human-readable size, permissions, modified time, and per-row quick actions (**Open**, **Download / Save As**, **Delete**).

2. **Device & App Sandbox (`run-as`) Backend (`src/adb/files.rs`)**
   - **Pure-Rust `ls -la` Parser**: parses Android toybox / busybox / GNU `ls -la` output (including `total N` header, permissions, size, date/time, filenames with spaces, and `name -> target` symlinks; handles CRLF and filters `.` / `..`).
   - **Standard Device Mode** (`DevicePath`):
     - Browse: `adb -s <serial> shell ls -la <escaped_path>`
     - Open/Preview: `adb -s <serial> pull <remote> <plugin_dir>/device-files/...` inside `host::begin_task` → `host::open_location(&local_path, 0, 0)` (works for XML, JSON, text, logs, PNG/JPG images, etc. with zero extra `fs.*` permissions).
     - Download (`Save As`): `host::pick_file(save=true)` → `adb pull <remote> <chosen_path>` inside `host::begin_task`.
     - Upload (`Push`): `host::pick_file(save=false)` → `adb push <local> <remote_dir>/<name>` inside `host::begin_task`.
     - New Folder: `host::input` → `adb shell mkdir -p <escaped_path>`.
     - Delete: explicit `host::confirm` → `adb shell rm -rf <escaped_path>`.
   - **Debug App Sandbox Mode** (`AppSandbox { package }`):
     - Browse: `adb -s <serial> shell run-as <pkg> ls -la <escaped_rel>` (gracefully detects non-debuggable / uninstalled apps and explains clearly).
     - Open/Preview: pulls via `run-as <pkg> cat <escaped_rel>` (text/XML/JSON/log) or `run-as <pkg> base64 <escaped_rel>` + pure-Rust base64 decode (binary-safe for `.db`/`.png`/etc.) → writes into `host::fs::plugin_dir()` → `host::open_location(&local_path, 0, 0)` (with `ContentTab` fallback for text if needed).
     - Upload: pushes local file to `/data/local/tmp/oi_push_<seq>`, copies into sandbox via `run-as <pkg> cp /data/local/tmp/oi_push_<seq> <escaped_rel>`, and unconditionally cleans up `/data/local/tmp/oi_push_<seq>`.
     - New Folder / Delete: `run-as <pkg> mkdir -p` / `run-as <pkg> rm -rf` (with `host::confirm`).

3. **Security & Red Lines**
   - `required` capabilities remain strictly `["project.read", "storage", "process:adb"]`. Zero `process:sh`/`bash`/`cmd`; zero new Rust crates.
   - Strict path & name validation (`validate_device_path`, `validate_sandbox_rel_path`, `validate_remote_entry_name`) + `shell_escape_posix` on every remote argument.
   - Hard-blocked destructive delete guard: never allows deleting `/`, `/data`, `/system`, `/sdcard`, `/storage`, `/storage/emulated`, `/storage/emulated/0`, or sandbox root `.`.
   - Zero `unwrap()`/`expect()` in non-test Rust code; zero raw `innerHTML` in `web/files/`.

## Acceptance Criteria

- [ ] `src/adb/files.rs` accurately parses toybox/busybox/GNU `ls -la` outputs (dirs, files, spaces, symlinks, CRLF) and implements base64 decoding without extra crates.
- [ ] Path validators reject control chars, `..` traversal, and protected root paths on delete; all remote shell arguments pass through `shell_escape_posix`.
- [ ] WebView `web/files/` renders dark/light themed breadcrumbs, quick jumps, filter, directory/file rows, and communicates over typed JSON (`FilesHostToWebMsg` / `FilesWebToHostMsg`) with zero `innerHTML`.
- [ ] End-to-end `MockHost` tests verify browse (standard & `run-as`), open/pull, push/upload (including temp cleanup), mkdir, confirm-gated delete, and non-debuggable `run-as` error messaging.
- [ ] Static audit, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `openidea-plugin build`, `openidea-plugin check`, and live OpenIDEA verification all pass.
