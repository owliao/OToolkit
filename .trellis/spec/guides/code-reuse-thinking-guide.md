# Code Reuse Thinking Guide

> 避免多处散落相似逻辑导致后续修复遗漏。本项目中以下能力必须保持**唯一事实来源（Single Source of Truth）**。

---

## 1. 项目内必须复用的唯一入口

| 能力 | 唯一归属模块 | 禁止行为 |
| :--- | :--- | :--- |
| 活动设备自动解析 | `resolve_active_device()` | 在各命令处理器里重复写「0 台 / 1 台 / ≥2 台」判断分支 |
| 输入白名单校验与 POSIX 转义 | `src/validation.rs` | 在 `adb/actions.rs` 或 `runner/` 里临时手写字符过滤或单引号拼接 |
| ADB 命令执行与 stderr 诊断 | `src/adb/mod.rs` + `src/error.rs` | 在业务动作里各自匹配 `INSTALL_FAILED_*` 或 `unauthorized` 字符串 |
| `host::storage` 键名与 LRU 逻辑 | `src/state.rs` | 在其他模块硬编码 `"android.active_device"` 等键名或重写截断逻辑 |
| `Body::Tree` 节点 Key 构造与解析 | `src/views/device_tree.rs` | 在 `render()` 与 `handle()` 中各自手写 `format!("dev_act:{serial}:...")` |
| Gradle 注释剥离与块扫描工具 | `src/project/gradle.rs` | 为 `settings.gradle` 和 `build.gradle` 各写一套注释剥离状态机 |

---

## 2. 修改前的黄金习惯

修改任何常量、Key 前缀、Command ID、Setting Key 或错误文案前，先搜索全局引用：

```bash
grep -rn "<symbol_or_key>" plugin.toml src/ web/ tests/
```

当相同模式出现第 3 次（或跨 2 个以上模块出现）时，优先提取到对应唯一归属模块，而不是复制粘贴。
