/*
 * OpenIDEA Android OToolkit — Persistent WebView Logcat Engine (Zero-Bundler Vanilla JS)
 *
 * Critical OpenIDEA PTY backpressure contract (M0 S-04 / ptyBridge.ts):
 * - Always spawn `adb logcat` with `-T 200` so historical burst stays well below 256 KiB.
 * - Immediately send `pty-ack` on the FIRST line of every `pty-data` handler.
 * - Render all device log strings exclusively via `textContent` (never raw HTML markup injection).
 */
(function (root) {
  "use strict";

  const LEVEL_ORDER = Object.freeze({ V: 0, D: 1, I: 2, W: 3, E: 4, F: 5 });
  const THREADTIME_RE =
    /^(\d{2}-\d{2}\s+(\d{2}:\d{2}:\d{2}\.\d{3}))\s+(\d+)\s+(\d+)\s+([VDIWEFA])\s+(.*?)\s*:\s?(.*)$/;
  const STACK_FRAME_RE =
    /^\s*at\s+([A-Za-z0-9_.$]+)\.[A-Za-z0-9_<>$]+\(([A-Za-z0-9_$-]+\.(?:kt|java)):(\d+)\)/;
  const SYSTEM_PREFIXES = [
    "android.",
    "androidx.",
    "java.",
    "javax.",
    "kotlin.",
    "kotlinx.",
    "dalvik.",
    "sun.",
    "com.android.",
    "com.google.android.",
    "org.chromium.",
  ];

  const ROW_HEIGHT = 24;
  const OVERSCAN = 20;
  const RENDER_INTERVAL_MS = 100;

  /** Fixed-capacity ring buffer with O(1) push and O(1) indexed lookup. */
  class RingBuffer {
    constructor(capacity) {
      this.capacity = Math.max(100, Number(capacity) || 10000);
      this._buf = new Array(this.capacity);
      this._head = 0;
      this._size = 0;
    }

    get length() {
      return this._size;
    }

    push(item) {
      if (this._size < this.capacity) {
        this._buf[(this._head + this._size) % this.capacity] = item;
        this._size += 1;
      } else {
        this._buf[this._head] = item;
        this._head = (this._head + 1) % this.capacity;
      }
    }

    get(index) {
      if (index < 0 || index >= this._size) return undefined;
      return this._buf[(this._head + index) % this.capacity];
    }

    clear() {
      this._buf = new Array(this.capacity);
      this._head = 0;
      this._size = 0;
    }

    resize(newCapacity) {
      const cap = Math.max(100, Number(newCapacity) || 10000);
      if (cap === this.capacity) return;
      const keep = Math.min(this._size, cap);
      const start = this._size - keep;
      const next = new Array(cap);
      for (let i = 0; i < keep; i += 1) {
        next[i] = this.get(start + i);
      }
      this.capacity = cap;
      this._buf = next;
      this._head = 0;
      this._size = keep;
    }
  }

  /** Extracts `(className, fileName, line)` from a Java/Kotlin stacktrace line, or `null`. */
  function extractStackFrame(msg) {
    if (!msg || msg.indexOf("at ") === -1) return null;
    const m = STACK_FRAME_RE.exec(msg);
    if (!m) return null;
    const line = parseInt(m[3], 10);
    if (!Number.isFinite(line) || line <= 0) return null;
    return { className: m[1], fileName: m[2], line };
  }

  /** Derives root package prefix (e.g. `com.owliao.m0sample.debug` -> `com.owliao.m0sample.`). */
  function deriveProjectPrefixes(namespace, packageName) {
    const prefixes = [];
    const add = (raw) => {
      if (!raw || typeof raw !== "string") return;
      let cleaned = raw.trim();
      if (!cleaned) return;
      // Strip common buildType suffix if present.
      cleaned = cleaned.replace(/\.(debug|release|staging|beta|dev|qa)$/i, "");
      if (cleaned && !prefixes.includes(cleaned + ".")) {
        prefixes.push(cleaned + ".");
      }
      const parts = cleaned.split(".");
      if (parts.length >= 3) {
        const root3 = parts.slice(0, 3).join(".") + ".";
        if (!prefixes.includes(root3)) prefixes.push(root3);
      }
    };
    add(namespace);
    add(packageName);
    return prefixes;
  }

  /** Returns `true` when `className` looks like a user workspace source frame (not Android/JVM). */
  function isOwnSourceClass(className, namespace, packageName) {
    if (!className) return false;
    for (let i = 0; i < SYSTEM_PREFIXES.length; i += 1) {
      if (className.startsWith(SYSTEM_PREFIXES[i])) return false;
    }
    const prefixes = deriveProjectPrefixes(namespace, packageName);
    if (prefixes.length === 0) return true;
    for (let i = 0; i < prefixes.length; i += 1) {
      if (className.startsWith(prefixes[i])) return true;
    }
    return false;
  }

  /**
   * Parses a single `adb logcat -v threadtime` line.
   * Continuation lines inherit `pid`, `level`, and `tag` from `lastEntry`.
   */
  function parseLogcatLine(rawLine, lastEntry) {
    const line = rawLine.replace(/\r$/, "");
    if (line.length === 0) return null;

    if (line.startsWith("--------- ")) {
      return {
        raw: line,
        time: "",
        pid: "",
        tid: "",
        level: "I",
        tag: "logcat",
        msg: line,
        isContinuation: false,
        isBanner: true,
        stackFrame: null,
      };
    }

    const m = THREADTIME_RE.exec(line);
    if (m) {
      const rawLevel = m[5];
      const level = rawLevel === "A" ? "F" : rawLevel;
      const msg = m[7];
      return {
        raw: line,
        time: m[2],
        pid: m[3],
        tid: m[4],
        level,
        tag: m[6].trim() || "?",
        msg,
        isContinuation: false,
        isBanner: false,
        stackFrame: extractStackFrame(msg),
      };
    }

    const stackFrame = extractStackFrame(line);
    if (lastEntry && !lastEntry.isBanner) {
      return {
        raw: line,
        time: "",
        pid: lastEntry.pid,
        tid: lastEntry.tid,
        level: lastEntry.level,
        tag: lastEntry.tag,
        msg: line,
        isContinuation: true,
        isBanner: false,
        stackFrame,
      };
    }

    return {
      raw: line,
      time: "",
      pid: "",
      tid: "",
      level: "V",
      tag: "",
      msg: line,
      isContinuation: false,
      isBanner: false,
      stackFrame,
    };
  }

  /**
   * Compiles the space-separated AND filter query into structured matchers.
   * Supports: `tag:X`, `-tag:X`, `level:W`, `pid:123`, `/regex/`, and keywords.
   */
  function parseQueryTokens(rawQuery, caseSensitive) {
    const tokens = [];
    let error = null;
    const parts = (rawQuery || "").trim().split(/\s+/).filter(Boolean);
    const norm = (s) => (caseSensitive ? s : s.toLowerCase());

    for (let i = 0; i < parts.length; i += 1) {
      const tok = parts[i];
      if (tok.startsWith("tag:") && tok.length > 4) {
        tokens.push({ kind: "tag", value: norm(tok.slice(4)) });
      } else if (tok.startsWith("-tag:") && tok.length > 5) {
        tokens.push({ kind: "notTag", value: norm(tok.slice(5)) });
      } else if (tok.startsWith("level:") && tok.length > 6) {
        const lvl = tok.slice(6).toUpperCase().charAt(0);
        if (LEVEL_ORDER[lvl] !== undefined) {
          tokens.push({ kind: "level", minOrder: LEVEL_ORDER[lvl] });
        }
      } else if (tok.startsWith("pid:") && tok.length > 4) {
        tokens.push({ kind: "pid", value: tok.slice(4) });
      } else if (tok.length >= 2 && tok.startsWith("/") && tok.endsWith("/")) {
        const pattern = tok.slice(1, -1);
        try {
          tokens.push({ kind: "regex", regex: new RegExp(pattern, caseSensitive ? "" : "i") });
        } catch (err) {
          error = "Invalid regex: " + String(err && err.message ? err.message : err);
        }
      } else {
        tokens.push({ kind: "text", value: norm(tok) });
      }
    }

    return { tokens, error };
  }

  /** Evaluates whether a single log entry passes active app/level/query filters. */
  function matchesEntry(entry, opts) {
    if (!entry) return false;
    if (entry.isBanner) {
      return !opts.appOnly && opts.tokens.length === 0 && opts.minLevelOrder <= LEVEL_ORDER.I;
    }

    if (opts.appOnly && opts.activePid) {
      if (entry.pid !== opts.activePid) return false;
    }

    const entryOrder = LEVEL_ORDER[entry.level] !== undefined ? LEVEL_ORDER[entry.level] : 0;
    if (entryOrder < opts.minLevelOrder) return false;

    if (opts.tokens.length === 0) return true;

    const norm = (s) => (opts.caseSensitive ? s : s.toLowerCase());
    const tagNorm = norm(entry.tag);
    const msgNorm = norm(entry.msg);

    for (let i = 0; i < opts.tokens.length; i += 1) {
      const t = opts.tokens[i];
      switch (t.kind) {
        case "tag":
          if (tagNorm.indexOf(t.value) === -1) return false;
          break;
        case "notTag":
          if (tagNorm.indexOf(t.value) !== -1) return false;
          break;
        case "level":
          if (entryOrder < t.minOrder) return false;
          break;
        case "pid":
          if (entry.pid !== t.value) return false;
          break;
        case "regex":
          if (!t.regex.test(entry.msg) && !t.regex.test(entry.tag)) return false;
          break;
        case "text":
          if (tagNorm.indexOf(t.value) === -1 && msgNorm.indexOf(t.value) === -1) return false;
          break;
        default:
          break;
      }
    }

    return true;
  }

  /** Formats visible log entries for `.log` file export. */
  function formatExportLines(ring, indices) {
    const out = new Array(indices.length);
    for (let i = 0; i < indices.length; i += 1) {
      const e = ring.get(indices[i]);
      out[i] = e ? e.raw : "";
    }
    return out.join("\n") + (out.length ? "\n" : "");
  }

  // Export pure engine functions for automated Node.js unit & stress tests.
  if (typeof module !== "undefined" && module.exports) {
    module.exports = {
      LEVEL_ORDER,
      RingBuffer,
      extractStackFrame,
      isOwnSourceClass,
      parseLogcatLine,
      parseQueryTokens,
      matchesEntry,
      formatExportLines,
    };
  }

  if (typeof document === "undefined") {
    return;
  }

  // ---------- Browser / OpenIDEA Sandboxed WebView Runtime ----------
  const bridge = root.openidea;

  const els = {
    deviceSelect: document.getElementById("deviceSelect"),
    refreshCtxBtn: document.getElementById("refreshCtxBtn"),
    logCountBadge: document.getElementById("logCountBadge"),
    appOnlyBtn: document.getElementById("appOnlyBtn"),
    appOnlyDot: document.getElementById("appOnlyDot"),
    appOnlyLabel: document.getElementById("appOnlyLabel"),
    appPidLabel: document.getElementById("appPidLabel"),
    startAppBtn: document.getElementById("startAppBtn"),
    searchBox: document.getElementById("searchBox"),
    filterInput: document.getElementById("filterInput"),
    clearQueryBtn: document.getElementById("clearQueryBtn"),
    caseToggleBtn: document.getElementById("caseToggleBtn"),
    levelChips: Array.from(document.querySelectorAll(".lvl-chip[data-lvl]")),
    pauseBtn: document.getElementById("pauseBtn"),
    clearViewBtn: document.getElementById("clearViewBtn"),
    clearDeviceBtn: document.getElementById("clearDeviceBtn"),
    exportBtn: document.getElementById("exportBtn"),
    viewport: document.getElementById("viewport"),
    spacer: document.getElementById("spacer"),
    rowsLayer: document.getElementById("rowsLayer"),
    emptyState: document.getElementById("emptyState"),
    emptyTitle: document.getElementById("emptyTitle"),
    emptyHint: document.getElementById("emptyHint"),
    streamDot: document.getElementById("streamDot"),
    streamStatus: document.getElementById("streamStatus"),
    filterError: document.getElementById("filterError"),
    bufferStats: document.getElementById("bufferStats"),
    toast: document.getElementById("toast"),
  };

  const state = {
    serial: null,
    model: null,
    packageName: null,
    namespace: null,
    pid: null,
    devices: [],
    maxLines: 10000,
    minLevel: "D",
    levelInitialized: false,
    appOnly: true,
    caseSensitive: false,
    paused: false,
    autoFollow: true,
    query: "",
    compiledQuery: { tokens: [], error: null },
    streamState: "idle", // idle | streaming | stopped | error
    streamError: null,
    sessionSeq: 0,
    activeSessionId: null,
    incompleteLineBuffer: "",
    lastEntry: null,
    ring: new RingBuffer(10000),
    filteredIndices: [],
    dirty: false,
    filterDirty: true,
    lastRenderStart: -1,
    lastRenderEnd: -1,
  };

  let toastTimer = null;
  function showToast(message) {
    if (!message) return;
    els.toast.textContent = String(message);
    els.toast.classList.add("show");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => els.toast.classList.remove("show"), 2600);
  }

  function postHost(msg) {
    if (!bridge || typeof bridge.postMessage !== "function") return;
    bridge.postMessage(JSON.stringify(msg));
  }

  function killActivePty() {
    if (!state.activeSessionId) return;
    const sid = state.activeSessionId;
    state.activeSessionId = null;
    postHost({ op: "pty-kill", sessionId: sid });
  }

  function startLogcatStream(serial) {
    killActivePty();
    state.incompleteLineBuffer = "";
    state.lastEntry = null;
    state.streamError = null;

    if (!serial) {
      state.streamState = "idle";
      updateHeaderAndStatus();
      renderEmptyState();
      return;
    }

    const sid = `otoolkit-logcat-${++state.sessionSeq}`;
    state.activeSessionId = sid;
    state.streamState = "streaming";
    updateHeaderAndStatus();

    // Always pass `-T 200` to stay safely within OpenIDEA's 256 KiB PTY output backpressure cap.
    postHost({
      op: "pty-spawn",
      sessionId: sid,
      program: "adb",
      args: ["-s", serial, "logcat", "-v", "threadtime", "-T", "200"],
      cols: 240,
      rows: 40,
    });
  }

  function ingestChunk(chunk) {
    const combined = state.incompleteLineBuffer + chunk;
    const lines = combined.split("\n");
    state.incompleteLineBuffer = lines.pop() || "";

    for (let i = 0; i < lines.length; i += 1) {
      const entry = parseLogcatLine(lines[i], state.lastEntry);
      if (!entry) continue;
      state.lastEntry = entry;
      state.ring.push(entry);
    }

    if (lines.length > 0) {
      state.dirty = true;
    }
  }

  function recompFilter() {
    state.compiledQuery = parseQueryTokens(state.query, state.caseSensitive);
    els.searchBox.classList.toggle("invalid", Boolean(state.compiledQuery.error));
    if (state.compiledQuery.error) {
      els.filterError.textContent = state.compiledQuery.error;
      els.filterError.classList.remove("hidden");
    } else {
      els.filterError.textContent = "";
      els.filterError.classList.add("hidden");
    }
    state.filterDirty = true;
  }

  function rebuildFilteredIndices() {
    const opts = {
      appOnly: state.appOnly && Boolean(state.packageName),
      activePid: state.pid,
      minLevelOrder: LEVEL_ORDER[state.minLevel] !== undefined ? LEVEL_ORDER[state.minLevel] : 0,
      caseSensitive: state.caseSensitive,
      tokens: state.compiledQuery.tokens,
    };

    const next = [];
    // If appOnly is enabled for a detected package that is NOT currently running (no PID),
    // show zero entries instead of noisy system logs, while surfacing the inline Start App CTA.
    if (!(opts.appOnly && !opts.activePid)) {
      const total = state.ring.length;
      for (let i = 0; i < total; i += 1) {
        const entry = state.ring.get(i);
        if (matchesEntry(entry, opts)) {
          next.push(i);
        }
      }
    }

    state.filteredIndices = next;
    state.dirty = false;
    state.filterDirty = false;
    state.lastRenderStart = -1;
    state.lastRenderEnd = -1;
  }

  function buildRowElement(entry) {
    const row = document.createElement("div");
    let tint = "";
    if (entry.level === "F") tint = " row-fatal";
    else if (entry.level === "E") tint = " row-err";
    else if (entry.level === "W") tint = " row-warn";
    row.className = "log-row" + tint;

    const bar = document.createElement("span");
    bar.className = "gutter-bar bar-" + entry.level;

    const time = document.createElement("span");
    time.className = "log-time tabular";
    time.textContent = entry.isContinuation ? "" : entry.time;

    const pid = document.createElement("span");
    pid.className = "log-pid tabular";
    pid.textContent = entry.isContinuation ? "" : entry.pid;

    const badge = document.createElement("span");
    badge.className = "lvl-badge pill-" + entry.level + (entry.isContinuation ? " cont" : "");
    badge.textContent = entry.level;

    const tag = document.createElement("span");
    tag.className = "log-tag tag-" + entry.level;
    tag.textContent = entry.isContinuation ? "" : entry.tag;
    if (!entry.isContinuation && entry.tag) {
      tag.title = entry.tag;
    }

    const msg = document.createElement("span");
    msg.className = "log-msg";
    if (entry.isBanner) {
      msg.className += " sys-banner";
      msg.textContent = entry.msg;
    } else if (entry.stackFrame) {
      const own = isOwnSourceClass(entry.stackFrame.className, state.namespace, state.packageName);
      if (own) {
        msg.className += " source-link";
        msg.textContent = entry.msg + "  ↗";
        msg.title = `Open ${entry.stackFrame.fileName}:${entry.stackFrame.line}`;
        msg.dataset.jumpClass = entry.stackFrame.className;
        msg.dataset.jumpFile = entry.stackFrame.fileName;
        msg.dataset.jumpLine = String(entry.stackFrame.line);
      } else {
        msg.className += " sys-frame";
        msg.textContent = entry.msg;
        msg.title = `${entry.stackFrame.fileName}:${entry.stackFrame.line} (external)`;
      }
    } else {
      if (entry.level === "F") msg.className += " msg-fatal";
      msg.textContent = entry.msg;
    }

    row.append(bar, time, pid, badge, tag, msg);
    return row;
  }

  function renderEmptyState() {
    const visibleCount = state.filteredIndices.length;
    if (visibleCount > 0) {
      els.emptyState.classList.add("hidden");
      return;
    }

    els.emptyState.classList.remove("hidden");
    if (!state.serial) {
      els.emptyTitle.textContent = "No Online Android Device";
      els.emptyHint.textContent =
        "Connect a USB/Wi-Fi device or launch an AVD Emulator from Android OToolkit, then click Refresh.";
    } else if (state.streamState === "error") {
      els.emptyTitle.textContent = "Logcat Stream Error";
      els.emptyHint.textContent = state.streamError || "Unable to stream `adb logcat`.";
    } else if (state.appOnly && state.packageName && !state.pid) {
      els.emptyTitle.textContent = `${state.packageName} is not running`;
      els.emptyHint.textContent =
        "Click Start App above to launch and attach PID automatically, or toggle package:mine off to inspect all device logs.";
    } else if (state.ring.length === 0) {
      els.emptyTitle.textContent = `Listening on ${state.model || state.serial}…`;
      els.emptyHint.textContent = "Waiting for incoming logcat entries.";
    } else {
      els.emptyTitle.textContent = "No matching log entries";
      els.emptyHint.textContent = "Adjust level chips, filter query, or toggle package:mine.";
    }
  }

  function renderVisibleSlice(force) {
    const total = state.filteredIndices.length;
    els.spacer.style.height = total * ROW_HEIGHT + "px";

    if (total === 0) {
      els.rowsLayer.textContent = "";
      els.rowsLayer.style.transform = "translateY(0px)";
      state.lastRenderStart = 0;
      state.lastRenderEnd = 0;
      renderEmptyState();
      return;
    }

    els.emptyState.classList.add("hidden");
    const viewportHeight = els.viewport.clientHeight || 320;
    const scrollTop = els.viewport.scrollTop;
    const start = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN);
    const end = Math.min(total, Math.ceil((scrollTop + viewportHeight) / ROW_HEIGHT) + OVERSCAN);

    if (!force && start === state.lastRenderStart && end === state.lastRenderEnd) {
      return;
    }

    state.lastRenderStart = start;
    state.lastRenderEnd = end;
    els.rowsLayer.style.transform = `translateY(${start * ROW_HEIGHT}px)`;

    const frag = document.createDocumentFragment();
    for (let i = start; i < end; i += 1) {
      const entry = state.ring.get(state.filteredIndices[i]);
      if (entry) {
        frag.appendChild(buildRowElement(entry));
      }
    }
    els.rowsLayer.textContent = "";
    els.rowsLayer.appendChild(frag);
  }

  function updateHeaderAndStatus() {
    // Device selector
    const prevVal = els.deviceSelect.value;
    els.deviceSelect.textContent = "";
    if (!state.devices.length) {
      const opt = document.createElement("option");
      opt.value = "";
      opt.textContent = "No devices";
      els.deviceSelect.appendChild(opt);
    } else {
      for (let i = 0; i < state.devices.length; i += 1) {
        const d = state.devices[i];
        const opt = document.createElement("option");
        opt.value = d.serial;
        opt.textContent = `${d.name} · ${d.transport}${d.online ? "" : " (offline)"}`;
        opt.disabled = !d.online;
        els.deviceSelect.appendChild(opt);
      }
    }
    els.deviceSelect.value = state.serial || prevVal || "";

    // package:mine pill & inline Start App CTA
    const hasPkg = Boolean(state.packageName);
    const filterByApp = state.appOnly && hasPkg;
    els.appOnlyBtn.classList.toggle("active", filterByApp);
    if (!hasPkg) {
      els.appOnlyLabel.textContent = "package:all";
      els.appPidLabel.textContent = "";
      els.appOnlyDot.className = "dot dot-idle";
      els.startAppBtn.classList.add("hidden");
    } else {
      els.appOnlyLabel.textContent = state.packageName;
      if (state.pid) {
        els.appPidLabel.textContent = `(${state.pid})`;
        els.appOnlyDot.className = filterByApp ? "dot dot-ok" : "dot dot-idle";
        els.startAppBtn.classList.add("hidden");
      } else {
        els.appPidLabel.textContent = "(stopped)";
        els.appOnlyDot.className = filterByApp ? "dot dot-warn" : "dot dot-idle";
        els.startAppBtn.classList.toggle("hidden", !state.serial);
      }
    }

    // Level chips
    for (let i = 0; i < els.levelChips.length; i += 1) {
      const btn = els.levelChips[i];
      btn.classList.toggle("active", btn.dataset.lvl === state.minLevel);
    }

    // Counts & status bar
    const visible = state.filteredIndices.length;
    const buffered = state.ring.length;
    els.logCountBadge.textContent = String(visible);
    els.bufferStats.textContent = `${visible} / ${buffered} (cap ${state.maxLines})`;

    if (state.paused) {
      els.streamDot.className = "dot dot-warn";
      els.streamStatus.textContent = "Paused";
    } else if (state.streamState === "streaming") {
      els.streamDot.className = "dot dot-ok";
      els.streamStatus.textContent = `Streaming · ${state.model || state.serial || ""}`;
    } else if (state.streamState === "error") {
      els.streamDot.className = "dot dot-err";
      els.streamStatus.textContent = state.streamError || "Stream error";
    } else if (state.streamState === "stopped") {
      els.streamDot.className = "dot dot-warn";
      els.streamStatus.textContent = "Disconnected";
    } else {
      els.streamDot.className = "dot dot-idle";
      els.streamStatus.textContent = "Idle";
    }

    els.pauseBtn.classList.toggle("active", state.paused);
    els.caseToggleBtn.classList.toggle("active", state.caseSensitive);
    els.clearQueryBtn.classList.toggle("hidden", state.query.length === 0);
  }

  function flushRender() {
    if (!state.dirty && !state.filterDirty) return;
    const wasFollowing = !state.paused && state.autoFollow;
    rebuildFilteredIndices();
    if (wasFollowing) {
      const targetHeight = state.filteredIndices.length * ROW_HEIGHT;
      els.spacer.style.height = targetHeight + "px";
      els.viewport.scrollTop = Math.max(0, targetHeight - els.viewport.clientHeight);
    }
    renderVisibleSlice(true);
    updateHeaderAndStatus();
  }

  function applyHostContext(msg) {
    const prevSerial = state.serial;
    const prevPid = state.pid;
    state.serial = msg.serial || null;
    state.model = msg.model || msg.serial || null;
    state.packageName = msg.packageName || null;
    state.namespace = msg.namespace || null;
    state.pid = msg.pid || null;
    state.devices = Array.isArray(msg.devices) ? msg.devices : [];

    if (Number.isFinite(msg.maxLines) && msg.maxLines >= 100) {
      state.maxLines = msg.maxLines;
      state.ring.resize(state.maxLines);
    }

    if (!state.levelInitialized && msg.defaultLevel && LEVEL_ORDER[msg.defaultLevel] !== undefined) {
      state.minLevel = msg.defaultLevel;
      state.levelInitialized = true;
    }

    if (msg.statusMessage) {
      showToast(msg.statusMessage);
    }

    if (state.serial !== prevSerial) {
      state.ring.clear();
      state.filteredIndices = [];
      state.autoFollow = true;
      startLogcatStream(state.serial);
    } else if (state.serial && !state.activeSessionId && state.streamState !== "streaming") {
      startLogcatStream(state.serial);
    }

    if (state.pid !== prevPid || state.serial !== prevSerial) {
      state.filterDirty = true;
    }
    state.dirty = true;
    flushRender();
  }

  function handleIncomingMessage(text) {
    let msg;
    try {
      msg = JSON.parse(text);
    } catch {
      return;
    }
    if (!msg || typeof msg !== "object") return;

    // 1. OpenIDEA PTY Bridge Protocol — CRITICAL: ack immediately before any processing.
    if (msg.op === "pty-data") {
      postHost({ op: "pty-ack", sessionId: msg.sessionId, sequence: msg.sequence });
      if (msg.sessionId !== state.activeSessionId) return;
      if (typeof msg.data === "string" && msg.data.length > 0) {
        ingestChunk(msg.data);
      }
      return;
    }
    if (msg.op === "pty-error") {
      if (msg.sessionId && msg.sessionId !== state.activeSessionId) return;
      state.activeSessionId = null;
      state.streamState = "error";
      state.streamError = msg.error || "PTY stream error";
      updateHeaderAndStatus();
      renderEmptyState();
      return;
    }
    if (msg.op === "pty-exit") {
      if (msg.sessionId !== state.activeSessionId) return;
      state.activeSessionId = null;
      state.streamState = "stopped";
      updateHeaderAndStatus();
      return;
    }

    // 2. Rust WASM <-> WebView Protocol (`HostToWebMsg`)
    switch (msg.type) {
      case "context":
        applyHostContext(msg);
        break;
      case "clearConfirmed":
        state.ring.clear();
        state.filteredIndices = [];
        state.lastEntry = null;
        state.filterDirty = true;
        flushRender();
        showToast("Cleared device Logcat buffer");
        break;
      case "sourceResolved":
        if (!msg.ok && msg.message) {
          showToast(msg.message);
        }
        break;
      case "notice":
        if (msg.message) {
          showToast(msg.message);
        }
        break;
      default:
        break;
    }
  }

  // ---------- Event Listeners ----------
  els.deviceSelect.addEventListener("change", () => {
    const nextSerial = els.deviceSelect.value;
    if (nextSerial && nextSerial !== state.serial) {
      postHost({ type: "switchDevice", serial: nextSerial });
    }
  });

  els.refreshCtxBtn.addEventListener("click", () => {
    postHost({ type: "refreshContext" });
  });

  els.appOnlyBtn.addEventListener("click", () => {
    if (!state.packageName) {
      showToast("No Android package detected in workspace");
      return;
    }
    state.appOnly = !state.appOnly;
    if (state.appOnly && state.serial && !state.pid) {
      postHost({ type: "refreshPid", serial: state.serial, packageName: state.packageName });
    }
    state.filterDirty = true;
    flushRender();
  });

  els.startAppBtn.addEventListener("click", () => {
    if (!state.serial || !state.packageName) return;
    showToast(`Starting ${state.packageName}…`);
    postHost({ type: "startApp", serial: state.serial, packageName: state.packageName });
  });

  els.filterInput.addEventListener("input", () => {
    state.query = els.filterInput.value;
    recompFilter();
    flushRender();
  });

  els.clearQueryBtn.addEventListener("click", () => {
    els.filterInput.value = "";
    state.query = "";
    recompFilter();
    flushRender();
    els.filterInput.focus();
  });

  els.caseToggleBtn.addEventListener("click", () => {
    state.caseSensitive = !state.caseSensitive;
    recompFilter();
    flushRender();
  });

  for (let i = 0; i < els.levelChips.length; i += 1) {
    els.levelChips[i].addEventListener("click", (ev) => {
      const lvl = ev.currentTarget.dataset.lvl;
      if (lvl && LEVEL_ORDER[lvl] !== undefined) {
        state.minLevel = lvl;
        state.levelInitialized = true;
        state.filterDirty = true;
        flushRender();
      }
    });
  }

  els.pauseBtn.addEventListener("click", () => {
    state.paused = !state.paused;
    if (!state.paused) {
      state.autoFollow = true;
      state.dirty = true;
      flushRender();
    } else {
      updateHeaderAndStatus();
    }
  });

  els.clearViewBtn.addEventListener("click", () => {
    state.ring.clear();
    state.filteredIndices = [];
    state.lastEntry = null;
    state.filterDirty = true;
    flushRender();
    showToast("Cleared Logcat view");
  });

  els.clearDeviceBtn.addEventListener("click", () => {
    if (!state.serial) {
      showToast("No active device selected");
      return;
    }
    postHost({ type: "clearDeviceLogcat", serial: state.serial });
  });

  els.exportBtn.addEventListener("click", async () => {
    if (!state.filteredIndices.length) {
      showToast("No visible logs to export");
      return;
    }
    const content = formatExportLines(state.ring, state.filteredIndices);
    const safeSerial = (state.serial || "device").replace(/[^A-Za-z0-9._-]/g, "_");
    const fileName = `logcat_${safeSerial}.log`;
    if (bridge && typeof bridge.saveFile === "function") {
      try {
        const saved = await bridge.saveFile({
          name: fileName,
          data: content,
          filters: [{ name: "Log file", extensions: ["log", "txt"] }],
        });
        if (saved) {
          showToast(`Exported ${state.filteredIndices.length} lines`);
        }
      } catch (err) {
        showToast("Export failed: " + String(err));
      }
    } else {
      showToast("File export API unavailable in this host");
    }
  });

  els.viewport.addEventListener("scroll", () => {
    const distanceFromBottom =
      els.viewport.scrollHeight - els.viewport.scrollTop - els.viewport.clientHeight;
    state.autoFollow = distanceFromBottom <= ROW_HEIGHT * 2;
    renderVisibleSlice(false);
  });

  els.rowsLayer.addEventListener("click", (ev) => {
    const target = ev.target;
    if (!target || !target.dataset || !target.dataset.jumpFile) return;
    const className = target.dataset.jumpClass;
    const fileName = target.dataset.jumpFile;
    const line = parseInt(target.dataset.jumpLine, 10) || 1;
    postHost({ type: "jumpToSource", className, fileName, line });
  });

  // Periodic 100ms batch flush (never re-renders per incoming line).
  setInterval(flushRender, RENDER_INTERVAL_MS);

  // Clean up PTY on frame teardown so no orphan `adb logcat` process remains.
  window.addEventListener("beforeunload", killActivePty);
  window.addEventListener("pagehide", killActivePty);

  if (bridge && typeof bridge.onMessage === "function") {
    bridge.onMessage(handleIncomingMessage);
  }

  updateHeaderAndStatus();
  renderEmptyState();
  postHost({ type: "ready" });
})(typeof window !== "undefined" ? window : globalThis);
