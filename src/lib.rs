pub mod adb;
pub mod error;
pub mod models;
pub mod project;
pub mod runner;
pub mod state;
pub mod tools;
pub mod validation;
pub mod views;

use std::collections::{HashMap, HashSet};

use openidea_plugin::views::{View, ViewEvent, Viewport, Views};
use openidea_plugin::{
    ContentTab, Context, Error, Event, FileDialog, FileFilter, Invocation, NotificationLevel,
    PickItem, Plugin, PluginRunConfiguration, RunConfigurations, host, register_plugin,
};

use crate::adb::actions;
use crate::adb::devices;
use crate::error::{OToolkitError, RecoveryAction, sdk_path_hint};
use crate::models::{
    AndroidModule, AndroidProject, AppTargetOverride, BuildVariant, Device, DeviceState,
    DeviceTransport, PendingDeployPipeline, PersistedState,
};
use crate::project::normalize_activity_name;
use crate::runner::{emulator, gradle_run, scrcpy};
use crate::tools::vector;
use crate::validation::{
    validate_activity_name, validate_apk_path, validate_deep_link, validate_package_name,
    validate_serial,
};
use crate::views::{
    AppActionKind, BTN_LOGCAT, BTN_QUICK_MENU, BTN_REFRESH, BTN_WIFI, DeviceActionKind,
    DeviceTreeSnapshot, HostToWebMsg, LogcatDeviceOption, LogcatPreset, ResolvedAppSummary,
    SECTION_APP, SECTION_DEVICES, SECTION_RECENT, TreeAction, VIEW_LOGCAT, WebToHostMsg,
    device_key, logcat_bridge, parse_tree_key, render_device_tree,
};

/// Tool window view ID declared in `plugin.toml`.
pub const VIEW_DEVICES: &str = "android.devices";

/// Resolved target application coordinates used by ADB Idea actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAppTarget {
    pub application_id: String,
    pub namespace: Option<String>,
    pub launcher_activity: Option<String>,
    pub permissions: Vec<String>,
    pub custom_apk_path: Option<String>,
    pub subtitle: String,
}

impl ResolvedAppTarget {
    fn to_summary(&self) -> ResolvedAppSummary {
        let launcher_short = self.launcher_activity.as_deref().map(|act| {
            act.rsplit_once('.')
                .map(|(_, short)| format!(".{short}"))
                .unwrap_or_else(|| act.to_owned())
        });
        ResolvedAppSummary {
            application_id: self.application_id.clone(),
            subtitle: self.subtitle.clone(),
            launcher_short,
            permission_count: self.permissions.len(),
        }
    }
}

/// Main OpenIDEA Android OToolkit plugin state machine.
pub struct AndroidOToolkit {
    initialized: bool,
    devices_loaded: bool,
    granted_capabilities: HashSet<String>,
    env_error: Option<OToolkitError>,
    last_status: String,
    cached_project_root: Option<String>,
    cached_project: Option<AndroidProject>,
    cached_devices: Vec<Device>,
    expanded_nodes: HashSet<String>,
    state: PersistedState,
    // Keyed by module_gradle_path (e.g. ":app") to deduplicate concurrent Gradle builds.
    pending_deploys: HashMap<String, PendingDeployPipeline>,
}

impl Default for AndroidOToolkit {
    fn default() -> Self {
        let mut expanded_nodes = HashSet::new();
        expanded_nodes.insert(SECTION_DEVICES.to_owned());
        expanded_nodes.insert(SECTION_APP.to_owned());
        expanded_nodes.insert(SECTION_RECENT.to_owned());

        Self {
            initialized: false,
            devices_loaded: false,
            granted_capabilities: HashSet::new(),
            env_error: None,
            last_status: String::new(),
            cached_project_root: None,
            cached_project: None,
            cached_devices: Vec::new(),
            expanded_nodes,
            state: PersistedState::default(),
            pending_deploys: HashMap::new(),
        }
    }
}

impl AndroidOToolkit {
    /// Hydrates `PersistedState` from `host::storage` and scans the open workspace (fast file reads
    /// only, never invokes `adb` from `Views::render`).
    pub fn ensure_loaded(&mut self, ctx: Option<&Invocation>) {
        let project = ctx
            .and_then(Invocation::project)
            .or_else(host::invoking_project);
        let current_root = project
            .as_ref()
            .and_then(|p| p.root().ok())
            .map(|r| state::normalize_project_root(&r));

        let root_changed = current_root != self.cached_project_root;
        if self.initialized && !root_changed {
            return;
        }

        self.cached_project_root = current_root;
        self.state = state::load_state(self.cached_project_root.as_deref());
        self.cached_project = project
            .as_ref()
            .and_then(project::scan_workspace_project);

        if let Some(serial) = &self.state.active_device_serial {
            self.expanded_nodes.insert(device_key(serial));
        }
        self.initialized = true;
    }

    fn set_active_device(&mut self, serial: &str) {
        self.state.active_device_serial = Some(serial.to_owned());
        state::save_active_device(Some(serial));
        self.expanded_nodes.insert(device_key(serial));
        self.last_status = format!("Active device: {serial}");
        host::refresh_view(VIEW_DEVICES);
        self.push_logcat_context(None, None);
    }

    /// Refreshes connected Android devices (`adb devices -l`) and rescans the active workspace.
    pub fn refresh_devices(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        let res = self.refresh_devices_inner(ctx);
        if res.is_ok() {
            self.push_logcat_context(ctx, None);
        }
        res
    }

    fn refresh_devices_inner(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        self.ensure_loaded(ctx);

        // Re-scan project on explicit refresh so Gradle/Manifest edits are picked up.
        if let Some(proj) = ctx
            .and_then(Invocation::project)
            .or_else(host::invoking_project)
        {
            self.cached_project = project::scan_workspace_project(&proj);
        }

        match devices::list_devices(true) {
            Ok(list) => {
                self.cached_devices = list;
                self.devices_loaded = true;
                self.env_error = None;

                let online: Vec<&Device> = self
                    .cached_devices
                    .iter()
                    .filter(|d| d.state.is_online())
                    .collect();

                let active_online = self
                    .state
                    .active_device_serial
                    .as_deref()
                    .is_some_and(|s| online.iter().any(|d| d.serial == s));

                if !active_online && online.len() == 1 {
                    let only_serial = online[0].serial.clone();
                    self.state.active_device_serial = Some(only_serial.clone());
                    state::save_active_device(Some(&only_serial));
                    self.expanded_nodes.insert(device_key(&only_serial));
                } else if let Some(active) = &self.state.active_device_serial {
                    self.expanded_nodes.insert(device_key(active));
                }

                let summary = format!(
                    "Found {} device(s) ({} online)",
                    self.cached_devices.len(),
                    online.len()
                );
                self.last_status = summary.clone();
                host::refresh_view(VIEW_DEVICES);
                Ok(summary)
            }
            Err(err) => {
                self.env_error = Some(err.clone());
                self.last_status = "ADB unavailable".into();
                host::refresh_view(VIEW_DEVICES);
                Err(err.into())
            }
        }
    }

    /// Single-source 4-branch active device resolver (`.trellis/spec/rust-plugin/wasm-runtime-and-ui.md` §4):
    /// 1. Cached `active_device_serial` is online -> return immediately.
    /// 2. Exactly 1 online device -> auto-select, persist, and return.
    /// 3. >= 2 online devices -> `host::pick`, persist, and return.
    /// 4. 0 online devices -> diagnose `Unauthorized` / `NoPermissions` / `Offline` / `NoDeviceConnected`.
    pub fn resolve_active_device(&mut self, ctx: Option<&Invocation>) -> Result<Device, Error> {
        self.ensure_loaded(ctx);
        if !self.devices_loaded || self.cached_devices.is_empty() {
            let _ = self.refresh_devices(ctx)?;
        }

        let online: Vec<Device> = self
            .cached_devices
            .iter()
            .filter(|d| d.state.is_online())
            .cloned()
            .collect();

        // Branch 1: cached active device is still online.
        if let Some(active_serial) = self.state.active_device_serial.as_deref()
            && let Some(found) = online.iter().find(|d| d.serial == active_serial)
        {
            return Ok(found.clone());
        }

        // Branch 2: exactly 1 online device -> auto-select without prompting.
        if online.len() == 1 {
            let only = online[0].clone();
            self.set_active_device(&only.serial);
            return Ok(only);
        }

        // Branch 3: multiple online devices -> let user choose.
        if online.len() >= 2 {
            let items: Vec<PickItem> = online
                .iter()
                .map(|d| {
                    let desc = match &d.android_version {
                        Some(v) => format!("{} · {} · Android {v}", d.transport_label(), d.serial),
                        None => format!("{} · {}", d.transport_label(), d.serial),
                    };
                    PickItem::new(&d.serial, d.display_name()).description(&desc)
                })
                .collect();
            let Some(chosen_serial) = host::pick("Select Active Android Device", &items)? else {
                return Err(Error::Cancelled);
            };
            validate_serial(&chosen_serial).map_err(Error::from)?;
            self.set_active_device(&chosen_serial);
            if let Some(found) = online.into_iter().find(|d| d.serial == chosen_serial) {
                return Ok(found);
            }
        }

        // Branch 4: 0 online devices -> actionable status diagnostics.
        if let Some(unauth) = self
            .cached_devices
            .iter()
            .find(|d| matches!(d.state, DeviceState::Unauthorized))
        {
            return Err(OToolkitError::DeviceUnauthorized {
                serial: unauth.serial.clone(),
            }
            .into());
        }
        if let Some(no_perm) = self
            .cached_devices
            .iter()
            .find(|d| matches!(d.state, DeviceState::NoPermissions))
        {
            return Err(OToolkitError::AdbFailed {
                subcommand: "devices".into(),
                exit_code: 1,
                stderr: format!(
                    "Device '{}' has insufficient USB permissions (Linux udev). Check `android-udev-rules` and plugdev group membership.",
                    no_perm.serial
                ),
                recovery: Some(Box::new(RecoveryAction::ShowUdevGuide)),
            }
            .into());
        }
        if let Some(offline) = self
            .cached_devices
            .iter()
            .find(|d| matches!(d.state, DeviceState::Offline))
        {
            return Err(OToolkitError::DeviceOffline {
                serial: offline.serial.clone(),
            }
            .into());
        }

        Err(OToolkitError::NoDeviceConnected.into())
    }

    fn resolve_device_by_serial(
        &mut self,
        serial: &str,
        ctx: Option<&Invocation>,
    ) -> Result<Device, Error> {
        self.ensure_loaded(ctx);
        validate_serial(serial).map_err(Error::from)?;
        if let Some(found) = self
            .cached_devices
            .iter()
            .find(|d| d.serial == serial)
            .cloned()
        {
            return Ok(found);
        }
        let _ = self.refresh_devices(ctx)?;
        self.cached_devices
            .iter()
            .find(|d| d.serial == serial)
            .cloned()
            .ok_or_else(|| OToolkitError::NoDeviceConnected.into())
    }

    /// Resolves the target Android app coordinates using precedence:
    /// `AppTargetOverride` > OpenIDEA Settings (`android.default*`) > static `AndroidProject`.
    pub fn resolve_target_app(&self) -> Option<ResolvedAppTarget> {
        let settings = state::read_plugin_settings(&self.state.scrcpy_options);
        let override_cfg = self.state.target_override.as_ref();

        let selected_module = self.cached_project.as_ref().and_then(|proj| {
            if let Some(mod_path) = override_cfg.and_then(|o| o.module_path.as_deref()) {
                proj.modules
                    .iter()
                    .find(|m| m.gradle_path == mod_path)
                    .or_else(|| proj.modules.first())
            } else {
                proj.modules.first()
            }
        });

        let selected_variant = selected_module.and_then(|module| {
            if let Some(v_name) = override_cfg.and_then(|o| o.variant_name.as_deref()) {
                module
                    .variants
                    .iter()
                    .find(|v| v.name == v_name)
                    .or_else(|| module.variants.first())
            } else {
                module
                    .variants
                    .iter()
                    .find(|v| v.build_type == "debug")
                    .or_else(|| module.variants.first())
            }
        });

        let override_pkg = override_cfg
            .and_then(|o| o.application_id.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let app_id = override_pkg
            .or(settings.default_package_name.as_deref())
            .or_else(|| selected_variant.and_then(|v| v.application_id.as_deref()))
            .or_else(|| selected_module.and_then(|m| m.base_application_id.as_deref()))
            .or_else(|| selected_module.and_then(|m| m.namespace.as_deref()))?
            .to_owned();

        let ns_for_norm = selected_module
            .and_then(|m| m.namespace.as_deref())
            .or(Some(app_id.as_str()))
            .unwrap_or("");

        let raw_activity = override_cfg
            .and_then(|o| o.launcher_activity.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(settings.default_launch_activity.as_deref())
            .or_else(|| selected_module.and_then(|m| m.launcher_activity.as_deref()));

        let launcher_activity = raw_activity.map(|raw| normalize_activity_name(raw, ns_for_norm));

        let permissions = selected_module
            .map(|m| m.permissions.clone())
            .unwrap_or_default();

        let subtitle = if override_pkg.is_some() {
            "manual override".to_owned()
        } else if settings.default_package_name.is_some() {
            "settings override".to_owned()
        } else if let (Some(m), Some(v)) = (selected_module, selected_variant) {
            format!("{} / {}", m.gradle_path, v.name)
        } else if let Some(m) = selected_module {
            m.gradle_path.clone()
        } else {
            String::new()
        };

        Some(ResolvedAppTarget {
            application_id: app_id,
            namespace: selected_module
                .and_then(|m| m.namespace.clone())
                .or_else(|| selected_module.and_then(|m| m.base_application_id.clone())),
            launcher_activity,
            permissions,
            custom_apk_path: override_cfg.and_then(|o| o.custom_apk_path.clone()),
            subtitle,
        })
    }

    fn require_target_app(&self) -> Result<ResolvedAppTarget, Error> {
        let target = self
            .resolve_target_app()
            .ok_or_else(|| Error::from(OToolkitError::PackageNotDetected))?;
        validate_package_name(&target.application_id).map_err(Error::from)?;
        Ok(target)
    }

    fn cmd_select_device(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        let _ = self.refresh_devices(ctx)?;
        if self.cached_devices.is_empty() {
            return Err(OToolkitError::NoDeviceConnected.into());
        }
        let items: Vec<PickItem> = self
            .cached_devices
            .iter()
            .map(|d| {
                let is_active = self.state.active_device_serial.as_deref() == Some(&d.serial);
                let label = if is_active {
                    format!("★ {}", d.display_name())
                } else {
                    d.display_name().to_owned()
                };
                let desc = format!("{} · {} · {:?}", d.transport_label(), d.serial, d.state);
                PickItem::new(&d.serial, &label).description(&desc)
            })
            .collect();
        let Some(chosen) = host::pick("Select Active Android Device", &items)? else {
            return Err(Error::Cancelled);
        };
        validate_serial(&chosen).map_err(Error::from)?;
        self.set_active_device(&chosen);
        Ok(format!("Active device set to {chosen}"))
    }

    fn cmd_wifi_menu(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        self.ensure_loaded(ctx);
        let mut items = vec![
            PickItem::new("usb", "Switch USB Device to Wi-Fi (tcpip:5555)")
                .description("Detect WLAN IP, enable port 5555, and connect wirelessly"),
            PickItem::new("pair", "Pair Device via Wi-Fi (Android 11+ Pairing Code)")
                .description("Use Wireless debugging pairing IP:Port and 6-digit code"),
        ];
        for (idx, endpoint) in self.state.recent_wifi_hosts.iter().enumerate() {
            items.push(
                PickItem::new(&format!("recent:{idx}"), &format!("Reconnect {endpoint}"))
                    .description("Recent Wi-Fi ADB endpoint"),
            );
        }
        let Some(choice) = host::pick("ADB Wi-Fi Wireless Debugging", &items)? else {
            return Err(Error::Cancelled);
        };
        if choice == "usb" {
            self.cmd_wifi_connect_usb(None, ctx)
        } else if choice == "pair" {
            self.cmd_wifi_pair(ctx)
        } else if let Some(idx_str) = choice.strip_prefix("recent:")
            && let Ok(idx) = idx_str.parse::<usize>()
        {
            self.cmd_wifi_reconnect_index(idx, ctx)
        } else {
            Err(Error::Cancelled)
        }
    }

    fn cmd_wifi_connect_usb(
        &mut self,
        explicit_serial: Option<&str>,
        ctx: Option<&Invocation>,
    ) -> Result<String, Error> {
        self.ensure_loaded(ctx);
        let usb_serial = if let Some(s) = explicit_serial {
            validate_serial(s).map_err(Error::from)?.to_owned()
        } else {
            if !self.devices_loaded || self.cached_devices.is_empty() {
                let _ = self.refresh_devices(ctx)?;
            }
            let usb_devices: Vec<&Device> = self
                .cached_devices
                .iter()
                .filter(|d| d.state.is_online() && matches!(d.transport, DeviceTransport::Usb))
                .collect();
            match usb_devices.len() {
                0 => {
                    return Err(Error::Failed(
                        "No online USB Android device found. Plug in a device via USB first.".into(),
                    ));
                }
                1 => usb_devices[0].serial.clone(),
                _ => {
                    let items: Vec<PickItem> = usb_devices
                        .iter()
                        .map(|d| PickItem::new(&d.serial, d.display_name()).description(&d.serial))
                        .collect();
                    let Some(chosen) = host::pick("Select USB Device to Switch to Wi-Fi", &items)? else {
                        return Err(Error::Cancelled);
                    };
                    chosen
                }
            }
        };

        let endpoint = devices::connect_usb_to_wifi(&usb_serial).map_err(Error::from)?;
        state::record_recent_wifi(&mut self.state, &endpoint);
        let _ = self.refresh_devices(ctx);
        self.set_active_device(&endpoint);

        let msg = format!("Connected over Wi-Fi: {endpoint} (safe to unplug USB)");
        host::notify(NotificationLevel::Info, "Android OToolkit: Wi-Fi ADB", &msg);
        Ok(msg)
    }

    fn cmd_wifi_pair(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        self.ensure_loaded(ctx);
        let endpoint = devices::pair_wifi_interactive()?;
        state::record_recent_wifi(&mut self.state, &endpoint);
        let _ = self.refresh_devices(ctx);
        self.set_active_device(&endpoint);

        let msg = format!("Paired and connected via Wi-Fi: {endpoint}");
        host::notify(NotificationLevel::Info, "Android OToolkit: Wi-Fi ADB", &msg);
        Ok(msg)
    }

    fn cmd_wifi_reconnect_index(
        &mut self,
        index: usize,
        ctx: Option<&Invocation>,
    ) -> Result<String, Error> {
        self.ensure_loaded(ctx);
        let Some(endpoint) = self.state.recent_wifi_hosts.get(index).cloned() else {
            return Err(Error::NotFound("Recent Wi-Fi endpoint not found".into()));
        };
        let connected = devices::connect_wifi_endpoint(&endpoint).map_err(Error::from)?;
        state::record_recent_wifi(&mut self.state, &connected);
        let _ = self.refresh_devices(ctx);
        self.set_active_device(&connected);

        let msg = format!("Reconnected Wi-Fi ADB: {connected}");
        host::notify(NotificationLevel::Info, "Android OToolkit: Wi-Fi ADB", &msg);
        Ok(msg)
    }

    fn cmd_wifi_disconnect(
        &mut self,
        endpoint: &str,
        ctx: Option<&Invocation>,
    ) -> Result<String, Error> {
        self.ensure_loaded(ctx);
        let msg = devices::disconnect_wifi(endpoint).map_err(Error::from)?;
        let _ = self.refresh_devices(ctx);
        self.last_status = msg.clone();
        host::notify(NotificationLevel::Info, "Android OToolkit: Wi-Fi ADB", &msg);
        Ok(msg)
    }

    fn cmd_quick_menu(&mut self, ctx: &Invocation) -> Result<String, Error> {
        self.ensure_loaded(Some(ctx));
        let dev_hint = self
            .state
            .active_device_serial
            .as_deref()
            .unwrap_or("auto-select");
        let pkg_hint = self
            .resolve_target_app()
            .map(|t| t.application_id)
            .unwrap_or_else(|| "not configured".into());

        let title = format!("ADB Idea · Device: {dev_hint} · App: {pkg_hint}");
        let items = [
            PickItem::new("app.build-and-run", "🔨 Build, Install & Run (Gradle)")
                .description("Assemble APK, adb install -r -t & launch"),
            PickItem::new("apk.install", "📦 Install APK on Device…")
                .description("Pick & install a local .apk file"),
            PickItem::new("app.start", "▶ Start App").description(&pkg_hint),
            PickItem::new("app.restart", "🔄 Restart App").description("Force stop & start"),
            PickItem::new("app.clear-and-restart", "🧹 Clear Data & Restart")
                .description("pm clear + start"),
            PickItem::new("app.clear-data", "🧽 Clear App Data").description("pm clear"),
            PickItem::new("app.kill", "⏹ Force Stop App").description("am force-stop"),
            PickItem::new("app.uninstall", "🗑 Uninstall App").description("adb uninstall"),
            PickItem::new("app.permissions", "🔐 Manage Runtime Permissions…")
                .description("Grant or revoke permissions"),
            PickItem::new("app.deep-link", "🔗 Send Deep Link / Intent…")
                .description("am start VIEW -d"),
            PickItem::new("device.layout-bounds", "📐 Toggle Layout Bounds")
                .description("debug.layout + immediate refresh"),
            PickItem::new("device.screenshot", "📷 Take Screenshot")
                .description("Capture PNG & open preview"),
            PickItem::new("device.shell", "💻 Open ADB Shell")
                .description("Interactive terminal"),
            PickItem::new("device.scrcpy", "🖥 Launch Scrcpy")
                .description("Mirror device screen"),
            PickItem::new("device.logcat", "🪵 Open Logcat")
                .description("Live ProcessLog stream"),
            PickItem::new("wifi.connect-usb", "📶 USB → Wi-Fi (5555)")
                .description("Switch USB device to wireless"),
            PickItem::new("wifi.pair", "📡 Pair Wi-Fi (Android 11+)")
                .description("Pair with 6-digit code"),
            PickItem::new("app.configure-target", "⚙ Configure Target Package / Activity…")
                .description("Select module/variant or override"),
            PickItem::new("devices.select", "📱 Select Active Device…")
                .description("Switch target device"),
            PickItem::new("emulator.launch", "▶ Launch AVD Emulator…")
                .description("List & start local Android Virtual Devices"),
            PickItem::new("devices.refresh", "↻ Refresh Devices").description("adb devices -l"),
        ];

        let Some(chosen) = host::pick(&title, &items)? else {
            return Err(Error::Cancelled);
        };
        self.dispatch_command(&chosen, ctx, None)
    }

    fn resolve_selected_module_variant(
        &self,
        explicit: Option<(&str, &str)>,
    ) -> Option<(AndroidModule, BuildVariant)> {
        let proj = self.cached_project.as_ref()?;
        let override_cfg = self.state.target_override.as_ref();

        let (want_mod, want_var) = match explicit {
            Some((m, v)) => (Some(m), Some(v)),
            None => (
                override_cfg.and_then(|o| o.module_path.as_deref()),
                override_cfg.and_then(|o| o.variant_name.as_deref()),
            ),
        };

        let module = if let Some(mod_path) = want_mod {
            proj.modules
                .iter()
                .find(|m| m.gradle_path == mod_path)
                .or_else(|| proj.modules.first())?
        } else {
            proj.modules.first()?
        };

        let variant = if let Some(var_name) = want_var {
            module
                .variants
                .iter()
                .find(|v| v.name == var_name)
                .or_else(|| module.variants.first())?
        } else {
            module
                .variants
                .iter()
                .find(|v| v.build_type == "debug")
                .or_else(|| module.variants.first())?
        };

        Some((module.clone(), variant.clone()))
    }

    fn cmd_build_and_run(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        self.ensure_loaded(ctx);
        let dev = match self.resolve_active_device(ctx) {
            Ok(d) => d,
            Err(err) => {
                // If no online device is connected, offer 1-click AVD launch instead of a dead end.
                if let Ok(avds) = emulator::list_avds()
                    && !avds.is_empty()
                {
                    let mut items: Vec<PickItem> = avds
                        .iter()
                        .map(|avd| {
                            PickItem::new(avd, &format!("▶ Start Emulator '{avd}'"))
                                .description("No online device found — boot this AVD, then click Build & Run again")
                        })
                        .collect();
                    items.push(
                        PickItem::new("__cancel__", "Cancel")
                            .description("Connect a USB/Wi-Fi device manually first"),
                    );
                    if let Ok(Some(choice)) = host::pick("No Online Android Device — Start an Emulator?", &items)
                        && choice != "__cancel__"
                    {
                        let launched = emulator::launch_avd(&choice).map_err(Error::from)?;
                        host::notify(
                            NotificationLevel::Info,
                            "Android OToolkit: Emulator",
                            &format!("{launched}. Click Build & Run again once booted."),
                        );
                        self.last_status = launched.clone();
                        host::refresh_view(VIEW_DEVICES);
                        return Ok(launched);
                    }
                }
                return Err(err);
            }
        };

        if self.cached_project.is_none()
            && let Some(proj) = ctx
                .and_then(Invocation::project)
                .or_else(host::invoking_project)
        {
            self.cached_project = project::scan_workspace_project(&proj);
        }

        let (module, variant) = self
            .resolve_selected_module_variant(None)
            .ok_or_else(|| {
                Error::Failed(
                    "No Android Application module detected in this workspace. Open an Android Gradle project first."
                        .into(),
                )
            })?;

        let settings = state::read_plugin_settings(&self.state.scrcpy_options);
        let launcher_activity = self
            .resolve_target_app()
            .and_then(|t| t.launcher_activity)
            .or_else(|| module.launcher_activity.clone());

        let pipeline = gradle_run::start_build_pipeline(
            &module,
            &variant,
            &dev,
            launcher_activity,
            &settings.gradle_mode,
        )?;
        let msg = format!(
            "Building {} ({}) for {} (run_id={})",
            module.gradle_path,
            variant.name,
            dev.display_name(),
            pipeline.run_id
        );
        // Keyed by module_gradle_path: supersedes any older in-flight build for this module.
        self.pending_deploys
            .insert(pipeline.module_gradle_path.clone(), pipeline);
        self.last_status = msg.clone();
        host::refresh_view(VIEW_DEVICES);
        Ok(msg)
    }

    fn cmd_install_apk(
        &mut self,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<String, Error> {
        self.ensure_loaded(Some(ctx));
        let apk_path = match extract_apk_from_invocation(ctx, arg) {
            Some(path) => path,
            None => {
                let dialog = FileDialog {
                    save: false,
                    name: None,
                    filters: vec![FileFilter {
                        name: "Android APK".into(),
                        extensions: vec!["apk".into()],
                    }],
                };
                match host::pick_file("Select Android APK to Install", &dialog)? {
                    Some(picked) => picked,
                    None => return Err(Error::Cancelled),
                }
            }
        };
        let valid_apk = validate_apk_path(&apk_path)
            .map_err(Error::from)?
            .to_owned();

        let dev = self.resolve_active_device(Some(ctx))?;
        let known_pkg = self.resolve_target_app().map(|t| t.application_id);
        let res =
            actions::install_apk_with_recovery(&dev.serial, &valid_apk, known_pkg.as_deref())?;

        host::notify(NotificationLevel::Info, "Android OToolkit: Install APK", &res.message);
        self.last_status = res.message.clone();
        host::refresh_view(VIEW_DEVICES);
        Ok(res.message)
    }

    fn cmd_app_start(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        let dev = self.resolve_active_device(ctx)?;
        let app = self.require_target_app()?;
        let res = actions::start_app(&dev.serial, &app.application_id, app.launcher_activity.as_deref())
            .map_err(Error::from)?;
        if res.used_monkey_fallback {
            host::notify(
                NotificationLevel::Warning,
                "Android OToolkit: Monkey Fallback",
                &format!(
                    "{}. Use 'Android: Configure Target Package / Activity' to set the exact Launcher Activity.",
                    res.message
                ),
            );
        }
        self.last_status = res.message.clone();
        host::refresh_view(VIEW_DEVICES);
        self.push_logcat_context(ctx, None);
        Ok(res.message)
    }

    fn cmd_app_restart(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        let dev = self.resolve_active_device(ctx)?;
        let app = self.require_target_app()?;
        let res = actions::restart_app(&dev.serial, &app.application_id, app.launcher_activity.as_deref())
            .map_err(Error::from)?;
        self.last_status = res.message.clone();
        host::refresh_view(VIEW_DEVICES);
        self.push_logcat_context(ctx, None);
        Ok(res.message)
    }

    fn cmd_app_clear_data(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        let dev = self.resolve_active_device(ctx)?;
        let app = self.require_target_app()?;
        let msg = actions::clear_app_data(&dev.serial, &app.application_id).map_err(Error::from)?;
        self.last_status = msg.clone();
        host::notify(NotificationLevel::Info, "Android OToolkit", &msg);
        host::refresh_view(VIEW_DEVICES);
        Ok(msg)
    }

    fn cmd_app_clear_and_restart(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        let dev = self.resolve_active_device(ctx)?;
        let app = self.require_target_app()?;
        let res = actions::clear_and_restart_app(
            &dev.serial,
            &app.application_id,
            app.launcher_activity.as_deref(),
        )
        .map_err(Error::from)?;
        let msg = format!("Cleared data & {}", res.message);
        self.last_status = msg.clone();
        host::notify(NotificationLevel::Info, "Android OToolkit", &msg);
        host::refresh_view(VIEW_DEVICES);
        self.push_logcat_context(ctx, None);
        Ok(msg)
    }

    fn cmd_app_kill(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        let dev = self.resolve_active_device(ctx)?;
        let app = self.require_target_app()?;
        let msg = actions::kill_app(&dev.serial, &app.application_id).map_err(Error::from)?;
        self.last_status = msg.clone();
        host::refresh_view(VIEW_DEVICES);
        Ok(msg)
    }

    fn cmd_app_uninstall(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        let dev = self.resolve_active_device(ctx)?;
        let app = self.require_target_app()?;
        let res = actions::uninstall_app(&dev.serial, &app.application_id).map_err(Error::from)?;
        host::notify(NotificationLevel::Info, "Android OToolkit: Uninstall", &res.message);
        self.last_status = res.message.clone();
        host::refresh_view(VIEW_DEVICES);
        Ok(res.message)
    }

    fn cmd_app_permissions(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        let dev = self.resolve_active_device(ctx)?;
        let app = self.require_target_app()?;
        let msg = actions::manage_permissions_interactive(
            &dev.serial,
            &app.application_id,
            &app.permissions,
        )?;
        self.last_status = msg.clone();
        host::notify(NotificationLevel::Info, "Android OToolkit: Permissions", &msg);
        host::refresh_view(VIEW_DEVICES);
        Ok(msg)
    }

    fn cmd_app_deep_link(
        &mut self,
        explicit_uri: Option<&str>,
        ctx: Option<&Invocation>,
    ) -> Result<String, Error> {
        let dev = self.resolve_active_device(ctx)?;
        let uri = if let Some(u) = explicit_uri {
            u.to_owned()
        } else if self.state.recent_deep_links.is_empty() {
            let Some(entered) = host::input(
                "Deep Link / Intent URI (e.g. myapp://product/10086)",
                None,
            )?
            else {
                return Err(Error::Cancelled);
            };
            entered
        } else {
            let mut items = vec![
                PickItem::new("__new__", "New Deep Link…")
                    .description("Type a new scheme://... URI"),
            ];
            for (idx, link) in self.state.recent_deep_links.iter().enumerate() {
                items.push(
                    PickItem::new(&format!("idx:{idx}"), link).description("Recent Deep Link"),
                );
            }
            let Some(chosen) = host::pick("Send Deep Link / Intent", &items)? else {
                return Err(Error::Cancelled);
            };
            if chosen == "__new__" {
                let Some(entered) = host::input(
                    "Deep Link / Intent URI (e.g. myapp://product/10086)",
                    None,
                )?
                else {
                    return Err(Error::Cancelled);
                };
                entered
            } else if let Some(idx_str) = chosen.strip_prefix("idx:")
                && let Ok(idx) = idx_str.parse::<usize>()
                && let Some(link) = self.state.recent_deep_links.get(idx)
            {
                link.clone()
            } else {
                return Err(Error::Cancelled);
            }
        };

        let trimmed = uri.trim();
        validate_deep_link(trimmed).map_err(Error::from)?;
        let msg = actions::send_deep_link(&dev.serial, trimmed).map_err(Error::from)?;
        state::record_recent_deep_link(
            &mut self.state,
            self.cached_project_root.as_deref(),
            trimmed,
        );
        self.last_status = msg.clone();
        host::refresh_view(VIEW_DEVICES);
        Ok(msg)
    }

    fn cmd_configure_target(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        self.ensure_loaded(ctx);

        let mut items = Vec::new();
        if let Some(proj) = &self.cached_project {
            for module in &proj.modules {
                for variant in &module.variants {
                    let pkg = variant
                        .application_id
                        .as_deref()
                        .or(module.base_application_id.as_deref())
                        .or(module.namespace.as_deref())
                        .unwrap_or("unknown");
                    items.push(
                        PickItem::new(
                            &format!("mv:{}\t{}", module.gradle_path, variant.name),
                            &format!("{} ({})", module.gradle_path, variant.name),
                        )
                        .description(pkg),
                    );
                }
            }
        }
        items.push(
            PickItem::new("__manual__", "Manual Override…")
                .description("Specify applicationId, Launcher Activity, and optional APK path"),
        );
        if self.state.target_override.is_some() {
            items.push(
                PickItem::new("__reset__", "Reset to Auto-Detect")
                    .description("Clear saved per-project override"),
            );
        }

        let Some(chosen) = host::pick("Configure Target Android App", &items)? else {
            return Err(Error::Cancelled);
        };

        if chosen == "__reset__" {
            self.state.target_override = None;
            state::save_target_override(self.cached_project_root.as_deref(), None);
            self.last_status = "Reset target app to auto-detect".into();
            host::refresh_view(VIEW_DEVICES);
            self.push_logcat_context(ctx, None);
            return Ok(self.last_status.clone());
        }

        if let Some(rest) = chosen.strip_prefix("mv:")
            && let Some((mod_path, var_name)) = rest.split_once('\t')
        {
            let cfg = AppTargetOverride {
                module_path: Some(mod_path.to_owned()),
                variant_name: Some(var_name.to_owned()),
                application_id: None,
                launcher_activity: None,
                custom_apk_path: None,
            };
            state::save_target_override(self.cached_project_root.as_deref(), Some(&cfg));
            self.state.target_override = Some(cfg);
            self.last_status = format!("Target set to {mod_path} ({var_name})");
            host::refresh_view(VIEW_DEVICES);
            self.push_logcat_context(ctx, None);
            return Ok(self.last_status.clone());
        }

        // Manual override flow
        let cur = self.resolve_target_app();
        let pkg_prefill = cur.as_ref().map(|c| c.application_id.as_str());
        let Some(pkg_raw) = host::input("Target applicationId / package name", pkg_prefill)? else {
            return Err(Error::Cancelled);
        };
        let pkg = validate_package_name(pkg_raw.trim()).map_err(Error::from)?.to_owned();

        let act_prefill = cur.as_ref().and_then(|c| c.launcher_activity.as_deref());
        let Some(act_raw) = host::input(
            "Launcher Activity (optional, empty = monkey fallback)",
            act_prefill,
        )?
        else {
            return Err(Error::Cancelled);
        };
        let act_trimmed = act_raw.trim();
        let launcher_activity = if act_trimmed.is_empty() {
            None
        } else {
            Some(validate_activity_name(act_trimmed).map_err(Error::from)?.to_owned())
        };

        let apk_prefill = self
            .state
            .target_override
            .as_ref()
            .and_then(|o| o.custom_apk_path.as_deref());
        let Some(apk_raw) = host::input("Custom APK Path (optional, empty = auto)", apk_prefill)?
        else {
            return Err(Error::Cancelled);
        };
        let custom_apk_path = {
            let t = apk_raw.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.replace('\\', "/"))
            }
        };

        let cfg = AppTargetOverride {
            module_path: None,
            variant_name: None,
            application_id: Some(pkg.clone()),
            launcher_activity,
            custom_apk_path,
        };
        state::save_target_override(self.cached_project_root.as_deref(), Some(&cfg));
        self.state.target_override = Some(cfg);
        self.last_status = format!("Target package set to {pkg}");
        host::refresh_view(VIEW_DEVICES);
        self.push_logcat_context(ctx, None);
        Ok(self.last_status.clone())
    }

    fn cmd_toggle_layout_bounds(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        let dev = self.resolve_active_device(ctx)?;
        let enabled = actions::toggle_layout_bounds(&dev.serial).map_err(Error::from)?;
        let msg = format!(
            "Layout bounds {} on {}",
            if enabled { "enabled" } else { "disabled" },
            dev.display_name()
        );
        self.last_status = msg.clone();
        host::notify(NotificationLevel::Info, "Android OToolkit", &msg);
        host::refresh_view(VIEW_DEVICES);
        Ok(msg)
    }

    fn cmd_open_shell(
        &mut self,
        explicit_serial: Option<&str>,
        ctx: Option<&Invocation>,
    ) -> Result<String, Error> {
        let dev = match explicit_serial {
            Some(s) => self.resolve_device_by_serial(s, ctx)?,
            None => self.resolve_active_device(ctx)?,
        };
        let msg = actions::open_adb_shell(&dev).map_err(Error::from)?;
        self.last_status = msg.clone();
        host::refresh_view(VIEW_DEVICES);
        Ok(msg)
    }

    fn cmd_take_screenshot(
        &mut self,
        explicit_serial: Option<&str>,
        ctx: Option<&Invocation>,
    ) -> Result<String, Error> {
        let dev = match explicit_serial {
            Some(s) => self.resolve_device_by_serial(s, ctx)?,
            None => self.resolve_active_device(ctx)?,
        };
        let settings = state::read_plugin_settings(&self.state.scrcpy_options);
        let project = ctx
            .and_then(Invocation::project)
            .or_else(host::invoking_project);
        let has_project_write = self.granted_capabilities.contains("project.write");

        let res = actions::take_screenshot(
            &dev.serial,
            project.as_ref(),
            &settings.screenshot_dir,
            has_project_write,
        )
        .map_err(Error::from)?;

        if let Some(notice) = &res.fallback_notice {
            host::notify(NotificationLevel::Warning, "Android OToolkit: Screenshot", notice);
        }
        let msg = format!("Screenshot saved: {}", res.local_path);
        host::notify(NotificationLevel::Info, "Android OToolkit: Screenshot", &msg);
        self.last_status = msg.clone();
        host::refresh_view(VIEW_DEVICES);
        Ok(msg)
    }

    fn cmd_launch_scrcpy(
        &mut self,
        explicit_serial: Option<&str>,
        ctx: Option<&Invocation>,
    ) -> Result<String, Error> {
        let dev = match explicit_serial {
            Some(s) => self.resolve_device_by_serial(s, ctx)?,
            None => self.resolve_active_device(ctx)?,
        };
        let settings = state::read_plugin_settings(&self.state.scrcpy_options);
        match scrcpy::launch_scrcpy(&dev, &settings.scrcpy) {
            Ok(msg) => {
                self.last_status = msg.clone();
                host::refresh_view(VIEW_DEVICES);
                Ok(msg)
            }
            Err(err) => {
                // Graceful degradation for optional scrcpy capability/binary (no duplicate hint).
                let body = format_error_with_hint(&err, "scrcpy");
                host::notify(NotificationLevel::Warning, "Android OToolkit: Scrcpy Unavailable", &body);
                self.last_status = "Scrcpy unavailable".into();
                host::refresh_view(VIEW_DEVICES);
                Err(err.into())
            }
        }
    }

    fn cmd_launch_emulator(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        self.ensure_loaded(ctx);
        let avds = match emulator::list_avds() {
            Ok(list) => list,
            Err(err) => {
                let body = format_error_with_hint(&err, "emulator");
                host::notify(
                    NotificationLevel::Warning,
                    "Android OToolkit: Emulator Unavailable",
                    &body,
                );
                self.last_status = "Emulator unavailable".into();
                host::refresh_view(VIEW_DEVICES);
                return Err(err.into());
            }
        };

        if avds.is_empty() {
            let msg = "No Android Virtual Devices (AVDs) found. Create an AVD via Android Studio Device Manager or `avdmanager`.";
            host::notify(NotificationLevel::Info, "Android OToolkit: Emulator", msg);
            self.last_status = "No AVDs found".into();
            host::refresh_view(VIEW_DEVICES);
            return Err(Error::NotFound(msg.into()));
        }

        let chosen = if avds.len() == 1 {
            avds[0].clone()
        } else {
            let items: Vec<PickItem> = avds
                .iter()
                .map(|name| {
                    PickItem::new(name, name).description("Start Android Virtual Device in managed terminal")
                })
                .collect();
            let Some(picked) = host::pick("Launch Android Virtual Device (AVD)", &items)? else {
                return Err(Error::Cancelled);
            };
            picked
        };

        match emulator::launch_avd(&chosen) {
            Ok(msg) => {
                host::notify(
                    NotificationLevel::Info,
                    "Android OToolkit: Emulator",
                    &format!("{msg}. Click Refresh once the emulator finishes booting."),
                );
                self.last_status = msg.clone();
                host::refresh_view(VIEW_DEVICES);
                Ok(msg)
            }
            Err(err) => {
                let body = format_error_with_hint(&err, "emulator");
                host::notify(
                    NotificationLevel::Warning,
                    "Android OToolkit: Emulator Unavailable",
                    &body,
                );
                self.last_status = "Emulator launch failed".into();
                host::refresh_view(VIEW_DEVICES);
                Err(err.into())
            }
        }
    }

    /// Builds a [`HostToWebMsg::Context`] snapshot for the persistent `android.logcat` WebView.
    fn build_logcat_context(&mut self, status_message: Option<String>) -> HostToWebMsg {
        let settings = state::read_plugin_settings(&self.state.scrcpy_options);
        let online_devices: Vec<&Device> = self
            .cached_devices
            .iter()
            .filter(|d| d.state.is_online())
            .collect();

        let active_device = self
            .state
            .active_device_serial
            .as_deref()
            .and_then(|s| online_devices.iter().find(|d| d.serial == s).copied())
            .or_else(|| online_devices.first().copied())
            .cloned();

        let target_app = self.resolve_target_app();
        let pid = match (&active_device, &target_app) {
            (Some(dev), Some(app)) => {
                logcat_bridge::query_app_pid(&dev.serial, &app.application_id)
            }
            _ => None,
        };

        let devices = self
            .cached_devices
            .iter()
            .map(LogcatDeviceOption::from_device)
            .collect();

        HostToWebMsg::Context {
            serial: active_device.as_ref().map(|d| d.serial.clone()),
            model: active_device.as_ref().map(|d| d.display_name().to_owned()),
            package_name: target_app.as_ref().map(|t| t.application_id.clone()),
            pid,
            namespace: target_app.as_ref().and_then(|t| t.namespace.clone()),
            max_lines: settings.logcat_max_lines,
            default_level: settings.logcat_default_level,
            devices,
            status_message,
        }
    }

    /// Best-effort context push to the `android.logcat` WebView (silent no-op if the view is closed).
    fn push_logcat_context(&mut self, ctx: Option<&Invocation>, status_message: Option<String>) {
        self.ensure_loaded(ctx);
        let msg = self.build_logcat_context(status_message);
        let _ = logcat_bridge::post_logcat_message(&msg);
    }

    /// Handles `ViewEvent::Message` JSON commands sent from `web/logcat/app.js`.
    fn handle_logcat_web_message(
        &mut self,
        raw: &str,
        ctx: &Invocation,
    ) -> Result<(), Error> {
        let msg = match logcat_bridge::parse_web_message(raw) {
            Ok(parsed) => parsed,
            Err(_) => return Ok(()),
        };
        self.ensure_loaded(Some(ctx));

        match msg {
            WebToHostMsg::Ready => {
                if !self.devices_loaded || self.cached_devices.is_empty() {
                    let _ = self.refresh_devices_inner(Some(ctx));
                }
                let payload = self.build_logcat_context(None);
                let _ = logcat_bridge::post_logcat_message(&payload);
            }
            WebToHostMsg::RefreshContext => {
                let _ = self.refresh_devices_inner(Some(ctx));
                let payload = self.build_logcat_context(Some("Refreshed devices & PID".into()));
                let _ = logcat_bridge::post_logcat_message(&payload);
            }
            WebToHostMsg::SwitchDevice { serial } => {
                if validate_serial(&serial).is_ok() {
                    self.set_active_device(&serial);
                } else {
                    let _ = logcat_bridge::post_logcat_message(&HostToWebMsg::Notice {
                        level: "error".into(),
                        message: format!("Invalid device serial: {serial}"),
                    });
                }
            }
            WebToHostMsg::RefreshPid { .. } => {
                let payload = self.build_logcat_context(None);
                let _ = logcat_bridge::post_logcat_message(&payload);
            }
            WebToHostMsg::StartApp {
                serial,
                package_name,
            } => {
                let target_serial = serial
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .or(self.state.active_device_serial.as_deref())
                    .map(str::to_owned);
                let target_app = self.resolve_target_app();
                let target_pkg = package_name
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_owned)
                    .or_else(|| target_app.as_ref().map(|t| t.application_id.clone()));

                let (Some(dev_serial), Some(pkg)) = (target_serial, target_pkg) else {
                    let _ = logcat_bridge::post_logcat_message(&HostToWebMsg::Notice {
                        level: "warn".into(),
                        message: "No active device or Android package configured.".into(),
                    });
                    return Ok(());
                };

                let launcher = target_app.as_ref().and_then(|t| t.launcher_activity.as_deref());
                match actions::start_app(&dev_serial, &pkg, launcher) {
                    Ok(_) => {
                        let pid = logcat_bridge::poll_app_pid(&dev_serial, &pkg, 6);
                        let notice = match &pid {
                            Some(p) => format!("Started {pkg} (PID {p})"),
                            None => format!("Started {pkg}; waiting for PID…"),
                        };
                        let payload = self.build_logcat_context(Some(notice));
                        let _ = logcat_bridge::post_logcat_message(&payload);
                    }
                    Err(err) => {
                        let _ = logcat_bridge::post_logcat_message(&HostToWebMsg::Notice {
                            level: "error".into(),
                            message: err.to_string(),
                        });
                    }
                }
            }
            WebToHostMsg::ClearDeviceLogcat { serial } => {
                let target_serial = serial
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .or(self.state.active_device_serial.as_deref())
                    .map(str::to_owned);
                let Some(dev_serial) = target_serial else {
                    let _ = logcat_bridge::post_logcat_message(&HostToWebMsg::Notice {
                        level: "warn".into(),
                        message: "No active device selected to clear Logcat.".into(),
                    });
                    return Ok(());
                };
                match logcat_bridge::clear_device_logcat(&dev_serial) {
                    Ok(()) => {
                        let _ = logcat_bridge::post_logcat_message(&HostToWebMsg::ClearConfirmed {
                            serial: dev_serial,
                        });
                    }
                    Err(err) => {
                        let _ = logcat_bridge::post_logcat_message(&HostToWebMsg::Notice {
                            level: "error".into(),
                            message: err.to_string(),
                        });
                    }
                }
            }
            WebToHostMsg::JumpToSource {
                class_name,
                file_name,
                line,
            } => {
                let workspace = ctx
                    .project()
                    .or_else(host::invoking_project)
                    .or_else(|| host::projects().ok().and_then(|mut l| l.drain(..).next()));
                let resolved = workspace.as_ref().and_then(|proj| {
                    project::resolve_source_location(
                        proj,
                        self.cached_project.as_ref(),
                        &class_name,
                        &file_name,
                    )
                });
                match resolved {
                    Some(rel_path) => {
                        let target_line = line.max(1);
                        match host::open_location(&rel_path, target_line, 1) {
                            Ok(()) => {
                                let _ = logcat_bridge::post_logcat_message(
                                    &HostToWebMsg::SourceResolved {
                                        ok: true,
                                        message: None,
                                        path: Some(rel_path),
                                        line: Some(target_line),
                                    },
                                );
                            }
                            Err(err) => {
                                let _ = logcat_bridge::post_logcat_message(
                                    &HostToWebMsg::SourceResolved {
                                        ok: false,
                                        message: Some(format!("Failed to open {rel_path}: {err}")),
                                        path: Some(rel_path),
                                        line: Some(target_line),
                                    },
                                );
                            }
                        }
                    }
                    None => {
                        let _ =
                            logcat_bridge::post_logcat_message(&HostToWebMsg::SourceResolved {
                                ok: false,
                                message: Some(format!(
                                    "'{file_name}' ({class_name}) is outside this workspace (Android SDK or external dependency)."
                                )),
                                path: None,
                                line: None,
                            });
                    }
                }
            }
        }
        Ok(())
    }

    fn cmd_open_logcat_preset(
        &mut self,
        explicit_serial: Option<&str>,
        preset: LogcatPreset,
        ctx: Option<&Invocation>,
    ) -> Result<String, Error> {
        let dev = match explicit_serial {
            Some(s) => self.resolve_device_by_serial(s, ctx)?,
            None => self.resolve_active_device(ctx)?,
        };
        let settings = state::read_plugin_settings(&self.state.scrcpy_options);
        let app = self.resolve_target_app();
        let msg = logcat_bridge::open_logcat_preset(
            &dev,
            preset,
            app.as_ref().map(|t| t.application_id.as_str()),
            app.as_ref().and_then(|t| t.launcher_activity.as_deref()),
            &settings.logcat_default_level,
        )?;
        self.last_status = msg.clone();
        host::refresh_view(VIEW_DEVICES);
        Ok(msg)
    }

    fn cmd_open_logcat_default(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        self.ensure_loaded(ctx);
        if !self.devices_loaded || self.cached_devices.is_empty() {
            let _ = self.refresh_devices_inner(ctx);
        }
        let _ = host::reveal_view(VIEW_LOGCAT);
        self.push_logcat_context(ctx, None);
        let msg = "Opened Android Logcat panel".to_owned();
        self.last_status = msg.clone();
        host::refresh_view(VIEW_DEVICES);
        Ok(msg)
    }

    fn handle_env_warning_click(&mut self, ctx: Option<&Invocation>) -> Result<(), Error> {
        let body = match &self.env_error {
            Some(err) => format_error_with_hint(err, "adb"),
            None => sdk_path_hint("adb"),
        };
        host::notify(
            NotificationLevel::Warning,
            "Android OToolkit: ADB Environment Setup",
            &body,
        );
        let _ = self.refresh_devices(ctx);
        Ok(())
    }

    fn dispatch_command(
        &mut self,
        id: &str,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<String, Error> {
        match id {
            "adb.quick-menu" => self.cmd_quick_menu(ctx),
            "devices.refresh" => self.refresh_devices(Some(ctx)),
            "devices.select" => self.cmd_select_device(Some(ctx)),
            "emulator.launch" => self.cmd_launch_emulator(Some(ctx)),
            "wifi.connect-usb" => self.cmd_wifi_connect_usb(None, Some(ctx)),
            "wifi.pair" => self.cmd_wifi_pair(Some(ctx)),
            "app.build-and-run" => self.cmd_build_and_run(Some(ctx)),
            "apk.install" => self.cmd_install_apk(ctx, arg),
            "app.start" => self.cmd_app_start(Some(ctx)),
            "app.restart" => self.cmd_app_restart(Some(ctx)),
            "app.clear-and-restart" => self.cmd_app_clear_and_restart(Some(ctx)),
            "app.clear-data" => self.cmd_app_clear_data(Some(ctx)),
            "app.kill" => self.cmd_app_kill(Some(ctx)),
            "app.uninstall" => self.cmd_app_uninstall(Some(ctx)),
            "app.permissions" => self.cmd_app_permissions(Some(ctx)),
            "app.deep-link" => self.cmd_app_deep_link(None, Some(ctx)),
            "app.configure-target" => self.cmd_configure_target(Some(ctx)),
            "device.layout-bounds" => self.cmd_toggle_layout_bounds(Some(ctx)),
            "device.scrcpy" => self.cmd_launch_scrcpy(None, Some(ctx)),
            "device.logcat" => self.cmd_open_logcat_default(Some(ctx)),
            "device.shell" => self.cmd_open_shell(None, Some(ctx)),
            "device.screenshot" => self.cmd_take_screenshot(None, Some(ctx)),
            "vector.svg-to-xml" => self.cmd_svg_to_vector_xml(ctx, arg),
            "vector.xml-to-svg" => self.cmd_vector_xml_to_svg(ctx, arg),
            _ => Err(Error::NotFound(format!("Unknown command: {id}"))),
        }
    }

    fn cmd_svg_to_vector_xml(
        &mut self,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<String, Error> {
        let project = ctx
            .project()
            .or_else(host::invoking_project)
            .ok_or_else(|| Error::Invalid("Open an Android project to convert SVG files.".into()))?;
        let source_path = match extract_path_with_ext(ctx, arg, ".svg") {
            Some(p) => p,
            None => match host::pick_file(
                "Select SVG File to Convert to VectorDrawable XML",
                &FileDialog {
                    save: false,
                    name: None,
                    filters: vec![FileFilter {
                        name: "SVG Vector".into(),
                        extensions: vec!["svg".into()],
                    }],
                },
            )? {
                Some(p) => p,
                None => return Err(Error::Cancelled),
            },
        };

        let svg_text = project.read_file(&source_path).map_err(|err| {
            Error::Failed(format!(
                "Cannot read SVG file '{source_path}' inside the open project: {err}"
            ))
        })?;
        let doc = vector::parse_svg(&svg_text)
            .map_err(|err| Error::Invalid(format!("Failed to parse SVG: {err}")))?;
        let xml_out = vector::vector_to_android_xml(&doc);

        let stem = file_stem_of(&source_path);
        let android_name = vector::sanitize_android_drawable_name(stem);
        let target_file_name = format!("{android_name}.xml");
        let target_path = replace_file_name(&source_path, &target_file_name);

        let delivered = deliver_converted_file(
            &project,
            &target_path,
            &target_file_name,
            "xml",
            &xml_out,
            &doc.warnings,
        )?;
        self.last_status = delivered.clone();
        Ok(delivered)
    }

    fn cmd_vector_xml_to_svg(
        &mut self,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<String, Error> {
        let project = ctx
            .project()
            .or_else(host::invoking_project)
            .ok_or_else(|| {
                Error::Invalid("Open an Android project to convert VectorDrawable XML files.".into())
            })?;
        let source_path = match extract_path_with_ext(ctx, arg, ".xml") {
            Some(p) => p,
            None => match host::pick_file(
                "Select VectorDrawable XML to Convert to SVG",
                &FileDialog {
                    save: false,
                    name: None,
                    filters: vec![FileFilter {
                        name: "Android VectorDrawable XML".into(),
                        extensions: vec!["xml".into()],
                    }],
                },
            )? {
                Some(p) => p,
                None => return Err(Error::Cancelled),
            },
        };

        let xml_text = project.read_file(&source_path).map_err(|err| {
            Error::Failed(format!(
                "Cannot read XML file '{source_path}' inside the open project: {err}"
            ))
        })?;
        let doc = vector::parse_vector_drawable(&xml_text)
            .map_err(|err| Error::Invalid(format!("Cannot convert XML to SVG: {err}")))?;
        let svg_out = vector::vector_to_svg(&doc);

        let stem = file_stem_of(&source_path);
        let target_file_name = format!("{stem}.svg");
        let target_path = replace_file_name(&source_path, &target_file_name);

        let delivered = deliver_converted_file(
            &project,
            &target_path,
            &target_file_name,
            "xml",
            &svg_out,
            &doc.warnings,
        )?;
        self.last_status = delivered.clone();
        Ok(delivered)
    }

    fn execute_deploy_pipeline(
        &mut self,
        pipeline: PendingDeployPipeline,
        ctx: &Invocation,
    ) {
        let Some(project) = ctx.project().or_else(host::invoking_project) else {
            host::notify(
                NotificationLevel::Error,
                "Android OToolkit: Deploy Failed",
                "No open project available to locate the built APK.",
            );
            return;
        };

        match gradle_run::deploy_built_apk(
            &project,
            &pipeline,
            self.state.target_override.as_ref(),
        ) {
            Ok(summary) => {
                self.last_status = summary;
                if let Some(pkg) = self
                    .state
                    .target_override
                    .as_ref()
                    .and_then(|o| o.application_id.as_deref())
                    .or(pipeline.variant.application_id.as_deref())
                {
                    let _ = logcat_bridge::poll_app_pid(&pipeline.device_serial, pkg, 6);
                }
                if pipeline.auto_open_logcat {
                    let _ = host::reveal_view(VIEW_LOGCAT);
                }
                self.push_logcat_context(Some(ctx), None);
            }
            Err(Error::Cancelled) => {
                self.last_status = "APK deployment cancelled".into();
            }
            Err(err) => {
                let msg = err.to_string();
                self.last_status = "Deploy failed".into();
                host::notify(
                    NotificationLevel::Error,
                    "Android OToolkit: Deploy Failed",
                    &msg,
                );
            }
        }
        host::refresh_view(VIEW_DEVICES);
    }
}

/// Formats an [`OToolkitError`] with executable setup guidance without repeating the hint
/// when [`OToolkitError::BinaryNotFound`] already embeds it.
pub fn format_error_with_hint(err: &OToolkitError, program: &str) -> String {
    match err {
        OToolkitError::BinaryNotFound { .. } => err.to_string(),
        other => format!("{other}\n{}", sdk_path_hint(program)),
    }
}

fn extract_apk_from_invocation(ctx: &Invocation, arg: Option<&str>) -> Option<String> {
    extract_path_with_ext(ctx, arg, ".apk")
}

fn extract_path_with_ext(ctx: &Invocation, arg: Option<&str>, ext: &str) -> Option<String> {
    let ext_lower = ext.to_ascii_lowercase();
    for path in ctx.selected_paths() {
        let trimmed = path.trim();
        if trimmed.to_ascii_lowercase().ends_with(&ext_lower) {
            return Some(trimmed.to_owned());
        }
    }
    if let Some(editor) = ctx.editor() {
        let p = editor.path();
        if p.to_ascii_lowercase().ends_with(&ext_lower) {
            return Some(p);
        }
    }
    if let Some(raw) = arg.map(str::trim).filter(|s| !s.is_empty()) {
        if raw.to_ascii_lowercase().ends_with(&ext_lower) {
            return Some(raw.to_owned());
        }
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) {
            if let Some(p) = val.get("path").and_then(|v| v.as_str())
                && p.trim().to_ascii_lowercase().ends_with(&ext_lower)
            {
                return Some(p.trim().to_owned());
            }
            if let Some(arr) = val.get("paths").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(p) = item.as_str()
                        && p.trim().to_ascii_lowercase().ends_with(&ext_lower)
                    {
                        return Some(p.trim().to_owned());
                    }
                }
            }
        }
    }
    None
}

fn file_stem_of(path: &str) -> &str {
    let normalized = path.rsplit(['/', '\\']).next().unwrap_or(path);
    normalized
        .rsplit_once('.')
        .map(|(stem, _)| stem)
        .filter(|s| !s.is_empty())
        .unwrap_or("vector")
}

fn replace_file_name(path: &str, new_file_name: &str) -> String {
    if let Some(idx) = path.rfind(['/', '\\']) {
        format!("{}/{new_file_name}", &path[..idx])
    } else {
        new_file_name.to_owned()
    }
}

fn deliver_converted_file(
    project: &openidea_plugin::Project,
    target_path: &str,
    target_file_name: &str,
    language: &str,
    content: &str,
    warnings: &[String],
) -> Result<String, Error> {
    let warn_suffix = if warnings.is_empty() {
        String::new()
    } else {
        format!(" ({} warning(s))", warnings.len())
    };

    if project.exists(target_path).unwrap_or(false) {
        let confirmed = host::confirm(
            "Overwrite Existing File?",
            &format!("'{target_file_name}' already exists. Overwrite it with the converted output?"),
        )?;
        if !confirmed {
            return Err(Error::Cancelled);
        }
    }

    match project.write_file(target_path, content) {
        Ok(()) => {
            let _ = host::open_location(target_path, 0, 0);
            let msg = format!("Converted and saved {target_file_name}{warn_suffix}");
            host::notify(
                if warnings.is_empty() {
                    NotificationLevel::Info
                } else {
                    NotificationLevel::Warning
                },
                "Android OToolkit: Vector Converter",
                &msg,
            );
            Ok(msg)
        }
        Err(Error::Denied(_)) | Err(Error::Invalid(_)) => {
            host::open_content_tab(&ContentTab {
                key: format!("android-vector-convert-{target_file_name}"),
                title: target_file_name.to_owned(),
                file_name: Some(target_file_name.to_owned()),
                language: Some(language.to_owned()),
                content: content.to_owned(),
                read_only: false,
                actions: Vec::new(),
            })?;
            let msg = format!(
                "Opened converted {target_file_name} in a temporary tab (grant optional project.write to save directly){warn_suffix}"
            );
            host::notify(
                NotificationLevel::Info,
                "Android OToolkit: Vector Converter",
                &msg,
            );
            Ok(msg)
        }
        Err(err) => Err(err),
    }
}

impl Plugin for AndroidOToolkit {
    fn activate(&mut self, ctx: &Context) -> Result<(), Error> {
        self.granted_capabilities = ctx.capabilities.iter().cloned().collect();
        // Fast storage-only hydration during activate (zero external CLI calls).
        self.state = state::load_state(self.cached_project_root.as_deref());
        if let Some(serial) = &self.state.active_device_serial {
            self.expanded_nodes.insert(device_key(serial));
        }
        Ok(())
    }

    fn run_command(
        &mut self,
        id: &str,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        self.dispatch_command(id, ctx, arg).map(Some)
    }

    fn handle_events(&mut self, events: &[Event], ctx: &Invocation) {
        self.ensure_loaded(Some(ctx));
        for event in events {
            let completion = if let Some(exited) = event.run_exited() {
                Some((exited.id, Some(exited.config), exited.status, exited.killed))
            } else if let Some(term) = event.terminal_exited() {
                Some((term.id, None, term.status, term.closed))
            } else {
                None
            };

            let Some((op_id, config_id, status, aborted)) = completion else {
                continue;
            };

            // 1. Check explicit pending_deploys entry matching op_id (deduplicates stale re-triggers).
            let matched_module = self
                .pending_deploys
                .iter()
                .find(|(_, p)| p.run_id == op_id)
                .map(|(k, _)| k.clone());

            if let Some(module_key) = matched_module {
                let Some(pipeline) = self.pending_deploys.remove(&module_key) else {
                    continue;
                };
                if aborted || status != Some(0) {
                    let msg = format!(
                        "Gradle build {} for {} (status={status:?})",
                        if aborted { "cancelled" } else { "failed" },
                        pipeline.variant.assemble_task
                    );
                    self.last_status = msg.clone();
                    host::notify(NotificationLevel::Warning, "Android OToolkit: Build Stopped", &msg);
                    host::refresh_view(VIEW_DEVICES);
                    continue;
                }
                self.execute_deploy_pipeline(pipeline, ctx);
                continue;
            }

            // 2. Support direct execution from top-bar dynamic RunConfigurations (android-run.*).
            let Some(cfg_id) = config_id else {
                continue;
            };
            let Some((module, variant)) = self
                .cached_project
                .as_ref()
                .and_then(|proj| gradle_run::find_module_variant_by_config_id(proj, &cfg_id))
                .map(|(m, v)| (m.clone(), v.clone()))
            else {
                continue;
            };
            // If a newer explicit build owns this module, ignore this stale completion.
            if self.pending_deploys.contains_key(&module.gradle_path) {
                continue;
            }
            if aborted || status != Some(0) {
                let msg = format!(
                    "Gradle build {} for {} ({}) (status={status:?})",
                    if aborted { "cancelled" } else { "failed" },
                    module.gradle_path,
                    variant.name
                );
                self.last_status = msg.clone();
                host::notify(NotificationLevel::Warning, "Android OToolkit: Build Stopped", &msg);
                host::refresh_view(VIEW_DEVICES);
                continue;
            }

            let Ok(device) = self.resolve_active_device(Some(ctx)) else {
                continue;
            };
            let pipeline = PendingDeployPipeline {
                run_id: op_id,
                module_gradle_path: module.gradle_path,
                module_dir_rel: module.dir_rel,
                variant,
                device_serial: device.serial,
                launcher_activity: module.launcher_activity,
                auto_open_logcat: true,
            };
            self.execute_deploy_pipeline(pipeline, ctx);
        }
    }
}

impl RunConfigurations for AndroidOToolkit {
    fn configurations(&mut self, project_root: &str) -> Vec<PluginRunConfiguration> {
        let norm_root = state::normalize_project_root(project_root);
        if self.cached_project.is_none() || self.cached_project_root.as_deref() != Some(&norm_root)
        {
            let matched_project = host::projects()
                .ok()
                .and_then(|list| {
                    list.into_iter().find(|p| {
                        p.root()
                            .ok()
                            .map(|r| state::normalize_project_root(&r))
                            .as_deref()
                            == Some(&norm_root)
                    })
                })
                .or_else(|| host::project_of(project_root))
                .or_else(host::invoking_project);
            if let Some(proj) = matched_project {
                self.cached_project_root = Some(norm_root);
                self.cached_project = project::scan_workspace_project(&proj);
            }
        }
        self.cached_project
            .as_ref()
            .map(gradle_run::build_run_configurations)
            .unwrap_or_default()
    }
}

impl Views for AndroidOToolkit {
    /// Strictly pure in-memory render (< 5ms); never executes external CLIs or project I/O.
    fn render(
        &mut self,
        view: &str,
        _viewport: Option<Viewport>,
        _ctx: &Invocation,
    ) -> Result<View, Error> {
        if view != VIEW_DEVICES {
            return Ok(View::message("Android OToolkit"));
        }

        let app_summary = self.resolve_target_app().map(|t| t.to_summary());
        let snapshot = DeviceTreeSnapshot {
            initialized: self.initialized,
            devices_loaded: self.devices_loaded,
            env_error: self.env_error.as_ref(),
            devices: &self.cached_devices,
            active_serial: self.state.active_device_serial.as_deref(),
            app_summary: app_summary.as_ref(),
            recent_wifi: &self.state.recent_wifi_hosts,
            recent_deep_links: &self.state.recent_deep_links,
            expanded_nodes: &self.expanded_nodes,
            last_status: &self.last_status,
        };
        Ok(render_device_tree(&snapshot))
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        if view == VIEW_LOGCAT {
            if let ViewEvent::Message(raw) = event {
                self.handle_logcat_web_message(&raw, ctx)?;
            }
            return Ok(());
        }
        if view != VIEW_DEVICES {
            return Ok(());
        }

        match event {
            ViewEvent::Expand(key) => {
                self.expanded_nodes.insert(key);
                host::refresh_view(VIEW_DEVICES);
            }
            ViewEvent::Collapse(key) => {
                self.expanded_nodes.remove(&key);
                host::refresh_view(VIEW_DEVICES);
            }
            ViewEvent::Button(id) => match id.as_str() {
                BTN_REFRESH => {
                    let _ = self.refresh_devices(Some(ctx))?;
                }
                BTN_WIFI => {
                    let _ = self.cmd_wifi_menu(Some(ctx))?;
                }
                BTN_QUICK_MENU => {
                    let _ = self.cmd_quick_menu(ctx)?;
                }
                BTN_LOGCAT => {
                    let _ = self.cmd_open_logcat_default(Some(ctx))?;
                }
                _ => {}
            },
            ViewEvent::Activate(key) => {
                let Some(action) = parse_tree_key(&key) else {
                    return Ok(());
                };
                match action {
                    TreeAction::EnvWarning => {
                        self.handle_env_warning_click(Some(ctx))?;
                    }
                    TreeAction::RefreshDevices => {
                        let _ = self.refresh_devices(Some(ctx))?;
                    }
                    TreeAction::LaunchEmulator => {
                        let _ = self.cmd_launch_emulator(Some(ctx))?;
                    }
                    TreeAction::SelectDevice(serial) => {
                        self.ensure_loaded(Some(ctx));
                        if validate_serial(&serial).is_ok() {
                            self.set_active_device(&serial);
                        }
                    }
                    TreeAction::DeviceAction { serial, action } => match action {
                        DeviceActionKind::Activate => {
                            validate_serial(&serial).map_err(Error::from)?;
                            self.set_active_device(&serial);
                        }
                        DeviceActionKind::Scrcpy => {
                            let _ = self.cmd_launch_scrcpy(Some(&serial), Some(ctx))?;
                        }
                        DeviceActionKind::LogcatApp => {
                            let _ = self.cmd_open_logcat_preset(
                                Some(&serial),
                                LogcatPreset::AppOnly,
                                Some(ctx),
                            )?;
                        }
                        DeviceActionKind::LogcatAll => {
                            let _ = self.cmd_open_logcat_preset(
                                Some(&serial),
                                LogcatPreset::All,
                                Some(ctx),
                            )?;
                        }
                        DeviceActionKind::Shell => {
                            let _ = self.cmd_open_shell(Some(&serial), Some(ctx))?;
                        }
                        DeviceActionKind::Screenshot => {
                            let _ = self.cmd_take_screenshot(Some(&serial), Some(ctx))?;
                        }
                        DeviceActionKind::WifiSwitch => {
                            let _ = self.cmd_wifi_connect_usb(Some(&serial), Some(ctx))?;
                        }
                        DeviceActionKind::WifiDisconnect => {
                            let _ = self.cmd_wifi_disconnect(&serial, Some(ctx))?;
                        }
                        DeviceActionKind::FixStatus => {
                            if let Some(dev) = self.cached_devices.iter().find(|d| d.serial == serial)
                                && matches!(dev.state, DeviceState::NoPermissions)
                            {
                                host::notify(
                                    NotificationLevel::Warning,
                                    "Android OToolkit: Linux USB Permissions",
                                    "Install `android-udev-rules`, add your user to `plugdev`, then run `adb kill-server` and reconnect USB.",
                                );
                            }
                            let _ = self.refresh_devices(Some(ctx))?;
                        }
                    },
                    TreeAction::AppAction(app_act) => match app_act {
                        AppActionKind::SwitchTarget => {
                            let _ = self.cmd_configure_target(Some(ctx))?;
                        }
                        AppActionKind::BuildRun => {
                            let _ = self.cmd_build_and_run(Some(ctx))?;
                        }
                        AppActionKind::Start => {
                            let _ = self.cmd_app_start(Some(ctx))?;
                        }
                        AppActionKind::Restart => {
                            let _ = self.cmd_app_restart(Some(ctx))?;
                        }
                        AppActionKind::ClearRestart => {
                            let _ = self.cmd_app_clear_and_restart(Some(ctx))?;
                        }
                        AppActionKind::Clear => {
                            let _ = self.cmd_app_clear_data(Some(ctx))?;
                        }
                        AppActionKind::Kill => {
                            let _ = self.cmd_app_kill(Some(ctx))?;
                        }
                        AppActionKind::Uninstall => {
                            let _ = self.cmd_app_uninstall(Some(ctx))?;
                        }
                        AppActionKind::Permissions => {
                            let _ = self.cmd_app_permissions(Some(ctx))?;
                        }
                        AppActionKind::DeepLink => {
                            let _ = self.cmd_app_deep_link(None, Some(ctx))?;
                        }
                        AppActionKind::LayoutBounds => {
                            let _ = self.cmd_toggle_layout_bounds(Some(ctx))?;
                        }
                    },
                    TreeAction::RecentWifi(idx) => {
                        let _ = self.cmd_wifi_reconnect_index(idx, Some(ctx))?;
                    }
                    TreeAction::RecentDeepLink(idx) => {
                        self.ensure_loaded(Some(ctx));
                        if let Some(uri) = self.state.recent_deep_links.get(idx).cloned() {
                            let _ = self.cmd_app_deep_link(Some(&uri), Some(ctx))?;
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

register_plugin!(AndroidOToolkit, views, run_configurations);

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::ProcessOutput;
    use openidea_plugin::mock::MockHost;
    use openidea_plugin::views::Body;

    #[test]
    fn views_render_executes_zero_processes_and_tracks_expand_collapse() {
        let mock = MockHost::install().with_capabilities(&["project.read", "storage", "process:adb"]);
        let mut plugin = AndroidOToolkit::default();
        let inv = mock.invocation();

        let view = plugin.render(VIEW_DEVICES, None, &inv).expect("render should succeed");
        assert!(mock.process_runs().is_empty(), "render() must never spawn processes");
        let Body::Tree(items) = view.body else {
            panic!("expected Body::Tree");
        };
        assert!(items.iter().any(|i| i.key == "hint:load_devices"));

        // Collapse section:devices removes its children from rendered tree.
        plugin
            .handle(VIEW_DEVICES, ViewEvent::Collapse(SECTION_DEVICES.into()), &inv)
            .expect("collapse");
        let collapsed = plugin.render(VIEW_DEVICES, None, &inv).expect("render");
        let Body::Tree(items2) = collapsed.body else {
            panic!("expected Body::Tree");
        };
        assert!(!items2.iter().any(|i| i.key == "hint:load_devices"));
    }

    #[test]
    fn resolve_active_device_covers_all_four_branches() {
        // Branch 2 (1 online device -> auto-select & persist) + Branch 1 (cached online)
        {
            let mock = MockHost::install().with_capabilities(&["project.read", "storage", "process:adb"]);
            mock.on_process("adb", |args, _| {
                if args == ["devices", "-l"] {
                    return Ok(ProcessOutput {
                        status: Some(0),
                        stdout: "List of devices attached\n3A121FDH300012 device model:Pixel_8_Pro transport_id:1\n".into(),
                        stderr: String::new(),
                    });
                }
                Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "14\n".into(),
                    stderr: String::new(),
                })
            });

            let mut plugin = AndroidOToolkit::default();
            let inv = mock.invocation();
            let dev = plugin.resolve_active_device(Some(&inv)).expect("auto-select single online");
            assert_eq!(dev.serial, "3A121FDH300012");
            assert_eq!(
                mock.storage().get(state::KEY_ACTIVE_DEVICE).map(String::as_str),
                Some("3A121FDH300012")
            );

            // Second call uses cached online device without extra adb calls.
            let prev_runs = mock.process_runs().len();
            let dev2 = plugin.resolve_active_device(Some(&inv)).expect("cached online");
            assert_eq!(dev2.serial, "3A121FDH300012");
            assert_eq!(mock.process_runs().len(), prev_runs);
        }

        // Branch 3 (>= 2 online devices -> host::pick & persist)
        {
            let mock = MockHost::install().with_capabilities(&["project.read", "storage", "process:adb"]);
            mock.answer_next_prompt(Some(&["192.168.1.23:5555"]));
            mock.on_process("adb", |args, _| {
                if args == ["devices", "-l"] {
                    return Ok(ProcessOutput {
                        status: Some(0),
                        stdout: "List of devices attached\n3A121FDH300012 device model:Pixel_8\n192.168.1.23:5555 device model:Galaxy_S24\n".into(),
                        stderr: String::new(),
                    });
                }
                Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "14\n".into(),
                    stderr: String::new(),
                })
            });

            let mut plugin = AndroidOToolkit::default();
            let inv = mock.invocation();
            let dev = plugin.resolve_active_device(Some(&inv)).expect("multi-device pick");
            assert_eq!(dev.serial, "192.168.1.23:5555");
            assert_eq!(
                mock.storage().get(state::KEY_ACTIVE_DEVICE).map(String::as_str),
                Some("192.168.1.23:5555")
            );
        }

        // Branch 4 (0 online devices: Unauthorized vs NoDeviceConnected)
        {
            let mock = MockHost::install().with_capabilities(&["project.read", "storage", "process:adb"]);
            mock.on_process("adb", |_, _| {
                Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "List of devices attached\n3A121FDH300012 unauthorized\n".into(),
                    stderr: String::new(),
                })
            });
            let mut plugin = AndroidOToolkit::default();
            let inv = mock.invocation();
            let err = plugin
                .resolve_active_device(Some(&inv))
                .expect_err("unauthorized should error");
            assert!(err.to_string().contains("unauthorized"));
        }
    }

    #[test]
    fn cold_start_restores_persisted_state_and_dispatches_commands() {
        let mock = MockHost::install().with_capabilities(&["project.read", "storage", "process:adb"]);
        mock.set_project_root(Some("/work/my-app"));
        mock.add_file("settings.gradle.kts", r#"include(":app")"#);
        mock.add_file(
            "app/build.gradle.kts",
            r#"
            plugins { id("com.android.application") }
            android {
                namespace = "com.example.shop"
                defaultConfig { applicationId = "com.example.shop" }
            }
            "#,
        );
        mock.add_file(
            "app/src/main/AndroidManifest.xml",
            r#"
            <manifest xmlns:android="http://schemas.android.com/apk/res/android">
                <application>
                    <activity android:name=".MainActivity">
                        <intent-filter>
                            <action android:name="android.intent.action.MAIN" />
                            <category android:name="android.intent.category.LAUNCHER" />
                        </intent-filter>
                    </activity>
                </application>
            </manifest>
            "#,
        );
        mock.on_process("adb", |args, _| {
            if args == ["devices", "-l"] {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "List of devices attached\nemulator-5554 device model:Pixel_API_35\n".into(),
                    stderr: String::new(),
                });
            }
            if args.iter().any(|a| a == "clear") {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "Success\n".into(),
                    stderr: String::new(),
                });
            }
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "Starting: Intent { cmp=com.example.shop/.MainActivity }\n".into(),
                stderr: String::new(),
            })
        });

        let inv = mock.invocation();
        let mut plugin = AndroidOToolkit::default();
        plugin.activate(&mock.context("owliao.android-otoolkit")).expect("activate");

        let out = plugin
            .run_command("app.clear-and-restart", &inv, None)
            .expect("clear-and-restart")
            .expect("some msg");
        assert!(out.contains("com.example.shop"));

        // Simulate WASM instance reclaim and fresh cold start: active device restored from storage.
        let mut cold_plugin = AndroidOToolkit::default();
        cold_plugin
            .activate(&mock.context("owliao.android-otoolkit"))
            .expect("cold activate");
        assert_eq!(
            cold_plugin.state.active_device_serial.as_deref(),
            Some("emulator-5554")
        );
    }

    #[test]
    fn quick_menu_configure_target_deep_link_and_wifi_tree_routing_work_end_to_end() {
        let mock = MockHost::install().with_capabilities(&["project.read", "storage", "process:adb"]);
        mock.set_project_root(Some("/work/routing-demo"));
        mock.on_process("adb", |args, _| {
            if args == ["devices", "-l"] {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "List of devices attached\n192.168.1.23:5555 device model:Pixel_8_Pro\n".into(),
                    stderr: String::new(),
                });
            }
            if args.first().map(String::as_str) == Some("disconnect") {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "disconnected 192.168.1.23:5555\n".into(),
                    stderr: String::new(),
                });
            }
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "Starting: Intent\n".into(),
                stderr: String::new(),
            })
        });

        let inv = mock.invocation();
        let mut plugin = AndroidOToolkit::default();
        plugin
            .activate(&mock.context("owliao.android-otoolkit"))
            .expect("activate");

        // 1. Configure manual target via app.configure-target
        mock.answer_next_prompt(Some(&["__manual__"]));
        mock.answer_next_prompt(Some(&["com.custom.manual"]));
        mock.answer_next_prompt(Some(&[".HomeActivity"]));
        mock.answer_next_prompt(Some(&[""]));
        plugin
            .run_command("app.configure-target", &inv, None)
            .expect("configure target");
        let resolved = plugin.resolve_target_app().expect("resolved target");
        assert_eq!(resolved.application_id, "com.custom.manual");
        assert_eq!(
            resolved.launcher_activity.as_deref(),
            Some("com.custom.manual.HomeActivity")
        );

        // 2. Dispatch app.deep-link through adb.quick-menu and verify LRU persistence
        mock.answer_next_prompt(Some(&["app.deep-link"]));
        mock.answer_next_prompt(Some(&["myapp://order/42"]));
        plugin
            .run_command("adb.quick-menu", &inv, None)
            .expect("quick menu -> deep link");
        assert_eq!(plugin.state.recent_deep_links, vec!["myapp://order/42"]);

        // 3. Activate Wi-Fi disconnect action node containing a colon in serial
        plugin
            .handle(
                VIEW_DEVICES,
                ViewEvent::Activate("dev_act:192.168.1.23:5555:wifi_disconn".into()),
                &inv,
            )
            .expect("wifi disconnect route");
        assert!(
            mock.process_runs()
                .iter()
                .any(|r| r.args == ["disconnect", "192.168.1.23:5555"])
        );
    }

    #[test]
    fn format_error_with_hint_avoids_duplicating_binary_not_found_hint() {
        let hint = sdk_path_hint("scrcpy");
        let err = OToolkitError::BinaryNotFound {
            program: "scrcpy",
            hint: hint.clone(),
        };
        let formatted = format_error_with_hint(&err, "scrcpy");
        assert_eq!(formatted.matches(&hint).count(), 1);

        let denied = OToolkitError::CapabilityDenied {
            capability: "process:scrcpy".into(),
        };
        let formatted_denied = format_error_with_hint(&denied, "scrcpy");
        assert_eq!(formatted_denied.matches(&hint).count(), 1);
    }

    #[test]
    fn gradle_run_deduplicates_stale_run_ids_aborts_on_failure_and_deploys_on_success() {
        let mock = MockHost::install().with_capabilities(&[
            "project.read",
            "storage",
            "process:adb",
            "process:gradle",
        ]);
        mock.set_project_root(Some("/work/shop"));
        mock.add_file("settings.gradle.kts", r#"include(":app")"#);
        mock.add_file(
            "app/build.gradle.kts",
            r#"
            plugins { id("com.android.application") }
            android {
                namespace = "com.example.shop"
                defaultConfig { applicationId = "com.example.shop" }
                buildTypes { getByName("debug") { applicationIdSuffix = ".debug" } }
            }
            "#,
        );
        mock.add_file(
            "app/src/main/AndroidManifest.xml",
            r#"
            <manifest xmlns:android="http://schemas.android.com/apk/res/android">
                <application>
                    <activity android:name=".MainActivity">
                        <intent-filter>
                            <action android:name="android.intent.action.MAIN" />
                            <category android:name="android.intent.category.LAUNCHER" />
                        </intent-filter>
                    </activity>
                </application>
            </manifest>
            "#,
        );
        mock.add_file(
            "app/build/outputs/apk/debug/output-metadata.json",
            r#"{"version":3,"elements":[{"outputFile":"app-debug.apk"}]}"#,
        );
        mock.add_file("app/build/outputs/apk/debug/app-debug.apk", "apk");
        mock.set_run_configurations(vec![PluginRunConfiguration {
            id: gradle_run::RUN_DETECTOR_GRADLE_ID.into(),
            name: "Android Gradle".into(),
            program: "gradle".into(),
            args: vec![],
            cwd: None,
            test: false,
            framework: None,
        }]);
        mock.on_process("adb", |args, _| {
            if args == ["devices", "-l"] {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "List of devices attached\nemulator-5554 device model:Pixel_API_37\n".into(),
                    stderr: String::new(),
                });
            }
            if args.iter().any(|a| a == "install") {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "Performing Streamed Install\nSuccess\n".into(),
                    stderr: String::new(),
                });
            }
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "Starting: Intent\n".into(),
                stderr: String::new(),
            })
        });

        let inv = mock.invocation();
        let mut plugin = AndroidOToolkit::default();
        plugin
            .activate(&mock.context("owliao.android-otoolkit"))
            .expect("activate");

        // Dynamic RunConfigurations exposes debug + release variants.
        let configs = plugin.configurations("/work/shop");
        assert!(configs.iter().any(|c| c.name == "Android: app (debug)"));

        // Trigger build #1 then immediately supersede with build #2.
        plugin
            .run_command("app.build-and-run", &inv, None)
            .expect("build #1");
        plugin
            .run_command("app.build-and-run", &inv, None)
            .expect("build #2");
        let runs = mock.configuration_runs();
        assert_eq!(runs.len(), 2);
        let stale_id = runs[0].0.clone();
        let active_id = runs[1].0.clone();

        // Stale run_id exiting 0 must be silently ignored (zero adb install calls).
        let stale_event = Event::Other {
            kind: "run-exited".into(),
            data: serde_json::json!({
                "id": stale_id,
                "config": gradle_run::RUN_DETECTOR_GRADLE_ID,
                "status": 0,
                "killed": false
            })
            .to_string(),
        };
        plugin.handle_events(&[stale_event], &inv);
        assert!(
            !mock
                .process_runs()
                .iter()
                .any(|r| r.args.iter().any(|a| a == "install"))
        );

        // Active run_id exiting 0 chains install -r -t + am start!
        let active_event = Event::Other {
            kind: "run-exited".into(),
            data: serde_json::json!({
                "id": active_id,
                "config": gradle_run::RUN_DETECTOR_GRADLE_ID,
                "status": 0,
                "killed": false
            })
            .to_string(),
        };
        plugin.handle_events(&[active_event], &inv);
        assert!(
            mock.process_runs()
                .iter()
                .any(|r| r.args.iter().any(|a| a == "install"))
        );
        assert!(
            mock.process_runs()
                .iter()
                .any(|r| r.args.iter().any(|a| a == "start"))
        );

        // Failed build from top-bar dynamic config aborts before install.
        let prev_installs = mock
            .process_runs()
            .iter()
            .filter(|r| r.args.iter().any(|a| a == "install"))
            .count();
        let failed_event = Event::Other {
            kind: "run-exited".into(),
            data: serde_json::json!({
                "id": "run-fail-99",
                "config": gradle_run::encode_run_config_id(":app", "debug"),
                "status": 1,
                "killed": false
            })
            .to_string(),
        };
        plugin.handle_events(&[failed_event], &inv);
        let after_installs = mock
            .process_runs()
            .iter()
            .filter(|r| r.args.iter().any(|a| a == "install"))
            .count();
        assert_eq!(prev_installs, after_installs);
    }

    #[test]
    fn apk_install_command_uses_selected_paths_from_project_view() {
        let mock = MockHost::install().with_capabilities(&["project.read", "storage", "process:adb"]);
        mock.select_paths(&["/work/demo/app-release.apk"]);
        mock.on_process("adb", |args, _| {
            if args == ["devices", "-l"] {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "List of devices attached\n3A121FDH300012 device model:Pixel_8\n".into(),
                    stderr: String::new(),
                });
            }
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "Success\n".into(),
                stderr: String::new(),
            })
        });

        let inv = mock.invocation();
        let mut plugin = AndroidOToolkit::default();
        plugin
            .activate(&mock.context("owliao.android-otoolkit"))
            .expect("activate");
        let msg = plugin
            .run_command("apk.install", &inv, None)
            .expect("apk.install")
            .expect("some");
        assert!(msg.contains("app-release.apk"));
        assert!(mock.process_runs().iter().any(|r| {
            r.args == ["-s", "3A121FDH300012", "install", "-r", "-t", "/work/demo/app-release.apk"]
        }));
    }

    #[test]
    fn logcat_webview_bridge_pushes_context_clears_buffer_and_jumps_to_source() {
        let mock = MockHost::install().with_capabilities(&[
            "project.read",
            "storage",
            "process:adb",
        ]);
        mock.add_file("settings.gradle.kts", "include(\":app\")");
        mock.add_file(
            "app/build.gradle.kts",
            r#"
plugins { id("com.android.application") }
android {
    namespace = "com.owliao.m0sample"
    defaultConfig { applicationId = "com.owliao.m0sample" }
    buildTypes { debug { applicationIdSuffix = ".debug" } }
}
"#,
        );
        mock.add_file(
            "app/src/main/java/com/owliao/m0sample/MainActivity.kt",
            "package com.owliao.m0sample\nclass MainActivity {}\n",
        );
        mock.on_process("adb", |args, _| {
            if args == ["devices", "-l"] {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "List of devices attached\nemulator-5554 device model:sdk_gphone64_arm64\n".into(),
                    stderr: String::new(),
                });
            }
            if args.iter().any(|a| a == "pidof") {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "3447\n".into(),
                    stderr: String::new(),
                });
            }
            if args.ends_with(&["logcat".into(), "-c".into()]) {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: String::new(),
                    stderr: String::new(),
                });
            }
            Ok(ProcessOutput::default())
        });

        let inv = mock.invocation();
        let mut plugin = AndroidOToolkit::default();
        plugin
            .activate(&mock.context("owliao.android-otoolkit"))
            .expect("activate");

        // 1. WebView sends ready -> plugin pushes context with device, packageName, pid, namespace
        plugin
            .handle(VIEW_LOGCAT, ViewEvent::Message(r#"{"type":"ready"}"#.into()), &inv)
            .expect("handle ready");

        // 2. WebView requests clearDeviceLogcat -> runs `adb -s emulator-5554 logcat -c`
        plugin
            .handle(
                VIEW_LOGCAT,
                ViewEvent::Message(
                    r#"{"type":"clearDeviceLogcat","serial":"emulator-5554"}"#.into(),
                ),
                &inv,
            )
            .expect("handle clear");
        assert!(
            mock.process_runs()
                .iter()
                .any(|r| r.args == ["-s", "emulator-5554", "logcat", "-c"])
        );

        // 3. WebView clicks Kotlin inner/lambda stacktrace frame -> resolves exact workspace path
        let resolved = project::resolve_source_location(
            &inv.project().expect("project"),
            plugin.cached_project.as_ref(),
            "com.owliao.m0sample.MainActivity$onCreate$1",
            "MainActivity.kt",
        );
        assert_eq!(
            resolved.as_deref(),
            Some("app/src/main/java/com/owliao/m0sample/MainActivity.kt")
        );

        // External framework class returns None cleanly
        let external = project::resolve_source_location(
            &inv.project().expect("project"),
            plugin.cached_project.as_ref(),
            "android.app.Activity",
            "Activity.java",
        );
        assert_eq!(external, None);

        // End-to-end jumpToSource event completes without error
        plugin
            .handle(
                VIEW_LOGCAT,
                ViewEvent::Message(
                    r#"{"type":"jumpToSource","className":"com.owliao.m0sample.MainActivity$onCreate$1","fileName":"MainActivity.kt","line":42}"#
                        .into(),
                ),
                &inv,
            )
            .expect("handle jumpToSource");
    }

    #[test]
    fn emulator_launch_command_lists_avds_and_opens_terminal_session() {
        let mock = MockHost::install().with_capabilities(&[
            "project.read",
            "storage",
            "process:adb",
            "process:emulator",
        ]);
        mock.on_process("emulator", |args, _| {
            assert_eq!(args, &["-list-avds"]);
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "Medium_Phone_API_37.0\n".into(),
                stderr: String::new(),
            })
        });

        let inv = mock.invocation();
        let mut plugin = AndroidOToolkit::default();
        plugin
            .activate(&mock.context("owliao.android-otoolkit"))
            .expect("activate");

        let msg = plugin
            .run_command("emulator.launch", &inv, None)
            .expect("emulator.launch")
            .expect("some");
        assert!(msg.contains("Medium_Phone_API_37.0"));
        assert!(
            mock.finish_terminal("android-emulator-medium_phone_api_37.0")
                .is_some()
        );
    }

    #[test]
    fn vector_svg_to_xml_command_writes_sanitized_drawable_when_write_granted() {
        let mock = MockHost::install().with_capabilities(&[
            "project.read",
            "project.write",
            "storage",
            "process:adb",
        ]);
        mock.set_project_root(Some("/work/demo"));
        mock.add_file(
            "app/src/main/res/drawable/My-Arrow.svg",
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M5,12L19,12" stroke="#FF0000" stroke-width="2"/></svg>"##,
        );
        mock.select_paths(&["/work/demo/app/src/main/res/drawable/My-Arrow.svg"]);

        let inv = mock.invocation();
        let mut plugin = AndroidOToolkit::default();
        plugin
            .activate(&mock.context("owliao.android-otoolkit"))
            .expect("activate");

        let msg = plugin
            .run_command("vector.svg-to-xml", &inv, None)
            .expect("svg-to-xml")
            .expect("some");
        assert!(msg.contains("my_arrow.xml"));

        let written = inv
            .project()
            .expect("project")
            .read_file("app/src/main/res/drawable/my_arrow.xml")
            .expect("written xml");
        assert!(written.contains("<vector"));
        assert!(written.contains("android:pathData=\"M5,12L19,12\""));
    }

    #[test]
    fn vector_xml_to_svg_falls_back_to_content_tab_when_write_denied() {
        let mock =
            MockHost::install().with_capabilities(&["project.read", "storage", "process:adb"]);
        mock.set_project_root(Some("/work/demo"));
        mock.add_file(
            "app/src/main/res/drawable/ic_star.xml",
            r##"<vector xmlns:android="http://schemas.android.com/apk/res/android" android:width="24dp" android:height="24dp" android:viewportWidth="24" android:viewportHeight="24"><path android:fillColor="#FFD700" android:pathData="M12,2L15,9L22,9L17,14L19,21L12,17L5,21L7,14L2,9L9,9Z"/></vector>"##,
        );
        mock.select_paths(&["/work/demo/app/src/main/res/drawable/ic_star.xml"]);

        let inv = mock.invocation();
        let mut plugin = AndroidOToolkit::default();
        plugin
            .activate(&mock.context("owliao.android-otoolkit"))
            .expect("activate");

        let msg = plugin
            .run_command("vector.xml-to-svg", &inv, None)
            .expect("xml-to-svg")
            .expect("some");
        assert!(msg.contains("temporary tab"));
    }
}
