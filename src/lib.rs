pub mod adb;
pub mod error;
pub mod models;
pub mod project;
pub mod runner;
pub mod state;
pub mod validation;
pub mod views;

use std::collections::{HashMap, HashSet};

use openidea_plugin::views::{View, ViewEvent, Viewport, Views};
use openidea_plugin::{Context, Error, Invocation, NotificationLevel, PickItem, Plugin, host, register_plugin};

use crate::adb::actions;
use crate::adb::devices;
use crate::error::{OToolkitError, RecoveryAction, sdk_path_hint};
use crate::models::{
    AndroidProject, AppTargetOverride, Device, DeviceState, DeviceTransport, PendingDeployPipeline,
    PersistedState,
};
use crate::project::normalize_activity_name;
use crate::runner::scrcpy;
use crate::validation::{validate_activity_name, validate_deep_link, validate_package_name, validate_serial};
use crate::views::{
    AppActionKind, BTN_LOGCAT, BTN_QUICK_MENU, BTN_REFRESH, BTN_WIFI, DeviceActionKind,
    DeviceTreeSnapshot, ResolvedAppSummary, SECTION_APP, SECTION_DEVICES, SECTION_RECENT,
    TreeAction, device_key, parse_tree_key, render_device_tree,
};

/// Tool window view ID declared in `plugin.toml`.
pub const VIEW_DEVICES: &str = "android.devices";

/// Resolved target application coordinates used by ADB Idea actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAppTarget {
    pub application_id: String,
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
    // Reserved for Phase 3 (M2) Gradle Build & Run deploy pipeline deduplication.
    #[allow(dead_code)]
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
    }

    /// Refreshes connected Android devices (`adb devices -l`) and rescans the active workspace.
    pub fn refresh_devices(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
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
            PickItem::new("devices.refresh", "↻ Refresh Devices").description("adb devices -l"),
        ];

        let Some(chosen) = host::pick(&title, &items)? else {
            return Err(Error::Cancelled);
        };
        self.dispatch_command(&chosen, ctx)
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
        Ok(res.message)
    }

    fn cmd_app_restart(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        let dev = self.resolve_active_device(ctx)?;
        let app = self.require_target_app()?;
        let res = actions::restart_app(&dev.serial, &app.application_id, app.launcher_activity.as_deref())
            .map_err(Error::from)?;
        self.last_status = res.message.clone();
        host::refresh_view(VIEW_DEVICES);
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
                // Graceful degradation for optional scrcpy capability/binary.
                let body = format!("{err}\n{}", sdk_path_hint("scrcpy"));
                host::notify(NotificationLevel::Warning, "Android OToolkit: Scrcpy Unavailable", &body);
                self.last_status = "Scrcpy unavailable".into();
                host::refresh_view(VIEW_DEVICES);
                Err(err.into())
            }
        }
    }

    fn cmd_open_logcat(
        &mut self,
        explicit_serial: Option<&str>,
        filter_current_app: bool,
        ctx: Option<&Invocation>,
    ) -> Result<String, Error> {
        let dev = match explicit_serial {
            Some(s) => self.resolve_device_by_serial(s, ctx)?,
            None => self.resolve_active_device(ctx)?,
        };
        let pkg = if filter_current_app {
            self.resolve_target_app().map(|t| t.application_id)
        } else {
            None
        };
        let msg = actions::open_process_logcat(&dev, pkg.as_deref()).map_err(Error::from)?;
        self.last_status = msg.clone();
        host::refresh_view(VIEW_DEVICES);
        Ok(msg)
    }

    fn handle_env_warning_click(&mut self, ctx: Option<&Invocation>) -> Result<(), Error> {
        let guide = self
            .env_error
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_else(|| sdk_path_hint("adb"));
        host::notify(
            NotificationLevel::Warning,
            "Android OToolkit: ADB Environment Setup",
            &format!("{guide}\n\n{}", sdk_path_hint("adb")),
        );
        let _ = self.refresh_devices(ctx);
        Ok(())
    }

    fn dispatch_command(&mut self, id: &str, ctx: &Invocation) -> Result<String, Error> {
        match id {
            "adb.quick-menu" => self.cmd_quick_menu(ctx),
            "devices.refresh" => self.refresh_devices(Some(ctx)),
            "devices.select" => self.cmd_select_device(Some(ctx)),
            "wifi.connect-usb" => self.cmd_wifi_connect_usb(None, Some(ctx)),
            "wifi.pair" => self.cmd_wifi_pair(Some(ctx)),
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
            "device.logcat" => self.cmd_open_logcat(None, false, Some(ctx)),
            "device.shell" => self.cmd_open_shell(None, Some(ctx)),
            "device.screenshot" => self.cmd_take_screenshot(None, Some(ctx)),
            _ => Err(Error::NotFound(format!("Unknown command: {id}"))),
        }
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
        _arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        self.dispatch_command(id, ctx).map(Some)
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
                    let _ = self.cmd_open_logcat(None, false, Some(ctx))?;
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
                            let _ = self.cmd_open_logcat(Some(&serial), true, Some(ctx))?;
                        }
                        DeviceActionKind::LogcatAll => {
                            let _ = self.cmd_open_logcat(Some(&serial), false, Some(ctx))?;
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

register_plugin!(AndroidOToolkit, views);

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
}
