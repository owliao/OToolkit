# OpenIDEA Android OToolkit

[English](./README.md) | **简体中文**

> [!NOTE]
> **状态：持续开发中（WIP）· 使用 AI 开发**  
> 本项目目前仍处于积极开发阶段，且使用 AI 辅助开发完成。功能、界面与配置可能会持续迭代优化，欢迎反馈建议与提交 Issue。

专为 **OpenIDEA** 打造的一站式 Android 开发与真机调试效率插件 —— 将现代卡片式设备面板、状态栏与顶部工具栏设备快捷切换、ADB Wi-Fi 无线调试、ADB Idea 常用指令、专业 WebView Logcat、设备文件浏览器（支持 `run-as` 应用私有沙盒）、二进制 APK 分析器、Android `R.*`/`@res` 资源跳转与内联取色器、Gradle Version Catalog 智能升级、VectorDrawable 实时预览、AVD 模拟器管理与 Scrcpy 投屏深度集成至 IDE 中。

- **插件 ID**：`owliao.android-otoolkit`
- **当前版本**：`0.5.1`
- **作者**：`owliao <owliao@outlook.com>`
- **运行环境**：OpenIDEA `^1.16`（`wasm32-wasip2`，UI 零阻塞，WebView 零打包依赖）

---

## 界面预览

<table>
  <tr>
    <td align="center" valign="top" width="50%">
      <strong>现代卡片式设备面板</strong><br/>
      <sub>多设备卡片、一键切换、Build &amp; Run 主按钮与 ADB Idea 网格</sub><br/><br/>
      <img src="./docs/screenshots/devices-dashboard.png" alt="Android OToolkit 设备控制面板" width="320" />
    </td>
    <td align="center" valign="top" width="50%">
      <strong>设备文件浏览器（支持 <code>run-as</code> 沙盒）</strong><br/>
      <sub>支持 <code>/sdcard</code> 常规路径与 Debug 应用私有目录浏览</sub><br/><br/>
      <img src="./docs/screenshots/device-file-explorer.png" alt="设备文件浏览器" width="320" />
    </td>
  </tr>
</table>

### 二进制 APK 分析器（`*.apk`）
![二进制 APK 分析器](./docs/screenshots/apk-analyzer.png)

### 持久化 WebView Logcat（`package:mine` + 堆栈一键跳转源码）
![Android WebView Logcat](./docs/screenshots/webview-logcat.png)

### VectorDrawable 实时预览与 SVG 双向转换
![VectorDrawable 实时预览](./docs/screenshots/vector-preview.png)

---

## 核心功能一览

### 1. 现代卡片式设备面板、状态栏/工具栏切换与定制图标
- **现代卡片式侧边栏面板（`android.devices`）**：基于 OpenIDEA 主题 Token 自动适配深/浅色模式，采用单色矢量 SVG 图标，打开即自动检测已连接设备；支持活跃设备高亮卡片、对称 **3×2 设备快捷工具网格**（`Scrcpy`、`Logcat`、`All Logs`、`Files`、`Shell`、`Shot`）、Target App 信息卡、醒目的 **`Build, Install & Run`** 主按钮、分组式 ADB Idea 操作网格，以及按需展示的近期 Wi-Fi / Deep Link 快捷记录。
- **底部状态栏实时设备指示 + 原生下拉切换菜单**：常驻底部状态栏实时显示当前活跃设备（如 `📱 Pixel 8 · USB`、`📱 Pixel 9 · Wi-Fi`、`📱 No Android Device`），打开项目文件自动静默探测设备；点击直接弹出原生下拉菜单，支持**一键切换设备**、刷新设备、连接/配对 Wi-Fi、启动 AVD、构建运行、打开 Logcat 与设备文件浏览。
- **顶部主工具栏设备快捷按钮（`mainToolbar`）**：位于顶部运行栏右侧，点击立即弹出 Quick Pick 快速切换活跃设备（未连设备时也提供启动 AVD、连接 Wi-Fi 和刷新入口）。
- **全套定制矢量图标**：包含插件主图标（`icon.svg` / `icon-dark.svg`），以及自动适配深/浅色与选中高亮的 `Android OToolkit`、`Android Logcat`、`Device Files` 侧边栏与主工具栏单色 SVG 图标。

### 2. Android 资源导航与内联取色器（`R.*` / `@res` + `colors.xml`）
- 按项目文件世代（`project.generation()`）缓存的资源索引，覆盖 `res/values*/*.xml`、`res/layout*/*.xml`（`@+id`）以及文件类资源（`drawable`、`mipmap`、`layout`、`menu`、`xml`、`raw`、`anim`、`animator`、`font`、`navigation`）。
- 在 Kotlin、Java、XML 中全面支持 `R.<type>.<name>` 与 `@<type>/<name>` 的 **转到定义（Go to Definition）、悬停预览（Hover，含多语言字符串对照表与防循环 `@color/` 别名解析）、内联提示（Inlay Hints）与自动补全**。
- **编辑器原生色块与取色器（`LanguageFeatures::colors`）**：在 `#RGB`/`#ARGB`/`#RRGGBB`/`#AARRGGBB`、Compose `Color(0xAARRGGBB)`、`@color/*`、`R.color.*` 旁实时渲染色块；色值字面量可直接调色修改并保留原格式，符号引用安全只读预览。

### 3. 设备文件浏览器（`android.files`）
- 零打包右侧栏 WebView（`web/files/`），同时支持**常规设备存储路径**（`/sdcard`、`/sdcard/Download`、`/data/local/tmp` 等）与 **Debug 应用私有沙盒（`run-as <package>`：`shared_prefs/`、`files/`、`databases/`、`cache/`）**。
- 纯 Rust Toybox/Busybox `ls -la` 解析器与 Base64 解码器，支持面包屑导航、快捷跳转标签、搜索过滤、一键拉取并在编辑器打开、另存为、上传文件（自动清理 `/data/local/tmp` 中转文件）、新建目录，以及带二次确认和系统根目录防误删保护的删除功能。

### 4. 二进制 APK 分析器自定义编辑器（`android.apk-analyzer`）
- 在项目中直接点击任意 `*.apk` 即以可视化分析器标签页打开，基于 OpenIDEA `binary = true` 分块 `readRange` API（仅按中央目录 `O(Central Directory)` 内存解析，毫秒级打开 30–300+ MB APK）。
- 提供分类体积占比（**DEX**、**按 ABI 细分的 Native `lib/<abi>`**、**Resources**、**Assets**、**META-INF**）、**v1 / v2 / v3 / v3.1** 签名方案检测（`APK Sig Block 42`）、可搜索排序的压缩包文件树、纯 JS 二进制 `AndroidManifest.xml`（`AXML`）反编译查看（包名、版本、SDK、debuggable、权限、组件清单及可复制 XML），以及 **一键安装到当前设备**。

### 5. Gradle Version Catalog（`libs.versions.toml`）导航与一键升级
- **跳转与悬停**：在 `build.gradle(.kts)` 中对 `libs.*`、`libs.plugins.*`、`libs.bundles.*`、`libs.versions.*` 支持转到定义与 Hover 预览（支持 `settings.gradle(.kts)` 自定义 `versionCatalogs`），TOML 内部支持 `version.ref` 与 `[bundles]` 互跳。
- **智能补全**：在 `dependencies { }` 与 `plugins { }` 中提供上下文代码片段、按段对齐的多级 Catalog 补全以及 TOML 内部 `version.ref` / `[bundles]` 补全。
- **静默版本更新提示与一键升级**：打开或保存文件时在后台静默查询 Google Maven、Maven Central 与 Gradle Plugin Portal（依赖可选权限 `events` + `net:*`），通过 **Inlay Hints**、可点击的 **`↑ Update to <latest>` CodeLens** 及 **Hover / `Alt+Enter` Quick Fix** 一键原地升级（支持编辑器原生 Undo）。

### 6. Android `VectorDrawable` 实时预览与 SVG 双向转换
- 打开 `ic_*.xml` / `vd_*.xml` / `vec_*.xml` 时自动以分屏自定义编辑器预览（任意 `*.xml` 也可通过 `Open With` 打开），实时渲染 `<vector>`、`<group>` 变换、`<path>`、`<clip-path>`、`trimPath*`、`#AARRGGBB` 与 `<gradient>`，支持缩放拖拽、网格、棋盘格/浅/深背景与 Tint 着色预览。
- 支持 SVG ↔ Android `VectorDrawable` XML 双向无损转换（通过预览工具栏按钮或项目视图右键菜单调用）。

### 7. 专业持久化 WebView Logcat（`android.logcat`）
- 底部独立工具窗口（`web/logcat/`），跟随 OpenIDEA 深/浅色主题；默认绑定当前活跃设备与项目包名（`package:mine`），应用未启动时可直接点击内置 **Start App** 启动并自动附着 PID。
- `3px` 日志级别色条 + `V/D/I/W/E/F` 徽标、固定容量环形缓冲（`android.logcat.maxLines`，默认 `10,000` 行）+ `100ms` 节流虚拟滚动、结构化查询语法（`tag:`、`-tag:`、`level:`、`pid:`、`/regex/`、关键词与大小写开关）、暂停/清屏/清空设备日志/导出 `.log`，以及 **Kotlin/Java 异常堆栈一键跳回源码**。

### 8. 轻量 Gradle 构建运行、右键装 APK、ADB Idea、Wi-Fi ADB、AVD 与 Scrcpy
- **Gradle 构建与运行**：静态解析 Groovy / Kotlin DSL（含多维度 `flavorDimensions` 与 `AndroidManifest.xml`），自动注册原生顶部 **Run Configurations**（如 `Android: app (debug)`）与一键 **`Build, Install & Run`**，自动串联 4 级 APK 定位、`adb install -r -t` 签名/降级冲突一键修复并拉起应用。
- **右键安装 `.apk`**：在项目文件树右键任意 `.apk` 直接安装到当前活跃设备。
- **ADB Wi-Fi 无线调试**：一键 **USB → TCP/IP 5555**（自动探测手机 WLAN IP）、**Android 11+ 无线配对（`adb pair`）**、历史 Wi-Fi 一键重连与断开。
- **ADB Idea 快捷菜单（`adb.quick-menu`）**：启动应用（缺 Launcher Activity 时自动 `monkey` 兜底）、重启、强停、清数据、清数据并重启、卸载、运行时权限管理、发送 Deep Link（按项目 LRU 记忆）、切换布局边界（Layout Bounds）、配置目标包名/Activity。
- **AVD 模拟器、安全截图、ADB Shell 与 Scrcpy**：发现并管理本地 AVD 模拟器（`emulator -list-avds`）、二进制安全截图（自动清理临时文件）、托管式 `adb shell` 终端，以及可配置分辨率/码率/息屏/置顶的 `scrcpy` 投屏。

---

## 安装与前置依赖

1. 获取或本地打包签名归档 `owliao.android-otoolkit-0.5.1.oiplugin`（开发调试阶段也可在项目根目录运行 `openidea-plugin link .`）。
2. 在 OpenIDEA 中打开 **Settings › Plugins › Install from Disk…** 选择 `owliao.android-otoolkit-0.5.1.oiplugin` 安装。
3. 授予必需权限（`project.read`、`storage`、`process:adb`），并按需开启可选权限（`process:gradle`、`process:scrcpy`、`process:emulator`、`project.write`、`editor.read`/`editor.write`、`events`、`net:*`）。

### 外部命令行依赖说明（不会自动下载）
所有静态 IDE 能力（**Android 资源导航与取色器**、**Version Catalog**、**VectorDrawable 实时预览**、**二进制 APK 分析器**）均**零外部依赖、开箱即用**。

真机与模拟器调试依赖本机 CLI 工具（因 WASM 沙盒安全机制不会自动下载）。插件已在 `Android OToolkit` 侧边栏内置了 **Environment & Install Guide（环境与安装指引）**（点击右上角扳手图标或底部 `Setup`，缺失工具报错时也会出现一键入口），提供按系统区分的一键复制安装命令与官方下载页直达：

- **ADB（`platform-tools`，真机/模拟器调试必需）**：
  - macOS：`brew install --cask android-platform-tools`
  - Windows：`winget install Google.PlatformTools`
  - Linux：`sudo apt install android-tools-adb`
  - 已安装 Android Studio 的用户通常已自带。
- **Scrcpy（可选，60 FPS 投屏）**：
  - macOS：`brew install scrcpy` · Windows：`winget install Genymobile.scrcpy` · Linux：`sudo apt install scrcpy`
- **Gradle / Android Emulator（可选）**：含 `./gradlew` 的项目首次构建会自动拉取 Gradle；AVD 模拟器可通过 Android Studio SDK Manager 安装。

---

## 最小权限原则

Android OToolkit 严格遵循**最小权限原则**，绝不申请任何通用 Shell 权限（`process:sh`、`process:bash`、`process:cmd`、`process:powershell`）。

| 权限 | 级别 | 用途说明 |
| :--- | :---: | :--- |
| `project.read` | 必需 | 静态扫描 Gradle 脚本、`AndroidManifest.xml`、`libs.versions.toml` 与 `res/` 资源 |
| `storage` | 必需 | 持久化活跃设备、项目级目标包名覆写以及 Wi-Fi / Deep Link 历史记录 |
| `process:adb` | 必需 | 设备发现、Wi-Fi ADB、ADB Idea 操作、文件浏览器、Shell、截图与 Logcat |
| `process:scrcpy` | 可选 | 在托管终端标签页中启动 Scrcpy 投屏 |
| `process:gradle` | 可选 | 轻量 Gradle 构建运行与顶部 Run Configurations |
| `process:emulator` | 可选 | 扫描本地 AVD 并在托管终端标签页中启动模拟器 |
| `project.write` | 可选 | 将截图保存到自定义项目目录，或直接写出转换后的 SVG / VectorDrawable 文件 |
| `editor.read` / `editor.write` | 可选 | 读取当前编辑器内容并执行支持撤销（Undo）的 Version Catalog 一键升级 |
| `events` | 可选 | 监听 `file-opened` / `file-saved` 事件，用于后台静默检测依赖更新与自动探测设备 |
| `net:dl.google.com` / `net:repo1.maven.org` / `net:plugins.gradle.org` | 可选 | 查询远端 `maven-metadata.xml` 获取最新稳定版本号（未授权或离线时静默降级） |

---

## 命令列表

| 命令 ID | 显示名称 |
| :--- | :--- |
| `adb.quick-menu` | Android: ADB Idea Quick Menu |
| `devices.refresh` | Android: Refresh Devices |
| `devices.select` | Android: Select Active Device |
| `emulator.launch` | Android: Launch AVD Emulator |
| `wifi.connect-usb` | Android: Connect Device via Wi-Fi (USB to TCP/IP) |
| `wifi.pair` | Android: Pair Device via Wi-Fi (Android 11+) |
| `app.build-and-run` | Android: Build, Install & Run (Gradle) |
| `apk.install` | Android: Install APK on Device |
| `app.start` | Android: ADB Start App |
| `app.restart` | Android: ADB Restart App |
| `app.clear-and-restart` | Android: ADB Clear Data & Restart |
| `app.clear-data` | Android: ADB Clear App Data |
| `app.kill` | Android: ADB Force Stop App |
| `app.uninstall` | Android: ADB Uninstall App |
| `app.permissions` | Android: ADB Manage Runtime Permissions |
| `app.deep-link` | Android: ADB Send Deep Link |
| `app.configure-target` | Android: Configure Target Package / Activity |
| `device.layout-bounds` | Android: Toggle Layout Bounds |
| `device.scrcpy` | Android: Launch Scrcpy |
| `device.logcat` | Android: Open Logcat |
| `device.shell` | Android: Open ADB Shell |
| `device.screenshot` | Android: Take Screenshot |
| `device.files` | Android: Open Device File Explorer |
| `vector.svg-to-xml` | Android: Convert SVG to VectorDrawable XML |
| `vector.xml-to-svg` | Android: Convert VectorDrawable XML to SVG |
| `catalog.check-updates` | Android: Refresh Version Catalog Updates |
| `catalog.apply-update` | Android: Update Version Catalog Dependency |

---

## 插件配置项

可在 OpenIDEA 全局设置中配置，或在项目 `.openidea/settings.toml` 中按工作区覆写：

| 配置键 | 类型 | 默认值 | 说明 |
| :--- | :--- | :--- | :--- |
| `android.defaultPackageName` | `string` | `""` | 手动指定目标 `applicationId`（留空则自动从 Gradle / Manifest 识别） |
| `android.defaultLaunchActivity` | `string` | `""` | 手动指定启动 Activity |
| `android.gradleMode` | `string` | `"gradle"` | Gradle 调用模式（`"auto" \| "gradle" \| "gradlew" \| "terminal"`） |
| `android.scrcpy.maxSize` | `integer` | `1080` | 投屏最大边长（`-m`，`0` 表示不限制） |
| `android.scrcpy.bitRate` | `string` | `"8M"` | 投屏视频码率（`-b`） |
| `android.scrcpy.turnScreenOff` | `boolean` | `false` | 投屏时关闭手机屏幕（`--turn-screen-off`） |
| `android.scrcpy.alwaysOnTop` | `boolean` | `false` | 投屏窗口置顶（`--always-on-top`） |
| `android.scrcpy.stayAwake` | `boolean` | `true` | 充电投屏时保持设备常亮（`--stay-awake`） |
| `android.screenshotDir` | `string` | `""` | 留空保存到插件私有目录；填相对路径则保存到项目内（需 `project.write`） |
| `android.logcat.defaultLevel` | `string` | `"D"` | Logcat 默认过滤级别（`V`/`D`/`I`/`W`/`E`） |
| `android.logcat.maxLines` | `integer` | `10000` | WebView Logcat 环形缓冲最大行数 |

---

## 常见问题排查

- **macOS 提示找不到 `adb`**：将 `~/Library/Android/sdk/platform-tools` 加入 `~/.zprofile`，或在 **Settings › Plugins › Android OToolkit › Permissions** 中点击 **Choose executable…** 直接绑定 `adb` 路径。
- **Windows**：确认 `%LOCALAPPDATA%\Android\Sdk\platform-tools\adb.exe` 已加入 `PATH` 或在插件权限中手动指定；所有解析器已自动兼容 `\r\n` 与路径分隔符。
- **Linux 提示 `no permissions`**：安装 `android-udev-rules`，将当前用户加入 `plugdev` 组后执行 `adb kill-server` 并重插 USB。
- **开发模式 Reload 插件后顶部运行栏报错**：若在插件页点 **Reload** 后直接运行顶部 `Android: app (debug)` 提示 *“the plugin that detected this configuration is no longer enabled”*，请在顶部运行栏点击 **`⋮ › Reload Run Configurations`**（或直接使用右侧栏 **`Build, Install & Run`** 按钮）。

---

## 本地开发、测试与打包

```bash
# 1. 运行 Rust 单元测试与 MockHost 集成测试
cargo test

# 2. 运行 APK 分析器纯 JS 解析测试
node tests/apk_parser_test.mjs

# 3. 严格静态检查
cargo clippy --all-targets -- -D warnings

# 4. 构建 Release WASM 并校验清单与 SVG 图标
openidea-plugin build
openidea-plugin check .

# 5. 生成签名密钥并打包发布（切勿将 publisher.key 提交到 Git！）
openidea-plugin keygen publisher.key
openidea-plugin pack . --key publisher.key --publisher owliao
```

## 作者与许可

- **作者**：owliao（`owliao@outlook.com`）
- **开源协议**：MIT
