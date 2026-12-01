(function () {
  "use strict";

  const openidea = window.openidea;
  const Parser = window.ApkParser;

  const CAT_COLORS = {
    dex: "var(--cat-dex)",
    lib: "var(--cat-lib)",
    res: "var(--cat-res)",
    assets: "var(--cat-assets)",
    meta: "var(--cat-meta)",
    other: "var(--cat-other)",
  };

  const els = {
    apkTitle: document.getElementById("apk-title"),
    apkSubtitle: document.getElementById("apk-subtitle"),
    sigBadges: document.getElementById("sig-badges"),
    btnInstall: document.getElementById("btn-install"),
    btnReload: document.getElementById("btn-reload"),
    banner: document.getElementById("banner"),
    tabs: Array.from(document.querySelectorAll(".tab")),
    panels: {
      overview: document.getElementById("panel-overview"),
      files: document.getElementById("panel-files"),
      manifest: document.getElementById("panel-manifest"),
      xml: document.getElementById("panel-xml"),
    },
    tabFilesCount: document.getElementById("tab-files-count"),
    metaCards: document.getElementById("meta-cards"),
    sizeBar: document.getElementById("size-bar"),
    sizeLegend: document.getElementById("size-legend"),
    catTbody: document.getElementById("cat-tbody"),
    abiSection: document.getElementById("abi-section"),
    abiTbody: document.getElementById("abi-tbody"),
    largestTbody: document.getElementById("largest-tbody"),
    fileSearch: document.getElementById("file-search"),
    fileCatFilter: document.getElementById("file-cat-filter"),
    fileSort: document.getElementById("file-sort"),
    filesSummary: document.getElementById("files-summary"),
    filesTbody: document.getElementById("files-tbody"),
    manifestError: document.getElementById("manifest-error"),
    permCount: document.getElementById("perm-count"),
    permList: document.getElementById("perm-list"),
    componentsWrap: document.getElementById("components-wrap"),
    btnCopyXml: document.getElementById("btn-copy-xml"),
    xmlPre: document.getElementById("xml-pre"),
  };

  let currentReport = null;

  function clearChildren(node) {
    while (node.firstChild) node.removeChild(node.firstChild);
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

  function formatBytes(n) {
    if (n === null || n === undefined) return "0 B";
    if (n < 1024) return n + " B";
    if (n < 1024 * 1024) return (n / 1024).toFixed(1) + " KB";
    return (n / (1024 * 1024)).toFixed(2) + " MB";
  }

  function formatPct(part, total) {
    if (!total) return "0%";
    return ((part / total) * 100).toFixed(1) + "%";
  }

  function makeBadge(text, variant) {
    const span = document.createElement("span");
    span.className = "badge" + (variant ? " " + variant : "");
    span.textContent = text;
    return span;
  }

  function makeCard(label, value) {
    const card = document.createElement("div");
    card.className = "card";
    const l = document.createElement("div");
    l.className = "card-label";
    l.textContent = label;
    const v = document.createElement("div");
    v.className = "card-value";
    v.textContent = value;
    card.appendChild(l);
    card.appendChild(v);
    return card;
  }

  function makeRow(cells) {
    const tr = document.createElement("tr");
    for (const c of cells) {
      const td = document.createElement("td");
      if (c.cls) td.className = c.cls;
      td.textContent = c.text;
      tr.appendChild(td);
    }
    return tr;
  }

  function renderReport(report, fileName) {
    currentReport = report;
    els.apkTitle.textContent = fileName || "Android APK";
    els.apkSubtitle.textContent =
      "APK Size: " +
      formatBytes(report.fileSize) +
      "  ·  Raw: " +
      formatBytes(report.totalUncompressed) +
      "  ·  " +
      report.entryCount +
      " entries  ·  " +
      report.dexCount +
      " DEX";
    els.tabFilesCount.textContent = String(report.entryCount);

    // Signature badges
    clearChildren(els.sigBadges);
    const s = report.signatures || {};
    if (s.v1) els.sigBadges.appendChild(makeBadge("v1 JAR", "ok"));
    if (s.v2) els.sigBadges.appendChild(makeBadge("v2", "ok"));
    if (s.v3) els.sigBadges.appendChild(makeBadge("v3", "ok"));
    if (s.v3_1) els.sigBadges.appendChild(makeBadge("v3.1", "ok"));
    if (!s.v1 && !s.v2 && !s.v3 && !s.v3_1) {
      els.sigBadges.appendChild(makeBadge("Unsigned", "warn"));
    }
    if (report.manifest && report.manifest.debuggable) {
      els.sigBadges.appendChild(makeBadge("Debuggable", "accent"));
    }

    // Overview metadata cards
    clearChildren(els.metaCards);
    const m = report.manifest;
    els.metaCards.appendChild(makeCard("Application ID", (m && m.packageName) || "Unknown"));
    els.metaCards.appendChild(
      makeCard(
        "Version",
        m && (m.versionName || m.versionCode)
          ? (m.versionName || "?") + (m.versionCode ? " (" + m.versionCode + ")" : "")
          : "Unknown",
      ),
    );
    els.metaCards.appendChild(
      makeCard(
        "SDK (min / target)",
        m && (m.minSdkVersion || m.targetSdkVersion)
          ? (m.minSdkVersion || "?") + " / " + (m.targetSdkVersion || "?")
          : "Unknown",
      ),
    );
    els.metaCards.appendChild(makeCard("APK File Size", formatBytes(report.fileSize)));
    els.metaCards.appendChild(makeCard("Uncompressed Size", formatBytes(report.totalUncompressed)));
    els.metaCards.appendChild(
      makeCard(
        "Native ABIs",
        report.abis.length ? report.abis.map((a) => a.abi).join(", ") : "None (Universal)",
      ),
    );

    // Size bar + legend + category table
    clearChildren(els.sizeBar);
    clearChildren(els.sizeLegend);
    clearChildren(els.catTbody);

    const denom = report.totalCompressed || report.fileSize || 1;
    for (const cat of report.categories) {
      const pct = (cat.compressed / denom) * 100;
      const seg = document.createElement("div");
      seg.className = "size-seg";
      seg.style.width = Math.max(pct, 0.5).toFixed(2) + "%";
      seg.style.background = CAT_COLORS[cat.id] || "var(--accent)";
      seg.title = cat.label + ": " + formatBytes(cat.compressed) + " (" + pct.toFixed(1) + "%)";
      els.sizeBar.appendChild(seg);

      const leg = document.createElement("span");
      leg.className = "legend-item";
      const dot = document.createElement("span");
      dot.className = "dot";
      dot.style.background = CAT_COLORS[cat.id] || "var(--accent)";
      const txt = document.createElement("span");
      txt.textContent = cat.label + " (" + formatPct(cat.compressed, denom) + ")";
      leg.appendChild(dot);
      leg.appendChild(txt);
      els.sizeLegend.appendChild(leg);

      els.catTbody.appendChild(
        makeRow([
          { text: cat.label },
          { text: String(cat.count), cls: "num" },
          { text: formatBytes(cat.compressed), cls: "num" },
          { text: formatBytes(cat.uncompressed), cls: "num" },
          { text: formatPct(cat.compressed, denom), cls: "num" },
        ]),
      );
    }

    // Native ABIs table
    clearChildren(els.abiTbody);
    if (report.abis.length) {
      els.abiSection.classList.remove("hidden");
      for (const abi of report.abis) {
        els.abiTbody.appendChild(
          makeRow([
            { text: abi.abi, cls: "mono" },
            { text: String(abi.count), cls: "num" },
            { text: formatBytes(abi.compressed), cls: "num" },
            { text: formatBytes(abi.uncompressed), cls: "num" },
          ]),
        );
      }
    } else {
      els.abiSection.classList.add("hidden");
    }

    // Largest files
    clearChildren(els.largestTbody);
    for (const f of report.largestFiles) {
      els.largestTbody.appendChild(
        makeRow([
          { text: f.name, cls: "mono" },
          { text: f.category },
          { text: formatBytes(f.compressedSize), cls: "num" },
          { text: formatBytes(f.uncompressedSize), cls: "num" },
        ]),
      );
    }

    renderFilesTable();
    renderManifestPanel(report);
  }

  function renderFilesTable() {
    if (!currentReport) return;
    const q = (els.fileSearch.value || "").trim().toLowerCase();
    const cat = els.fileCatFilter.value || "all";
    const sort = els.fileSort.value || "compressed";

    const filtered = currentReport.entries.filter((e) => {
      if (cat !== "all" && e.category !== cat) return false;
      if (q && !e.name.toLowerCase().includes(q)) return false;
      return true;
    });

    filtered.sort((a, b) => {
      if (sort === "uncompressed") return b.uncompressedSize - a.uncompressedSize;
      if (sort === "name") return a.name.localeCompare(b.name);
      return b.compressedSize - a.compressedSize;
    });

    const limit = 300;
    els.filesSummary.textContent =
      "Showing " +
      Math.min(filtered.length, limit) +
      " of " +
      filtered.length +
      " matching entries";

    clearChildren(els.filesTbody);
    for (const f of filtered.slice(0, limit)) {
      els.filesTbody.appendChild(
        makeRow([
          { text: f.name, cls: "mono" },
          { text: f.category },
          { text: formatBytes(f.compressedSize), cls: "num" },
          { text: formatBytes(f.uncompressedSize), cls: "num" },
        ]),
      );
    }
  }

  function renderManifestPanel(report) {
    if (report.manifestError) {
      els.manifestError.classList.remove("hidden");
      els.manifestError.textContent = "AndroidManifest.xml decode warning: " + report.manifestError;
    } else {
      els.manifestError.classList.add("hidden");
    }

    const m = report.manifest;
    clearChildren(els.permList);
    clearChildren(els.componentsWrap);

    if (!m) {
      els.permCount.textContent = "0";
      els.xmlPre.textContent = report.manifestXml || "(AndroidManifest.xml not found)";
      return;
    }

    els.permCount.textContent = String(m.permissions.length);
    if (!m.permissions.length) {
      const li = document.createElement("li");
      li.className = "pill-item";
      li.textContent = "No <uses-permission> declared";
      els.permList.appendChild(li);
    } else {
      for (const perm of m.permissions) {
        const li = document.createElement("li");
        li.className = "pill-item";
        li.textContent = perm;
        els.permList.appendChild(li);
      }
    }

    const groups = [
      { title: "Activities", items: m.activities },
      { title: "Services", items: m.services },
      { title: "Broadcast Receivers", items: m.receivers },
      { title: "Content Providers", items: m.providers },
    ];
    for (const g of groups) {
      if (!g.items.length) continue;
      const box = document.createElement("div");
      box.className = "comp-group";
      const t = document.createElement("div");
      t.className = "comp-group-title";
      t.textContent = g.title + " (" + g.items.length + ")";
      const ul = document.createElement("ul");
      ul.className = "comp-list";
      for (const item of g.items) {
        const li = document.createElement("li");
        li.className = "comp-row";
        const name = document.createElement("span");
        name.textContent = item.name;
        const bwrap = document.createElement("span");
        bwrap.className = "badges";
        if (item.isLauncher) bwrap.appendChild(makeBadge("LAUNCHER", "accent"));
        if (item.exported === true) bwrap.appendChild(makeBadge("exported", "warn"));
        li.appendChild(name);
        li.appendChild(bwrap);
        ul.appendChild(li);
      }
      box.appendChild(t);
      box.appendChild(ul);
      els.componentsWrap.appendChild(box);
    }

    els.xmlPre.textContent = report.manifestXml || "";
  }

  async function loadApk() {
    showBanner("info", "Analyzing APK structure...");
    try {
      if (!openidea || !openidea.document) {
        throw new Error("OpenIDEA document bridge is unavailable.");
      }
      const meta = await openidea.document.get().catch(() => ({ name: "application.apk" }));
      const size = await openidea.document.size();
      const readRange = (offset, length) => openidea.document.readRange(offset, length);
      const report = await Parser.analyzeApk(readRange, size);
      showBanner(null, "");
      renderReport(report, (meta && meta.name) || "application.apk");
    } catch (err) {
      showBanner("error", "Failed to analyze APK: " + (err instanceof Error ? err.message : String(err)));
    }
  }

  for (const tab of els.tabs) {
    tab.addEventListener("click", () => {
      const target = tab.getAttribute("data-tab");
      for (const t of els.tabs) t.classList.toggle("active", t === tab);
      for (const [key, panel] of Object.entries(els.panels)) {
        panel.classList.toggle("active", key === target);
      }
    });
  }

  els.fileSearch.addEventListener("input", renderFilesTable);
  els.fileCatFilter.addEventListener("change", renderFilesTable);
  els.fileSort.addEventListener("change", renderFilesTable);

  els.btnReload.addEventListener("click", () => void loadApk());

  els.btnInstall.addEventListener("click", () => {
    if (!openidea || typeof openidea.postMessage !== "function") return;
    els.btnInstall.disabled = true;
    showBanner("info", "Installing APK onto active Android device...");
    const packageName =
      currentReport && currentReport.manifest && currentReport.manifest.packageName
        ? currentReport.manifest.packageName
        : null;
    openidea.postMessage(JSON.stringify({ type: "installApk", packageName }));
  });

  els.btnCopyXml.addEventListener("click", async () => {
    const text = els.xmlPre.textContent || "";
    if (!text) return;
    try {
      if (navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(text);
        showBanner("info", "Copied decoded AndroidManifest.xml to clipboard.");
      }
    } catch {
      showBanner("warn", "Clipboard copy is restricted in this frame; select and copy from the XML box.");
    }
  });

  if (openidea && typeof openidea.onMessage === "function") {
    openidea.onMessage((raw) => {
      let msg;
      try {
        msg = typeof raw === "string" ? JSON.parse(raw) : raw;
      } catch {
        return;
      }
      if (msg && msg.type === "installResult") {
        els.btnInstall.disabled = false;
        showBanner(msg.ok ? "info" : "error", msg.message || "");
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

  void loadApk();
})();
