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
│   │   ├── mod.rs                  # AndroidProject 聚合扫描与源码路径探测
│   │   ├── gradle.rs               # 单遍注释剥离 + Groovy/KTS 块级词法解析
│   │   └── manifest.rs             # quick-xml 流式解析 Launcher Activity 与权限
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

- M0 阶段新增或调整 `plugin.toml` 字段（如 `settings`、`fileActions`、`events`）必须以 `openidea-plugin check` 实测通过为准。
- 禁止在仓库中提交发布者私钥文件（如 `publisher.key`）。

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

---

## 5. Settings 配置项命名规范

全局与 `.openidea/settings.toml` 项目级覆盖统一使用 `android.*` 命名空间：
- `android.defaultPackageName` / `android.defaultLaunchActivity`
- `android.gradleMode`（`"auto" | "gradle" | "gradlew" | "terminal"`）
- `android.scrcpy.{maxSize, bitRate, turnScreenOff, alwaysOnTop, stayAwake}`
- `android.logcat.{defaultLevel, maxLines}`
- `android.screenshotDir`（空字符串表示临时目录；填项目相对路径时需检查 `optional:project.write`）
