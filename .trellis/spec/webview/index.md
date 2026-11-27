# WebView Development Guidelines (`webview`)

> 适用于 M3 阶段上线的持久增强版 Logcat WebView（`web/logcat/`）。
> M1–M2 阶段不引入前端代码与前端构建工具链；进入 M3 时严格遵循本目录规范。
> 权威工程设计来源：[android_otoolkit_plan.md](../../../android_otoolkit_plan.md) 第 1.3、5.5 节；已锁定视觉原型：[docs/ui-prototype.html](../../../docs/ui-prototype.html)。

---

## Pre-Development Checklist

- [ ] **零打包原生实现**：`web/logcat/` 仅包含纯 Vanilla `index.html`、`app.js`、`style.css`，严禁引入 React / Vite / Webpack / npm 依赖。
- [ ] **视觉基线对齐**：严格对齐 [docs/ui-prototype.html](../../../docs/ui-prototype.html)（JetBrains Islands 分层、单色线性 SVG 图标、禁杂乱 Emoji、`3px` 级别色条、项目堆栈高亮/系统堆栈降灰）。
- [ ] **主题令牌一致**：所有背景、前景、边框色引用 OpenIDEA CSS Design Tokens，不写死亮/暗主题背景色。
- [ ] **高频流不卡顿**：日志输出 `> 1,000 行/秒` 时必须通过 `RingBuffer(10000)` + `100ms` 批量节流 + 固定行高虚拟滚动保持 60fps。
- [ ] **消息契约同步**：修改 `HostToWebMsg` / `WebToHostMsg` 字段时必须同步更新 Rust 侧 `src/views/logcat_bridge.rs`。
- [ ] **进程零泄漏**：页面销毁/卸载或切换设备时必须释放旧 `pty-spawn` 会话。

---

## Guidelines Index

| 文档 | 覆盖范围 | 何时必读 |
| :--- | :--- | :--- |
| [Vanilla UI & Theme Tokens](./vanilla-ui-and-tokens.md) | 零打包目录、工具栏布局、OpenIDEA CSS Design Tokens、虚拟滚动结构 | 编写或修改 `web/logcat/` 页面结构与样式时 |
| [Streaming & Bridge Protocol](./streaming-and-protocol.md) | 环形缓冲、跨 chunk 行拼接、堆栈续行继承、组合过滤语法、WASM ↔ WebView JSON 协议 | 编写或修改日志解析、过滤、消息桥接或源码跳转时 |

---

## Quality Check

1. **零外部打包依赖**：确认 `web/logcat/` 可直接被 OpenIDEA WebView 加载，无第三方 CDN 或构建步骤。
2. **主题切换检查**：在亮色、暗色及第三方主题（如 Catppuccin）下核对日志级别色标可读性与对比度。
3. **压测检查**：连续高频日志输出 30 秒无卡顿掉帧、内存受 `maxLines`（默认 `10000`）上限约束。
4. **安全渲染**：日志内容一律使用 `textContent`（禁止用未转义 `innerHTML` 渲染设备日志），防止日志文本触发 XSS。
5. **堆栈跳转**：验证 Java/Kotlin 源码行（含内部类 `$` / Lambda 后缀）点击跳转准确率。
