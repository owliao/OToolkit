(function () {
  "use strict";

  const openidea = window.openidea;
  const SVG_NS = "http://www.w3.org/2000/svg";

  const els = {
    statusDot: document.getElementById("status-dot"),
    topbarActions: document.getElementById("topbar-actions"),
    envBanner: document.getElementById("env-banner"),
    noticeBanner: document.getElementById("notice-banner"),
    devicesBadge: document.getElementById("devices-badge"),
    devicesList: document.getElementById("devices-list"),
    btnLaunchAvd: document.getElementById("btn-launch-avd"),
    btnConfigureApp: document.getElementById("btn-configure-app"),
    appCard: document.getElementById("app-card"),
    btnBuildRun: document.getElementById("btn-build-run"),
    btnBuildRunIcon: document.getElementById("btn-build-run-icon"),
    ctaVariantPill: document.getElementById("cta-variant-pill"),
    appLifecycleGrid: document.getElementById("app-lifecycle-grid"),
    appToolsGrid: document.getElementById("app-tools-grid"),
    recentSection: document.getElementById("recent-section"),
    recentBadge: document.getElementById("recent-badge"),
    recentList: document.getElementById("recent-list"),
    dashboardView: document.getElementById("dashboard-view"),
    setupView: document.getElementById("setup-view"),
    btnSetupBack: document.getElementById("btn-setup-back"),
    btnSetupRecheck: document.getElementById("btn-setup-recheck"),
    osTabs: document.getElementById("os-tabs"),
    setupCards: document.getElementById("setup-cards"),
    footerStatus: document.getElementById("footer-status"),
    btnFooterSetup: document.getElementById("btn-footer-setup"),
    btnFooterLogcat: document.getElementById("btn-footer-logcat"),
  };

  function detectDefaultOs() {
    const ua = (navigator.userAgent || navigator.platform || "").toLowerCase();
    if (ua.includes("win")) return "windows";
    if (ua.includes("linux") && !ua.includes("android")) return "linux";
    return "macos";
  }

  const state = {
    devicesLoaded: false,
    envError: null,
    devices: [],
    activeSerial: null,
    app: null,
    recentWifi: [],
    recentDeepLinks: [],
    statusMessage: "Ready",
    tools: {
      adbReady: true,
      gradleGranted: false,
      emulatorGranted: false,
      scrcpyGranted: false,
    },
    showSetup: false,
    setupFocusTool: null,
    selectedOs: detectDefaultOs(),
  };

  const SETUP_GUIDES = [
    {
      id: "adb",
      name: "ADB (Android Platform-Tools)",
      required: true,
      desc: "Required for device discovery, Wi-Fi ADB, Logcat, Device Files, and ADB Idea actions.",
      url: "https://developer.android.com/tools/releases/platform-tools",
      urlLabel: "Platform-Tools Download ↗",
      commands: {
        macos: "brew install --cask android-platform-tools",
        windows: "winget install Google.PlatformTools",
        linux: "sudo apt install android-tools-adb",
      },
      note: "Included automatically if Android Studio is already installed.",
    },
    {
      id: "scrcpy",
      name: "Scrcpy (Screen Mirroring)",
      required: false,
      desc: "Optional — mirrors and controls your Android device screen at 60 FPS.",
      url: "https://github.com/Genymobile/scrcpy/releases",
      urlLabel: "GitHub Releases ↗",
      commands: {
        macos: "brew install scrcpy",
        windows: "winget install Genymobile.scrcpy",
        linux: "sudo apt install scrcpy",
      },
      note: "Enable optional process:scrcpy permission after installing.",
    },
    {
      id: "emulator",
      name: "Android Emulator (AVD)",
      required: false,
      desc: "Optional — discovers and launches local Android Virtual Devices.",
      url: "https://developer.android.com/studio",
      urlLabel: "Android Studio ↗",
      commands: {
        macos: "sdkmanager \"emulator\" \"platform-tools\"",
        windows: "sdkmanager \"emulator\" \"platform-tools\"",
        linux: "sdkmanager \"emulator\" \"platform-tools\"",
      },
      note: "Install via Android Studio › SDK Manager › Android Emulator.",
    },
    {
      id: "gradle",
      name: "Gradle (Build & Run)",
      required: false,
      desc: "Optional — powers Build, Install & Run and top-bar Run Configurations.",
      url: "https://gradle.org/install/",
      urlLabel: "Gradle Install ↗",
      commands: {
        macos: "brew install gradle",
        windows: "winget install Gradle.Gradle",
        linux: "sdk install gradle",
      },
      note: "Projects with ./gradlew automatically download Gradle on first build.",
    },
  ];

  function post(msg) {
    if (openidea && typeof openidea.postMessage === "function") {
      openidea.postMessage(JSON.stringify(msg));
    }
  }

  function clear(node) {
    while (node.firstChild) node.removeChild(node.firstChild);
  }

  // Pure DOM SVG builder using createElementNS only.
  const ICON_PATHS = {
    refresh: [
      { tag: "path", d: "M21 12a9 9 0 1 1-2.64-6.36" },
      { tag: "polyline", points: "21 3 21 9 15 9" },
    ],
    wifi: [
      { tag: "path", d: "M5 12.55a11 11 0 0 1 14.08 0" },
      { tag: "path", d: "M8.53 16.11a6 6 0 0 1 6.95 0" },
      { tag: "circle", cx: "12", cy: "20", r: "1" },
    ],
    bolt: [{ tag: "polygon", points: "13 2 3 14 12 14 11 22 21 10 12 10 13 2" }],
    phone: [
      { tag: "rect", x: "6", y: "2.5", width: "12", height: "19", rx: "2.5" },
      { tag: "line", x1: "10", y1: "5.5", x2: "14", y2: "5.5" },
      { tag: "circle", cx: "12", cy: "18.5", r: "0.75" },
    ],
    screen: [
      { tag: "rect", x: "3", y: "4", width: "18", height: "13", rx: "2" },
      { tag: "line", x1: "8", y1: "21", x2: "16", y2: "21" },
      { tag: "line", x1: "12", y1: "17", x2: "12", y2: "21" },
    ],
    logcat: [
      { tag: "path", d: "M4 6h16" },
      { tag: "path", d: "M4 12h12" },
      { tag: "path", d: "M4 18h8" },
    ],
    logsAll: [
      { tag: "rect", x: "3", y: "4", width: "18", height: "16", rx: "2" },
      { tag: "line", x1: "7", y1: "9", x2: "17", y2: "9" },
      { tag: "line", x1: "7", y1: "13", x2: "17", y2: "13" },
      { tag: "line", x1: "7", y1: "17", x2: "13", y2: "17" },
    ],
    folder: [
      { tag: "path", d: "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" },
    ],
    terminal: [
      { tag: "polyline", points: "4 17 10 11 4 5" },
      { tag: "line", x1: "12", y1: "19", x2: "20", y2: "19" },
    ],
    camera: [
      { tag: "path", d: "M4 8h3l2-2h6l2 2h3a1.5 1.5 0 0 1 1.5 1.5v9A1.5 1.5 0 0 1 20 20H4a1.5 1.5 0 0 1-1.5-1.5v-9A1.5 1.5 0 0 1 4 8z" },
      { tag: "circle", cx: "12", cy: "14", r: "3" },
    ],
    play: [{ tag: "polygon", points: "6 4 20 12 6 20 6 4" }],
    restart: [
      { tag: "path", d: "M3 12a9 9 0 1 0 3-6.7L3 8" },
      { tag: "polyline", points: "3 3 3 8 8 8" },
    ],
    stop: [{ tag: "rect", x: "6", y: "6", width: "12", height: "12", rx: "2" }],
    broom: [
      { tag: "path", d: "M3 21l6-6" },
      { tag: "path", d: "M15 3l6 6-9 9-6-6 9-9z" },
    ],
    trash: [
      { tag: "polyline", points: "3 6 5 6 21 6" },
      { tag: "path", d: "M8 6V4h8v2" },
      { tag: "path", d: "M6 6l1 14h10l1-14" },
    ],
    shield: [
      { tag: "path", d: "M12 3l7 3v6c0 4.5-3 7.5-7 9-4-1.5-7-4.5-7-9V6l7-3z" },
    ],
    link: [
      { tag: "path", d: "M10 13a5 5 0 0 0 7.54.54l2-2a5 5 0 0 0-7.07-7.07l-1.2 1.2" },
      { tag: "path", d: "M14 11a5 5 0 0 0-7.54-.54l-2 2a5 5 0 0 0 7.07 7.07l1.2-1.2" },
    ],
    grid: [
      { tag: "rect", x: "3", y: "3", width: "7", height: "7", rx: "1" },
      { tag: "rect", x: "14", y: "3", width: "7", height: "7", rx: "1" },
      { tag: "rect", x: "3", y: "14", width: "7", height: "7", rx: "1" },
      { tag: "rect", x: "14", y: "14", width: "7", height: "7", rx: "1" },
    ],
    box: [
      { tag: "path", d: "M12 3l8 4.5v9L12 21l-8-4.5v-9L12 3z" },
      { tag: "polyline", points: "4 7.5 12 12 20 7.5" },
      { tag: "line", x1: "12", y1: "12", x2: "12", y2: "21" },
    ],
    wrench: [
      { tag: "path", d: "M14.7 6.3a4 4 0 0 0-5.4 5.4l-5.6 5.6a1.6 1.6 0 0 0 2.3 2.3l5.6-5.6a4 4 0 0 0 5.4-5.4l-2.2 2.2-2.3-2.3 2.2-2.2z" },
    ],
  };

  function svgIcon(name, size) {
    const px = size || 14;
    const svg = document.createElementNS(SVG_NS, "svg");
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("width", String(px));
    svg.setAttribute("height", String(px));
    svg.setAttribute("fill", "none");
    svg.setAttribute("stroke", "currentColor");
    svg.setAttribute("stroke-width", "1.8");
    svg.setAttribute("stroke-linecap", "round");
    svg.setAttribute("stroke-linejoin", "round");
    svg.setAttribute("aria-hidden", "true");
    const defs = ICON_PATHS[name] || [];
    for (const def of defs) {
      const node = document.createElementNS(SVG_NS, def.tag);
      for (const [k, v] of Object.entries(def)) {
        if (k !== "tag") node.setAttribute(k, v);
      }
      svg.appendChild(node);
    }
    return svg;
  }

  function copyText(text, btn) {
    const markCopied = () => {
      const prev = btn.textContent;
      btn.textContent = "Copied ✓";
      setTimeout(() => {
        btn.textContent = prev;
      }, 1400);
    };
    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      navigator.clipboard.writeText(text).then(markCopied).catch(() => fallbackCopy(text, markCopied));
    } else {
      fallbackCopy(text, markCopied);
    }
  }

  function fallbackCopy(text, onDone) {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.setAttribute("readonly", "");
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    try {
      document.execCommand("copy");
      onDone();
    } catch {
      // Clipboard blocked in sandbox; user can select from code box directly.
    }
    document.body.removeChild(ta);
  }

  function openSetupGuide(focusTool) {
    state.showSetup = true;
    state.setupFocusTool = focusTool || null;
    renderViewMode();
    renderSetupGuide();
  }

  function closeSetupGuide() {
    state.showSetup = false;
    state.setupFocusTool = null;
    renderViewMode();
  }

  function renderViewMode() {
    els.dashboardView.classList.toggle("hidden", state.showSetup);
    els.setupView.classList.toggle("hidden", !state.showSetup);
  }

  function showNotice(level, message, setupTool) {
    clear(els.noticeBanner);
    if (!message) {
      els.noticeBanner.classList.add("hidden");
      return;
    }
    els.noticeBanner.className = "notice-bar " + (level || "info");
    const text = document.createElement("span");
    text.className = "notice-text";
    text.textContent = message;
    els.noticeBanner.appendChild(text);

    if (setupTool) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "notice-action";
      btn.textContent = "Install Guide";
      btn.addEventListener("click", () => openSetupGuide(setupTool));
      els.noticeBanner.appendChild(btn);
    }
  }

  let setupTopBtn = null;

  function initStaticChrome() {
    // Topbar icon buttons
    const topBtns = [
      { id: "refresh", icon: "refresh", title: "Refresh ADB Devices", onClick: () => post({ type: "refresh" }) },
      { id: "wifi", icon: "wifi", title: "ADB Wi-Fi Debugging", onClick: () => post({ type: "wifiMenu" }) },
      { id: "logcat", icon: "logcat", title: "Open Logcat", onClick: () => post({ type: "openLogcat" }) },
      { id: "quick", icon: "bolt", title: "ADB Idea Quick Menu", onClick: () => post({ type: "quickMenu" }) },
      {
        id: "setup",
        icon: "wrench",
        title: "Environment & Install Guide",
        onClick: () => (state.showSetup ? closeSetupGuide() : openSetupGuide(state.envError ? "adb" : null)),
      },
    ];
    clear(els.topbarActions);
    for (const def of topBtns) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "icon-btn";
      btn.title = def.title;
      btn.setAttribute("aria-label", def.title);
      btn.appendChild(svgIcon(def.icon, 14));
      btn.addEventListener("click", def.onClick);
      if (def.id === "setup") setupTopBtn = btn;
      els.topbarActions.appendChild(btn);
    }

    clear(els.btnBuildRunIcon);
    els.btnBuildRunIcon.appendChild(svgIcon("play", 13));

    // App Lifecycle Tiles (3x2)
    const lifecycleDefs = [
      { action: "start", label: "Start", icon: "play", danger: false, title: "Start App on active device" },
      { action: "restart", label: "Restart", icon: "restart", danger: false, title: "Force-stop and restart App" },
      { action: "kill", label: "Kill", icon: "stop", danger: true, title: "Force-stop App process" },
      { action: "clear_restart", label: "Clear & Run", icon: "broom", danger: false, title: "Clear App data and relaunch" },
      { action: "clear", label: "Clear Data", icon: "trash", danger: true, title: "Clear App storage data" },
      { action: "uninstall", label: "Uninstall", icon: "trash", danger: true, title: "Uninstall App from device" },
    ];
    clear(els.appLifecycleGrid);
    for (const def of lifecycleDefs) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "action-tile" + (def.danger ? " danger" : "");
      btn.title = def.title;
      btn.appendChild(svgIcon(def.icon, 12));
      const span = document.createElement("span");
      span.textContent = def.label;
      btn.appendChild(span);
      btn.addEventListener("click", () => post({ type: "appAction", action: def.action }));
      els.appLifecycleGrid.appendChild(btn);
    }

    // App Debug Tools Tiles (2x2)
    const toolDefs = [
      { action: "permissions", label: "Permissions", icon: "shield", title: "Grant or revoke runtime permissions" },
      { action: "deeplink", label: "Deep Link", icon: "link", title: "Send Android Intent / Deep Link URI" },
      { action: "layout_bounds", label: "Layout Bounds", icon: "grid", title: "Toggle Android debug layout bounds" },
      { action: "sandbox_files", label: "App Sandbox", icon: "box", title: "Browse Debug App private files (run-as)" },
    ];
    clear(els.appToolsGrid);
    for (const def of toolDefs) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "action-tile";
      btn.title = def.title;
      btn.appendChild(svgIcon(def.icon, 12));
      const span = document.createElement("span");
      span.textContent = def.label;
      btn.appendChild(span);
      btn.addEventListener("click", () => post({ type: "appAction", action: def.action }));
      els.appToolsGrid.appendChild(btn);
    }
  }

  function renderTopStatus() {
    const onlineCount = state.devices.filter((d) => d.isOnline).length;
    if (state.envError) {
      els.statusDot.className = "status-dot error";
    } else if (onlineCount > 0) {
      els.statusDot.className = "status-dot online";
    } else if (state.devices.length > 0) {
      els.statusDot.className = "status-dot warn";
    } else {
      els.statusDot.className = "status-dot idle";
    }

    els.devicesBadge.textContent = state.devicesLoaded
      ? onlineCount + " online"
      : String(state.devices.length);
  }

  function renderEnvBanner() {
    clear(els.envBanner);
    if (!state.envError) {
      els.envBanner.classList.add("hidden");
      return;
    }
    els.envBanner.classList.remove("hidden");

    const head = document.createElement("div");
    head.className = "alert-head";
    const title = document.createElement("span");
    title.className = "alert-title";
    title.textContent = "ADB Unavailable";
    const btnGroup = document.createElement("div");
    btnGroup.className = "device-badges";
    const guideBtn = document.createElement("button");
    guideBtn.type = "button";
    guideBtn.className = "alert-btn";
    guideBtn.textContent = "Install Guide";
    guideBtn.addEventListener("click", () => openSetupGuide("adb"));
    const retryBtn = document.createElement("button");
    retryBtn.type = "button";
    retryBtn.className = "alert-btn";
    retryBtn.textContent = "Retry";
    retryBtn.addEventListener("click", () => post({ type: "envWarning" }));
    btnGroup.appendChild(guideBtn);
    btnGroup.appendChild(retryBtn);
    head.appendChild(title);
    head.appendChild(btnGroup);

    const detail = document.createElement("div");
    detail.className = "alert-detail";
    detail.textContent = state.envError;

    els.envBanner.appendChild(head);
    els.envBanner.appendChild(detail);
  }

  function renderDevices() {
    clear(els.devicesList);

    if (!state.devices.length) {
      const empty = document.createElement("div");
      empty.className = "empty-card";

      const iconWrap = document.createElement("div");
      iconWrap.className = "empty-icon";
      iconWrap.appendChild(svgIcon("phone", 24));
      empty.appendChild(iconWrap);

      const title = document.createElement("div");
      title.className = "empty-title";
      title.textContent = state.devicesLoaded
        ? "No Android devices connected"
        : "Detect connected devices";
      empty.appendChild(title);

      const sub = document.createElement("div");
      sub.className = "empty-sub";
      sub.textContent = "Connect USB, pair Wi-Fi debugging, or start an AVD emulator.";
      empty.appendChild(sub);

      const actions = document.createElement("div");
      actions.className = "empty-actions";

      const scanBtn = document.createElement("button");
      scanBtn.type = "button";
      scanBtn.className = "soft-btn";
      scanBtn.appendChild(svgIcon("refresh", 12));
      scanBtn.appendChild(document.createTextNode("Scan ADB"));
      scanBtn.addEventListener("click", () => post({ type: "refresh" }));

      const wifiBtn = document.createElement("button");
      wifiBtn.type = "button";
      wifiBtn.className = "soft-btn";
      wifiBtn.appendChild(svgIcon("wifi", 12));
      wifiBtn.appendChild(document.createTextNode("Wi-Fi"));
      wifiBtn.addEventListener("click", () => post({ type: "wifiMenu" }));

      actions.appendChild(scanBtn);
      actions.appendChild(wifiBtn);
      empty.appendChild(actions);
      els.devicesList.appendChild(empty);
      return;
    }

    const showExpandedActions = (dev) => dev.isActive || state.devices.length === 1;

    for (const dev of state.devices) {
      const card = document.createElement("div");
      card.className =
        "device-card" + (dev.isActive ? " active" : " clickable");

      if (!dev.isActive) {
        card.addEventListener("click", () => {
          post({ type: "selectDevice", serial: dev.serial });
        });
      }

      // Row 1: status dot + name + pills
      const top = document.createElement("div");
      top.className = "device-top";

      const nameWrap = document.createElement("div");
      nameWrap.className = "device-name-wrap";

      const dot = document.createElement("span");
      dot.className =
        "status-dot " + (dev.isOnline ? "online" : dev.state === "offline" ? "error" : "warn");
      nameWrap.appendChild(dot);

      const name = document.createElement("span");
      name.className = "device-name";
      name.textContent = dev.displayName;
      name.title = dev.displayName;
      nameWrap.appendChild(name);
      top.appendChild(nameWrap);

      const badges = document.createElement("div");
      badges.className = "device-badges";

      const transportPill = document.createElement("span");
      transportPill.className = "pill";
      transportPill.textContent = dev.transport;
      badges.appendChild(transportPill);

      if (dev.androidVersion) {
        const verPill = document.createElement("span");
        verPill.className = "pill";
        verPill.textContent = "API " + dev.androidVersion;
        if (/^\d+(\.\d+)?$/.test(dev.androidVersion)) {
          verPill.textContent = "Android " + dev.androidVersion;
        }
        badges.appendChild(verPill);
      }

      if (!dev.isOnline) {
        const stPill = document.createElement("span");
        stPill.className = "pill " + (dev.state === "offline" ? "danger" : "warn");
        stPill.textContent = dev.state.replace("_", " ");
        badges.appendChild(stPill);
      } else if (dev.isActive) {
        const actPill = document.createElement("span");
        actPill.className = "pill accent";
        actPill.textContent = "Active";
        badges.appendChild(actPill);
      }

      top.appendChild(badges);
      card.appendChild(top);

      // Row 2: serial + contextual pill button
      const meta = document.createElement("div");
      meta.className = "device-meta";

      const serial = document.createElement("span");
      serial.className = "device-serial";
      serial.textContent = dev.serial;
      serial.title = dev.serial;
      meta.appendChild(serial);

      if (!dev.isOnline) {
        const fixBtn = document.createElement("button");
        fixBtn.type = "button";
        fixBtn.className = "mini-pill-btn";
        fixBtn.textContent = "Diagnose / Retry";
        fixBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          post({ type: "deviceAction", serial: dev.serial, action: "fix_status" });
        });
        meta.appendChild(fixBtn);
      } else if (!dev.isActive) {
        const useBtn = document.createElement("button");
        useBtn.type = "button";
        useBtn.className = "mini-pill-btn";
        useBtn.textContent = "Use";
        useBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          post({ type: "selectDevice", serial: dev.serial });
        });
        meta.appendChild(useBtn);
      } else if (dev.isUsb) {
        const wifiBtn = document.createElement("button");
        wifiBtn.type = "button";
        wifiBtn.className = "mini-pill-btn";
        wifiBtn.title = "Switch this USB device to Wi-Fi ADB (tcpip:5555)";
        wifiBtn.appendChild(svgIcon("wifi", 11));
        wifiBtn.appendChild(document.createTextNode("To Wi-Fi"));
        wifiBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          post({ type: "deviceAction", serial: dev.serial, action: "wifi_switch" });
        });
        meta.appendChild(wifiBtn);
      } else if (dev.isWifi) {
        const discBtn = document.createElement("button");
        discBtn.type = "button";
        discBtn.className = "mini-pill-btn danger";
        discBtn.title = "Disconnect Wi-Fi ADB device";
        discBtn.textContent = "Disconnect";
        discBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          post({ type: "deviceAction", serial: dev.serial, action: "wifi_disconn" });
        });
        meta.appendChild(discBtn);
      }

      card.appendChild(meta);

      // Row 3: Symmetric 3x2 tool grid for online active device (or single device)
      if (dev.isOnline && showExpandedActions(dev)) {
        const grid = document.createElement("div");
        grid.className = "device-actions-grid";
        const devTools = [
          { action: "scrcpy", label: "Scrcpy", icon: "screen", title: "Mirror screen with Scrcpy" },
          { action: "logcat_app", label: "Logcat", icon: "logcat", title: "Open App-only Logcat" },
          { action: "logcat_all", label: "All Logs", icon: "logsAll", title: "Open full device Logcat" },
          { action: "files", label: "Files", icon: "folder", title: "Open Device File Explorer" },
          { action: "shell", label: "Shell", icon: "terminal", title: "Open ADB Shell terminal" },
          { action: "screenshot", label: "Shot", icon: "camera", title: "Capture screenshot to project" },
        ];
        for (const t of devTools) {
          const btn = document.createElement("button");
          btn.type = "button";
          btn.className = "dev-tile";
          btn.title = t.title;
          btn.appendChild(svgIcon(t.icon, 14));
          const lbl = document.createElement("span");
          lbl.textContent = t.label;
          btn.appendChild(lbl);
          btn.addEventListener("click", (e) => {
            e.stopPropagation();
            post({ type: "deviceAction", serial: dev.serial, action: t.action });
          });
          grid.appendChild(btn);
        }
        card.appendChild(grid);
      }

      els.devicesList.appendChild(card);
    }
  }

  function renderAppCard() {
    clear(els.appCard);
    if (!state.app) {
      const idEl = document.createElement("div");
      idEl.className = "app-id muted";
      idEl.textContent = "No Android app module detected";
      const sub = document.createElement("div");
      sub.className = "app-sub";
      sub.textContent = "Click Configure to set package ID & launcher activity.";
      els.appCard.appendChild(idEl);
      els.appCard.appendChild(sub);
      els.ctaVariantPill.classList.add("hidden");
      return;
    }

    const idEl = document.createElement("div");
    idEl.className = "app-id";
    idEl.textContent = state.app.applicationId;
    idEl.title = state.app.applicationId;
    els.appCard.appendChild(idEl);

    const subRow = document.createElement("div");
    subRow.className = "app-sub-row";

    const sub = document.createElement("span");
    sub.className = "app-sub";
    const parts = [];
    if (state.app.subtitle) parts.push(state.app.subtitle);
    if (state.app.launcherShort) parts.push(state.app.launcherShort);
    sub.textContent = parts.join(" · ") || "Android Application";
    sub.title = sub.textContent;
    subRow.appendChild(sub);

    if (state.app.permissionCount > 0) {
      const permPill = document.createElement("span");
      permPill.className = "pill";
      permPill.textContent = state.app.permissionCount + " perms";
      subRow.appendChild(permPill);
    }

    els.appCard.appendChild(subRow);

    // Extract variant badge from subtitle if available (e.g. ":app · debug")
    const subParts = (state.app.subtitle || "").split("·").map((s) => s.trim()).filter(Boolean);
    const variantHint = subParts.length >= 2 ? subParts[1] : "";
    if (variantHint) {
      els.ctaVariantPill.textContent = variantHint;
      els.ctaVariantPill.classList.remove("hidden");
    } else {
      els.ctaVariantPill.classList.add("hidden");
    }
  }

  function renderRecent() {
    clear(els.recentList);
    const total = state.recentWifi.length + state.recentDeepLinks.length;
    if (total === 0) {
      els.recentSection.classList.add("hidden");
      return;
    }
    els.recentSection.classList.remove("hidden");
    els.recentBadge.textContent = String(total);

    state.recentWifi.forEach((endpoint, idx) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "recent-row";
      btn.title = "Reconnect Wi-Fi ADB " + endpoint;
      btn.appendChild(svgIcon("wifi", 12));
      const text = document.createElement("span");
      text.className = "recent-row-text";
      text.textContent = endpoint;
      const tag = document.createElement("span");
      tag.className = "recent-row-tag";
      tag.textContent = "Wi-Fi";
      btn.appendChild(text);
      btn.appendChild(tag);
      btn.addEventListener("click", () => post({ type: "recentWifi", index: idx }));
      els.recentList.appendChild(btn);
    });

    state.recentDeepLinks.forEach((uri, idx) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "recent-row";
      btn.title = "Send Deep Link " + uri;
      btn.appendChild(svgIcon("link", 12));
      const text = document.createElement("span");
      text.className = "recent-row-text";
      text.textContent = uri;
      const tag = document.createElement("span");
      tag.className = "recent-row-tag";
      tag.textContent = "Link";
      btn.appendChild(text);
      btn.appendChild(tag);
      btn.addEventListener("click", () => post({ type: "recentDeepLink", index: idx }));
      els.recentList.appendChild(btn);
    });
  }

  function toolStatusBadge(toolId) {
    const t = state.tools || {};
    if (toolId === "adb") {
      return state.envError || !t.adbReady
        ? { text: "Needs Setup", cls: "danger" }
        : { text: "Ready", cls: "success" };
    }
    if (toolId === "scrcpy") {
      return t.scrcpyGranted ? { text: "Granted", cls: "success" } : { text: "Optional", cls: "" };
    }
    if (toolId === "emulator") {
      return t.emulatorGranted ? { text: "Granted", cls: "success" } : { text: "Optional", cls: "" };
    }
    if (toolId === "gradle") {
      return t.gradleGranted ? { text: "Granted", cls: "success" } : { text: "Optional", cls: "" };
    }
    return { text: "Optional", cls: "" };
  }

  function renderSetupGuide() {
    clear(els.osTabs);
    const osList = [
      { id: "macos", label: "macOS" },
      { id: "windows", label: "Windows" },
      { id: "linux", label: "Linux" },
    ];
    for (const os of osList) {
      const tab = document.createElement("button");
      tab.type = "button";
      tab.role = "tab";
      tab.className = "os-tab" + (state.selectedOs === os.id ? " active" : "");
      tab.textContent = os.label;
      tab.addEventListener("click", () => {
        state.selectedOs = os.id;
        renderSetupGuide();
      });
      els.osTabs.appendChild(tab);
    }

    clear(els.setupCards);
    for (const guide of SETUP_GUIDES) {
      const card = document.createElement("div");
      card.className =
        "setup-card" + (state.setupFocusTool === guide.id ? " highlight" : "");

      const head = document.createElement("div");
      head.className = "setup-card-head";
      const name = document.createElement("span");
      name.className = "setup-card-name";
      name.textContent = guide.name;
      const badgeInfo = toolStatusBadge(guide.id);
      const pill = document.createElement("span");
      pill.className = "pill" + (badgeInfo.cls ? " " + badgeInfo.cls : "");
      pill.textContent = badgeInfo.text;
      head.appendChild(name);
      head.appendChild(pill);
      card.appendChild(head);

      const desc = document.createElement("div");
      desc.className = "setup-card-desc";
      desc.textContent = guide.desc;
      card.appendChild(desc);

      const cmd = guide.commands[state.selectedOs] || guide.commands.macos;
      const cmdBox = document.createElement("div");
      cmdBox.className = "cmd-box";
      const code = document.createElement("code");
      code.className = "cmd-code";
      code.textContent = cmd;
      const copyBtn = document.createElement("button");
      copyBtn.type = "button";
      copyBtn.className = "mini-pill-btn";
      copyBtn.textContent = "Copy";
      copyBtn.addEventListener("click", () => copyText(cmd, copyBtn));
      cmdBox.appendChild(code);
      cmdBox.appendChild(copyBtn);
      card.appendChild(cmdBox);

      const foot = document.createElement("div");
      foot.className = "setup-card-foot";
      const note = document.createElement("span");
      note.className = "setup-note";
      note.textContent = guide.note;
      const dlBtn = document.createElement("button");
      dlBtn.type = "button";
      dlBtn.className = "ghost-link";
      dlBtn.textContent = guide.urlLabel;
      dlBtn.addEventListener("click", () => post({ type: "openUrl", url: guide.url }));
      foot.appendChild(note);
      foot.appendChild(dlBtn);
      card.appendChild(foot);

      els.setupCards.appendChild(card);
    }
  }

  function renderAll() {
    renderTopStatus();
    if (setupTopBtn) {
      setupTopBtn.classList.toggle("warn-highlight", Boolean(state.envError));
    }
    renderEnvBanner();
    renderDevices();
    renderAppCard();
    renderRecent();
    renderViewMode();
    if (state.showSetup) {
      renderSetupGuide();
    }
    els.footerStatus.textContent = state.statusMessage || "Ready";
  }

  els.btnLaunchAvd.addEventListener("click", () => post({ type: "launchEmulator" }));
  els.btnConfigureApp.addEventListener("click", () =>
    post({ type: "appAction", action: "switch_target" }),
  );
  els.btnBuildRun.addEventListener("click", () =>
    post({ type: "appAction", action: "build_run" }),
  );
  els.btnFooterSetup.addEventListener("click", () =>
    state.showSetup ? closeSetupGuide() : openSetupGuide(state.envError ? "adb" : null),
  );
  els.btnFooterLogcat.addEventListener("click", () => post({ type: "openLogcat" }));
  els.btnSetupBack.addEventListener("click", closeSetupGuide);
  els.btnSetupRecheck.addEventListener("click", () => post({ type: "refresh" }));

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
        state.devicesLoaded = Boolean(msg.devicesLoaded);
        state.envError = msg.envError || null;
        state.devices = Array.isArray(msg.devices) ? msg.devices : [];
        state.activeSerial = msg.activeSerial || null;
        state.app = msg.app || null;
        state.recentWifi = Array.isArray(msg.recentWifi) ? msg.recentWifi : [];
        state.recentDeepLinks = Array.isArray(msg.recentDeepLinks) ? msg.recentDeepLinks : [];
        state.statusMessage = msg.statusMessage || "Ready";
        if (msg.tools && typeof msg.tools === "object") {
          state.tools = {
            adbReady: Boolean(msg.tools.adbReady),
            gradleGranted: Boolean(msg.tools.gradleGranted),
            emulatorGranted: Boolean(msg.tools.emulatorGranted),
            scrcpyGranted: Boolean(msg.tools.scrcpyGranted),
          };
        }
        showNotice(null, "", null);
        renderAll();
      } else if (msg.type === "notice") {
        showNotice(msg.level || "info", msg.message || "", msg.setupTool || null);
        if (msg.message) els.footerStatus.textContent = msg.message;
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

  initStaticChrome();
  renderAll();
  post({ type: "ready" });
})();
