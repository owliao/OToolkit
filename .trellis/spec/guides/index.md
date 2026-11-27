# Thinking Guides (`guides`)

> 在跨模块、跨平台或复用抽象设计前先看这里，把「没想到」的隐患消解在编码之前。

---

## Available Guides

| Guide | 适用场景 |
| :--- | :--- |
| [Cross-Layer Thinking Guide](./cross-layer-thinking-guide.md) | 改动涉及 `plugin.toml`、Rust 路由、`host::storage`、Gradle 运行事件或 WASM ↔ WebView 消息桥接时 |
| [Cross-Platform Thinking Guide](./cross-platform-thinking-guide.md) | 改动涉及外部 CLI 路径、换行符、路径分隔符、设备权限或 `openidea-server` 远程开发时 |
| [Code Reuse Thinking Guide](./code-reuse-thinking-guide.md) | 编写新的校验函数、ADB 封装、错误映射、树节点 Key 或存储键读写前 |

---

## Quick Reference: Thinking Triggers

### 触发 Cross-Layer 检查
- [ ] 新增或重命名了 Command ID、View ID、Setting Key 或 Capability
- [ ] 新增或改动了 `Body::Tree` 的节点 Key 前缀或子动作
- [ ] 修改了 `PersistedState` 或 `host::storage` 的序列化字段
- [ ] 改动了 `pending_deploys` / `run-exited` 部署流水线
- [ ] 新增或修改了 `HostToWebMsg` / `WebToHostMsg` JSON 字段

→ 阅读 [Cross-Layer Thinking Guide](./cross-layer-thinking-guide.md)

### 触发 Cross-Platform 检查
- [ ] 解析 `adb` / `gradle` / `ip route` 等外部命令输出
- [ ] 拼接或比较项目内路径、APK 路径、截屏保存路径
- [ ] 展示环境缺失引导或处理 `scrcpy` / `adb` 远程运行场景

→ 阅读 [Cross-Platform Thinking Guide](./cross-platform-thinking-guide.md)

### 触发 Code Reuse 检查
- [ ] 准备写新的设备选择逻辑（已有统一 `resolve_active_device()`）
- [ ] 准备写新的输入校验或字符串转义（必须归口 `src/validation.rs`）
- [ ] 准备解析 `adb` 错误字符串（必须归口 `src/error.rs`）
- [ ] 准备修改任何常量、Key 前缀或 Storage Key（改前先全局 `grep`）

→ 阅读 [Code Reuse Thinking Guide](./code-reuse-thinking-guide.md)
