# OpenIDEA Android OToolkit — 从需求到实现工程设计文档（EDD）

> **文档目的**：本规格书面向直接编码落地，完整覆盖 **需求拆解 → 交互与命令路由 → OpenIDEA 清单与 WIT 契约 → 数据模型与缓存架构 → 核心算法与错误处理 → 跨平台与远程开发适配 → M0 验证剧本与 M1–M4 交付计划 → 测试与上架发布**。

---

## 一、产品定位与需求规格（Requirements）

### 1.1 目标用户与核心痛点
- **目标用户**：希望用轻量级、高响应的 OpenIDEA 打开/维护 Android（Kotlin/Java）项目，或频繁在真机/模拟器上执行调试操作的开发者。
- **当前痛点**：
  1. OpenIDEA 目前无原生 Android 插件，插件市场中 Android 专项插件为 **0**；
  2. 开发者连最基础的「看设备、无线连接、杀进程清缓存、装包启动、看实时 Logcat、投屏」都必须切回终端手动敲长串 `adb` / `scrcpy` / `gradle` 命令；
  3. 仅为了调试一个简单改动或验证接口就打开重量级 Android Studio，内存占用与启动耗时过高。

### 1.2 功能需求矩阵（Functional Requirements）

| 编号 | 模块 | 功能需求描述 | 优先级 | 里程碑 |
| :--- | :--- | :--- | :---: | :---: |
| **FR-01** | 设备中心 | 列出所有已连接 USB / Wi-Fi / 模拟器 Android 设备（含序列号、机型、Android 版本、状态、传输方式），支持刷新、切换当前活动设备、记住上次选择 | P0 | M1 |
| **FR-02** | ADB Wi-Fi | 支持「USB 转 TCP/IP 5555 一键无线连接」、Android 11+ `adb pair` 配对连接、断开连接及历史 IP:Port 快捷重连 | P0 | M1 |
| **FR-03** | ADB Idea 动作 | 一键对目标 App 执行：启动、强杀、重启、清数据、清数据并重启、卸载、授予/撤销运行时权限、发送 Deep Link / Intent、开关布局边界/触摸显示 | P0 | M1 |
| **FR-04** | 设备快捷工具 | 一键打开指定设备的 `adb shell` 终端、截屏并保存到本地后自动打开预览、右键 `.apk` 文件直接安装到当前设备 | P0 | M1/M2 |
| **FR-05** | Scrcpy 投屏 | 可选集成 `scrcpy`，一键投屏当前设备，支持配置分辨率、码率、熄屏投屏、置顶、保持唤醒等常用预设 | P1 | M1 |
| **FR-06** | 轻量 Gradle Run | 静态解析 Android 项目模块/变体与 Launcher Activity，注册 OpenIDEA 原生 Run 配置，实现「编译 → 定位 APK → `adb install -r -t` → `am start`」一键闭环 | P0 | M2 |
| **FR-07** | 实时 Logcat | M2 提供基于宿主 `ProcessLog` 的原生实时日志（按当前 App PID/级别过滤）；M3 升级为 WebView + `pty-spawn` 富交互日志（组合查询语法、正则、着色、导出、点击异常堆栈跳转项目源码） | P0 / P1 | M2 / M3 |
| **FR-08** | 模拟器启动 | 可选集成 `emulator`，列出本机 AVD 列表并一键启动模拟器（后台托管，无须离开 IDE） | P2 | M3 |

### 1.3 非功能需求（Non-Functional Requirements）

| 维度 | 指标与约束 |
| :--- | :--- |
| **UI 零阻塞与超时控制** | `Views::render()` 必须纯内存渲染（**< 5ms**），严禁在 `render()` 内同步执行外部 CLI；WASM 同步调用默认 5s 限制，`adb install` / `screencap` / `adb pair` 等耗时操作必须包裹 `tasks.begin`（放宽至 60s）或交由 Terminal / Run Tool Window 托管 |
| **大流量稳定性** | Logcat 持续输出（> 1,000 行/秒）时不阻塞 IDE 主线程：M2 依托宿主 `ProcessLog`（5,000 行缓冲），M3 WebView 采用 10,000 行环形缓冲 + 100ms 批量节流 + 虚拟滚动 |
| **权限最小化与安全** | 仅将 `project.read`、`storage`、`process:adb` 设为 `required`；`scrcpy`、`gradle`、`emulator`、`project.write` 均为 `optional`；**严禁申请 `process:sh`/`bash`/`cmd`**；全部参数经 `argv` 传参 + 白名单校验 + 设备端 `sh` 单引号转义 |
| **跨平台一致** | 兼容 macOS / Linux / Windows 路径分隔符、CRLF 换行符及 Android SDK 默认路径引导 |
| **容错兜底** | 任意项目即使 Gradle DSL 极复杂（如 `buildSrc` / Convention Plugins 动态生成 `applicationId`），也必须支持用户手动指定/记忆 `applicationId`、Launcher Activity 与 APK 路径，绝不阻断使用 |
| **视觉一致** | Declarative View 复用原生组件；M3 WebView 绑定 OpenIDEA CSS Design Tokens，天然兼容亮/暗及 Catppuccin 等第三方主题 |

### 1.4 端到端核心验收标准（Acceptance Criteria）
1. **无设备/无 `adb` 时**：面板不报错崩溃，展示清晰的环境诊断卡片（分系统指引加入 `PATH` 或前往 `Settings › Plugins` 指定 `adb` 路径）。
2. **ADB 闭环**：插上真机后刷新 2 秒内显示机型；点击「ADB: Clear Data & Restart」能在 5 秒内完成清数据并拉起主页面；点击「USB 转无线」拔线后设备保持在线。
3. **编译运行闭环**：打开标准单模块或多模块 Android 项目，顶部 Run 下拉出现 `Android: app (debug)`；点击运行后在 Run 面板完成编译，编译成功自动安装 APK 并启动应用；若遇签名冲突（`INSTALL_FAILED_UPDATE_INCOMPATIBLE`）弹窗提供「卸载旧包并重新安装」一键恢复；编译失败时中止安装并保留错误输出。
4. **Logcat 闭环**：启动实时 Logcat 后可按当前应用包名/级别过滤；M3 版本点击堆栈中项目源码行（如 `MainActivity.kt:42`）可精准打开并定位到对应文件第 42 行。
5. **进程零泄漏**：关闭 Logcat 标签页、点击 Stop 停止 Scrcpy、关闭 IDE 窗口或禁用插件后，后台不残留僵尸 `adb logcat` / `scrcpy` 进程。

---

## 二、交互架构与命令路由规格（UX & Command Dispatch）

### 2.1 Device & App Tool Window（`Body::Tree` 节点 Key 规范）

工具栏按钮（`View::button`）：
- `btn:refresh`（刷新设备与项目信息）
- `btn:wifi`（无线连接入口：USB 转 Wi-Fi / Android 11+ 配对）
- `btn:quick_menu`（呼出 ADB Idea 聚合菜单）
- `btn:logcat`（打开当前活动设备的 Logcat）

树形结构与精确 `TreeItem` Key 路由规范（用于 `Views::handle(ViewEvent::Activate(key))` 无歧义分发）：

```text
Key 规范                                  显示文本示例
────────────────────────────────────────────────────────────────────────────
section:env_warning                       ⚠ ADB 不可用 — 点击查看配置指引（仅异常时出现）
section:devices                           📱 Devices (2)
  ├── dev:<serial>                        ★ Pixel 8 Pro · Android 14 (USB · 3A121F...)
  │   ├── dev_act:<serial>:activate       ✓ Set as Active Device（非当前设备显示）
  │   ├── dev_act:<serial>:scrcpy         ▶ Launch Scrcpy
  │   ├── dev_act:<serial>:logcat_app     🪵 Logcat (Current App)
  │   ├── dev_act:<serial>:logcat_all     🪵 Logcat (All)
  │   ├── dev_act:<serial>:shell          💻 Open ADB Shell
  │   ├── dev_act:<serial>:screenshot     📷 Take Screenshot
  │   ├── dev_act:<serial>:wifi_switch    📶 Switch to Wi-Fi (USB → tcpip:5555)（仅 USB）
  │   └── dev_act:<serial>:wifi_disconn   ✕ Disconnect Wi-Fi（仅 Wi-Fi）
section:app                               📦 App: com.example.demo.debug (:app / debug)
  ├── app_act:switch_target               ⚙ Switch Module / Variant / Override Package…
  ├── app_act:start                       ▶ Start App (.MainActivity)
  ├── app_act:restart                     🔄 Restart App
  ├── app_act:clear_restart               🧹 Clear Data & Restart
  ├── app_act:clear                       🧽 Clear App Data
  ├── app_act:kill                        ⏹ Force Stop
  ├── app_act:uninstall                   🗑 Uninstall
  ├── app_act:permissions                 🔐 Manage Runtime Permissions (12)
  ├── app_act:deeplink                    🔗 Send Deep Link / Intent…
  └── app_act:layout_bounds               📐 Toggle Layout Bounds
section:recent                            🕘 Recent Wi-Fi & Deep Links
  ├── recent_wifi:<index>                 📶 Reconnect 192.168.1.23:5555
  └── recent_link:<index>                 🔗 myapp://product/10086
```

### 2.2 全命令前置条件与交互流矩阵

| Command ID | 前置校验链 | 交互步骤（无歧义路径） | 耗时托管 |
| :--- | :--- | :--- | :--- |
| `adb.quickMenu` | Trusted + ADB | 弹出 `host::pick` 列出全部高频动作（含当前设备与目标包名副标题），选中后转发至对应命令处理器 | 随目标动作 |
| `devices.refresh` | Trusted + ADB | 执行 `adb devices -l` → 更新内存 `cached_devices` → 按需刷新 `cached_project` → 校验 `active_device` 是否仍在线 → `host::refresh_view` | 同步（< 1s） |
| `devices.select` | Trusted + ADB | 先静默刷新设备列表；0 台提示插线；≥1 台弹 `host::pick` → 选中后写入 `storage` 并 `refresh_view` | 同步 |
| `wifi.connectUsb` | Trusted + ADB + 选中 USB 设备 | `ip route` 取 WLAN IP → `tcpip 5555` → `adb connect <ip>:5555` → 写入 `recent_wifi` 并切为活动设备 | `tasks.begin` |
| `wifi.pair` | Trusted + ADB | `input("Pairing IP:Port")` → `input("6-digit Pairing Code")` → `adb pair` → `input("Connect IP:Port", prefill=ip)` → `adb connect` → 写入 `recent_wifi` | `tasks.begin` |
| `app.start` | Trusted + ADB + 设备 + 包名 | 有 Launcher Activity 时 `am start -n <pkg>/<act>`；无时降级 `monkey -p <pkg> -c ... 1` | 同步 |
| `app.restart` | Trusted + ADB + 设备 + 包名 | `am force-stop <pkg>` → `app.start` | 同步 |
| `app.clearData` | Trusted + ADB + 设备 + 包名 | `pm clear <pkg>`（校验 `Success`） | 同步 |
| `app.clearAndRestart` | Trusted + ADB + 设备 + 包名 | `pm clear <pkg>` → `app.start` | 同步 |
| `app.kill` | Trusted + ADB + 设备 + 包名 | `am force-stop <pkg>` | 同步 |
| `app.uninstall` | Trusted + ADB + 设备 + 包名 | `adb uninstall <pkg>`；若返回 `Unknown package` 给友好提示「设备未安装该应用」 | `tasks.begin` |
| `app.permissions` | Trusted + ADB + 设备 + 包名 | 读取 Manifest `<uses-permission>`（为空时允许手输）→ `host::pick` 选权限 → `host::pick("Grant" / "Revoke")` → `pm grant/revoke` | 同步 |
| `app.deepLink` | Trusted + ADB + 设备 | 若有历史记录先 `host::pick`（首项 `New Deep Link…`）→ 校验并 `shell_escape_posix` → `am start -a android.intent.action.VIEW -d '<uri>'` → 写入 LRU | 同步 |
| `device.layoutBounds` | Trusted + ADB + 设备 | 读 `getprop debug.layout` → 取反写入 `setprop` → 执行 `service call activity 1599295570` 立即生效 → notify 当前状态 | 同步 |
| `device.scrcpy` | Trusted + `optional:scrcpy` + 设备 | 检查 `scrcpy` 可用性（不可用弹出安装指引）→ 按 `ScrcpyOptions` 拼装 `argv` → `host::open_terminal("Scrcpy · <model>", "scrcpy", &args)` | Terminal 托管 |
| `device.logcat` | Trusted + ADB + 设备 | M2：`host::open_log_tab` 启动 `adb -s <id> logcat -v threadtime`（可选按 `pidof` 过滤）；M3：`host::reveal_view("android.logcat")` + `post_view_message(context)` | ProcessLog / WebView PTY |
| `device.shell` | Trusted + ADB + 设备 | `host::open_terminal("ADB Shell · <model>", "adb", &["-s", id, "shell"])` | Terminal 托管 |
| `device.screenshot` | Trusted + ADB + 设备 | `shell screencap -p /data/local/tmp/oi_cap.png` → `pull` 至目标目录（`screenshot_<ts>.png`）→ `shell rm` → 通知路径并打开预览 | `tasks.begin` |
| `app.configureTarget` | Trusted | `host::pick` 选模块/变体，或选择 `Manual Override…` 依次 `input` 包名、Launcher Activity、自定义 APK 路径 → 持久化至 `storage` | 同步 |

**设备自动解析辅助函数 `resolve_active_device()` 策略**：
1. 若 `active_device_serial` 存在且在最新在线 `DeviceState::Device` 列表中 → 直接返回；
2. 若在线设备恰好只有 **1 台** → 自动选中该设备并更新状态（免弹窗打断）；
3. 若在线设备 **≥ 2 台** → 弹出 `host::pick` 让用户选择并记住；
4. 若在线设备为 **0 台** → 若存在 `Unauthorized` 设备提示「请在手机上点击允许 USB 调试」；否则提示「未检测到可用 Android 设备，请插线或通过 Wi-Fi 连接」。

### 2.3 Settings 配置项（全局 + `.openidea/settings.toml` 项目级覆盖）
- `android.defaultPackageName`：手动覆盖 `applicationId`（空字符串 = 自动解析）
- `android.defaultLaunchActivity`：手动覆盖 Launcher Activity
- `android.gradleMode`：`"auto" | "gradle" | "gradlew" | "terminal"`（由 M0 实测确定默认项）
- `android.scrcpy.maxSize`：整数，默认 `1080`（`0` = 不限制）
- `android.scrcpy.bitRate`：字符串，默认 `"8M"`
- `android.scrcpy.turnScreenOff`：布尔，默认 `false`
- `android.scrcpy.alwaysOnTop`：布尔，默认 `false`
- `android.scrcpy.stayAwake`：布尔，默认 `true`
- `android.logcat.defaultLevel`：`"V" | "D" | "I" | "W" | "E"`，默认 `"D"`
- `android.logcat.maxLines`：整数，默认 `10000`
- `android.screenshotDir`：字符串，默认 `""`（空表示保存至系统/插件临时目录，填相对路径如 `.android-screenshots` 则需 `project.write`）

---

## 三、OpenIDEA 契约与清单设计（Manifest & WIT Contract）

### 3.1 `plugin.toml` 完整草案

> M0 阶段以 `openidea-plugin check` 实测为准，对齐最新 SDK 字段（尤其是 `settings`、`fileActions`、`events` 订阅项）。

```toml
id = "<publisher>.android-otoolkit"
name = "Android OToolkit"
version = "0.1.0"
description = "All-in-one Android workflow for OpenIDEA: ADB Idea, ADB Wi-Fi, Scrcpy, lightweight Gradle Run, and real-time Logcat."
authors = ["Your Name <you@example.com>"]
license = "MIT"
icon = "icon.svg"
icon-dark = "icon-dark.svg"
engines.openidea = "^1.4"
wasm = "dist/plugin.wasm"

[capabilities]
required = [
  "project.read",
  "storage",
  "process:adb",
]
optional = [
  "process:scrcpy",
  "process:gradle",
  "process:emulator",
  "project.write",
]

# ---------- Views ----------
[[contributes.views]]
id = "android.devices"
title = "Android OToolkit"
location = "right"

# M3 开启：持久挂载的增强版 Logcat WebView
# [[contributes.views]]
# id = "android.logcat"
# title = "Android Logcat"
# location = "bottom"
# web = "web/logcat/index.html"

# ---------- Commands ----------
[[contributes.commands]]
id = "adb.quickMenu"
title = "Android: ADB Idea Quick Menu"
category = "Android"

[[contributes.commands]]
id = "devices.refresh"
title = "Android: Refresh Devices"
category = "Android"

[[contributes.commands]]
id = "devices.select"
title = "Android: Select Active Device"
category = "Android"

[[contributes.commands]]
id = "wifi.connectUsb"
title = "Android: Connect Device via Wi-Fi (USB → TCP/IP)"
category = "Android"

[[contributes.commands]]
id = "wifi.pair"
title = "Android: Pair Device via Wi-Fi (Android 11+)"
category = "Android"

[[contributes.commands]]
id = "app.start"
title = "Android: ADB Start App"
category = "Android"

[[contributes.commands]]
id = "app.restart"
title = "Android: ADB Restart App"
category = "Android"

[[contributes.commands]]
id = "app.clearAndRestart"
title = "Android: ADB Clear Data & Restart"
category = "Android"

[[contributes.commands]]
id = "app.clearData"
title = "Android: ADB Clear App Data"
category = "Android"

[[contributes.commands]]
id = "app.kill"
title = "Android: ADB Force Stop App"
category = "Android"

[[contributes.commands]]
id = "app.uninstall"
title = "Android: ADB Uninstall App"
category = "Android"

[[contributes.commands]]
id = "app.permissions"
title = "Android: ADB Manage Runtime Permissions"
category = "Android"

[[contributes.commands]]
id = "app.deepLink"
title = "Android: ADB Send Deep Link"
category = "Android"

[[contributes.commands]]
id = "device.layoutBounds"
title = "Android: Toggle Layout Bounds"
category = "Android"

[[contributes.commands]]
id = "device.scrcpy"
title = "Android: Launch Scrcpy"
category = "Android"

[[contributes.commands]]
id = "device.logcat"
title = "Android: Open Logcat"
category = "Android"

[[contributes.commands]]
id = "device.shell"
title = "Android: Open ADB Shell"
category = "Android"

[[contributes.commands]]
id = "device.screenshot"
title = "Android: Take Screenshot"
category = "Android"

[[contributes.commands]]
id = "app.configureTarget"
title = "Android: Configure Target Package / Activity"
category = "Android"
```

### 3.2 Rust SDK 导出接口与宿主 API 映射表

| 插件职责 | 需实现的 Trait / 导出 | 调用的宿主 API（`openidea_plugin::host`） | 最低 API 版本 |
| :--- | :--- | :--- | :---: |
| 命令分发与生命周期 | `Plugin` (`run_command`, `activate`, `deactivate`) | `pick`, `input`, `notify`, `storage::*`, `tasks::begin` | `1.0` |
| 设备树视图与交互 | `Views` (`render`, `handle`) | `refresh_view`, `reveal_view`, `Body::Tree`, `Button` | `1.0` |
| 执行一次性 ADB 命令 | — | `run_process` / `run_command` / `run_captured` | `1.0` / `1.3` / `1.15` |
| ADB Shell / Scrcpy 托管 | — | `open_terminal` / `open_terminal_session` | `1.0` / `1.3` |
| M2 实时 Logcat | `Detail`（可选）或命令触发 | `open_log_tab` / `Pane::ProcessLog` | `1.3` |
| M3 WebView Logcat | `Views::handle(ViewEvent::Message)` | `post_view_message` + 页面侧 `window.openidea` (`pty-spawn`, `openFile`) | `1.3` |
| M2 轻量 Gradle 运行 | `RunConfigurations` + `on_event(run-exited)` | `start_run` + `output_append` | `1.4` |
| M2 APK 右键安装 | `FileActions` | `run_command("adb", ...)` + `tasks::begin` | `1.3` |

---

## 四、核心数据模型、缓存架构与入口骨架

### 4.1 核心 Rust 数据结构（`src/models.rs`）

```rust
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceState {
    Device,
    Unauthorized,
    Offline,
    Recovery,
    Unknown(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceTransport {
    Usb,
    Wifi { host: String, port: u16 },
    Emulator,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Device {
    pub serial: String,
    pub state: DeviceState,
    pub transport: DeviceTransport,
    pub model: Option<String>,
    pub product: Option<String>,
    pub device_name: Option<String>,
    pub transport_id: Option<String>,
    pub android_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AndroidProject {
    pub root_path: String,
    pub modules: Vec<AndroidModule>,
    pub has_gradlew: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AndroidModule {
    pub gradle_path: String,               // ":app"
    pub dir_rel: String,                   // "app"
    pub base_application_id: Option<String>,
    pub namespace: Option<String>,
    pub launcher_activity: Option<String>, // 规范化后的全限定类名
    pub permissions: Vec<String>,
    pub variants: Vec<BuildVariant>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildVariant {
    pub name: String,                      // "freeDebug" / "debug"
    pub flavors: Vec<String>,              // 支持多 flavorDimensions，如 ["free", "staging"]
    pub build_type: String,                // "debug" / "release"
    pub application_id: Option<String>,
    pub assemble_task: String,             // ":app:assembleFreeStagingDebug"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppTargetOverride {
    pub module_path: Option<String>,
    pub variant_name: Option<String>,
    pub application_id: Option<String>,
    pub launcher_activity: Option<String>,
    pub custom_apk_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingDeployPipeline {
    pub run_id: String,
    pub module_gradle_path: String,
    pub module_dir_rel: String,
    pub variant: BuildVariant,
    pub device_serial: String,
    pub launcher_activity: Option<String>,
    pub auto_open_logcat: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PersistedState {
    pub active_device_serial: Option<String>,
    pub target_override: Option<AppTargetOverride>,
    pub recent_wifi_hosts: Vec<String>,    // LRU，上限 8
    pub recent_deep_links: Vec<String>,    // LRU，上限 10
    pub scrcpy_options: ScrcpyOptions,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScrcpyOptions {
    pub max_size: u32,
    pub bit_rate: String,
    pub turn_screen_off: bool,
    pub always_on_top: bool,
    pub stay_awake: bool,
}
```

### 4.2 `host::storage` 键 Schema

| Key | 作用域 | 内容与上限 |
| :--- | :--- | :--- |
| `android.active_device` | 全局 | 上次选中的设备 `serial` |
| `android.target_override` | 项目级 | JSON 序列化的 `AppTargetOverride` |
| `android.recent_wifi` | 全局 | JSON 数组，最多 8 条（去重 LRU） |
| `android.recent_deeplinks` | 项目级 | JSON 数组，最多 10 条（去重 LRU） |
| `android.scrcpy_opts` | 全局 | JSON 序列化的 `ScrcpyOptions` |

### 4.3 内存缓存与零阻塞渲染架构（`src/lib.rs` 骨架）

> **核心工程约束**：OpenIDEA 随时可能触发 `Views::render()`，且 5 分钟空闲后可能回收 WASM 实例。因此设计为 **「冷启动按需初始化 + 内存快照渲染 + 显式事件刷新」**，绝不在 `render()` 里执行慢速外部进程！

```rust
#[derive(Default)]
pub struct AndroidOToolkit {
    initialized: bool,
    env_error: Option<OToolkitError>,
    cached_devices: Vec<Device>,
    cached_project: Option<AndroidProject>,
    expanded_nodes: std::collections::HashSet<String>,
    state: PersistedState,
    // key = module_gradle_path，同一模块只保留最新一次待部署管线，防并发竞态
    pending_deploys: std::collections::HashMap<String, PendingDeployPipeline>,
}
```

- **`ensure_loaded()`**：首次进入任何命令或 `handle()` 时，若 `!self.initialized`，从 `host::storage` 恢复 `PersistedState`，执行一次轻量项目静态解析（纯文件读取）与一次 `adb devices -l`。
- **`Views::render()`**：只读 `self.env_error`、`self.cached_devices`、`self.cached_project`、`self.state` 与 `self.expanded_nodes`，在 **< 2ms** 内返回 `Body::Tree`；若 `!self.initialized`，直接展示「点击 Refresh 加载设备」占位提示或在 `activate` 阶段预热。
- **展开状态记忆**：`ViewEvent::Expand(key)` / `ViewEvent::Collapse(key)` 更新 `self.expanded_nodes` 并调用 `host::refresh_view("android.devices")`。

---

## 五、分模块详细实现规格（Implementation Spec）

### 5.1 错误码体系与 ADB 智能恢复（`src/error.rs` & `src/adb/`）

#### 1. 统一错误枚举 `OToolkitError`
```rust
#[derive(Debug, Clone)]
pub enum OToolkitError {
    UntrustedProject,
    BinaryNotFound { program: &'static str, hint: String },
    CapabilityDenied { capability: String },
    NoDeviceConnected,
    DeviceUnauthorized { serial: String },
    DeviceOffline { serial: String },
    PackageNotDetected,
    ApkNotFound { searched_dir: String },
    InvalidInput { field: &'static str, reason: String },
    AdbFailed {
        subcommand: String,
        exit_code: i32,
        stderr: String,
        recovery: Option<RecoveryAction>,
    },
}

#[derive(Debug, Clone)]
pub enum RecoveryAction {
    UninstallAndReinstall { serial: String, package: String, apk_path: String },
    OpenTargetConfig,
    ShowSdkPathGuide,
}
```

#### 2. ADB 常见报错模式匹配与自动恢复表

| `adb` 输出关键词 | 归类与用户提示 | 自动恢复能力 |
| :--- | :--- | :--- |
| `device unauthorized` | 「设备未授权 USB 调试，请在手机屏幕勾选『一律允许』并确认」 | 提示后自动刷新 |
| `device offline` | 「设备处于离线状态，尝试重连 Wi-Fi 或重新插拔 USB」 | Wi-Fi 设备自动尝试 `adb reconnect` |
| `INSTALL_FAILED_UPDATE_INCOMPATIBLE` | 「设备已存在签名不一致的同名应用」 | 弹窗 `host::pick` 提供 **「卸载旧包并重新安装」** 一键恢复 |
| `INSTALL_FAILED_VERSION_DOWNGRADE` | 「目标 APK 版本号低于设备已安装版本」 | 弹窗提供 **「使用 `-d` 降级安装 / 卸载重装」** |
| `INSTALL_FAILED_TEST_ONLY` | 「APK 标记为 `testOnly`」 | 已默认附加 `-t` 参数，从根源消除 |
| `INSTALL_FAILED_INSUFFICIENT_STORAGE` | 「设备存储空间不足，无法安装 APK」 | 明确报错提示清理空间 |
| `Activity class {...} does not exist` | 「解析到的 Launcher Activity 不存在（可能使用了 `activity-alias` 或自定义入口）」 | 降级尝试 `monkey -p <pkg> ... 1`，并引导用户 `Configure Target` |
| `unable to connect to` / `Connection refused` | 「无线连接被拒绝：请确认设备与电脑在同一局域网，且已开启无线调试/5555 端口」 | 引导重新配对 |

#### 3. 安全校验与远端 Shell 转义（`src/validation.rs`）

> [!WARNING]
> **防注入双防线**：
> 1. **本机防线**：OpenIDEA `process:adb` 直接传递 `argv` 不经过本机 shell，需防止 `-` 开头参数被 `adb` 当作 flag；
> 2. **设备端防线**：`adb shell <args...>` 会在 Android 设备端由 `/system/bin/sh` 拼接解析！因此所有经 `adb shell` 传递的动态值（特别是 Deep Link URI）必须经过 `shell_escape_posix`。

```rust
pub fn validate_serial(s: &str) -> Result<&str, OToolkitError> {
    if s.is_empty() || s.starts_with('-') || s.len() > 128 {
        return Err(OToolkitError::InvalidInput { field: "serial", reason: "invalid serial format".into() });
    }
    if !s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-')) {
        return Err(OToolkitError::InvalidInput { field: "serial", reason: "illegal characters".into() });
    }
    Ok(s)
}

pub fn validate_package_name(pkg: &str) -> Result<&str, OToolkitError> {
    let mut parts = pkg.split('.');
    let mut count = 0;
    for part in &mut parts {
        count += 1;
        let mut chars = part.bytes();
        match chars.next() {
            Some(c) if c.is_ascii_alphabetic() || c == b'_' => {}
            _ => return Err(OToolkitError::InvalidInput { field: "package", reason: "invalid identifier".into() }),
        }
        if !chars.all(|c| c.is_ascii_alphanumeric() || c == b'_') {
            return Err(OToolkitError::InvalidInput { field: "package", reason: "invalid identifier".into() });
        }
    }
    if count < 2 {
        return Err(OToolkitError::InvalidInput { field: "package", reason: "must contain at least one dot".into() });
    }
    Ok(pkg)
}

pub fn validate_deep_link(uri: &str) -> Result<&str, OToolkitError> {
    if uri.is_empty() || uri.len() > 2048 || !uri.contains("://") {
        return Err(OToolkitError::InvalidInput { field: "deep_link", reason: "expected scheme://...".into() });
    }
    if uri.bytes().any(|b| b <= 0x20 || b == 0x7F) {
        return Err(OToolkitError::InvalidInput { field: "deep_link", reason: "whitespace/control chars not allowed".into() });
    }
    Ok(uri)
}

/// 将任意字符串安全转义为 Android /system/bin/sh 单引号字面量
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
```

#### 4. `adb devices -l` 与 `ip route` 精确解析逻辑（`src/adb/devices.rs`）
- **`parse_adb_devices_l(stdout: &str) -> Vec<Device>`**：
  1. 逐行 `line.trim()`（自动兼容 Windows `\r\n`）；跳过空行、以 `* daemon` 开头的启动提示行、以及 `List of devices attached`。
  2. 按 ASCII 空白拆分为 `tokens`；要求 `tokens.len() >= 2`：`serial = tokens[0]`，`state = parse_state(tokens[1])`。
  3. 扫描 `tokens[2..]` 中的 `k:v` 键值对，提取 `model`（将 `_` 替换为空格便于展示，如 `Pixel_8_Pro` → `Pixel 8 Pro`）、`product`、`device`、`transport_id`。
  4. 推断 `DeviceTransport`：
     - 若 `serial.starts_with("emulator-")` → `Emulator`；
     - 若 `serial.rsplit_once(':')` 后半段可解析为 `u16` → `Wifi { host, port }`；
     - 否则 → `Usb`。
- **`parse_device_ip(route_out: &str, wlan_out: Option<&str>) -> Option<String>`**：
  1. 优先扫描 `ip route` 输出：优先选含 `wlan0` 且含 `src <ip>` 的行；次选任意含 `src <ip>` 的非回环（非 `127.`）私有网段行；
  2. 若 `ip route` 无结果，回退解析 `ip -f inet addr show wlan0` 中 `inet <ip>/<mask>` 字段。

#### 5. 截屏二进制安全方案
为避免 `io.wit` stdout UTF-8 字符串转换损坏 PNG 二进制数据，统一采用设备中转法：
1. `adb -s <id> shell screencap -p /data/local/tmp/openidea_cap.png`
2. `adb -s <id> pull /data/local/tmp/openidea_cap.png <local_target_path>`
3. `adb -s <id> shell rm -f /data/local/tmp/openidea_cap.png`（放在 `finally` 路径，确保失败也尽量清理）

---

### 5.2 Android 项目静态解析器（`src/project/`）

#### 1. 预处理：统一剥离注释（`strip_gradle_comments`）
在扫描 `settings.gradle(.kts)` 与 `build.gradle(.kts)` 前，用单遍状态机剥离 `// ...` 与 `/* ... */` 注释（**注意保留单引号/双引号字符串字面量内部的 `//` 如 `https://...`**），防止被注释掉的旧 `applicationId` 或 Flavor 干扰解析。

#### 2. `settings.gradle(.kts)` 模块发现
- 扫描所有 `include` 语句块（支持 `include(":app", ":core:net")`、`include ':app'`、多行换行写法），提取以 `:` 开头的模块路径。
- 扫描 `project(":xxx").projectDir = file("custom/path")` 覆盖映射；未覆盖的 `:a:b` 默认映射为相对路径 `a/b`。
- 兜底规则：若 `settings.gradle(.kts)` 未解析出任何模块，检查 `app/build.gradle(.kts)` 是否存在，存在则默认加入 `:app`。

#### 3. `build.gradle(.kts)` 块级词法扫描（兼容 Groovy & Kotlin DSL）
使用基于大括号深度的轻量块解析器（避免引入重型 `regex` crate）：
1. **识别 Application 模块**：检查文件含 `com.android.application`、`libs.plugins.android.application`、`id("com.android.application")`、`alias(libs.plugins.androidApplication)` 或同时包含 `android {` 与 `applicationId`。
2. **提取 `namespace` 与 `defaultConfig.applicationId`**：
   - 在 `android {` 块内匹配 `namespace` 后紧跟 `=` 或空白，再提取紧随其后的 `"..."` / `'...'` 字符串字面量；
   - 在 `defaultConfig {` 块内同理提取 `applicationId`。
3. **提取 `buildTypes { ... }`**：
   - 追踪块内直接子块（支持 Groovy `debug { ... }` 与 Kotlin DSL `getByName("debug") { ... }` / `named("debug") { ... }` / `create("staging") { ... }`）；
   - 记录每个 BuildType 的 `applicationIdSuffix`；若未显式写 `debug` 或 `release`，按 AGP 默认规则自动补齐 `debug` 与 `release`。
4. **提取 `productFlavors { ... }` 与 `flavorDimensions`**：
   - 提取 `flavorDimensions` 顺序（若有）；
   - 提取每个 Flavor 块的 `dimension`、`applicationId`、`applicationIdSuffix`；
   - 按 `dimension` 分组做笛卡尔积，再与 `buildTypes` 组合生成完整 `BuildVariant`（驼峰命名如 `freeStagingDebug` → `:app:assembleFreeStagingDebug`，包名依次叠加 `base + flavorSuffixes + buildTypeSuffix`）。

#### 4. `AndroidManifest.xml` 解析（`quick-xml` 流式状态机）
- 一次流式遍历即可提取三类信息：
  1. `<manifest package="...">` 作为旧版 AGP 的 `namespace` 兜底；
  2. 所有 `<uses-permission android:name="..."/>` 去重收集；
  3. 追踪 `<activity>` 与 `<activity-alias>`：
     - 若属性含 `tools:node="remove"` 或 `android:enabled="false"` 则跳过；
     - 在其内部 `<intent-filter>` 中若同时出现 `<action android:name="android.intent.action.MAIN"/>` 与 `<category android:name="android.intent.category.LAUNCHER"/>`，记录该节点的 `android:name`（`<activity-alias>` 可直接作为 `am start -n <pkg>/<aliasName>` 的目标组件！）。
- **类名规范化函数 `normalize_activity_name(raw, namespace)`**：
  - `raw.starts_with('.')` → `format!("{namespace}{raw}")`
  - `!raw.contains('.')` → `format!("{namespace}.{raw}")`
  - 其他 → `raw.to_string()`

---

### 5.3 轻量 Gradle Build & Run 流水线（`src/runner/gradle_run.rs`）

#### 1. 端到端时序与并发防重入

```mermaid
sequenceDiagram
    participant User as 用户
    participant IDE as OpenIDEA Run Tool Window
    participant Plugin as Android OToolkit (WASM)
    participant Gradle as Gradle CLI
    participant ADB as ADB CLI

    User->>IDE: 点击运行 "Android: app (debug)"
    IDE->>Plugin: 触发 PluginRunConfiguration / start_run
    Plugin->>Plugin: 1. resolve_active_device() 校验可用设备
    Plugin->>Plugin: 2. 写入 pending_deploys[module_path] = PendingDeployPipeline
    Plugin->>IDE: host::start_run(gradle, [":app:assembleDebug"])
    IDE->>Gradle: 原生 Run 面板实时输出编译日志
    Gradle-->>IDE: 进程退出 (status, killed)
    IDE->>Plugin: on_event(run-exited {id, status, killed})
    Plugin->>Plugin: 3. 仅当 pending_deploys 命中该 run_id 时继续，并立即 remove
    alt status != 0 或 killed == true
        Plugin->>IDE: notify("Build failed / cancelled")，中止安装
    else status == 0
        Plugin->>Plugin: 4. find_built_apk() 定位 APK
        Plugin->>ADB: tasks.begin + adb -s <id> install -r -t <apk>
        alt 遇 INSTALL_FAILED_UPDATE_INCOMPATIBLE
            Plugin->>IDE: host::pick("卸载旧包并重装" / "取消")
        else 安装成功
            Plugin->>ADB: adb -s <id> shell am start -n <appId>/<activity>
            Plugin->>IDE: notify("Deployed to <model>") + 可选唤起 Logcat
        end
    end
```

- **并发防重入**：`pending_deploys` 以 `module_gradle_path` 为键存储最新 `run_id`。如果用户在编译中途重新点击运行，旧 `run_id` 退出时因不匹配当前记录会被静默忽略，绝不会把旧产物错装到手机上。

#### 2. `output-metadata.json` 解析与 APK 定位算法
```rust
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OutputMetadata {
    elements: Vec<OutputElement>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OutputElement {
    output_file: String,
    #[serde(default)]
    filters: Vec<serde_json::Value>,
}
```
查找顺序：
1. 若用户配置了 `target_override.custom_apk_path` 且文件存在 → 直接使用；
2. 拼接标准 AGP 路径 `<module_dir>/build/outputs/apk/<flavors_joined_camel>/<build_type>/output-metadata.json`（无 Flavor 时省去 flavor 层），读取 `elements[0].output_file` 得到精确 APK 路径；
3. 若 `output-metadata.json` 不存在，遍历 `<module_dir>/build/outputs/apk/` 下所有 `.apk`（过滤掉 `androidTest`、`-unsigned.apk`），按路径包含 `variant` 名称排序并取匹配度最高项；
4. 仍找不到时，若发现多个 `.apk` 则弹 `host::pick` 让用户手工选择，否则返回 `OToolkitError::ApkNotFound`。

---

### 5.4 Scrcpy 投屏托管（`src/runner/scrcpy.rs`）

- **参数拼装逻辑**：
  ```rust
  let mut args = vec!["-s".into(), serial.into(), "--window-title".into(), format!("Android OToolkit · {model}")];
  if opts.max_size > 0 { args.extend(["-m".into(), opts.max_size.to_string()]); }
  if !opts.bit_rate.is_empty() { args.extend(["-b".into(), opts.bit_rate.clone()]); }
  if opts.stay_awake { args.push("--stay-awake".into()); }
  if opts.turn_screen_off { args.push("--turn-screen-off".into()); }
  if opts.always_on_top { args.push("--always-on-top".into()); }
  ```
- **托管方式**：调用 `host::open_terminal(format!("Scrcpy · {model}"), "scrcpy", &args)`，由 OpenIDEA 终端标签页托管生命周期，支持多设备同时开启多个独立投屏标签页，关闭标签页自动终止 `scrcpy`。

---

### 5.5 实时 Logcat 双阶段实现（`src/views/logcat_bridge.rs` + `web/logcat/`）

#### 阶段一（M2）：原生 `ProcessLog`
- 零前端成本、零卡顿，通过 `host::open_log_tab` 由宿主直接拉起 `adb -s <serial> logcat -v threadtime`。
- 切换参数预设：
  - `App Only`：`--pid=<pid>`（先调用 `adb -s <serial> shell pidof -s <pkg>` 获取 PID；未运行时自动退回全量并 notify）
  - `Errors Only`：`*:E`
  - `Crash Buffer`：`-b crash`

#### 阶段二（M3）：持久 WebView + `pty-spawn` 专业版 Logcat

1. **WebView UI 布局与主题变量绑定**：
   - 顶部工具栏：设备标签 | 包名/PID 过滤开关 | 级别下拉（`V/D/I/W/E`）| 查询框（支持组合语法）| 暂停滚动 | 清屏 | 清设备缓存（`logcat -c`）| 导出 `.log`
   - 主体区：等宽字体虚拟滚动列表（固定行高 `20px`，仅渲染可视区 + 上下 20 行缓冲）
   - CSS 颜色完全引用 OpenIDEA 注入的设计令牌（`var(--bg-editor)`, `var(--bg-toolbar)`, `var(--fg-primary)`, `var(--fg-muted)`, `var(--border-subtle)`），日志级别色标分亮/暗主题两套高对比度语义色。

2. **组合过滤语法（贴近 Android Studio 新版 Logcat）**：
   - `tag:OkHttp`（正向 Tag 包含） / `-tag:Choreographer`（反向排除噪声 Tag）
   - `level:W`（最低日志级别 `V < D < I < W < E < F`）
   - `pid:12345`（按进程号过滤）
   - `/NullPointer|IllegalState/`（正则匹配消息体）
   - 普通关键词（大小写不敏感子串匹配，空格分隔为 AND 逻辑）

3. **环形缓冲与行解析引擎（`web/logcat/app.js`）**：
   - 接收 `pty-data` 分块文本 → 维护 `incompleteLineBuffer` 处理跨 chunk 截断行；
   - 用 `threadtime` 正则拆分 `(time, pid, tid, level, tag, msg)`；
   - 不匹配正则的续行（如 Exception StackTrace）直接继承上一条日志的 `pid`/`level`/`tag` 并标记 `isContinuation: true`，保证按 Tag/级别过滤时完整保留崩溃堆栈；
   - 存入定长 `RingBuffer(maxLines = 10000)`，标记 `dirty = true`，由 `setInterval(..., 100)` 批量计算可见过滤索引并触发虚拟列表局部重绘（`> 1,000 行/秒` 仍稳态 60fps）。

4. **WASM ↔ WebView JSON 协议与源码跳转**：
   ```typescript
   // WASM -> WebView (host::post_view_message)
   type HostToWebMsg =
     | { type: "context"; serial: string; model: string; packageName?: string; pid?: string; namespace?: string }
     | { type: "clearConfirmed" }
     | { type: "sourceResolved"; ok: boolean; message?: string };

   // WebView -> WASM (window.openidea.postMessage)
   type WebToHostMsg =
     | { type: "ready" }
     | { type: "refreshPid"; serial: string; packageName: string }
     | { type: "clearDeviceLogcat"; serial: string }
     | { type: "jumpToSource"; className: string; fileName: string; line: number };
   ```
   - **源码定位算法（WASM 侧处理 `jumpToSource`）**：
     1. 去除内部类/Lambda 后缀：`com.example.ui.MainActivity$onCreate$1` → `com.example.ui.MainActivity`；
     2. 提取包目录 `com/example/ui`；
     3. 遍历当前项目所有模块，按序探测 `<module>/src/main/kotlin/<pkg_dir>/<fileName>`、`<module>/src/main/java/<pkg_dir>/<fileName>`（含 Flavor 源码集 `<module>/src/<flavor>/...`）；
     4. 找到后通知前端或由宿主调用打开文件并定位至 `line` 行；未找到返回 `sourceResolved { ok: false }` 提示属于外部依赖库源码。

---

## 六、跨平台、远程开发与工程结构细则

### 6.1 跨平台与 `openidea-server` 远程开发适配

| 场景 | 差异点 | 处理策略 |
| :--- | :--- | :--- |
| **macOS** | Android SDK 常在 `~/Library/Android/sdk/platform-tools`，未必在 GUI 进程的 `PATH` 中 | 环境引导页提供精确路径，提示在 OpenIDEA `Settings › Plugins` 直接指定 `adb` 绝对路径 |
| **Windows** | 可执行名为 `adb.exe`，换行符 `\r\n`，路径反斜杠 `\` | 所有解析统一 `.trim()`；项目内路径操作统一用 `/` 规范化；提示 `%LOCALAPPDATA%\Android\Sdk\platform-tools\adb.exe` |
| **Linux** | udev 规则缺失会导致真机长期显示 `no permissions` | 识别 `no permissions` 状态时，引导文案附带 `android-udev-rules` 检查提示 |
| **远程开发（`openidea-server`）** | `process:adb` 在远程主机运行，适合远程构建机连设备或 `adb -H` 转发；但 `scrcpy` 需要本地 GUI 窗口，在无头远程 Linux 上无法弹窗 | 检测到 `scrcpy` 报 `Could not initialize SDL` / `DISPLAY` 错误时，明确提示「`scrcpy` 需在带图形界面的本机运行」 |

### 6.2 推荐工程目录与轻量依赖
```text
openidea-android-otoolkit/
├── plugin.toml
├── Cargo.toml                      # 仅依赖 openidea-plugin + serde + serde_json + quick-xml（不引入 regex）
├── icon.svg / icon-dark.svg
├── README.md
├── src/
│   ├── lib.rs                      # AndroidOToolkit 状态机、Plugin/Views/RunConfigurations 导出
│   ├── error.rs                    # OToolkitError 与 ADB stderr 智能诊断映射
│   ├── models.rs                   # Device / AndroidProject / BuildVariant / PendingDeployPipeline
│   ├── state.rs                    # host::storage 读写与 LRU 列表维护
│   ├── validation.rs               # 白名单校验 + shell_escape_posix
│   ├── adb/
│   │   ├── mod.rs                  # adb 执行封装、版本探测、错误解析
│   │   ├── devices.rs              # devices -l / ip route 解析、Wi-Fi 切换与 Android 11+ 配对
│   │   └── actions.rs              # ADB Idea 全套动作、权限、Deep Link、布局边界、截屏
│   ├── project/
│   │   ├── mod.rs                  # AndroidProject 聚合扫描
│   │   ├── gradle.rs               # 注释剥离 + Groovy/KTS 块级词法解析
│   │   └── manifest.rs             # quick-xml 流式解析 Launcher Activity 与权限
│   ├── runner/
│   │   ├── gradle_run.rs           # RunConfiguration 生成、run-exited 链式装包、output-metadata.json
│   │   └── scrcpy.rs               # Scrcpy 参数组装与 Terminal 托管
│   └── views/
│       ├── device_tree.rs          # Body::Tree 渲染与 Key 路由分发
│       └── logcat_bridge.rs        # M2 ProcessLog & M3 WebView 消息桥接
├── web/logcat/                     # M3 零打包纯 Vanilla HTML/JS/CSS
│   ├── index.html
│   ├── app.js
│   └── style.css
└── tests/
    ├── fixtures/                   # 各类 adb / gradle / manifest / output-metadata 样本
    ├── adb_parse_tests.rs
    ├── project_parse_tests.rs
    └── validation_tests.rs
```

---

## 七、M0 验证剧本与 M1–M4 交付路线

### 7.1 M0 技术验证 Spike 剧本（2–3 天，先验证后大面积编码）

| 编号 | 验证目标 | 实测动作 | PASS 标准 | FALLBACK 策略 |
| :--- | :--- | :--- | :--- | :--- |
| **S-01** | 工具链与 `process:adb` | `openidea-plugin new` → 声明 `process:adb` → 本地安装并执行 `adb devices -l` | 弹出权限确认框，批准后返回真机/模拟器列表 | 检查 OpenIDEA 版本与 `engines.openidea` 匹配度 |
| **S-02** | Gradle 调用策略 | 在真实 Android 项目中分别测试：① `PluginRunConfiguration` 指向 `./gradlew`；② `process:gradle`；③ `open_terminal_session` 写入 `./gradlew` | 确认至少一种方案稳定编译并触发退出事件 | 优先级：① `./gradlew` 原生放行 > ② `process:gradle` > ③ Terminal 会话托管 |
| **S-03** | `run-exited` 链式部署 | 编译成功后在 `run-exited` 回调里用 `tasks.begin` 执行 `adb install`（测试 > 30MB APK）+ `am start` | 60s 内顺利完成安装并启动 App，不报超时 | 改为在原生 Run / Terminal 中直接串行执行安装命令 |
| **S-04** | Logcat 流式与清理 | 分别测试 `open_log_tab`（`ProcessLog`）与 WebView `pty-spawn` 运行 `adb logcat -v threadtime` 并关闭标签页 | 实时滚动无丢行，关闭后 `ps` 检查无残留 `adb` 进程 | 若 `pty-spawn` 存在限制，M3 改用 `start_stream` + 定时 `poll` 推送 |

### 7.2 后续里程碑交付节奏

- **M1：MVP 上架版 `v0.1.0`（5–7 天）**
  - 完成 `validation`、`error`、`adb/*`、`project/*`、`views/device_tree`、`runner/scrcpy` 及全部单元测试；
  - 完成双主题图标、`README.md`、演示 GIF，执行 `openidea-plugin pack` 签名并提 PR 上架 `l0ng-ai/openidea-plugins`。
  - **门禁**：`cargo test` 全绿 + `openidea-plugin check` 零警告 + 真机/模拟器全量手工回归通过。
- **M2：开发闭环版 `v0.2.0`（5–7 天）**
  - 按 M0 锁定的 Gradle 策略落地 `runner/gradle_run.rs`（动态 Run 配置 + `output-metadata.json` + 签名冲突一键恢复）；
  - 上线 M2 原生 `ProcessLog` Logcat 与 `.apk` 右键 `file-actions`。
  - **门禁**：真实 Android 项目内实现「改代码 → Run 编译装包 → 自动启动 → Logcat 验证」零切窗闭环。
- **M3：专业体验版 `v0.3.0`（7–10 天）**
  - 上线 `web/logcat/` 持久 WebView（组合查询语法、虚拟滚动、主题 Token 适配、点击堆栈跳转源码）；
  - 集成 `optional = ["process:emulator"]` AVD 启动列表。
  - **门禁**：连续高频日志 30 秒无卡顿掉帧，Java/Kotlin 项目堆栈跳转准确率 100%。
- **M4：生态拓展（按社区反馈迭代）**
  - `VectorDrawable` XML Custom Editor 实时预览 & SVG 互转；
  - `libs.versions.toml`（Gradle Version Catalog）跳转与版本提示；
  - `strings.xml` 多语言表格编辑。

---

## 八、测试验证与上架发布清单

### 8.1 单元测试 Fixtures 覆盖清单（`cargo test`）
- `tests/adb_parse_tests.rs`：USB 真机、Wi-Fi `192.168.1.5:5555`、`emulator-5554`、`unauthorized`、`offline`、`no permissions`、Windows CRLF、`* daemon started successfully *` 噪声行、`ip route` 多网卡输出。
- `tests/project_parse_tests.rs`：单模块 Groovy、多模块 Kotlin DSL、带 `//` 与 `/* */` 注释干扰、多维度 `flavorDimensions` + `applicationIdSuffix`、`<activity-alias>` Launcher、相对类名 `.ui.MainActivity`、`output-metadata.json` 解析。
- `tests/validation_tests.rs`：`-s` 伪造 serial、非法包名、恶意 Deep Link（`myapp://x;rm -rf /`、含单引号/反引号/`$()`/换行符）的校验与 `shell_escape_posix` 断言。

### 8.2 端到端回归 Checklist
- [ ] macOS + 真机：USB 发现 → USB 转 Wi-Fi → 拔线后 Restart / Clear Data / Screenshot / Scrcpy / Logcat
- [ ] Android 11+ 真机：无线调试配对码（`adb pair` + `adb connect`）
- [ ] 异常容错：无 `adb` 引导、未信任项目提示、拒绝 `process:scrcpy` 后的优雅降级、签名冲突一键卸载重装
- [ ] 进程清理：关闭 Logcat、停止 Scrcpy、关闭窗口后校验无僵尸进程

### 8.3 打包签名与市场发布流程
```bash
# 1. 静态检查与发布编译
openidea-plugin check
openidea-plugin build --release

# 2. 生成发布者签名密钥（妥善保管私钥，严禁提交 Git）并打包
openidea-plugin keygen publisher.key
openidea-plugin pack . --key publisher.key --publisher <publisher>
```
1. 将签名产物 `.oiplugin` 上传到个人 GitHub 仓库 Release；
2. 按 `l0ng-ai/openidea-plugins` 规范提 PR 注册插件元数据与公钥，自查符合 `/zh/plugins/publishing/policy`（无宽泛权限、无 shell 注入、最小化 `required` 能力）。
