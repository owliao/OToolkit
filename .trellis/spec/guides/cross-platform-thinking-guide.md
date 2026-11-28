# Cross-Platform & Remote Development Thinking Guide

> 源文档依据：[android_otoolkit_plan.md](../../../android_otoolkit_plan.md) 第 1.3、6.1 节。
> OToolkit 必须同时稳定运行于 macOS、Windows、Linux 及 `openidea-server` 远程开发场景。

---

## 1. 平台差异与强制处理策略

| 运行环境 | 关键差异与踩坑点 | 必须落实的处理策略 |
| :--- | :--- | :--- |
| **macOS** | Android SDK 常位于 `~/Library/Android/sdk/platform-tools`；OpenIDEA 通过非交互登录 shell（`~/.zprofile`）读取并缓存 `login-path`，热启动复用旧缓存且后台刷新供下次生效；初次授权时若 `adb` 不在缓存 `PATH` 会报 `no program was confirmed for adb` | 环境诊断卡片给出精确路径，指引在 `Settings › Plugins › Android OToolkit › Permissions` 点击 `Choose executable...` 指定 `/Users/.../platform-tools/adb`，或先加入 `~/.zprofile` 执行 `Reload Environment` 再点 `Reset executable` |
| **Windows** | 可执行名为 `adb.exe`；命令行输出换行符为 `\r\n`；路径分隔符为 `\` | 所有文本解析统一 `.trim()` 剥离 `\r`；项目内相对路径比较与拼接统一规范化为 `/`；SDK 引导附带 `%LOCALAPPDATA%\Android\Sdk\platform-tools\adb.exe` |
| **Linux** | 缺少 udev 规则时真机长期显示 `no permissions` | `parse_adb_devices_l` 与错误诊断需识别 `no permissions`，引导用户检查 `android-udev-rules` |
| **远程开发（`openidea-server`）** | `process:adb` 在远程主机执行（适合远程构建机连设备或 `adb -H` 转发）；但 `scrcpy` 需要本地 GUI 窗口，无头 Linux 无法弹窗 | 检测 `scrcpy` 输出含 `Could not initialize SDL` / `DISPLAY` 错误时，给出明确提示「`scrcpy` 需在带图形界面的本机运行」 |

---

## 2. 跨平台代码自检清单

- [ ] **换行符**：所有逐行解析（`adb devices -l`、`ip route`、`gradle`、`logcat`）均处理 `\r\n`，不假设只有 `\n`。
- [ ] **路径分隔符**：不手写硬编码 `\\`；Gradle 模块相对路径、APK 扫描路径、源码跳转路径统一使用 `/` 规范化。
- [ ] **Gradle 调用策略（M0 S-02 已锁定）**：默认采用 `optional:process:gradle`（静态 `runDetectors` + 动态 `RunConfigurations`，兼容 `open_terminal_session`）；严禁在 `PluginRunConfiguration.program` 传入相对路径 `./gradlew`（会被 OpenIDEA `Capability::from_str` 拒绝）。
- [ ] **Fixture 覆盖**：`tests/adb_parse_tests.rs` 必须保留 Windows CRLF 与 Linux `no permissions` 样本。
