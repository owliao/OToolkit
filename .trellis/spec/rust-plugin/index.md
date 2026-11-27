# Rust Plugin Development Guidelines (`rust-plugin`)

> 适用于 OpenIDEA Android OToolkit 的核心 Rust → WASM 插件代码（`plugin.toml`、`Cargo.toml`、`src/**`、`tests/**`）。
> 权威工程设计来源：[android_otoolkit_plan.md](../../../android_otoolkit_plan.md)。

---

## Pre-Development Checklist

编码前必须确认以下硬红线：

- [ ] **零阻塞 UI**：`Views::render()` 仅读内存状态，耗时 `< 5ms`，严禁在 `render()` 内执行外部 CLI 或阻塞 I/O。
- [ ] **权限最小化**：仅 `project.read`、`storage`、`process:adb` 为 `required`；其余外部命令与写盘均为 `optional`；严禁申请 `process:sh`/`bash`/`cmd`。
- [ ] **安全校验**：所有进入 `adb` / `adb shell` 的动态参数均经 `src/validation.rs` 白名单校验，设备端 `sh` 参数必须经 `shell_escape_posix` 转义。
- [ ] **轻量依赖**：仅使用 `openidea-plugin`、`serde`、`serde_json`、`quick-xml`；禁止引入 `regex` 等重型 crate。
- [ ] **容错兜底**：任何静态解析失败都必须允许用户通过 `AppTargetOverride` 手动覆盖，不得阻断核心调试流程。

---

## Guidelines Index

| 文档 | 覆盖范围 | 何时必读 |
| :--- | :--- | :--- |
| [Directory Structure & Manifest](./directory-structure.md) | 目录职责、依赖红线、`plugin.toml` 最小权限、`host::storage` 键规范 | 新增文件、依赖、权限、设置或持久化键时 |
| [WASM Runtime & UI](./wasm-runtime-and-ui.md) | 零阻塞渲染、WASM 回收冷启动、超时托管、`Body::Tree` Key 路由、设备自动解析、部署防重入 | 改动 `lib.rs`、`views/`、`runner/` 或任何命令交互时 |
| [Security & ADB](./security-and-adb.md) | 双防线防注入、参数校验、`adb devices -l` / `ip route` 解析、二进制安全截屏、进程零泄漏 | 改动 `validation.rs` 或 `adb/` 下任何外部命令时 |
| [Error Handling](./error-handling.md) | `OToolkitError`、`RecoveryAction`、ADB stderr 智能恢复、环境缺失与权限拒绝降级 | 新增错误分支、错误提示或恢复交互时 |
| [Parsers & Testing](./parsers-and-testing.md) | Gradle 注释剥离与块词法扫描、`quick-xml` Manifest 解析、APK 定位、Fixtures 单测门禁 | 改动 `project/`、`runner/gradle_run.rs` 或 `tests/` 时 |

---

## Quality Check

提交前或任务收尾（Phase 2.2 最终全量检查）必须逐项验证：

1. **单元测试与 Fixtures**：`cargo test` 全绿（覆盖 `adb_parse_tests`、`project_parse_tests`、`validation_tests`）。
2. **插件静态检查**：`openidea-plugin check` 零警告；`plugin.toml` 声明的 commands / views / capabilities 与 Rust 导出一致。
3. **安全审计**：确认无 `process:sh`/`bash`/`cmd` 申请，无未校验的 `serial` / `package` / `deep_link` 透传，无直接拼接设备端 shell 字符串。
4. **渲染与生命周期审计**：确认 `Views::render()` 无外部进程调用，长耗时动作包裹 `tasks::begin` 或由 Terminal / Run 托管，无僵尸进程泄漏路径。
5. **跨平台检查**：解析逻辑统一 `.trim()` 兼容 `\r\n`，项目内路径统一 `/` 规范化。
