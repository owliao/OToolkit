# Security, Input Validation & ADB Conventions

> 源文档依据：[android_otoolkit_plan.md](../../../android_otoolkit_plan.md) 第 1.3、5.1 节。

---

## 1. 防命令注入双防线（CRITICAL）

1. **本机防线（`argv` 传参）**：
   - OpenIDEA `process:adb` 直接传递 `argv` 数组，不经过本机 shell。
   - **禁止**把用户输入拼成单个命令行字符串，也**禁止**申请 `process:sh`/`bash`/`cmd`。
   - 必须拒绝 `-` 开头的动态参数（如伪造 `-s` / `--flag` 的 `serial`）。
2. **Android 设备端防线（`/system/bin/sh` 转义）**：
   - `adb shell <args...>` 会在 Android 设备端由 `/system/bin/sh` 拼接解析！
   - 所有进入 `adb shell` 的动态值（特别是 Deep Link URI、文件路径等）必须先经过白名单校验，再经 `shell_escape_posix` 包裹为单引号字面量（将内部 `'` 替换为 `'\''`）。

---

## 2. `src/validation.rs` 校验契约

任何外部输入（用户弹窗 `host::input`、解析得到的 Manifest/Gradle 字段、持久化恢复值）在拼入 `adb` 参数前必须通过对应校验函数：

- `validate_serial(s)`: 非空、不以 `-` 开头、长度 `<= 128`、仅允许 ASCII 字母数字与 `.` `_` `:` `-`。
- `validate_package_name(pkg)`: 至少包含 2 段（含 `.`），每段首字节为 ASCII 字母或 `_`，其余为 ASCII 字母数字或 `_`。
- `validate_deep_link(uri)`: 非空、长度 `<= 2048`、包含合法 `scheme://...`、禁止任何控制字符或空白（`b <= 0x20 || b == 0x7F`）。
- `validate_wifi_endpoint(addr)` / `validate_pairing_code(code)` / `validate_activity_name(act)` / `validate_permission_name(perm)` / `validate_scrcpy_bit_rate(br)` / `validate_relative_dir(dir)`: 统一归口 `src/validation.rs`，拒绝 `-` 开头参数、控制字符与路径穿越（`..`）。
- `shell_escape_posix(raw)`: 返回安全单引号字面量；`am start -a android.intent.action.VIEW -d <escaped_uri>` 必须使用转义结果。

---

## 3. `adb devices -l` 与 `ip route` 解析规范（`src/adb/devices.rs`）

- **`parse_adb_devices_l(stdout)`**：
  1. 逐行 `.trim()`（兼容 Windows `\r\n`）；跳过空行、`* daemon` 开头行、`List of devices attached`。
  2. 按 ASCII 空白拆分，要求至少包含序列号与状态：优先识别 Linux 多词状态 `no permissions`（映射为显式 `DeviceState::NoPermissions`，跳过后续说明文案但保留 `transport_id` 等键值对），其余按单 token 映射为 `Device`/`Unauthorized`/`Offline`/`Recovery`/`Unknown`。
  3. 扫描 `tokens[2..]` 提取 `model`（`_` 转为空格便于展示，如 `Pixel_8_Pro` → `Pixel 8 Pro`）、`product`、`device`、`transport_id`。
  4. 推断 `DeviceTransport`：`serial.starts_with("emulator-")` → `Emulator`；`rsplit_once(':')` 后段可解析为 `u16` → `Wifi { host, port }`；否则 → `Usb`。
- **`parse_device_ip(route_out, wlan_out)`**：
  1. 优先扫描 `ip route` 中含 `wlan0` 且含 `src <ip>` 的行；次选任意含 `src <ip>` 的非回环（非 `127.`）私有网段行。
  2. 无结果时回退解析 `ip -f inet addr show wlan0` 中的 `inet <ip>/<mask>`。

---

## 4. 高频 ADB 动作执行细则（`src/adb/actions.rs`）

- **零退出码逻辑失败检查（Phase 2 落地）**：`adb connect`、`adb pair`、`shell am start`、`shell pm clear` 常在退出码为 `0` 时向 `stdout` 输出 `unable to connect`、`Error: Activity class ... does not exist` 或缺失 `Success`。执行层不得只判断 `status == Some(0)`，必须合并检查 `stdout + stderr` 并交由 `error::diagnose_adb_output` 诊断。
- **启动应用（`app.start`）**：优先 `am start -n <pkg>/<activity>`；无 Launcher Activity 或报 Activity 不存在时降级 `monkey -p <pkg> -c android.intent.category.LAUNCHER 1`。
- **安装 APK**：默认带 `-r -t`（覆盖安装 + 允许 `testOnly` 包，从根源消除 `INSTALL_FAILED_TEST_ONLY`）。
- **布局边界切换（`device.layoutBounds`）**：读 `getprop debug.layout` → 取反写 `setprop debug.layout <true|false>` → 必须追加 `service call activity 1599295570` 使界面立即生效。
- **二进制安全截屏（`device.screenshot`）**：
  - **严禁**直接读 `adb exec-out screencap -p` 的 UTF-8 stdout（会被字符串转换破坏 PNG 二进制）。
  - 必须走设备中转法：`shell screencap -p /data/local/tmp/openidea_cap.png` → `pull` 到本地目标文件 → 无论成功与否在清理路径执行 `shell rm -f /data/local/tmp/openidea_cap.png`。

---

## 5. 进程零泄漏原则

- 所有常驻子进程（`adb logcat`、`scrcpy`、`adb shell`、`emulator`）必须交由宿主生命周期托管（Terminal / ProcessLog / WebView PTY），不得在 WASM 侧遗留失控后台进程。
- 关闭标签页、停止运行或停用插件后，通过 `ps` 验证不得残留僵尸 `adb` / `scrcpy` 进程。
