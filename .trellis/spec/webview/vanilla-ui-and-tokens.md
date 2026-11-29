# Vanilla WebView UI, Visual Baseline & Theme Tokens

> 源文档依据：[android_otoolkit_plan.md](../../../android_otoolkit_plan.md) 第 1.3、5.5、6.2 节。
> 锁定视觉样板：[docs/ui-prototype.html](../../../docs/ui-prototype.html)（零依赖可离线打开，暗/亮双主题对照）。

---

## 1. 视觉风格基线（已锁定）

融合 **JetBrains Islands New UI + Tango ADB / ADB Pro + Android Studio New Logcat / BetterLogcat**：

- **克制的中性层次**：低饱和中性底色 + 岛屿圆角（`10px` 面板、`7px–8px` 控件/卡片、`5px` 徽章）+ `1px` 极细边框（`var(--border)` / `var(--border-subtle)`）。
- **单色线性图标规范**：统一使用 `1.5px–1.8px` 描边单色内联 SVG 图标，**禁止**在 WebView 工具栏、按钮、徽章中混用杂乱的彩色 Emoji。
- **语义色收敛**：仅在关键状态位使用语义色——在线绿、未授权/警告橙、错误/销毁红、项目源码链接与焦点强调蓝；普通日志正文始终使用主文本色。
- **等宽数字对齐**：时间、PID、计数器、序列号统一采用等宽字体 + `font-variant-numeric: tabular-nums`。

---

## 2. 零打包文件结构（`web/logcat/`）

```text
web/logcat/
├── index.html      # 语义化布局：单行工具栏 + 虚拟滚动主视口
├── app.js          # 状态管理、RingBuffer、threadtime 解析、组合过滤、window.openidea 桥接
└── style.css       # OpenIDEA CSS Design Tokens 绑定与日志级别语义色
```

**禁止事项**：
- 禁止引入 `package.json`、打包器（Vite/Webpack/esbuild）或 UI 框架（React/Vue/Tailwind）。
- 禁止外链在线字体或远程 CDN 脚本（插件须支持完全离线运行）。

---

## 3. 顶部单行工具栏与日志行视觉结构

### 单行工具栏（对标 Android Studio New Logcat）
1. 标题与当前可见条数徽章
2. `package:mine`（含 PID 提示）药丸开关
3. 统一结构化查询框（支持 `tag:` / `-tag:` / `level:` / `pid:` / `/regex/` / 关键词），框内右侧内嵌 `Cc`（区分大小写）切换按钮
4. 快捷最低级别 Chip（`V+` / `D+` / `W+` / `E`）
5. 工具图标组：暂停自动滚动、清屏 / 清设备缓存（`logcat -c`）、导出 `.log`

### 日志行与虚拟滚动（对标 BetterLogcat）
- 固定行高（`20px–24px`，全表等高便于 O(1) 虚拟滚动定位），仅渲染「可视区 + 上下 20 行缓冲」。
- 行内布局从左到右：
  1. **`3px` 左侧级别竖条**（`bar-V/D/I/W/E`）
  2. 等宽时间戳（续行留空）
  3. 紧凑单字母级别徽章（`V`/`D`/`I`/`W`/`E`，柔和半透明底 + 细边框）
  4. 定宽截断 Tag（对应级别色）
  5. 消息正文（`E`/`W` 整行叠极浅语义底色增强扫描效率）
- **堆栈视觉分层**：
  - 属于当前项目包名的源码行：使用链接强调色 + 点状下划线 + `↗` 提示可点击跳转；
  - 系统/三方框架堆栈行：降灰弱化（`var(--fg-muted)`）。
- **XSS 防护**：所有日志文本一律使用 `textContent` 写入，**严禁把原始日志直接拼入 `innerHTML`**。

---

## 4. OpenIDEA CSS Design Tokens 绑定（M0 实测确认，API 1.18）

OpenIDEA 在沙箱 WebView 根节点自动注入 `data-theme="light|dark"`、`openidea.theme`（`{ dark, vars }`）、`openidea.onThemeChange(fn)` 与以下标准 CSS 变量（所有样式必须引用这些官方变量并提供 fallback）：
- **背景层次**：`--openidea-bg`、`--openidea-bg-elevated`、`--openidea-bg-hover`、`--openidea-bg-selected`、`--openidea-bg-input`
- **文本与边框**：`--openidea-fg`、`--openidea-fg-strong`、`--openidea-fg-muted`、`--openidea-border`、`--openidea-focus-ring`、`--openidea-link`
- **强调与状态色**：`--openidea-accent`、`--openidea-fg-on-accent`、`--openidea-danger`、`--openidea-warning`、`--openidea-success`、`--openidea-info`
- **字体与字号**：`--openidea-font-ui`、`--openidea-font-mono`、`--openidea-font-size`
- **日志级别色标（`V` / `D` / `I` / `W` / `E` / `F`）**：基于 `data-theme="light|dark"` 分别为亮/暗及第三方主题提供高对比度语义色。

> **开发调试 Gotcha（M0 实测）**：底部 Tool Window 点 `—` 最小化不会卸载 WebView `<iframe>`，且仅对 linked 插件点 `Reload` 时 WebKit 可能保留旧缓存的 `web/` HTML。修改 `web/` 前端资源后须先 **Disable → Enable** 插件或重启 OpenIDEA 才可确保加载新版页面。

---

## 5. Custom Editors 与 `window.openidea.document` 桥接（M4 Step 5.1 实测确认，API 1.18）

1. **`[[contributes.customEditors]]` 路径规则**（`crates/ide-host/src/plugins/ui_points.rs:841-877`）：
   - `patterns` **仅支持文件名通配符**（禁止 `/` 或 `\` 目录分隔符，例如 `ic_*.xml`、`*.xml`）。
   - `priority = "default"` + `layout = "split"` 才自动包裹原生文本编辑器提供三态分屏（Editor / Split / Preview）；`priority = "option"` 仅出现在右键 `Open With` 中并以独立 Tab 打开。
   - 多个 Custom Editor 可共享同一 `web = "web/vector/index.html"` 入口（区分不同 `id`）。
2. **原生文档与文件桥接**（`src/features/plugins/views/frame-bridge.js`）：
   - `window.openidea.document.get()` → `{ version, text, readOnly, name }`
   - `window.openidea.document.onChange(({ version, text }) => ...)` → 文本编辑器击键实时同步，无需往返 WASM
   - `window.openidea.document.replace(version, newText)` → 直接写入共享缓冲区并保留原生 Undo/Redo/Save 生命周期（遇 `stale` 错误时重新 `get()` 再试）
   - `window.openidea.openFile({ filters })` 与 `window.openidea.saveFile({ name, data, filters })` → 沙箱内原生导入/导出对话框
3. **SVG 安全渲染红线**：
   - `web/vector/` 解析任意用户 XML 时必须通过 `DOMParser(..., "application/xml")` 解析为结构化 IR，再仅用白名单标签的 `document.createElementNS("http://www.w3.org/2000/svg", ...)` 构造预览 DOM，严禁将外部 XML/SVG 字符串注入 `innerHTML`。
