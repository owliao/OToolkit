# Logcat Streaming Engine & WASM Bridge Protocol

> 源文档依据：[android_otoolkit_plan.md](../../../android_otoolkit_plan.md) 第 5.5 节。

---

## 1. 高吞吐流式解析、PTY 背压与环形缓冲（`web/logcat/app.js`，M0 S-04 实测锁定）

1. **OpenIDEA PTY 256 KiB 背压契约（CRITICAL）**：
   - OpenIDEA Web Frame PTY（`ptyBridge.ts`）最多只允许 **1 个未确认输出分片**，且累计未确认输出上限为 **256 Ki UTF-16 码元**；超出即触发 `PTY output limit exceeded` 并强杀会话。
   - **必须限制初始历史爆发量**：`ProcessLog` 与 WebView `pty-spawn` 启动 `adb logcat` 时**必须携带 `-T <N>`**（推荐 `-T 100` ~ `-T 200`，约 14–28 KB），严禁不带 `-T` 直接运行（Android 模拟器历史缓冲常达 10 MB+，会瞬间冲爆 256 KiB 上限）。
   - **立即回发 `pty-ack`**：收到 `{ op: "pty-data", sessionId, data, sequence }` 时，**第一行即回发 `{ op: "pty-ack", sessionId, sequence }`**，再做字符串拆分与缓冲写入。
   - **单调 `sessionId` 与清理**：每次 `pty-spawn` 递增 `sessionId`（如 `otoolkit-logcat-<n>`），切换设备、点击停止及 `beforeunload` 时发送 `pty-kill`；M0 S-04 实测停止/关闭后 `ps` 零残留 `adb logcat` 进程。
2. **跨 Chunk 断行缓冲**：
   - `pty-data` 可能在任意字节处切分文本；必须维护 `incompleteLineBuffer`，仅对完整换行切分出的行执行解析，末尾残余片段留待下一次 chunk 拼接。
   - 统一剥离 `\r` 兼容 Windows CRLF。
3. **`threadtime` 行解析与堆栈续行继承**：
   - 匹配 `adb logcat -v threadtime` 输出，拆分为 `(time, pid, tid, level, tag, msg)`。
   - 不匹配 `threadtime` 头的续行（如 Java/Kotlin Exception StackTrace）必须**继承上一条日志的 `pid`、`level`、`tag`**，并标记 `isContinuation: true`，确保按 Tag 或级别过滤时完整保留崩溃堆栈。
4. **定长环形缓冲与批量节流**：
   - 使用固定容量 `RingBuffer(maxLines = 10000)`（受 `android.logcat.maxLines` 配置控制），写满覆写最旧条目。
   - 新数据到达仅写缓冲并置 `dirty = true`，由 `setInterval(..., 100)` 批量重算可见过滤索引并触发虚拟列表局部重绘，禁止逐行重绘 DOM。

---

## 2. 组合过滤语法

查询框按空格拆分词项（词项间为 **AND** 逻辑），支持以下语法：
- `tag:OkHttp` — 正向 Tag 包含
- `-tag:Choreographer` — 反向排除噪声 Tag
- `level:W` — 最低日志级别（序关系 `V < D < I < W < E < F`）
- `pid:12345` — 按进程号匹配
- `/NullPointer|IllegalState/` — 正则匹配消息体（非法正则需捕获异常并给出轻量错误态，不得崩溃）
- 普通关键词 — 大小写不敏感子串匹配

---

## 3. WASM ↔ WebView JSON 协议（单源契约）

`web/logcat/app.js` 与 `src/views/logcat_bridge.rs` 必须严格对齐以下消息结构，新增/修改字段须双端同步：

```typescript
// WASM -> WebView (host::post_view_message)
type LogcatDeviceOption = { serial: string; name: string; transport: string; online: boolean };

type HostToWebMsg =
  | {
      type: "context";
      serial?: string;
      model?: string;
      packageName?: string;
      pid?: string;
      namespace?: string;
      maxLines: number;
      defaultLevel: "V" | "D" | "I" | "W" | "E";
      devices: LogcatDeviceOption[];
      statusMessage?: string;
    }
  | { type: "clearConfirmed"; serial: string }
  | { type: "sourceResolved"; ok: boolean; message?: string; path?: string; line?: number }
  | { type: "notice"; level: "info" | "warn" | "error"; message: string };

// WebView -> WASM (window.openidea.postMessage)
type WebToHostMsg =
  | { type: "ready" }
  | { type: "refreshContext" }
  | { type: "switchDevice"; serial: string }
  | { type: "refreshPid"; serial?: string; packageName?: string }
  | { type: "startApp"; serial?: string; packageName?: string }
  | { type: "clearDeviceLogcat"; serial?: string }
  | { type: "jumpToSource"; className: string; fileName: string; line: number };
```

- WebView 初始化完成后发送 `{ type: "ready" }`，由 WASM 侧回推当前 `{ type: "context", ... }`。
- 切换设备或关闭面板前，务必清理已有 `pty-spawn` 进程，避免残留 `adb logcat`。

---

## 4. 堆栈源码定位协作约定

- WebView 识别堆栈行中的 `(className, fileName, line)` 并发送 `jumpToSource`。
- WASM 侧（`src/project/mod.rs` / `src/views/logcat_bridge.rs`）按序定位：
  1. 剥离内部类/Lambda 后缀：`com.example.ui.MainActivity$onCreate$1` → `com.example.ui.MainActivity`；
  2. 提取包目录 `com/example/ui`；
  3. 遍历项目所有模块探测 `<module>/src/main/kotlin/<pkg_dir>/<fileName>`、`<module>/src/main/java/<pkg_dir>/<fileName>` 及 Flavor 源码集 `<module>/src/<flavor>/...`；
  4. 找到则打开文件定位到 `line`；未找到返回 `sourceResolved { ok: false, message }` 提示属于外部依赖库源码。
