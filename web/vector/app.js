(function () {
  "use strict";

  const VC = window.VectorConverter;
  const openidea = window.openidea;

  const els = {
    stage: document.getElementById("stage"),
    viewport: document.getElementById("canvas-viewport"),
    artboard: document.getElementById("artboard"),
    svgMount: document.getElementById("svg-mount"),
    boundsOverlay: document.getElementById("bounds-overlay"),
    stateCard: document.getElementById("state-card"),
    stateTitle: document.getElementById("state-title"),
    stateDesc: document.getElementById("state-desc"),
    btnStateImport: document.getElementById("btn-state-import"),
    btnZoomOut: document.getElementById("btn-zoom-out"),
    btnZoomIn: document.getElementById("btn-zoom-in"),
    btnZoomFit: document.getElementById("btn-zoom-fit"),
    btnZoom1x: document.getElementById("btn-zoom-1x"),
    btnGrid: document.getElementById("btn-grid"),
    chkTint: document.getElementById("chk-tint"),
    inpTint: document.getElementById("inp-tint"),
    btnImportSvg: document.getElementById("btn-import-svg"),
    btnCopySvg: document.getElementById("btn-copy-svg"),
    btnExportSvg: document.getElementById("btn-export-svg"),
    importBanner: document.getElementById("import-banner"),
    importTitle: document.getElementById("import-title"),
    importMeta: document.getElementById("import-meta"),
    btnApplyImport: document.getElementById("btn-apply-import"),
    btnCopyImportXml: document.getElementById("btn-copy-import-xml"),
    btnSaveImportXml: document.getElementById("btn-save-import-xml"),
    btnCancelImport: document.getElementById("btn-cancel-import"),
    warningsDrawer: document.getElementById("warnings-drawer"),
    warningsList: document.getElementById("warnings-list"),
    btnCloseWarnings: document.getElementById("btn-close-warnings"),
    btnWarnings: document.getElementById("btn-warnings"),
    statFile: document.getElementById("stat-file"),
    statSize: document.getElementById("stat-size"),
    statViewport: document.getElementById("stat-viewport"),
    statCounts: document.getElementById("stat-counts"),
    statToast: document.getElementById("stat-toast"),
    segButtons: Array.from(document.querySelectorAll(".seg-btn")),
  };

  const state = {
    docVersion: 0,
    docName: "untitled.xml",
    docText: "",
    readOnly: false,
    parsedDoc: null,
    pendingImport: null, // { name, xml, doc }
    bgMode: "checker",
    zoomMode: "fit", // "fit" | "manual"
    zoom: 1,
    panX: 0,
    panY: 0,
    showGrid: false,
    tintEnabled: false,
    tintColor: "#4C8BF5",
    warningsOpen: false,
    renderTimer: null,
    toastTimer: null,
    dragging: false,
    dragStartX: 0,
    dragStartY: 0,
    dragOriginX: 0,
    dragOriginY: 0,
  };

  function showToast(msg) {
    els.statToast.textContent = msg;
    if (state.toastTimer) clearTimeout(state.toastTimer);
    state.toastTimer = setTimeout(() => {
      els.statToast.textContent = "";
    }, 2600);
  }

  function clearChildren(node) {
    while (node.firstChild) node.removeChild(node.firstChild);
  }

  function activeRenderDoc() {
    return state.pendingImport ? state.pendingImport.doc : state.parsedDoc;
  }

  function computeFitZoom(doc) {
    if (!doc) return 1;
    const rect = els.stage.getBoundingClientRect();
    const availW = Math.max(80, rect.width - 64);
    const availH = Math.max(80, rect.height - 64);
    const baseW = Math.max(1, doc.width);
    const baseH = Math.max(1, doc.height);
    const fit = Math.min(availW / baseW, availH / baseH);
    return Math.max(0.25, Math.min(12, fit));
  }

  function applyTransform() {
    const doc = activeRenderDoc();
    if (state.zoomMode === "fit" && doc) {
      state.zoom = computeFitZoom(doc);
      state.panX = 0;
      state.panY = 0;
    }
    els.viewport.style.transform =
      "translate(" +
      Math.round(state.panX) +
      "px, " +
      Math.round(state.panY) +
      "px) scale(" +
      state.zoom.toFixed(4) +
      ")";
    els.btnZoomFit.textContent =
      state.zoomMode === "fit" ? "Fit" : Math.round(state.zoom * 100) + "%";
  }

  function renderWarnings(warnings) {
    clearChildren(els.warningsList);
    if (!warnings || warnings.length === 0) {
      els.btnWarnings.classList.add("hidden");
      els.warningsDrawer.classList.add("hidden");
      state.warningsOpen = false;
      return;
    }
    els.btnWarnings.classList.remove("hidden");
    els.btnWarnings.textContent = warnings.length + (warnings.length === 1 ? " warning" : " warnings");
    for (const w of warnings) {
      const li = document.createElement("li");
      li.textContent = w;
      els.warningsList.appendChild(li);
    }
    els.warningsDrawer.classList.toggle("hidden", !state.warningsOpen);
  }

  function showStateCard(title, desc, isError) {
    clearChildren(els.svgMount);
    els.boundsOverlay.classList.add("hidden");
    els.stateTitle.textContent = title;
    els.stateDesc.textContent = desc;
    els.stateCard.classList.toggle("is-error", Boolean(isError));
    els.stateCard.classList.remove("hidden");
    els.btnCopySvg.disabled = true;
    els.btnExportSvg.disabled = true;
    els.statSize.textContent = "";
    els.statViewport.textContent = "";
    els.statCounts.textContent = "";
  }

  function renderDocument() {
    els.statFile.textContent = state.docName || "untitled.xml";
    const doc = activeRenderDoc();

    if (!doc) {
      const res = VC.parseVectorDrawable(state.docText);
      if (res.ok) {
        state.parsedDoc = res.doc;
      } else {
        state.parsedDoc = null;
        if (res.kind === "empty") {
          showStateCard("Empty XML Document", "Write a <vector> drawable or import an SVG file to generate Android VectorDrawable XML.", false);
        } else if (res.kind === "not-vector") {
          showStateCard(
            "Not a VectorDrawable (<" + res.rootTag + ">)",
            "This file is a <" + res.rootTag + "> resource rather than <vector>. Switch to Editor Only or import an SVG to convert.",
            false
          );
        } else {
          showStateCard("XML Syntax Error", res.message, true);
        }
        renderWarnings([]);
        return;
      }
    }

    const renderTarget = activeRenderDoc();
    if (!renderTarget) return;

    els.stateCard.classList.add("hidden");
    els.btnCopySvg.disabled = false;
    els.btnExportSvg.disabled = false;

    clearChildren(els.svgMount);
    const svgEl = VC.buildSvgElement(renderTarget, {
      tintOverride: state.tintEnabled ? state.tintColor : null,
      fallbackColor: state.tintEnabled ? state.tintColor : "#8899AA",
    });
    els.svgMount.appendChild(svgEl);
    els.boundsOverlay.classList.toggle("hidden", !state.showGrid);

    const counts = VC.countNodes(renderTarget.nodes);
    els.statSize.textContent = VC.fmtNum(renderTarget.width) + "×" + VC.fmtNum(renderTarget.height) + " dp";
    els.statViewport.textContent =
      "viewport " + VC.fmtNum(renderTarget.viewportWidth) + "×" + VC.fmtNum(renderTarget.viewportHeight);
    els.statCounts.textContent =
      counts.paths + (counts.paths === 1 ? " path" : " paths") +
      (counts.groups > 0 ? " · " + counts.groups + (counts.groups === 1 ? " group" : " groups") : "");

    renderWarnings(renderTarget.warnings);
    applyTransform();
  }

  function scheduleRenderFromSource() {
    if (state.renderTimer) clearTimeout(state.renderTimer);
    state.renderTimer = setTimeout(() => {
      state.renderTimer = null;
      const res = VC.parseVectorDrawable(state.docText);
      state.parsedDoc = res.ok ? res.doc : null;
      renderDocument();
    }, 50);
  }

  async function copyText(text, label) {
    try {
      if (navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(text);
        showToast(label + " copied");
        return;
      }
    } catch (_err) {
      // Fallback below
    }
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    try {
      document.execCommand("copy");
      showToast(label + " copied");
    } catch (_err) {
      showToast("Copy failed");
    } finally {
      document.body.removeChild(ta);
    }
  }

  function stemOf(fileName) {
    const base = String(fileName || "vector").split(/[\\/]/).pop() || "vector";
    const idx = base.lastIndexOf(".");
    return idx > 0 ? base.slice(0, idx) : base;
  }

  function setPendingImport(imported) {
    state.pendingImport = imported;
    if (!imported) {
      els.importBanner.classList.add("hidden");
      renderDocument();
      return;
    }
    els.importTitle.textContent = "Previewing imported SVG: " + imported.name;
    const warnCount = imported.doc.warnings.length;
    els.importMeta.textContent =
      VC.fmtNum(imported.doc.width) +
      "×" +
      VC.fmtNum(imported.doc.height) +
      "dp" +
      (warnCount ? " · " + warnCount + " warning(s)" : "");
    els.btnApplyImport.disabled = state.readOnly || !openidea || !openidea.document;
    els.importBanner.classList.remove("hidden");
    state.zoomMode = "fit";
    renderDocument();
  }

  async function handleImportSvg() {
    if (!openidea || !openidea.openFile) {
      showToast("openFile unavailable");
      return;
    }
    try {
      const picked = await openidea.openFile({
        filters: [{ name: "SVG Vector", extensions: ["svg"] }],
      });
      if (!picked || !picked.data) return;
      const bytes = picked.data instanceof Uint8Array ? picked.data : new Uint8Array(picked.data);
      const svgText = new TextDecoder("utf-8").decode(bytes);
      const res = VC.parseSvg(svgText);
      if (!res.ok) {
        showToast("SVG parse error: " + res.message);
        return;
      }
      const xml = VC.vectorToAndroidXml(res.doc);
      setPendingImport({ name: picked.name || "imported.svg", xml, doc: res.doc });
    } catch (err) {
      showToast("Import failed: " + (err && err.message ? err.message : String(err)));
    }
  }

  async function handleApplyImport() {
    if (!state.pendingImport || !openidea || !openidea.document) return;
    const xml = state.pendingImport.xml;
    try {
      const newVer = await openidea.document.replace(state.docVersion, xml);
      state.docVersion = newVer;
      state.docText = xml;
      setPendingImport(null);
      showToast("Applied VectorDrawable XML (Undo supported)");
    } catch (err) {
      if (err && String(err.message).includes("stale")) {
        try {
          const fresh = await openidea.document.get();
          state.docVersion = fresh.version;
          const newVer = await openidea.document.replace(state.docVersion, xml);
          state.docVersion = newVer;
          state.docText = xml;
          setPendingImport(null);
          showToast("Applied VectorDrawable XML");
          return;
        } catch (retryErr) {
          showToast("Apply failed: " + String(retryErr.message || retryErr));
          return;
        }
      }
      showToast("Apply failed: " + (err && err.message ? err.message : String(err)));
    }
  }

  async function handleExportSvg() {
    const doc = activeRenderDoc();
    if (!doc) return;
    const svgText = VC.vectorToSvgString(doc, {
      tintOverride: state.tintEnabled ? state.tintColor : null,
    });
    if (!openidea || !openidea.saveFile) {
      await copyText(svgText, "SVG");
      return;
    }
    try {
      const saved = await openidea.saveFile({
        name: stemOf(state.docName) + ".svg",
        data: svgText,
        filters: [{ name: "SVG Vector", extensions: ["svg"] }],
      });
      if (saved) showToast("Exported SVG");
    } catch (err) {
      showToast("Export failed: " + (err && err.message ? err.message : String(err)));
    }
  }

  async function handleSaveImportXml() {
    if (!state.pendingImport || !openidea || !openidea.saveFile) return;
    const outName = VC.sanitizeAndroidDrawableName(stemOf(state.pendingImport.name)) + ".xml";
    try {
      const saved = await openidea.saveFile({
        name: outName,
        data: state.pendingImport.xml,
        filters: [{ name: "Android VectorDrawable XML", extensions: ["xml"] }],
      });
      if (saved) showToast("Saved " + outName);
    } catch (err) {
      showToast("Save failed: " + (err && err.message ? err.message : String(err)));
    }
  }

  // Bind UI controls
  for (const btn of els.segButtons) {
    btn.addEventListener("click", () => {
      const mode = btn.dataset.bg || "checker";
      state.bgMode = mode;
      for (const b of els.segButtons) b.classList.toggle("active", b === btn);
      els.stage.classList.remove("bg-checker", "bg-light", "bg-dark", "bg-theme");
      els.stage.classList.add("bg-" + mode);
    });
  }

  function stepZoom(factor) {
    state.zoomMode = "manual";
    state.zoom = Math.max(0.25, Math.min(16, state.zoom * factor));
    applyTransform();
  }

  els.btnZoomIn.addEventListener("click", () => stepZoom(1.25));
  els.btnZoomOut.addEventListener("click", () => stepZoom(0.8));
  els.btnZoomFit.addEventListener("click", () => {
    state.zoomMode = "fit";
    state.panX = 0;
    state.panY = 0;
    applyTransform();
  });
  els.btnZoom1x.addEventListener("click", () => {
    state.zoomMode = "manual";
    state.zoom = 1;
    state.panX = 0;
    state.panY = 0;
    applyTransform();
  });

  els.btnGrid.addEventListener("click", () => {
    state.showGrid = !state.showGrid;
    els.btnGrid.setAttribute("aria-pressed", String(state.showGrid));
    els.boundsOverlay.classList.toggle("hidden", !state.showGrid || !activeRenderDoc());
  });

  els.chkTint.addEventListener("change", () => {
    state.tintEnabled = els.chkTint.checked;
    renderDocument();
  });
  els.inpTint.addEventListener("input", () => {
    state.tintColor = els.inpTint.value;
    if (!state.tintEnabled) {
      state.tintEnabled = true;
      els.chkTint.checked = true;
    }
    renderDocument();
  });

  els.btnImportSvg.addEventListener("click", handleImportSvg);
  els.btnStateImport.addEventListener("click", handleImportSvg);
  els.btnCopySvg.addEventListener("click", () => {
    const doc = activeRenderDoc();
    if (!doc) return;
    const svg = VC.vectorToSvgString(doc, { tintOverride: state.tintEnabled ? state.tintColor : null });
    void copyText(svg, "SVG");
  });
  els.btnExportSvg.addEventListener("click", handleExportSvg);

  els.btnApplyImport.addEventListener("click", handleApplyImport);
  els.btnCopyImportXml.addEventListener("click", () => {
    if (state.pendingImport) void copyText(state.pendingImport.xml, "XML");
  });
  els.btnSaveImportXml.addEventListener("click", handleSaveImportXml);
  els.btnCancelImport.addEventListener("click", () => setPendingImport(null));

  els.btnWarnings.addEventListener("click", () => {
    state.warningsOpen = !state.warningsOpen;
    els.warningsDrawer.classList.toggle("hidden", !state.warningsOpen);
  });
  els.btnCloseWarnings.addEventListener("click", () => {
    state.warningsOpen = false;
    els.warningsDrawer.classList.add("hidden");
  });

  // Mouse wheel zoom & drag-to-pan on canvas
  els.stage.addEventListener(
    "wheel",
    (e) => {
      if (!activeRenderDoc()) return;
      e.preventDefault();
      stepZoom(e.deltaY < 0 ? 1.12 : 0.89);
    },
    { passive: false }
  );

  els.stage.addEventListener("pointerdown", (e) => {
    if (e.button !== 0 || !activeRenderDoc()) return;
    if (e.target.closest(".state-card")) return;
    state.dragging = true;
    state.zoomMode = "manual";
    state.dragStartX = e.clientX;
    state.dragStartY = e.clientY;
    state.dragOriginX = state.panX;
    state.dragOriginY = state.panY;
    els.stage.classList.add("dragging");
    els.stage.setPointerCapture(e.pointerId);
  });

  els.stage.addEventListener("pointermove", (e) => {
    if (!state.dragging) return;
    state.panX = state.dragOriginX + (e.clientX - state.dragStartX);
    state.panY = state.dragOriginY + (e.clientY - state.dragStartY);
    applyTransform();
  });

  const stopDrag = () => {
    if (!state.dragging) return;
    state.dragging = false;
    els.stage.classList.remove("dragging");
  };
  els.stage.addEventListener("pointerup", stopDrag);
  els.stage.addEventListener("pointercancel", stopDrag);

  window.addEventListener("resize", () => {
    if (state.zoomMode === "fit") applyTransform();
  });

  // Bootstrap from OpenIDEA document bridge
  async function init() {
    if (openidea && openidea.document) {
      openidea.document.onChange((update) => {
        state.docVersion = update.version;
        state.docText = update.text || "";
        if (!state.pendingImport) {
          scheduleRenderFromSource();
        }
      });
      try {
        const initial = await openidea.document.get();
        state.docVersion = initial.version || 0;
        state.docText = initial.text || "";
        state.readOnly = Boolean(initial.readOnly);
        state.docName = initial.name || "untitled.xml";
      } catch (err) {
        showStateCard("Cannot Load Document", String(err && err.message ? err.message : err), true);
        return;
      }
    }
    const res = VC.parseVectorDrawable(state.docText);
    state.parsedDoc = res.ok ? res.doc : null;
    renderDocument();
  }

  void init();
})();
