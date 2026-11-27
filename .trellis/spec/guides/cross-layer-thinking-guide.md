# Cross-Layer Thinking Guide

> OToolkit 多数隐蔽 Bug 出现在「清单 ↔ Rust WASM ↔ 宿主 API ↔ 外部 CLI ↔ WebView」的层边界上。改动跨越任一边界前，先核对下表。

---

## 1. 本项目五大跨层边界

| 边界 | 数据/契约载体 | 常见错漏 |
| :--- | :--- | :--- |
| **`plugin.toml` ↔ `src/lib.rs`** | Command ID、View ID、Capabilities、Settings Key | 清单新增/改名命令但 `run_command` 未分发；调用 `scrcpy`/`gradle`/`project.write` 却忘在 `optional` 声明 |
| **`views/device_tree.rs` 渲染 ↔ 事件分发** | `TreeItem` Key（`dev_act:<serial>:<act>` 等） | `render()` 与 `handle(ViewEvent::Activate)` 各自手拼字符串，改一边漏另一边 |
| **`models.rs` ↔ `state.rs`（`host::storage`）** | `PersistedState` JSON + 5 个 Storage Key | 新增字段未加 `#[serde(default)]` 导致旧版本本地缓存反序列化失败 |
| **`runner/gradle_run.rs` ↔ OpenIDEA Run 宿主** | `start_run` 返回的 `run_id` ↔ `on_event(run-exited)` | 未校验 `pending_deploys[module_path].run_id` 导致旧编译退出误触发装包 |
| **WASM (`logcat_bridge.rs`) ↔ WebView (`web/logcat/app.js`)** | `HostToWebMsg` / `WebToHostMsg` JSON | 两端 `type` 或字段命名（camelCase vs snake_case）不一致 |

---

## 2. 跨层改动核对清单

### 新增/修改命令或设置时
- [ ] `plugin.toml` 声明与 `src/lib.rs` 分发 ID 完全一致
- [ ] 前置校验链齐全（Trusted → ADB/Capability → `resolve_active_device()` → 包名）
- [ ] 判断耗时归类：短操作同步 / 中耗时 `tasks::begin` / 长驻进程 `open_terminal`
- [ ] 若改动涉及 `Body::Tree` 入口，同步检查 `device_tree.rs` 的 Key 构造与解析函数

### 修改持久化结构（`PersistedState` / `AppTargetOverride` / `ScrcpyOptions`）时
- [ ] 新字段必须带 `#[serde(default)]`，保证平滑兼容已有 `host::storage` 数据
- [ ] LRU 列表（`recent_wifi` 上限 8、`recent_deeplinks` 上限 10）保持去重与截断在 `state.rs` 单点维护

### 修改 WASM ↔ WebView 协议时
- [ ] Rust 结构体明确标注 `#[serde(tag = "type", rename_all = "camelCase")]` 与前端 TS 契约一致
- [ ] 先查全局引用，确认发送端与接收端所有分支同步更新
