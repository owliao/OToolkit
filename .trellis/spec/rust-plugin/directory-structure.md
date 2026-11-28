# Directory Structure, Dependencies & Manifest Contract

> 源文档依据：[android_otoolkit_plan.md](../../../android_otoolkit_plan.md) 第三、四、六章。

---

## 1. 模块目录与职责边界

```text
├── plugin.toml                     # OpenIDEA 清单（capabilities / views / commands / settings / fileActions）
├── Cargo.toml                      # Rust WASM 插件 crate 配置
├── src/
│   ├── lib.rs                      # AndroidOToolkit 状态机、Plugin / Views / RunConfigurations / FileActions 导出
│   ├── error.rs                    # 统一错误枚举 OToolkitError、RecoveryAction 与 stderr 诊断映射
│   ├── models.rs                   # 纯数据模型（Device / AndroidProject / BuildVariant / PendingDeployPipeline / PersistedState）
│   ├── state.rs                    # host::storage 读写与 LRU 列表维护
│   ├── validation.rs               # 输入白名单校验 + shell_escape_posix
│   ├── adb/
│   │   ├── mod.rs                  # adb 执行封装、版本/环境探测、错误解析
│   │   ├── devices.rs              # devices -l / ip route 解析、USB→Wi-Fi 与 Android 11+ 配对
│   │   └── actions.rs              # ADB Idea 动作、运行时权限、Deep Link、布局边界、截屏
│   ├── project/
│   │   ├── mod.rs                  # AndroidProject 纯逻辑聚合与 output-metadata.json 解析
│   │   ├── gradle.rs               # 单遍注释剥离 + Groovy/KTS 块级词法解析
│   │   ├── manifest.rs             # quick-xml 流式解析 Launcher Activity 与权限
│   │   └── scanner.rs              # 宿主 host::Project 薄扫描层（调用纯解析器产出 AndroidProject）
│   ├── runner/
│   │   ├── gradle_run.rs           # RunConfiguration 生成、run-exited 链式部署、output-metadata.json
│   │   └── scrcpy.rs               # Scrcpy 参数组装与 Terminal 托管
│   └── views/
│       ├── device_tree.rs          # Body::Tree 纯内存渲染与 Key 路由分发
│       └── logcat_bridge.rs        # M2 ProcessLog 与 M3 WebView JSON 消息桥接
├── web/logcat/                     # M3 零打包纯 Vanilla HTML/JS/CSS（见 .trellis/spec/webview/）
└── tests/
    ├── fixtures/                   # adb / gradle / manifest / output-metadata 静态文本样本
    ├── adb_parse_tests.rs
    ├── project_parse_tests.rs
    └── validation_tests.rs
```

**分层纪律**：
- `models.rs`、`validation.rs`、`adb/devices.rs`（解析部分）、`project/gradle.rs`、`project/manifest.rs` 应保持为**纯 Rust 无宿主 I/O 函数**，以便直接通过本机 `cargo test` 验证，无需依赖 OpenIDEA WASM 运行时。
- 所有 `host::*` 调用集中在入口与适配层（`lib.rs`、`state.rs`、`adb/mod.rs`、`adb/actions.rs`、`runner/*`、`views/*`）。

---

## 2. 轻量依赖红线（`Cargo.toml`）

- 允许的核心依赖：`openidea-plugin`、`serde`（derive）、`serde_json`、`quick-xml`。
- **禁止引入 `regex` crate** 或重型解析器生成框架：WASM 插件需保持极小体积与低冷启动开销，词法/字符串扫描一律用轻量手写状态机实现。
- 如确需新增第三方 crate，必须先在任务 `design.md` 中说明必要性与对 WASM 体积的影响，再更新本规范。

---

## 3. `plugin.toml` 最小权限契约

| 级别 | 允许声明的 Capability | 说明 |
| :--- | :--- | :--- |
| `required` | `project.read`、`storage`、`process:adb` | 插件最小可用集合，不得随意扩大 |
| `optional` | `process:scrcpy`、`process:gradle`、`process:emulator`、`project.write` | 按需触发权限确认；被用户拒绝时优雅降级 |
| **严禁申请** | `process:sh`、`process:bash`、`process:cmd`、`process:powershell` | 违反最小权限与上架安全政策，绝对禁止 |

- M0 实测约束（OpenIDEA `v0.1.55` / API 1.18，`openidea-plugin check` 强制门禁）：
  - **Command ID 必须全小写**：`[[contributes.commands]]` 的 `id` 仅允许 `[a-z0-9][a-z0-9._-]*`（最长 64），**严禁驼峰命名**（如须用 `adb.quick-menu`、`wifi.connect-usb`，不可用 `adb.quickMenu`）。
  - **Settings 声明**：使用 `[contributes.settings]` 指向 `schema = "settings.schema.json"`（或 `[[contributes.settings.pages]]`），Rust 侧通过 `host::setting*` 读取。
  - **`.apk` 右键安装入口**：使用 `[[contributes.menus]]`（`menu = "projectView.context"`、`command = "apk.install"`）配合 `ctx.selected_paths()`（OpenIDEA v0.1.55 客户端无 `resourceExtname` 上下文键，命令侧校验 `.apk` 后缀并在未选中 `.apk` 时退回 `host::pick_file`），**不可**使用 `FileActions`（`FileActions` 仅用于编辑器 Quick Fix Code Action）。
  - **插件私有目录**：默认截屏/临时文件优先写入 `host::fs::plugin_dir()`（`0700` 权限，无需 `fs.*` 或 `project.write` 授权，且 `host::open_location` 可直接打开其内文件）。
  - **禁止提交私钥**：严禁在仓库中提交发布者私钥文件（如 `publisher.key`）。

---

## 4. `host::storage` 键 Schema 与 LRU 上限（`src/state.rs`）

所有持久化键必须集中定义在 `src/state.rs`，禁止在其他模块散落硬编码键名：

| Storage Key | 作用域 | 数据格式与约束 |
| :--- | :--- | :--- |
| `android.active_device` | 全局 | 上次选中的设备 `serial` 字符串 |
| `android.target_override` | 项目级 | JSON 序列化的 `AppTargetOverride` |
| `android.recent_wifi` | 全局 | JSON 数组，去重 LRU，上限 **8** 条 |
| `android.recent_deeplinks` | 项目级 | JSON 数组，去重 LRU，上限 **10** 条 |
| `android.scrcpy_opts` | 全局 | JSON 序列化的 `ScrcpyOptions` |

- **项目级键隔离契约（Phase 2 落地）**：OpenIDEA `host::storage` 为插件全局 KV 存储，不会按项目自动分桶。项目级键（`android.target_override`、`android.recent_deeplinks`）必须经 `state::scoped_project_key(base_key, project_root)` 规范化路径（`\` → `/`、去尾 `/`）并附加 64-bit FNV-1a 十六进制后缀（`{base}.{hash:016x}`）；无打开项目时回退裸键。
- **构建与 `MockHost` 实测约束（Phase 2 落地）**：
  - `openidea-plugin build` 默认即构建 `wasm32-wasip2` Release 产物，**不接受 `--release` 参数**（传入会报 `unknown option --release`）。
  - 宿主适配层（`state.rs`、`adb/*`、`runner/*`、`lib.rs`）可在原生 `cargo test` 中使用 `openidea_plugin::mock::MockHost` 测试；注意 `MockHost::install()` 默认不包含 `process:*` 能力，涉及外部命令的用例必须显式调用 `.with_capabilities(&[..., "process:adb"])`。

---

## 5. Settings 配置项命名规范

全局与 `.openidea/settings.toml` 项目级覆盖统一使用 `android.*` 命名空间：
- `android.defaultPackageName` / `android.defaultLaunchActivity`
- `android.gradleMode`（`"auto" | "gradle" | "gradlew" | "terminal"`；**M0 S-02 实测锁定默认策略为 `"gradle"`**，通过 `optional:process:gradle` 执行；OpenIDEA `Capability::from_str` 显式拒绝 `process:./gradlew` 相对路径）
- `android.scrcpy.{maxSize, bitRate, turnScreenOff, alwaysOnTop, stayAwake}`
- `android.logcat.{defaultLevel, maxLines}`
- `android.screenshotDir`（空字符串表示临时目录；填项目相对路径时需检查 `optional:project.write`）
