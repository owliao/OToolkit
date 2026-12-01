# OpenIDEA Android OToolkit — 需求清单与开发顺序计划

> **文档定位**：本文档是将工程设计书 [android_otoolkit_plan.md](./android_otoolkit_plan.md) 拆解为**可执行需求点**与**严格按依赖排序的开发路线图**，配合 `.trellis/spec/` 规范用于日常 Trellis 任务拆解与进度追踪。
>
> - 技术架构与接口细节以 [android_otoolkit_plan.md](./android_otoolkit_plan.md) 为准。
> - UI 视觉基线与交互参考以 [docs/ui-prototype.html](./docs/ui-prototype.html) 为准（JetBrains Islands × Tango ADB × BetterLogcat，零依赖可离线打开预览暗/亮双主题）。
> - 编码红线与验收约束以 [.trellis/spec/rust-plugin/index.md](./.trellis/spec/rust-plugin/index.md)、[.trellis/spec/webview/index.md](./.trellis/spec/webview/index.md) 和 [.trellis/spec/guides/index.md](./.trellis/spec/guides/index.md) 为准。

---

## 零、开发进度看板（Progress Dashboard）

> **状态说明**：`✅ 已完成` · `🚧 进行中` · `⬜ 未开始` · `⛔ 阻塞` · `⏸ 暂缓`
> **维护规则**：每完成或开启一个 Step，同步更新下表状态、关联 Trellis Task、Commit 与日期，并勾选第三章对应条目。

### 里程碑总览

| 阶段 | 里程碑目标 | 进度 | 状态 | 备注 |
| :--- | :--- | :---: | :---: | :--- |
| **Prep** | 工程设计、Trellis 规范与 UI 视觉基线 | 3 / 3 | ✅ 已完成 | EDD + 13 份 Spec + 离线 UI 原型已归档 |
| **Phase 0 (M0)** | 技术验证 Spike（S-01 ~ S-04） | 4 / 4 | ✅ 已完成 | S-01~S-04 真机/模拟器实测全绿，结论已回写 `.trellis/spec/` |
| **Phase 1 (M1)** | 纯逻辑核心层与 Fixtures 单测 | 4 / 4 | ✅ 已完成 | 41 单测 + `clippy` + `openidea-plugin check/build` 全绿（`273.9 KiB`） |
| **Phase 2 (M1)** | 宿主适配、设备中心与 MVP 上架（`v0.1.0`） | 6 / 6 | ✅ 已完成 | 68 单测（含 `MockHost`）+ `clippy` + `openidea-plugin build/check` 全绿（`458.3 KiB`）；待手工真机回归 & `pack` 上架 |
| **Phase 3 (M2)** | 轻量 Gradle Run + 原生 Logcat（`v0.2.0`） | 4 / 4 | ✅ 已完成 | 80 单测 + `clippy` + `openidea-plugin build/check` 全绿（`548.9 KiB`）；真机/模拟器实测通过（Run 配置/ANSI 分级着色包名 Logcat/APK 安装） |
| **Phase 4 (M3)** | 专业 WebView Logcat + AVD 启动（`v0.3.0`） | 5 / 5 | ✅ 已完成 | 零打包 `web/logcat/` + 堆栈跳转 + AVD 一键启动 + 30k 行压测与全量门禁全绿 |
| **Phase 5 (M4)** | 生态拓展（VectorDrawable / Catalog / strings） | 2 / 3 | ✅ 已完成（5.3 暂缓） | Step 5.1 & 5.2 已实测归档并发布 `v0.4.0`，Step 5.3 暂缓 |
| **Phase 6 (M5)** | Android 高阶工具与上架（资源导航 / 文件浏览器 / APK 分析 / 打包） | 4 / 4 | ✅ 已完成 | Step 6.1–6.4 全部完成并通过 `v0.5.0` `.oiplugin` 签名验包 |

### 全量 Step 进度追踪表

| Step | 阶段 | 核心内容 | 覆盖需求 | 状态 | Trellis Task | Commit | 更新日期 |
| :--- | :---: | :--- | :--- | :---: | :--- | :---: | :---: |
| **Prep.1** | Prep | 完成工程设计文档（EDD） | FR-01~09 / NFR | ✅ 已完成 | — | `edd224a` | 2026-11-27 |
| **Prep.2** | Prep | 初始化 Trellis（Antigravity/`native`）与 13 份项目 Spec | NFR-01~06 | ✅ 已完成 | `00-bootstrap-guidelines` | `4aaaa0d` | 2026-11-27 |
| **Prep.3** | Prep | 锁定 UI 视觉基线原型、补齐 `.gitignore` 与开发计划 | FR-01 / FR-07 | ✅ 已完成 | `00-bootstrap-guidelines` | `bd5c615` | 2026-11-28 |
| **0.1** | M0 | 脚手架 + `process:adb` 权限验证（S-01） | NFR-02 / NFR-06 | ✅ 已完成 | `11-28-m0-spike-verification` | `947ad57` | 2026-11-28 |
| **0.2** | M0 | Gradle 调用策略实测与锁定（S-02） | FR-06 / NFR-04 | ✅ 已完成 | `11-28-m0-spike-verification` | `947ad57` | 2026-11-28 |
| **0.3** | M0 | `run-exited` + `tasks::begin` 60s 安装验证（S-03） | FR-06 / NFR-01 | ✅ 已完成 | `11-28-m0-spike-verification` | `947ad57` | 2026-11-28 |
| **0.4** | M0 | `ProcessLog` & WebView `pty-spawn` 清理验证（S-04） | FR-07 / NFR-03 | ✅ 已完成 | `11-28-m0-spike-verification` | `947ad57` | 2026-11-28 |
| **1.1** | M1 | 核心数据模型与 `OToolkitError` / stderr 诊断映射 | FR-01~06 / NFR-05 | ✅ 已完成 | `11-28-m1-core-logic-and-parsers` | `a0eb175` | 2026-11-28 |
| **1.2** | M1 | `validation.rs` 双防线校验 + `shell_escape_posix` 单测 | FR-03 / NFR-02 | ✅ 已完成 | `11-28-m1-core-logic-and-parsers` | `a0eb175` | 2026-11-28 |
| **1.3** | M1 | `adb devices -l` / `ip route` 纯解析 + Fixtures 单测 | FR-01 / FR-02 / NFR-04 | ✅ 已完成 | `11-28-m1-core-logic-and-parsers` | `a0eb175` | 2026-11-28 |
| **1.4** | M1 | Gradle（Groovy/KTS）+ Manifest 流式解析 + 单测 | FR-03 / FR-06 / NFR-06 | ✅ 已完成 | `11-28-m1-core-logic-and-parsers` | `a0eb175` | 2026-11-28 |
| **2.1** | M1 | `state.rs` 存储/LRU + `lib.rs` 状态机与 `resolve_active_device` | FR-01 / NFR-01 / NFR-05 | ✅ 已完成 | `11-28-m1-host-adapter-and-mvp` | `63c6c21` | 2026-11-28 |
| **2.2** | M1 | `adb` 执行封装与 Wi-Fi 无线调试（USB 转 5555 / `adb pair`） | FR-01 / FR-02 / NFR-04 | ✅ 已完成 | `11-28-m1-host-adapter-and-mvp` | `63c6c21` | 2026-11-28 |
| **2.3** | M1 | ADB Idea 全套动作、安全截屏与 `adb shell` 终端托管 | FR-03 / FR-04 / NFR-02 | ✅ 已完成 | `11-28-m1-host-adapter-and-mvp` | `63c6c21` | 2026-11-28 |
| **2.4** | M1 | Scrcpy 投屏参数组装与 Terminal 托管 | FR-05 / NFR-03 / NFR-04 | ✅ 已完成 | `11-28-m1-host-adapter-and-mvp` | `63c6c21` | 2026-11-28 |
| **2.5** | M1 | `Body::Tree` 零阻塞侧边栏视图与 Key 路由分发 | FR-01~05 / NFR-01 | ✅ 已完成 | `11-28-m1-host-adapter-and-mvp` | `63c6c21` | 2026-11-28 |
| **2.6** | M1 | 双主题图标、`README.md`、门禁验证与 `v0.1.0` 打包准备 | NFR-06 | ✅ 已完成 | `11-28-m1-host-adapter-and-mvp` | `63c6c21` | 2026-11-28 |
| **3.1** | M2 | 轻量 Gradle Build & Run 流水线（防重入 + 签名恢复） | FR-06 / NFR-01 / NFR-05 | ✅ 已完成 | `11-28-m2-gradle-run-and-logcat` | `8fa99dc` | 2026-11-28 |
| **3.2** | M2 | 实时 ANSI 着色 Logcat（默认包名 PID / Start&Attach / Errors / Crash） | FR-07 / NFR-03 | ✅ 已完成 | `11-28-m2-gradle-run-and-logcat` | `8fa99dc` | 2026-11-28 |
| **3.3** | M2 | `.apk` 右键 `projectView.context` 直接安装 | FR-04 / NFR-01 | ✅ 已完成 | `11-28-m2-gradle-run-and-logcat` | `8fa99dc` | 2026-11-28 |
| **3.4** | M2 | M2 闭环验证、提示去重修复与 `v0.2.0` 发布准备 | FR-06 / FR-07 | ✅ 已完成 | `11-28-m2-gradle-run-and-logcat` | `8fa99dc` | 2026-11-28 |
| **4.1** | M3 | `web/logcat/` 零打包界面与 OpenIDEA Theme Tokens | FR-07 / NFR-02 | ✅ 已完成 | `11-28-m3-webview-logcat-and-emulator` | — | 2026-11-28 |
| **4.2** | M3 | 环形缓冲、100ms 批量节流虚拟滚动与组合查询引擎 | FR-07 / NFR-03 | ✅ 已完成 | `11-28-m3-webview-logcat-and-emulator` | — | 2026-11-28 |
| **4.3** | M3 | WASM ↔ WebView 协议桥接与 Kotlin/Java 堆栈跳转源码 | FR-07 / NFR-03 | ✅ 已完成 | `11-28-m3-webview-logcat-and-emulator` | — | 2026-11-28 |
| **4.4** | M3 | AVD 模拟器列表与一键托管启动 | FR-08 / NFR-02 | ✅ 已完成 | `11-28-m3-webview-logcat-and-emulator` | — | 2026-11-28 |
| **4.5** | M3 | 高频压测 30s 无掉帧验收与 `v0.3.0` 发布 | FR-07 / FR-08 | ✅ 已完成 | `11-28-m3-webview-logcat-and-emulator` | — | 2026-11-28 |
| **5.1** | M4 | `VectorDrawable` XML 实时预览 & SVG 互转 | FR-09 | ✅ 已完成 | `11-29-m4-vectordrawable-preview` | `74be03d` | 2026-11-29 |
| **5.2** | M4 | `libs.versions.toml`（Version Catalog）跳转、补全与一键升级 | FR-09 | ✅ 已完成 | `11-29-m4-version-catalog` | `23160a3` | 2026-11-30 |
| **5.3** | M4 | `strings.xml` 多语言表格编辑 | FR-09 | ⏸ 暂缓 | `11-29-m4-strings-i18n-editor` | — | 2026-11-30 |
| **6.1** | M5 | Android 资源导航与行内色块预览（`R.*` / `@res` + `colors.xml`） | FR-10 | ✅ 已完成 | `11-30-m5-android-resource-nav` | `d828baf` | 2026-11-30 |
| **6.2** | M5 | Device File Explorer（设备 & Debug App 沙盒文件浏览器） | FR-11 | ✅ 已完成 | `11-30-m5-device-file-explorer` | `0c7be05` | 2026-11-30 |
| **6.3** | M5 | APK Analyzer（`.apk` 体积分布与 Manifest 分析 Custom Editor） | FR-12 | ✅ 已完成 | `11-30-m5-apk-analyzer` | `ea18873` | 2026-11-30 |
| **6.4** | M5 | `v0.5.0` 签名打包（`.oiplugin`）与市场发布清单 | NFR-06 | ✅ 已完成 | `11-30-m5-release-packaging` | `61b6b85` | 2026-12-01 |

---

## 一、需求点全景清单

### 1.1 功能需求（Functional Requirements）

| 编号 | 模块 | 细化需求点 | 优先级 | 里程碑 |
| :--- | :--- | :--- | :---: | :---: |
| **FR-01** | **设备中心** | 1. 列出 USB / Wi-Fi / 模拟器设备（序列号、机型、Android 版本、状态、传输方式）<br>2. 刷新设备、切换并持久化活动设备（`android.active_device`）<br>3. `resolve_active_device()` 四分支自动解析（在线缓存 → 单台自动选 → 多台弹窗 → 零台引导）<br>4. `Body::Tree` 侧边栏（展开态记忆）与无 `adb` 环境诊断卡片 | P0 | M1 |
| **FR-02** | **ADB Wi-Fi** | 1. USB 设备一键转 TCP/IP 5555 无线连接（`ip route`/`wlan0` 取 IP → `tcpip` → `connect`）<br>2. Android 11+ `adb pair` 配对码无线连接<br>3. 断开 Wi-Fi 设备（`adb disconnect`）<br>4. 历史 Wi-Fi 快捷重连（`android.recent_wifi` LRU 上限 8） | P0 | M1 |
| **FR-03** | **ADB Idea 动作** | 1. `adb.quickMenu` 高频动作聚合入口<br>2. 应用生命周期：启动（`am start` + `monkey` 降级）、强杀、重启、清数据、清数据并重启、卸载<br>3. 运行时权限管理（读取 Manifest 权限或手输 → Grant / Revoke）<br>4. 发送 Deep Link / Intent（校验 + `shell_escape_posix` + LRU 上限 10）<br>5. 开关布局边界（`debug.layout` + `service call activity 1599295570` 立即生效）<br>6. 手动配置目标应用 `app.configureTarget`（切换模块/变体，或覆盖包名/Activity/APK 路径） | P0 | M1 |
| **FR-04** | **设备快捷工具** | 1. 一键打开指定设备 `adb shell` 终端（Terminal 托管）<br>2. 二进制安全截屏（设备中转 `screencap` → `pull` → `rm -f` 并自动打开预览）<br>3. 右键 `.apk` 文件直接安装到当前活动设备（`FileActions`，含签名冲突恢复） | P0 | M1 / M2 |
| **FR-05** | **Scrcpy 投屏** | 1. 可选能力 `optional:process:scrcpy`（未安装/被拒优雅降级）<br>2. 支持 `maxSize` / `bitRate` / `turnScreenOff` / `alwaysOnTop` / `stayAwake` 预设<br>3. 经 `open_terminal` 托管（多设备独立标签页、关标签即停、无头远程环境友好提示） | P1 | M1 |
| **FR-06** | **轻量 Gradle Run** | 1. 静态解析 `settings.gradle(.kts)`、`build.gradle(.kts)`（Groovy/KTS 注释剥离 + 块词法 + 多维度 Flavor 笛卡尔积）与 `AndroidManifest.xml`<br>2. 注册 OpenIDEA 原生 `RunConfigurations`（如 `Android: app (debug)`）<br>3. 编译 → `run-exited` 链式部署（`pending_deploys` 防并发重入）→ `output-metadata.json` / 回退扫描定位 APK → `adb install -r -t` → 签名/降级冲突一键恢复 → `am start` | P0 | M2 |
| **FR-07** | **实时 Logcat** | 1. **M2（阶段一）**：原生 `ProcessLog`（`open_log_tab`），支持 App PID / Errors Only / Crash Buffer 预设<br>2. **M3（阶段二）**：零打包 Vanilla WebView + `pty-spawn`，支持组合过滤语法（`tag:`/`-tag:`/`level:`/`pid:`/`/regex/`/关键词）、10,000 行环形缓冲 + 100ms 批量节流 + 虚拟滚动、堆栈续行继承、主题 Token 适配、导出 `.log`、点击堆栈跳转项目 Kotlin/Java 源码 | P0 / P1 | M2 / M3 |
| **FR-08** | **模拟器启动** | 1. 可选能力 `optional:process:emulator`<br>2. 列出本机 AVD 列表并后台托管一键启动 | P2 | M3 |
| **FR-09** | **生态拓展（待排期）** | 1. `VectorDrawable` XML 实时预览 & SVG 互转<br>2. `libs.versions.toml`（Version Catalog）跳转与版本提示<br>3. `strings.xml` 多语言表格编辑 | P3 | M4 |

---

### 1.2 非功能与工程红线需求（Non-Functional Requirements）

| 编号 | 维度 | 硬性约束 |
| :--- | :--- | :--- |
| **NFR-01** | **UI 零阻塞与超时托管** | `Views::render()` 必须纯内存渲染（`< 5ms`）；5–60s 耗时动作包裹 `tasks::begin`；常驻/交互进程交给 Terminal / ProcessLog / WebView PTY；兼容 WASM 空闲回收冷启动恢复 |
| **NFR-02** | **安全与最小权限** | 仅 `project.read` / `storage` / `process:adb` 为 `required`；**严禁申请 `process:sh`/`bash`/`cmd`**；`argv` + 白名单校验 + `shell_escape_posix` 双防线；WebView 禁止未转义 `innerHTML` |
| **NFR-03** | **高吞吐与进程零泄漏** | Logcat `> 1,000 行/秒` 不卡顿（M3 稳态 60fps）；关闭标签页/窗口/插件后无僵尸 `adb`/`scrcpy` 进程 |
| **NFR-04** | **跨平台与远程兼容** | 兼容 macOS / Windows（`adb.exe`、`\r\n`、路径 `/` 规范化）/ Linux（udev `no permissions`）及 `openidea-server` 远程开发 |
| **NFR-05** | **容错兜底** | 无 `adb` 展示诊断卡不崩溃；未信任项目拦截；复杂 Gradle 始终支持 `AppTargetOverride` 手动覆盖 |
| **NFR-06** | **轻量依赖与门禁** | `Cargo.toml` 仅依赖 `openidea-plugin` + `serde` + `serde_json` + `quick-xml`（禁 `regex`）；`cargo test` 全绿 + `openidea-plugin check` 零警告 |

---

## 二、总体开发依赖顺序

```mermaid
flowchart LR
    P0["Phase 0: M0 技术验证 Spike\n(S-01 ~ S-04)"]
    P1["Phase 1: M1 纯逻辑核心层\n(models / error / validation / parsers)"]
    P2["Phase 2: M1 宿主适配与 MVP 上架\n(v0.1.0)"]
    P3["Phase 3: M2 Gradle Run 与原生 Logcat\n(v0.2.0)"]
    P4["Phase 4: M3 WebView Logcat 与模拟器\n(v0.3.0)"]
    P5["Phase 5: M4 生态拓展\n(按社区反馈)"]

    P0 --> P1 --> P2 --> P3 --> P4 --> P5
```

> **排序原则**：
> 1. **先验证不确定性（M0）**：先确认 OpenIDEA 宿主对 `process:adb`、Gradle、`run-exited` 和 `pty-spawn` 的真实行为，避免返工。
> 2. **再写纯逻辑 + Fixtures 单测（Phase 1）**：把不依赖宿主运行时的模型、错误映射、安全校验、ADB/Gradle/Manifest 解析全部写透并锁定单测。
> 3. **随后串联宿主薄适配层（Phase 2）**：迅速交付可用的 MVP（`v0.1.0`）上架验证闭环。
> 4. **最后逐里程碑叠加重交互能力（M2 → M3 → M4）**：先用零前端成本的原生 `ProcessLog` 跑通开发闭环，再上 M3 WebView 专业日志体验。

---

## 三、分阶段详细开发顺序（Execution Roadmap）

### Phase 0：M0 技术验证 Spike（预计 2–3 天，前置阻塞项）

> 目标：验证 OpenIDEA 宿主 API 实测表现并锁定方案，产出结论同步回写 `.trellis/spec/`。建议 Trellis workflow：`native`。

- [x] **Step 0.1｜插件脚手架与 `process:adb` 权限验证（S-01）**
  - **覆盖**：NFR-02、NFR-06
  - **交付物**：初始化 `Cargo.toml`、`plugin.toml`（最小 `required`/`optional` 声明）、最小 `src/lib.rs`；本地安装并实测 `adb devices -l`
  - **验收**：弹出权限确认，批准后正常返回设备列表；`openidea-plugin check` 通过
- [x] **Step 0.2｜Gradle 调用策略验证（S-02）**
  - **覆盖**：FR-06、NFR-04
  - **交付物**：在真实 Android 项目实测 `./gradlew`、`process:gradle`、`open_terminal_session` 三种方案，锁定 `android.gradleMode` 默认值（`"gradle"`，静态 `runDetectors` + 动态 `RunConfigurations`，`open_terminal_session` 同步可用）
  - **验收**：确定至少一种方案稳定编译并正确触发进程退出事件
- [x] **Step 0.3｜`run-exited` 链式部署与 60s 超时验证（S-03）**
  - **覆盖**：FR-06、NFR-01
  - **交付物**：验证 `run-exited` / `terminal-exited` 回调内包裹 `host::begin_task` 执行 33MB APK `adb install -r -t` + `am start`
  - **验收**：60s 内顺利完成安装并拉起 App，不触发 5s 同步超时
- [x] **Step 0.4｜Logcat 流式输出与进程清理验证（S-04）**
  - **覆盖**：FR-07、NFR-03
  - **交付物**：实测 `open_log_tab`（`ProcessLog`）与 WebView `pty-spawn` 跑 `adb logcat -v threadtime -T 100/200`（带即时 `pty-ack`），关闭标签页后检查 `ps`
  - **验收**：实时流无丢行、关闭标签页后零残留僵尸 `adb` 进程；把 S-01~S-04 结论更新至 `.trellis/spec/`

---

### Phase 1：M1 纯逻辑核心层与单测底座（预计 2–3 天）

> 目标：完成所有无宿主 I/O 的纯 Rust 核心模块与 Fixtures 单测。本阶段可按需临时切 `trellis workflow` → `tdd`，完成后切回 `native`。

- [x] **Step 1.1｜核心数据模型与统一错误体系**
  - **覆盖**：FR-01 ~ FR-06、NFR-05
  - **文件**：`src/models.rs`、`src/error.rs`
  - **内容**：定义 `Device`/`DeviceState`/`DeviceTransport`/`AndroidProject`/`AndroidModule`/`BuildVariant`/`AppTargetOverride`/`PendingDeployPipeline`/`PersistedState`/`ScrcpyOptions`；实现 `OToolkitError`、`RecoveryAction` 及 ADB stderr 智能诊断映射表
  - **验收**：所有持久化结构带 `#[serde(default)]`；错误诊断覆盖 9 类高频 ADB 异常
- [x] **Step 1.2｜输入白名单校验与 POSIX Shell 转义**
  - **覆盖**：FR-03、NFR-02
  - **文件**：`src/validation.rs`、`tests/validation_tests.rs`
  - **内容**：实现 `validate_serial`、`validate_package_name`、`validate_deep_link`、`shell_escape_posix`
  - **验收**：恶意 serial（`-s`）、非法包名、注入型 Deep Link（`;rm -rf /`、单引号/反引号/`$()`/换行符）单测全绿
- [x] **Step 1.3｜`adb devices -l` 与 `ip route` 纯解析器**
  - **覆盖**：FR-01、FR-02、NFR-04
  - **文件**：`src/adb/devices.rs`（纯解析部分）、`tests/adb_parse_tests.rs`、`tests/fixtures/adb/`
  - **内容**：实现 `parse_adb_devices_l`（含传输方式推断与 model 格式化）与 `parse_device_ip`（`ip route` + `wlan0` 回退）
  - **验收**：覆盖 USB/Wi-Fi/模拟器/`unauthorized`/`offline`/`no permissions`/Windows CRLF/daemon 噪声/多网卡样本
- [x] **Step 1.4｜Android 项目静态解析器（Gradle + Manifest）**
  - **覆盖**：FR-03、FR-06、NFR-06
  - **文件**：`src/project/gradle.rs`、`src/project/manifest.rs`、`src/project/mod.rs`、`tests/project_parse_tests.rs`、`tests/fixtures/project/`
  - **内容**：单遍注释剥离（保留字符串内 `https://`）、`settings.gradle(.kts)` 模块发现、`build.gradle(.kts)` 块级词法扫描（Groovy/KTS、`buildTypes`、`flavorDimensions` × `productFlavors` 笛卡尔积）、`quick-xml` 流式解析 Manifest（`<activity>`/`<activity-alias>`/权限/`normalize_activity_name`）
  - **验收**：无 `regex` 依赖；单模块 Groovy、多模块 KTS、注释干扰、多维度 Flavor、`<activity-alias>` 样本单测全绿

---

### Phase 2：M1 宿主适配、设备中心与 MVP 上架（预计 3–4 天 → `v0.1.0`）

> 目标：打通全部 M1 核心命令、侧边栏视图与 Scrcpy 投屏，完成首个上架版本。建议 Trellis workflow：`native`。

- [x] **Step 2.1｜持久化存储与插件主状态机**
  - **覆盖**：FR-01、NFR-01、NFR-05
  - **文件**：`src/state.rs`、`src/project/scanner.rs`、`src/lib.rs`
  - **内容**：实现 5 个 `host::storage` 键读写（项目级键 FNV-1a 隔离）与 LRU（Wi-Fi 8 条 / Deep Link 10 条）；实现 `AndroidOToolkit` 内存缓存、`ensure_loaded()` 冷启动恢复、`resolve_active_device()` 四分支自动解析及 Settings 读取
  - **验收**：WASM 回收重建后能无感恢复 `active_device`、`target_override` 与 LRU
- [x] **Step 2.2｜ADB 执行封装与 Wi-Fi 无线调试**
  - **覆盖**：FR-01、FR-02、NFR-01、NFR-04
  - **文件**：`src/adb/mod.rs`、`src/adb/devices.rs`、`src/validation.rs`
  - **内容**：封装统一 `adb` 执行器（版本/可用性探测 + 接入 `src/error.rs` 诊断 + Wi-Fi 离线自动 `adb reconnect` 重试）；实现 `devices.refresh`、`devices.select`、`wifi.connect-usb`（`tasks::begin`）、`wifi.pair`（Android 11+ 配对码流程）、断开与历史重连
  - **验收**：USB 转无线拔线后保持在线；Android 11+ 配对流程畅通；无 `adb` 返回环境诊断
- [x] **Step 2.3｜ADB Idea 全套应用动作与设备快捷工具**
  - **覆盖**：FR-03、FR-04、NFR-02
  - **文件**：`src/adb/actions.rs`
  - **内容**：实现 `adb.quick-menu`、`app.start/restart/clear-data/clear-and-restart/kill/uninstall/permissions/deep-link/configure-target`、`device.layout-bounds`、`device.shell`（`open_terminal`）、`device.screenshot`（设备中转 + 保底 `rm -f` 清理 + 打开预览）及 `device.logcat`（原生 `ProcessLog`）
  - **验收**：`Clear Data & Restart` 5s 内完成；截屏 PNG 完整无损坏且设备临时文件已清理；Deep Link 经双防线转义
- [x] **Step 2.4｜Scrcpy 投屏托管**
  - **覆盖**：FR-05、NFR-03、NFR-04
  - **文件**：`src/runner/scrcpy.rs`
  - **内容**：检查 `optional:process:scrcpy`、拼装 `ScrcpyOptions` 参数、通过 `open_terminal` 托管、识别远程无头 `SDL`/`DISPLAY` 错误给清晰提示
  - **验收**：支持多设备独立投屏标签页；关闭标签页即终止 `scrcpy` 无残留
- [x] **Step 2.5｜Device & App Tool Window 视图与路由**
  - **覆盖**：FR-01 ~ FR-05、NFR-01
  - **文件**：`src/views/device_tree.rs`、`plugin.toml`
  - **内容**：实现纯内存 `< 5ms` 的 `Body::Tree` 渲染（4 工具栏按钮 + `env_warning`/`devices`/`app`/`recent` 分组）、集中式 Key 构造与 `rsplit_once(':')` 路由分发、展开/折叠状态记忆
  - **验收**：`render()` 内零外部进程调用；点击各树节点（含 Wi-Fi `ip:port`）路由无歧义
- [x] **Step 2.6｜M1 回归验收与 `v0.1.0` 发布准备**
  - **覆盖**：NFR-06、上架清单
  - **交付物**：双主题图标（`icon.svg` / `icon-dark.svg`）、完整 `README.md`；68 项原生单元与 `MockHost` 集成测试、真机回归清单与 `openidea-plugin pack` 发布指引
  - **门禁**：`cargo test` 全绿（68/68）+ `cargo clippy --all-targets -- -D warnings` 零警告 + `openidea-plugin build`（`458.3 KiB`）& `openidea-plugin check` 零警告通过

---

### Phase 3：M2 开发闭环版（预计 5–7 天 → `v0.2.0`）

> 目标：在真实 Android 项目中实现「改代码 → Run 编译装包 → 自动启动 → Logcat 验证」零切窗闭环。

- [x] **Step 3.1｜轻量 Gradle Build & Run 流水线**
  - **覆盖**：FR-06、NFR-01、NFR-05
  - **文件**：`src/runner/gradle_run.rs`、`src/adb/actions.rs`、`tests/project_parse_tests.rs`
  - **内容**：按 M0 锁定策略实现静态 `runDetectors` + 动态 `RunConfigurations` 双注册；实现 `pending_deploys[module_path]` 并发防重入与顶部 Run 下拉链式部署；实现四级 APK 定位（`custom_apk_path` → `output-metadata.json` → 过滤打分回退扫描 → `pick`）；`handle_events(run-exited / terminal-exited)` 链式执行 `host::begin_task` + `adb install -r -t` + 签名/降级冲突一键恢复 + `am start`
  - **验收**：编译失败中止安装；连续重触发不会错装旧产物；`INSTALL_FAILED_UPDATE_INCOMPATIBLE` / `INSTALL_FAILED_VERSION_DOWNGRADE` 可一键恢复
- [x] **Step 3.2｜原生 `ProcessLog` 实时 Logcat（阶段一）**
  - **覆盖**：FR-07（M2）、NFR-03
  - **文件**：`src/views/logcat_bridge.rs`
  - **内容**：通过 `host::open_log_tab` 拉起 `adb -s <serial> logcat -v threadtime -T 200`，支持 `App Only`（`pidof -s <pkg>`，未运行时自动退回全量并提示）、`All`（读取 `android.logcat.defaultLevel`）、`Errors Only`（`*:E`）、`Crash Buffer`（`-b crash`）四个预设
  - **验收**：实时日志无阻塞，关闭标签页无僵尸进程
- [x] **Step 3.3｜右键 `.apk` 文件安装（`projectView.context`）**
  - **覆盖**：FR-04（M2）、NFR-01
  - **文件**：`plugin.toml`、`src/lib.rs`、`src/adb/actions.rs`
  - **内容**：在 `projectView.context` 注册 `apk.install`（优先读取 `ctx.selected_paths()`，无 `.apk` 时退回 `host::pick_file`），复用 `resolve_active_device()`、`host::begin_task`、`adb install -r -t` 及签名/降级冲突恢复逻辑
  - **验收**：右键本地 APK 可直接装入活动设备并给出清晰结果通知
- [x] **Step 3.4｜M2 端到端闭环验收与 `v0.2.0` 发布准备**
  - **门禁**：`cargo test`（80/80）+ `cargo clippy --all-targets -- -D warnings`（0 警告）+ `openidea-plugin build`（`546.4 KiB`）& `openidea-plugin check`（0 警告）全绿；修复 Phase 2 Scrcpy/ADB 提示重复行小 Bug 并更新 `README.md` 与 `v0.2.0` 版本号

---

### Phase 4：M3 专业体验版（预计 7–10 天 → `v0.3.0`）

> 目标：升级为对标 Android Studio 的持久 WebView 专业 Logcat，并补齐模拟器启动能力。开发前加载 `.trellis/spec/webview/index.md`。

- [x] **Step 4.1｜零打包 Vanilla WebView 界面与主题令牌适配**
  - **覆盖**：FR-07（M3）、NFR-02
  - **文件**：`web/logcat/index.html`、`web/logcat/style.css`、`plugin.toml`
  - **内容**：启用底部持久视图 `android.logcat`；搭建顶部工具栏 + `24px` 固定行高虚拟滚动容器；绑定 OpenIDEA CSS Design Tokens（亮/暗及第三方主题语义色）
  - **验收**：零构建工具/零外部 CDN；亮暗主题切换对比度良好
- [x] **Step 4.2｜高吞吐流式解析、环形缓冲与组合查询引擎**
  - **覆盖**：FR-07（M3）、NFR-03
  - **文件**：`web/logcat/app.js`
  - **内容**：实现 `incompleteLineBuffer` 跨 chunk 断行拼接、`threadtime` 解析与堆栈续行继承（`isContinuation`）、`RingBuffer(10000)` + `100ms` 批量节流虚拟渲染、组合过滤语法（`tag:`/`-tag:`/`level:`/`pid:`/`/regex/`/AND 关键词）、暂停滚动/清屏/导出 `.log`（日志渲染仅用 `textContent`）
  - **验收**：连续 `> 1,000 行/秒` 高频输出 30s 稳态 60fps、无内存无限增长
- [x] **Step 4.3｜WASM ↔ WebView 消息桥接与堆栈源码跳转**
  - **覆盖**：FR-07（M3）、NFR-03
  - **文件**：`src/views/logcat_bridge.rs`、`src/project/mod.rs`、`web/logcat/app.js`
  - **内容**：对齐 `HostToWebMsg` / `WebToHostMsg` JSON 契约；实现 `jumpToSource` 源码定位算法（剥离 `$inner`/Lambda 后缀 → 探测各模块 `kotlin`/`java`/Flavor 源码集 → 打开文件定位行号）；确保切换设备/关面板销毁旧 `pty-spawn`
  - **验收**：Java/Kotlin 项目异常堆栈点击跳转准确率 100%，外部库源码给出友好提示，无僵尸进程
- [x] **Step 4.4｜模拟器 AVD 列表与一键启动（FR-08）**
  - **覆盖**：FR-08、NFR-02
  - **文件**：`src/runner/emulator.rs`、`src/views/device_tree.rs`、`plugin.toml`
  - **内容**：接入 `optional:process:emulator`，执行 `emulator -list-avds` 展示可用 AVD 并托管启动
  - **验收**：未安装或拒绝权限时优雅降级；启动后新模拟器出现在设备列表
- [x] **Step 4.5｜M3 压测门禁与 `v0.3.0` 发布**
  - **门禁**：高频压测 30s 无掉帧 + 堆栈跳转回归 + 进程清理核查 + `cargo test` & `openidea-plugin check` 全绿

---

### Phase 5：M4 生态拓展（按社区反馈按需排期）

- [x] **Step 5.1｜`VectorDrawable` XML Custom Editor 实时预览 & SVG 互转**（FR-09）
- [x] **Step 5.2｜`libs.versions.toml`（Gradle Version Catalog）跳转与版本提示**（FR-09）
- [ ] **Step 5.3｜`strings.xml` 多语言表格编辑**（FR-09）

---

## 四、使用建议（结合 Trellis 工作流）

1. **按 Step 建任务**：每个 Step（或相关联的 1–2 个 Step）对应一个 Trellis Task（如 `m0-spike-verification`、`m1-validation-and-adb-parser`），避免单任务跨度过大导致上下文漂移。
2. **回写规范闭环**：每完成一个关键阶段（尤其是 **Phase 0 M0 验证**后），通过 `trellis-update-spec` 将实测结论反写进 `.trellis/spec/`。
3. **进度追踪**：完成一个 Step 后勾选对应 `[x]`，保持本文档与代码库同步。
