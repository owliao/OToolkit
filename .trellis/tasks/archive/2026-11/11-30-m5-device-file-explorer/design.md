# Step 6.2 Technical Design — Device File Explorer

## 1. Architecture Overview

```text
plugin.toml
  activation += ["on-view:android.files"]
  [[contributes.views]]
    id = "android.files", title = "Device Files", location = "right", web = "web/files/index.html"
  [[contributes.commands]]
    id = "device.files", title = "Android: Open Device File Explorer"

src/validation.rs
  ├── validate_device_path(path) -> Result<String, OToolkitError>          // normalizes `/...`, rejects `..` & control chars
  ├── validate_sandbox_rel_path(path) -> Result<String, OToolkitError>     // `.` or `shared_prefs/app.xml`, rejects `..` & leading `/`
  ├── validate_remote_entry_name(name) -> Result<&str, OToolkitError>      // single path segment, rejects `/`, `.`, `..`, control chars
  └── assert_safe_delete_target(mode, path) -> Result<(), OToolkitError>   // blocks `/`, `/sdcard`, `/data`, `/system`, sandbox root `.`

src/adb/files.rs   (pure parser + base64 decoder + ADB file operations)
  ├── BrowseMode { Device, Sandbox { package } }
  ├── DeviceFileKind { Dir, File, Symlink }
  ├── DeviceFileEntry { name, path, kind, size_bytes, permissions, modified, link_target }
  ├── parse_ls_la(output, parent_path, is_sandbox) -> Vec<DeviceFileEntry>
  ├── decode_base64(input) -> Result<Vec<u8>, OToolkitError>
  ├── list_directory(serial, mode, path) -> Result<Vec<DeviceFileEntry>, OToolkitError>
  ├── pull_and_open(serial, mode, remote_path, file_name) -> Result<String, OToolkitError>
  ├── download_to_local(serial, mode, remote_path, local_path) -> Result<String, OToolkitError>
  ├── upload_local_file(serial, mode, local_path, remote_dir) -> Result<String, OToolkitError>
  ├── create_directory(serial, mode, parent_dir, folder_name) -> Result<String, OToolkitError>
  └── delete_entry(serial, mode, remote_path) -> Result<String, OToolkitError>

src/views/files_bridge.rs  (typed JSON WebView <-> WASM protocol)
  ├── FilesHostToWebMsg { Context, Listing, Notice, Busy }
  ├── FilesWebToHostMsg { Ready, Refresh, SwitchDevice, Navigate, OpenFile, DownloadFile, UploadFile, CreateFolder, DeleteEntry }
  └── post_files_message / parse_files_web_message

web/files/
  ├── index.html   (zero bundler, links styles.css + app.js)
  ├── styles.css   (OpenIDEA theme CSS vars, sticky header/breadcrumbs, responsive right-panel table)
  └── app.js       (DOM-safe textContent-only renderer, breadcrumbs, filter, row actions)

src/lib.rs & src/views/device_tree.rs
  ├── VIEW_FILES = "android.files"
  ├── DeviceActionKind::Files + AppActionKind::SandboxFiles -> reveal_view(VIEW_FILES) + push context/listing
  └── Views::handle(VIEW_FILES, ViewEvent::Message(raw), ctx) -> handle_files_web_message
```

## 2. Key Technical Details

### 2.1 Toybox / Busybox / GNU `ls -la` Line Parser
Android devices run Toybox (Android 6+) or Busybox/Toolbox. Typical `ls -la` lines:
- `drwxrwx--- 4 u0_a182 u0_a182 3488 2026-11-30 14:22 shared_prefs`
- `-rw-rw---- 1 u0_a182 u0_a182  512 2026-11-30 14:22 my prefs.xml`
- `lrw-r--r-- 1 root    root      21 2026-11-30 10:00 sdcard -> /storage/self/primary`
- Some older devices emit `Month Day HH:MM` (e.g. `Nov 30 14:22`) instead of `YYYY-MM-DD HH:MM`.

Parser strategy (no regex):
1. Skip blank lines and `total <N>`.
2. First whitespace token must be `>= 10` chars starting with `d`, `-`, `l`, `c`, `b`, `p`, or `s` (determines `Dir`, `File`, `Symlink`).
3. Locate the timestamp boundary by scanning tokens from index 4 onward:
   - ISO date: `YYYY-MM-DD` (len 10 with `-` at 4, 7) followed by `HH:MM` (len 5 with `:` at 2) → size is token immediately before date; filename is everything after `HH:MM ` (preserving spaces in filenames!).
   - POSIX date: 3-letter month (`Jan`..`Dec`) + day + `HH:MM` or `YYYY` → size is token immediately before month; filename is everything after time/year.
4. For symlinks, split filename on `" -> "` to extract `(name, link_target)`.
5. Skip `.` and `..`; sort directories first, then case-insensitive by name.

### 2.2 Safe Sandbox (`run-as`) File Transfer
- **Read/Open**:
  - Text-like extensions (`.xml`, `.json`, `.txt`, `.log`, `.properties`, `.cfg`, `.ini`, `.conf`, `.yaml`, `.yml`, `.csv`, `.html`, `.md`, `.kt`, `.java`, `.sql`) under 2 MiB: `adb -s <serial> shell run-as <pkg> cat <escaped_rel>` → saved to `<plugin_dir>/device-files/<safe_name>` via `host::fs::write_file` → `host::open_location(&local_path, 0, 0)`.
  - Binary files (`.db`, `.sqlite`, `.png`, `.jpg`, `.webp`, `.pb`, etc.): `adb -s <serial> shell run-as <pkg> base64 <escaped_rel>` → pure-Rust `decode_base64` → `host::fs::write_bytes(&local_path, &bytes)` → `host::open_location(&local_path, 0, 0)`.
- **Upload**:
  - Push local file to `/data/local/tmp/oi_push_<seq>` via `adb push`.
  - Copy into sandbox via `adb shell run-as <pkg> cp /data/local/tmp/oi_push_<seq> <escaped_dest>`.
  - Unconditionally clean up via `adb shell rm -f /data/local/tmp/oi_push_<seq>`.
- **Error Diagnostics**:
  - Detect `"is not debuggable"` / `"Package '...' is unknown"` / `"Permission denied"` in `ls -la` / `run-as` output and surface clear, actionable notices inside the WebView instead of cryptic shell errors.

### 2.3 Security & Shell-Injection Hardening
- `adb shell` concatenates arguments with spaces before passing to `/system/bin/sh -c` on Android.
- Therefore, EVERY path/filename argument passed to `adb shell` MUST be validated AND wrapped with `shell_escape_posix`.
- Delete always prompts `host::confirm` and passes `assert_safe_delete_target` before invoking `rm -rf`.
