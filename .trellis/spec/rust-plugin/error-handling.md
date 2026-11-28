# Error Handling & Recovery Guidelines

> 源文档依据：[android_otoolkit_plan.md](../../../android_otoolkit_plan.md) 第 1.4、5.1 节。

---

## 1. 统一错误体系（`src/error.rs`）

所有模块错误统一收敛为 `OToolkitError`，禁止向宿主返回原始裸 `String` 或未处理的 `unwrap()` / `expect()`（测试代码除外）：

- 环境与权限：`UntrustedProject`、`BinaryNotFound { program, hint }`、`CapabilityDenied { capability }`
- 设备状态：`NoDeviceConnected`、`DeviceUnauthorized { serial }`、`DeviceOffline { serial }`
- 项目与产物：`PackageNotDetected`、`ApkNotFound { searched_dir }`
- 输入与命令：`InvalidInput { field, reason }`、`AdbFailed { subcommand, exit_code, stderr, recovery: Option<Box<RecoveryAction>> }`（`Box` 包裹防止 `clippy::result_large_err`）

可恢复动作使用 `RecoveryAction` 显式建模：
- `UninstallAndReinstall { serial, package, apk_path }`、`DowngradeOrReinstall { serial, package, apk_path }`
- `AdbReconnect { serial }`、`FallbackMonkeyLaunch { serial, package }`
- `OpenTargetConfig`、`ShowSdkPathGuide`、`OpenPluginPermissions { program }`、`RefreshDevices`、`ShowUdevGuide`、`PromptWifiReconnect`

统一诊断入口（Phase 1 已落地）：
- `diagnose_adb_output(subcommand, exit_code, stdout, stderr, &AdbErrorContext) -> AdbDiagnostic`：必须同时传入 `stdout` 与 `stderr`（`adb install`/`uninstall`/`am start` 常把 `Failure [INSTALL_FAILED_*]` 或 `Unknown package` 写入 `stdout`）；检查 `diag.non_fatal` 区分非致命提示（如卸载未安装应用）与致命错误。
- `diagnose_host_error(program, raw_error)` 与 `host_error_recovery(program, raw_error)`：统一处理宿主层缺失可执行文件、权限拒绝与 M0 实测的 `no program was confirmed for <program>`。

---

## 2. ADB Stderr 智能诊断与自动恢复表

解析 `adb` 非零退出或异常 stdout/stderr 时，必须统一走 `src/error.rs` 的诊断映射，不得在各命令处理器重复字符串匹配：

| 输出关键词 | 归类与提示 | 必须支持的恢复策略 |
| :--- | :--- | :--- |
| `device unauthorized` | 提示在手机上勾选「一律允许 USB 调试」 | 提示后引导/触发刷新 |
| `device offline` | 提示设备离线 | Wi-Fi 设备自动尝试 `adb reconnect` |
| `no permissions` | Linux udev 规则缺失 | 提示检查 `android-udev-rules` |
| `INSTALL_FAILED_UPDATE_INCOMPATIBLE` | 签名不一致冲突 | 弹 `host::pick` 提供「卸载旧包并重新安装」一键恢复 |
| `INSTALL_FAILED_VERSION_DOWNGRADE` | 版本降级冲突 | 弹 `host::pick` 提供「`-d` 降级安装 / 卸载重装」 |
| `INSTALL_FAILED_INSUFFICIENT_STORAGE` | 设备存储不足 | 明确报错提示清理空间 |
| `Activity class {...} does not exist` | Launcher Activity 不可用 | 自动降级 `monkey -p <pkg> ... 1`，并引导 `Configure Target` |
| `unable to connect to` / `Connection refused` | Wi-Fi 端口/配对拒绝 | 引导检查局域网与无线调试或重新配对 |
| `Unknown package`（卸载时） | 应用未安装 | 友好提示「设备未安装该应用」，不按致命错误处理 |
| `no program was confirmed for adb`（OpenIDEA `Error::Denied`） | `process:adb` 已勾选授权但未绑定可执行文件（常见于初次授权时 `adb` 尚未进入 OpenIDEA 缓存 `login-path`） | 提示前往 `Settings › Plugins › Android OToolkit › Permissions` 点击 **`Choose executable...`** 选择 `adb`（或先执行 `Reload Environment` 再点 **`Reset executable`**） |

---

## 3. 优雅降级原则

- **无 `adb` 或 `PATH` 缺失**：面板绝不崩溃，在 `section:env_warning` 展示环境诊断卡片并按操作系统给出 SDK 默认路径指引。
- **未信任项目**：所有写/执行命令前置校验 Trusted 状态，拦截并返回清晰的 `UntrustedProject` 提示。
- **可选能力被拒绝**：拒绝 `process:scrcpy`、`process:gradle`、`process:emulator`、`project.write` 时，仅停用或降级对应动作，不影响其余 ADB 核心功能。
- **动态 Gradle DSL 无法静态解析**：绝不阻断用户，始终允许通过 `app.configureTarget` 手动指定并记忆 `applicationId`、Launcher Activity 与 `custom_apk_path`。
