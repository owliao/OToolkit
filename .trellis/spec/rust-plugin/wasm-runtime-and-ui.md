# WASM Runtime, UI Rendering & Lifecycle Rules

> 源文档依据：[android_otoolkit_plan.md](../../../android_otoolkit_plan.md) 第 1.3、二、四、5.3、5.4 节。

---

## 1. 零阻塞渲染与冷启动恢复（CRITICAL）

OpenIDEA 随时可能触发 `Views::render()`，且空闲约 5 分钟后可能回收 WASM 实例。

- **`Views::render()` 必须纯内存渲染（`< 5ms`）**：只读 `self.env_error`、`self.cached_devices`、`self.cached_project`、`self.state`、`self.expanded_nodes`。
- **严禁**在 `Views::render()` 中调用任何外部进程（如 `adb devices -l`）或重型文件扫描。
- 若 `!self.initialized`：`render()` 返回轻量的「点击 Refresh 加载设备」占位节点（或在 `activate` 预热），首次进入命令或 `handle()` 时执行 `ensure_loaded()` 从 `host::storage` 恢复 `PersistedState` 并按需刷新缓存。
- 展开/折叠状态维护：`ViewEvent::Expand(key)` / `ViewEvent::Collapse(key)` 更新 `self.expanded_nodes` 并调用 `host::refresh_view("android.devices")`。

---

## 2. 耗时操作与进程托管分类

WASM 同步调用默认有 **5s 超时限制**，所有外部命令必须按耗时归类：

| 类别 | 典型动作 | 托管方式 |
| :--- | :--- | :--- |
| **短耗时同步（< 5s）** | `devices.refresh`、`app.start/restart/clearData/kill`、`app.permissions`、`app.deepLink`、`device.layoutBounds` | 同步执行 + 刷新视图/通知 |
| **中耗时非交互（5s–60s）** | `wifi.connectUsb`、`wifi.pair`、`app.uninstall`、`device.screenshot`、`adb install` | **必须包裹 `host::begin_task(title, cancellable)`**（超时放宽至 60s；调用 `task.report(...)` / `task.is_cancelled()` 续期，drop 结束；M0 S-03 实测 33MB APK 安装+启动通过） |
| **交互/长生命周期进程** | `device.shell`、`device.scrcpy`、`emulator` | **必须交由 `host::open_terminal`** / `host::open_terminal_session` 托管，关标签即杀进程 |
| **编译与实时日志** | Gradle assemble、M2 Logcat、M3 Logcat | `host::start_run`（Run 面板，`[[contributes.runDetectors]]`）、`host::open_terminal_session`（M2 彩色 Logcat，**必须带 `-v color,threadtime -T 200`**；注意 OpenIDEA `PluginLogEditor`/`open_log_tab` 会剥离 ANSI 且仅高亮全词 `ERROR`/`WARN`/`INFO`，不识别单字母 `E`/`W`/`I`/`D`）、WebView `pty-spawn`（**必须带 `-T 100` + `pty-ack`**） |

---

## 3. `Body::Tree` Key 路由规范（`src/views/device_tree.rs`）

所有树节点与工具栏按钮 Key 必须遵循统一前缀协议，且 Key 构造与解析函数集中放在 `src/views/device_tree.rs`（禁止在多处手拼字符串）：

- **工具栏按钮**：`btn:refresh`、`btn:wifi`、`btn:quick_menu`、`btn:logcat`
- **分组节点**：`section:env_warning`（仅异常时显示）、`section:devices`、`section:app`、`section:recent`
- **设备与设备动作**：`dev:<serial>`、`dev_act:<serial>:<activate|scrcpy|logcat_app|logcat_all|shell|screenshot|wifi_switch|wifi_disconn|fix_status>`
  - `wifi_switch` 仅在 USB 在线设备显示；`wifi_disconn` 仅在 Wi-Fi 设备显示；`activate` 仅在非当前活动在线设备显示。
  - **Wi-Fi 序列号冒号防错规则（CRITICAL）**：Wi-Fi 设备序列号本身包含冒号（如 `192.168.1.23:5555`），解码 `dev_act:` 时**必须**先 `strip_prefix("dev_act:")` 再用 `rsplit_once(':')` 拆出 `(serial, action)`，**严禁**使用 `split(':')`：
    - ❌ Wrong：`key.split(':').collect()`（会把 `192.168.1.23:5555:scrcpy` 错拆成 4 段导致路由失效）
    - ✅ Correct：`key.strip_prefix("dev_act:")?.rsplit_once(':')`
- **App 动作**：`app_act:<switch_target|build_run|start|restart|clear_restart|clear|kill|uninstall|permissions|deeplink|layout_bounds>`
- **历史快捷项**：`recent_wifi:<index>`、`recent_link:<index>`

---

## 4. 设备自动解析策略 `resolve_active_device()`

所有依赖目标设备的命令必须统一调用 `resolve_active_device()`，不得各自写设备选择分支：

1. 若 `active_device_serial` 存在且在最新在线 `DeviceState::Device` 列表中 → 直接返回。
2. 若在线设备恰好为 **1 台** → 自动选中、写入状态并返回（不弹选择器打断用户）。
3. 若在线设备 **≥ 2 台** → 弹 `host::pick` 让用户选择并持久化。
4. 若在线设备为 **0 台** → 存在 `Unauthorized` 设备时提示「请在手机上点击允许 USB 调试」；否则返回 `OToolkitError::NoDeviceConnected`。

---

## 5. Gradle Build & Run 契约与并发防重入（`src/runner/gradle_run.rs`，M0 S-02/S-03 实测锁定）

- **静态 Detector + 动态 RunConfigurations 双注册（CRITICAL）**：
  - OpenIDEA v0.1.55 的动态 `RunConfigurations` 缓存（`self.shared.run_configurations`）在**插件 Reload / Disable→Enable / 任意权限变更确认**时会被 `clear_plugin` 清空，但宿主前端 `src/features/run/index.ts` 未监听 `pluginsChanged` 自动重新调用 `loadConfigs()`；因此在发生 Reload 或确认权限（例如首次同意 `scrcpy`/`emulator`）后直接点顶部 ▶ 运行动态配置，宿主 `run_detectors.rs:258` 会误报 `the plugin that detected this configuration is no longer enabled`，需在顶部 Run 栏右侧 **`⋮` → `Reload Run Configurations`**（`run.reloadConfigs`）刷新一次，或直接走侧边栏/静态 `android-gradle` Detector。
  - **正确模式**：在 `plugin.toml` 中声明静态 `[[contributes.runDetectors]]`（`id = "android-gradle"`、`command = "gradle"`、`args = []`），命令/侧边栏一律调用 `host::start_run("android-gradle", &[variant_task], false)` 透传动态任务参数（宿主仅对 `host::start_run` 注入 `plugin.operation` 并派发 `run-exited` 事件，用户直接点顶部下拉框 ▶ 不会触发 `run-exited`）；同时顶部 `RunConfigurations` 对 Debug 变体使用 `:install<Variant>` 以便原生点击 ▶ 也能完成编译并装包，而完整「编译 → 冲突恢复装包 → 启动应用 → `host::reveal_view("android.logcat")` 自动唤起日志面板」闭环通过 `app.build-and-run` 实现。
  - **备选验证通道**：`host::open_terminal_session(key, title, &Command::new("gradle").arg(task))` + `Event::terminal_exited()` 在 M0 S-02/S-03 中同样实测通过，可作为 `android.gradleMode = "terminal"` 备选方案。
  - **禁止 `./gradlew` 直调**：OpenIDEA `Capability::from_str` 拒绝相对路径 `process:./gradlew`，故严禁尝试在 `PluginRunConfiguration.program` 中传 `./gradlew`。
- **`pending_deploys` 并发防重入**：
  - `AndroidOToolkit.pending_deploys` 以 `module_gradle_path`（如 `":app"`）为键，仅保留该模块**最新一次** `PendingDeployPipeline`（含 `run_id`）。
  - 在 `Plugin::handle_events(&mut self, events: &[Event], ctx: &Invocation)` 中通过 `event.run_exited()` / `event.terminal_exited()` 接收本插件拥有的完成事件（无需 `events` 权限，且跨 WASM 空闲回收仍送达）：
    1. 仅当 `pending_deploys` 中存在匹配该 `run_id` 的记录时才继续，并**立即 `remove`**；旧 `run_id` 退出时静默忽略，防止把旧产物错装到设备。
    2. 顶部 Run 下拉框直接触发的动态配置 ID **必须严格符合 OpenIDEA `validate_item_id` 规则**（仅允许小写 `[a-z0-9._-]`、最长 64 字节、**禁止冒号 `:` 与大写字母**，如 `android-run.app.debug`；违反规则会导致宿主静默丢弃整批动态配置！）。在 `RunConfigurations::configurations(project_root)` 中优先通过 `host::projects()` 按规范化根路径查找项目，再回退 `host::project_of` / `host::invoking_project`；在 `handle_events` 中通过 `find_module_variant_by_config_id` 匹配 `exited.config` 触发链式部署。
    3. 若 `status != Some(0)` 或 `killed/closed == true`，提示构建失败/已取消并中止安装。
    4. 仅当 `status == Some(0)` 时进入 `find_built_apk()` → `host::begin_task(...)` 执行 `adb install -r -t`（含 `INSTALL_FAILED_UPDATE_INCOMPATIBLE` / `INSTALL_FAILED_VERSION_DOWNGRADE` 一键恢复）→ `am start`。

---

## 6. Scrcpy 托管规范（`src/runner/scrcpy.rs`）

- 通过 `host::open_terminal(format!("Scrcpy · {model}"), "scrcpy", &args)` 启动，支持多设备多独立标签页。
- 固定传入 `-s <serial>` 与 `--window-title "Android OToolkit · <model>"`，按 `ScrcpyOptions` 条件附加 `-m`（仅 `max_size > 0`）、`-b`（非空）、`--stay-awake`、`--turn-screen-off`、`--always-on-top`。
- 启动前检查 `optional:process:scrcpy` 可用性，不可用时提示安装指引而非直接报错崩溃。

---

## 7. Editor Providers 与可选网络隔离规范（M4 Step 5.2 实测确认，API 1.18）

- **50ms 编辑路径预算**：`Providers`（`definition`/`completion`/`code-actions`）、`HoverProvider`、`InlayHints`、`LanguageFeatures`（`code-lenses`）处于编辑器热路径（软限 ~50ms、硬限 500ms），必须遵守：
  1. 入口第一时间按文件名快速短路（非 `*.gradle(.kts)` / `*.versions.toml` 在 `< 0.1ms` 内返回空）。
  2. 通过 `host::project_of(&doc.path)` 获取项目句柄，并以 `(project_root, project.generation())` 缓存静态解析结果，避免每次击键重扫磁盘；编辑 `*.versions.toml` 本身时以 `doc.text` 覆盖内存条目以支持未保存内容即时导航。
  3. **严禁在编辑路径内调用 `host::fetch` 或外部进程**；远端 Maven 元数据查询仅允许在命令（`catalog.check-updates`）或事件回调（`Event::FileOpened` / `Event::FileSaved`，按 `(project_root, generation)` 去重）中包裹 `host::begin_task` 执行，并将结果写入 `host::storage` 供 `Hover` / `InlayHints` / `CodeLens` / `CodeAction` 只读消费。
- **可选网络与事件最小权限**：远端版本检查仅声明三个精确可选域名 `optional:net:dl.google.com`、`optional:net:repo1.maven.org`、`optional:net:plugins.gradle.org`，自动检测使用 `optional:events`，一键原地更新使用 `optional:editor.read`/`editor.write`/`project.write`；拒权或离线时优雅降级，不影响任何本地跳转/提示/补全功能。
- **CodeMirror 多段点号补全对齐（OpenIDEA v0.1.55 `src/editor/lsp/completion.ts` 实测）**：`serverTokenStart` 校验 `TOKEN.test(slice)` 会拒绝 `.`，因此在 `libs.androidx.c` 等多段路径补全中，`CompletionItem.replace` 必须从最后一个 `.` 之后开始且 `label`/`insert_text` 仅填剩余后缀（如 `core.ktx`），避免前端截断替换导致重复前缀。
- **Hover 浮窗内置一键 Quick Fix（OpenIDEA v0.1.55 `src/editor/lsp/hover.ts:150` 实测）**：宿主仅在 `d.severity !== "hint"` 时调用 `offerQuickFix`；因此可升级依赖的诊断必须发布为 **`Severity::Info`** 并搭配 `preferred: true` + `kind: Some("quickfix")` 的 `CodeAction`，OpenIDEA 悬停浮窗便会自动渲染可点击的一键更新按钮。
- **Gutter 色块预览与安全取色（OpenIDEA v0.1.55 `src/features/color-preview/pluginColors.ts` 实测，Step 6.1）**：`LanguageFeatures::colors` 返回的 `ColorInfo` 会在编辑器行号栏渲染原生 `ProviderSwatch`；点击取色后会调用 `color_presentations(doc, color)` 并替换 `color.range`。因此对字面量（`#RRGGBB`/`#AARRGGBB`/`0xAARRGGBB`）应返回保格式色值，而对符号引用（`@color/*`、`R.color.*`）**必须返回空列表 `Vec::new()`**，既保留行号栏色块预览又避免误把资源名覆盖为裸十六进制。
- **热更新 Gotcha（OpenIDEA v0.1.55 实测）**：`Disable → Enable` 仅重启内存中的旧 Manifest，**不会重读 `plugin.toml`**（也不会加载新增的 `providers`/`menus`/`commands`）；修改 `plugin.toml` 后必须点插件卡片上的 **Reload**（调用 `PluginHost::reload()` 卸载并从磁盘重新解析 `plugin.toml` + `plugin.wasm`），而修改 `web/` 静态资源后可再补一次 Disable → Enable 清 WebKit 缓存。
