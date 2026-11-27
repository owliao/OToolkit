# Vanilla WebView UI & Theme Tokens

> 源文档依据：[android_otoolkit_plan.md](../../../android_otoolkit_plan.md) 第 1.3、5.5、6.2 节。

---

## 1. 零打包文件结构（`web/logcat/`）

```text
web/logcat/
├── index.html      # 语义化布局：顶部工具栏 + 虚拟滚动主视口
├── app.js          # 状态管理、RingBuffer、threadtime 解析、组合过滤、window.openidea 桥接
└── style.css       # OpenIDEA CSS Design Tokens 绑定与日志级别语义色
```

**禁止事项**：
- 禁止引入 `package.json`、打包器（Vite/Webpack/esbuild）或 UI 框架（React/Vue/Tailwind）。
- 禁止外链在线字体或远程 CDN 脚本（插件须支持完全离线运行）。

---

## 2. 顶部工具栏与主体布局

顶部工具栏固定包含：
1. 设备标签（展示 `model` / `serial`）
2. 包名 / PID 过滤开关
3. 日志级别下拉（`V` / `D` / `I` / `W` / `E`）
4. 组合查询输入框
5. 暂停自动滚动开关
6. 清屏（仅清本地缓冲）
7. 清设备缓存（向 WASM 发送 `clearDeviceLogcat` 触发 `logcat -c`）
8. 导出 `.log`

主体日志区约束：
- 等宽字体 + **固定行高 `20px`**（便于 O(1) 虚拟滚动定位，不动态测量 DOM 行高）。
- 虚拟滚动仅渲染「可视区 + 上下 20 行缓冲」DOM 节点，禁止把 10,000 行全部挂载到 DOM。
- 所有日志文本必须用 `textContent` 写入（源码堆栈行可拆分安全文本节点 + 可点击 `<span>`/`<button>`），**严禁把原始日志直接拼入 `innerHTML`**。

---

## 3. OpenIDEA CSS Design Tokens 绑定

基础界面色必须引用宿主注入的 CSS 变量：
- 编辑器/日志区背景：`var(--bg-editor)`
- 工具栏背景：`var(--bg-toolbar)`
- 主文本：`var(--fg-primary)`
- 弱化/元数据文本：`var(--fg-muted)`
- 分割线与边框：`var(--border-subtle)`

日志级别色标（`V` / `D` / `I` / `W` / `E` / `F`）：
- 分别为亮色主题与暗色主题提供高对比度语义色，确保在默认亮/暗及第三方主题下均清晰可辨。
