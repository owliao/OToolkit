(function () {
  "use strict";

  const openidea = window.openidea;

  const els = {
    deviceSelect: document.getElementById("device-select"),
    btnRefresh: document.getElementById("btn-refresh"),
    btnUpload: document.getElementById("btn-upload"),
    btnMkdir: document.getElementById("btn-mkdir"),
    chipSandbox: document.getElementById("chip-sandbox"),
    quickChips: Array.from(document.querySelectorAll("#quick-chips .chip")),
    breadcrumbs: document.getElementById("breadcrumbs"),
    filterInput: document.getElementById("filter-input"),
    banner: document.getElementById("banner"),
    emptyState: document.getElementById("empty-state"),
    fileList: document.getElementById("file-list"),
    statCount: document.getElementById("stat-count"),
    statMsg: document.getElementById("stat-msg"),
  };

  const state = {
    serial: null,
    packageName: null,
    devices: [],
    mode: { kind: "device" },
    path: "/sdcard",
    entries: [],
    filter: "",
    error: null,
  };

  function post(msg) {
    if (openidea && typeof openidea.postMessage === "function") {
      openidea.postMessage(JSON.stringify(msg));
    }
  }

  function clearChildren(node) {
    while (node.firstChild) node.removeChild(node.firstChild);
  }

  function formatBytes(n) {
    if (n === null || n === undefined) return "";
    if (n < 1024) return n + " B";
    if (n < 1024 * 1024) return (n / 1024).toFixed(1) + " KB";
    if (n < 1024 * 1024 * 1024) return (n / (1024 * 1024)).toFixed(1) + " MB";
    return (n / (1024 * 1024 * 1024)).toFixed(2) + " GB";
  }

  function showBanner(level, message) {
    if (!message) {
      els.banner.classList.add("hidden");
      els.banner.textContent = "";
      return;
    }
    els.banner.className = "banner " + (level || "info");
    els.banner.textContent = message;
  }

  function renderDevices() {
    clearChildren(els.deviceSelect);
    if (!state.devices.length) {
      const opt = document.createElement("option");
      opt.value = "";
      opt.textContent = "No Android devices online";
      els.deviceSelect.appendChild(opt);
      els.deviceSelect.disabled = true;
      return;
    }
    els.deviceSelect.disabled = false;
    for (const d of state.devices) {
      const opt = document.createElement("option");
      opt.value = d.serial;
      opt.textContent = d.label || d.serial;
      if (d.serial === state.serial) opt.selected = true;
      els.deviceSelect.appendChild(opt);
    }
  }

  function renderChips() {
    const isSandbox = state.mode && state.mode.kind === "sandbox";
    els.chipSandbox.textContent = state.packageName
      ? "Sandbox: " + state.packageName.split(".").pop()
      : "App Sandbox";
    els.chipSandbox.title = state.packageName
      ? "Debug App Sandbox (run-as " + state.packageName + ")"
      : "Configure target Android package to browse sandbox";
    els.chipSandbox.disabled = !state.packageName;

    for (const chip of els.quickChips) {
      const jump = chip.getAttribute("data-jump");
      const active =
        (jump === "sandbox" && isSandbox) ||
        (!isSandbox && jump !== "sandbox" && state.path === jump);
      chip.classList.toggle("active", Boolean(active));
    }
  }

  function renderBreadcrumbs() {
    clearChildren(els.breadcrumbs);
    const isSandbox = state.mode && state.mode.kind === "sandbox";

    const addCrumb = (label, targetPath) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "crumb";
      btn.textContent = label;
      btn.addEventListener("click", () => {
        post({ type: "navigate", mode: state.mode, path: targetPath });
      });
      els.breadcrumbs.appendChild(btn);
    };

    const addSep = () => {
      const sep = document.createElement("span");
      sep.className = "crumb-sep";
      sep.textContent = "/";
      els.breadcrumbs.appendChild(sep);
    };

    if (isSandbox) {
      addCrumb("run-as:" + (state.mode.package || ""), ".");
      if (state.path && state.path !== ".") {
        const parts = state.path.split("/").filter(Boolean);
        let acc = "";
        for (const p of parts) {
          addSep();
          acc = acc ? acc + "/" + p : p;
          addCrumb(p, acc);
        }
      }
      return;
    }

    addCrumb("/", "/");
    const parts = (state.path || "/").split("/").filter(Boolean);
    let acc = "";
    for (const p of parts) {
      addSep();
      acc += "/" + p;
      addCrumb(p, acc);
    }
  }

  function parentPathOf() {
    const isSandbox = state.mode && state.mode.kind === "sandbox";
    if (isSandbox) {
      if (!state.path || state.path === ".") return null;
      const parts = state.path.split("/").filter(Boolean);
      parts.pop();
      return parts.length ? parts.join("/") : ".";
    }
    if (!state.path || state.path === "/") return null;
    const parts = state.path.split("/").filter(Boolean);
    parts.pop();
    return parts.length ? "/" + parts.join("/") : "/";
  }

  function iconFor(entry) {
    if (entry.kind === "dir") return "📁";
    if (entry.kind === "symlink") return "🔗";
    const lower = entry.name.toLowerCase();
    if (lower.endsWith(".xml") || lower.endsWith(".json") || lower.endsWith(".txt") || lower.endsWith(".log")) {
      return "📄";
    }
    if (lower.endsWith(".db") || lower.endsWith(".sqlite")) return "🗄";
    if (lower.endsWith(".png") || lower.endsWith(".jpg") || lower.endsWith(".webp")) return "🖼";
    if (lower.endsWith(".apk")) return "📦";
    return "📃";
  }

  function renderEntries() {
    clearChildren(els.fileList);
    const q = state.filter.trim().toLowerCase();
    const visible = state.entries.filter((e) => !q || e.name.toLowerCase().includes(q));

    const parent = parentPathOf();
    if (parent !== null && !q) {
      const upLi = document.createElement("li");
      upLi.className = "file-row";
      const icon = document.createElement("span");
      icon.className = "row-icon";
      icon.textContent = "⬆";
      const main = document.createElement("div");
      main.className = "row-main";
      const name = document.createElement("span");
      name.className = "row-name";
      name.textContent = "..";
      main.appendChild(name);
      upLi.appendChild(icon);
      upLi.appendChild(main);
      upLi.addEventListener("click", () => {
        post({ type: "navigate", mode: state.mode, path: parent });
      });
      els.fileList.appendChild(upLi);
    }

    if (!visible.length && !state.error) {
      els.emptyState.classList.remove("hidden");
      els.emptyState.textContent = q
        ? "No entries match filter \"" + state.filter + "\"."
        : state.serial
          ? "This folder is empty."
          : "Connect an Android device and click Refresh.";
    } else {
      els.emptyState.classList.add("hidden");
    }

    for (const entry of visible) {
      const li = document.createElement("li");
      li.className = "file-row";

      const icon = document.createElement("span");
      icon.className = "row-icon";
      icon.textContent = iconFor(entry);

      const main = document.createElement("div");
      main.className = "row-main";

      const name = document.createElement("span");
      name.className = "row-name";
      name.textContent = entry.linkTarget ? entry.name + " -> " + entry.linkTarget : entry.name;
      name.title = entry.path;

      const metaParts = [];
      if (entry.kind === "file" && entry.sizeBytes !== null && entry.sizeBytes !== undefined) {
        metaParts.push(formatBytes(entry.sizeBytes));
      }
      if (entry.modified) metaParts.push(entry.modified);
      if (entry.permissions) metaParts.push(entry.permissions);

      const meta = document.createElement("span");
      meta.className = "row-meta";
      meta.textContent = metaParts.join(" · ");

      main.appendChild(name);
      main.appendChild(meta);

      const actions = document.createElement("div");
      actions.className = "row-actions";

      if (entry.kind === "file") {
        const btnSave = document.createElement("button");
        btnSave.type = "button";
        btnSave.className = "row-btn";
        btnSave.textContent = "⬇";
        btnSave.title = "Save As...";
        btnSave.addEventListener("click", (ev) => {
          ev.stopPropagation();
          post({ type: "downloadFile", path: entry.path, name: entry.name });
        });
        actions.appendChild(btnSave);
      }

      const btnDel = document.createElement("button");
      btnDel.type = "button";
      btnDel.className = "row-btn danger";
      btnDel.textContent = "✕";
      btnDel.title = "Delete";
      btnDel.addEventListener("click", (ev) => {
        ev.stopPropagation();
        post({ type: "deleteEntry", path: entry.path, name: entry.name });
      });
      actions.appendChild(btnDel);

      li.appendChild(icon);
      li.appendChild(main);
      li.appendChild(actions);

      li.addEventListener("click", () => {
        if (entry.kind === "dir" || entry.kind === "symlink") {
          post({ type: "navigate", mode: state.mode, path: entry.path });
        } else {
          post({ type: "openFile", path: entry.path });
        }
      });

      els.fileList.appendChild(li);
    }

    els.statCount.textContent = visible.length + (visible.length === 1 ? " item" : " items");
  }

  function renderAll() {
    renderDevices();
    renderChips();
    renderBreadcrumbs();
    renderEntries();
  }

  els.deviceSelect.addEventListener("change", () => {
    const serial = els.deviceSelect.value;
    if (serial) post({ type: "switchDevice", serial });
  });

  els.btnRefresh.addEventListener("click", () => post({ type: "refresh" }));
  els.btnUpload.addEventListener("click", () => post({ type: "uploadFile" }));
  els.btnMkdir.addEventListener("click", () => post({ type: "createFolder" }));

  for (const chip of els.quickChips) {
    chip.addEventListener("click", () => {
      const jump = chip.getAttribute("data-jump");
      if (jump === "sandbox") {
        if (!state.packageName) return;
        post({
          type: "navigate",
          mode: { kind: "sandbox", package: state.packageName },
          path: ".",
        });
      } else if (jump) {
        post({ type: "navigate", mode: { kind: "device" }, path: jump });
      }
    });
  }

  els.filterInput.addEventListener("input", () => {
    state.filter = els.filterInput.value || "";
    renderEntries();
  });

  if (openidea && typeof openidea.onMessage === "function") {
    openidea.onMessage((raw) => {
      let msg;
      try {
        msg = typeof raw === "string" ? JSON.parse(raw) : raw;
      } catch {
        return;
      }
      if (!msg || !msg.type) return;

      if (msg.type === "state") {
        state.serial = msg.serial || null;
        state.packageName = msg.packageName || null;
        state.devices = Array.isArray(msg.devices) ? msg.devices : [];
        state.mode = msg.mode || { kind: "device" };
        state.path = msg.path || "/sdcard";
        state.entries = Array.isArray(msg.entries) ? msg.entries : [];
        state.error = msg.error || null;
        showBanner(state.error ? "error" : null, state.error || "");
        els.statMsg.textContent = msg.statusMessage || "";
        renderAll();
      } else if (msg.type === "notice") {
        showBanner(msg.level || "info", msg.message || "");
        els.statMsg.textContent = msg.message || "";
      }
    });
  }

  if (openidea && openidea.theme) {
    const applyTheme = (t) => {
      if (t && typeof t.dark === "boolean") {
        document.documentElement.setAttribute("data-theme", t.dark ? "dark" : "light");
      }
    };
    applyTheme(openidea.theme);
    if (typeof openidea.onThemeChange === "function") {
      openidea.onThemeChange(applyTheme);
    }
  }

  post({ type: "ready" });
})();
