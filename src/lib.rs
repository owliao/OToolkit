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

use openidea_plugin::hover::{Hover, HoverProvider};
use openidea_plugin::inlay_hints::{InlayHint, InlayHints, InlayKind};
use openidea_plugin::language_features::{CodeLens, ColorInfo, LanguageFeatures};
use openidea_plugin::providers::{CodeAction, CompletionItem, CompletionKind, Document, Providers};
use openidea_plugin::views::{View, ViewEvent, Viewport, Views};
use openidea_plugin::{
    ContentTab, Context, Error, Event, FileDialog, FileFilter, Invocation, Location,
    NotificationLevel, PickItem, Plugin, PluginRunConfiguration, Position, Range, RunConfigurations,
    StatusItem, StatusMenuEntry, TextEdit, host, register_plugin,
};
use serde::{Deserialize, Serialize};

use crate::adb::actions;
use crate::adb::devices;
use crate::adb::files::{self as adb_files, BrowseMode};
use crate::error::{OToolkitError, RecoveryAction, sdk_path_hint};
use crate::models::{
    AndroidModule, AndroidProject, AppTargetOverride, BuildVariant, Device, DeviceState,
    DeviceTransport, PendingDeployPipeline, PersistedState,
};
use crate::project::android_resources::{
    self, ResourceCompletionContext, ResourceType, ResourceWorkspaceIndex,
};
use crate::project::normalize_activity_name;
use crate::project::version_catalog::{
    self, CatalogCompletionContext, CatalogRefSection, GradleBlockKind, ResolvedCatalogEntry,
    TextSpan, TomlCursorHit, VersionCatalog, VersionSpec,
};
use crate::runner::{emulator, gradle_run, scrcpy};
use crate::tools::{maven_updates, vector};
use crate::validation::{
    validate_activity_name, validate_apk_path, validate_deep_link, validate_package_name,
    validate_serial,
};
use crate::views::{
    AppActionKind, BTN_LOGCAT, BTN_QUICK_MENU, BTN_REFRESH, BTN_WIFI, DashboardAppSummary,
    DashboardDeviceItem, DashboardToolStatus, DeviceActionKind, DeviceTreeSnapshot,
    DevicesHostToWebMsg, DevicesWebToHostMsg, FilesHostToWebMsg, FilesWebToHostMsg, HostToWebMsg,
    LogcatDeviceOption, LogcatPreset, ResolvedAppSummary, SECTION_APP, SECTION_DEVICES,
    SECTION_RECENT, TreeAction, VIEW_FILES, VIEW_LOGCAT, WebToHostMsg, device_key, files_bridge,
    logcat_bridge, parse_devices_web_message, parse_tree_key, post_devices_message,
    render_device_tree,
};

/// Tool window view ID declared in `plugin.toml`.
pub const VIEW_DEVICES: &str = "android.devices";
/// Binary Custom Editor ID declared in `plugin.toml` for `*.apk` analysis.
pub const VIEW_APK_ANALYZER: &str = "android.apk-analyzer";
/// Status bar item ID declared in `plugin.toml` for the active Android device indicator & switcher.
pub const STATUS_DEVICE_ID: &str = "android-device";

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

struct CatalogWorkspaceCache {
    project_root: String,
    generation: u64,
    catalogs: Vec<VersionCatalog>,
}

/// Main OpenIDEA Android OToolkit plugin state machine.
pub struct AndroidOToolkit {
    initialized: bool,
    devices_loaded: bool,
    auto_refreshed_devices: bool,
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
    // Cached Version Catalogs invalidated by OpenIDEA `project.generation()` (API 1.18).
    catalog_cache: Option<CatalogWorkspaceCache>,
    // Cached remote Maven latest-version results hydrated from `host::storage`.
    catalog_updates_cache: Option<(String, maven_updates::CatalogUpdateCache)>,
    // Tracks the last `(project_root, generation)` checked silently on file open/save.
    auto_checked_catalog_gen: Option<(String, u64)>,
    // Tracks recently opened Gradle build scripts so diagnostics stay synced after catalog updates.
    recent_gradle_files: HashSet<String>,
    // Cached Android resource index (`res/values*`, `res/layout*`, `res/drawable*`, etc.) by generation.
    resource_cache: Option<ResourceWorkspaceIndex>,
    // Current Device File Explorer (`android.files`) browsing mode & path.
    files_mode: BrowseMode,
    files_path: String,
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
            auto_refreshed_devices: false,
            granted_capabilities: HashSet::new(),
            env_error: None,
            last_status: String::new(),
            cached_project_root: None,
            cached_project: None,
            cached_devices: Vec::new(),
            expanded_nodes,
            state: PersistedState::default(),
            pending_deploys: HashMap::new(),
            catalog_cache: None,
            catalog_updates_cache: None,
            auto_checked_catalog_gen: None,
            recent_gradle_files: HashSet::new(),
            resource_cache: None,
            files_mode: BrowseMode::Device,
            files_path: "/sdcard".into(),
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
        self.sync_devices_view();
        self.sync_status_bar();
        self.push_logcat_context(None, None);
    }

    /// Synchronizes both the `android.devices` WebView Dashboard and tree view refresh signal.
    fn sync_devices_view(&self) {
        host::refresh_view(VIEW_DEVICES);
        self.push_devices_dashboard();
    }

    /// Pushes the current in-memory dashboard snapshot to `web/devices/app.js` (zero I/O).
    fn push_devices_dashboard(&self) {
        let active_serial = self.state.active_device_serial.as_deref();
        let devices: Vec<DashboardDeviceItem> = self
            .cached_devices
            .iter()
            .map(|d| DashboardDeviceItem::from_device(d, active_serial))
            .collect();
        let app = self
            .resolve_target_app()
            .map(|t| DashboardAppSummary::from(&t.to_summary()));
        let tools = DashboardToolStatus {
            adb_ready: self.env_error.is_none()
                && self.granted_capabilities.contains("process:adb"),
            gradle_granted: self.granted_capabilities.contains("process:gradle"),
            emulator_granted: self.granted_capabilities.contains("process:emulator"),
            scrcpy_granted: self.granted_capabilities.contains("process:scrcpy"),
        };
        let msg = DevicesHostToWebMsg::State {
            devices_loaded: self.devices_loaded,
            env_error: self.env_error.as_ref().map(ToString::to_string),
            devices,
            active_serial: self.state.active_device_serial.clone(),
            app,
            recent_wifi: self.state.recent_wifi_hosts.clone(),
            recent_deep_links: self.state.recent_deep_links.clone(),
            status_message: if self.last_status.trim().is_empty() {
                "Ready".to_owned()
            } else {
                self.last_status.clone()
            },
            tools,
        };
        let _ = post_devices_message(&msg);
    }

    fn execute_device_action(
        &mut self,
        serial: &str,
        action: DeviceActionKind,
        ctx: &Invocation,
    ) -> Result<(), Error> {
        match action {
            DeviceActionKind::Activate => {
                validate_serial(serial).map_err(Error::from)?;
                self.set_active_device(serial);
            }
            DeviceActionKind::Scrcpy => {
                let _ = self.cmd_launch_scrcpy(Some(serial), Some(ctx))?;
            }
            DeviceActionKind::LogcatApp => {
                let _ = self.cmd_open_logcat_preset(Some(serial), LogcatPreset::AppOnly, Some(ctx))?;
            }
            DeviceActionKind::LogcatAll => {
                let _ = self.cmd_open_logcat_preset(Some(serial), LogcatPreset::All, Some(ctx))?;
            }
            DeviceActionKind::Shell => {
                let _ = self.cmd_open_shell(Some(serial), Some(ctx))?;
            }
            DeviceActionKind::Screenshot => {
                let _ = self.cmd_take_screenshot(Some(serial), Some(ctx))?;
            }
            DeviceActionKind::Files => {
                let _ = self.cmd_open_device_files(Some(serial), false, Some(ctx))?;
            }
            DeviceActionKind::WifiSwitch => {
                let _ = self.cmd_wifi_connect_usb(Some(serial), Some(ctx))?;
            }
            DeviceActionKind::WifiDisconnect => {
                let _ = self.cmd_wifi_disconnect(serial, Some(ctx))?;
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
        }
        Ok(())
    }

    fn execute_app_action(&mut self, action: AppActionKind, ctx: &Invocation) -> Result<(), Error> {
        match action {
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
            AppActionKind::SandboxFiles => {
                let _ = self.cmd_open_device_files(None, true, Some(ctx))?;
            }
        }
        Ok(())
    }

    fn handle_devices_web_message(&mut self, raw: &str, ctx: &Invocation) -> Result<(), Error> {
        let msg = parse_devices_web_message(raw)?;
        let res: Result<(), Error> = match msg {
            DevicesWebToHostMsg::Ready => {
                self.ensure_loaded(Some(ctx));
                if !self.devices_loaded && self.granted_capabilities.contains("process:adb") {
                    let _ = self.refresh_devices(Some(ctx));
                }
                self.push_devices_dashboard();
                Ok(())
            }
            DevicesWebToHostMsg::Refresh => self.refresh_devices(Some(ctx)).map(|_| ()),
            DevicesWebToHostMsg::EnvWarning => self.handle_env_warning_click(Some(ctx)),
            DevicesWebToHostMsg::WifiMenu => self.cmd_wifi_menu(Some(ctx)).map(|_| ()),
            DevicesWebToHostMsg::QuickMenu => self.cmd_quick_menu(ctx).map(|_| ()),
            DevicesWebToHostMsg::LaunchEmulator => self.cmd_launch_emulator(Some(ctx)).map(|_| ()),
            DevicesWebToHostMsg::OpenLogcat => self.cmd_open_logcat_default(Some(ctx)).map(|_| ()),
            DevicesWebToHostMsg::OpenUrl { url } => {
                if is_allowed_setup_url(&url) {
                    host::open_url(&url)
                } else {
                    Err(Error::Invalid(format!(
                        "Refused to open non-allowlisted URL: {url}"
                    )))
                }
            }
            DevicesWebToHostMsg::SelectDevice { serial } => {
                self.ensure_loaded(Some(ctx));
                validate_serial(&serial).map_err(Error::from)?;
                self.set_active_device(&serial);
                Ok(())
            }
            DevicesWebToHostMsg::DeviceAction { serial, action } => {
                if let Some(kind) = DeviceActionKind::parse(&action) {
                    self.execute_device_action(&serial, kind, ctx)
                } else {
                    Err(Error::Invalid(format!("Unknown device action: {action}")))
                }
            }
            DevicesWebToHostMsg::AppAction { action } => {
                if let Some(kind) = AppActionKind::parse(&action) {
                    self.execute_app_action(kind, ctx)
                } else {
                    Err(Error::Invalid(format!("Unknown app action: {action}")))
                }
            }
            DevicesWebToHostMsg::RecentWifi { index } => {
                self.cmd_wifi_reconnect_index(index, Some(ctx)).map(|_| ())
            }
            DevicesWebToHostMsg::RecentDeepLink { index } => {
                self.ensure_loaded(Some(ctx));
                if let Some(uri) = self.state.recent_deep_links.get(index).cloned() {
                    self.cmd_app_deep_link(Some(&uri), Some(ctx)).map(|_| ())
                } else {
                    Ok(())
                }
            }
        };

        if let Err(err) = res
            && !matches!(err, Error::Cancelled)
        {
            let err_text = err.to_string();
            let setup_tool = infer_setup_tool_from_error(&err_text);
            let _ = post_devices_message(&DevicesHostToWebMsg::Notice {
                level: "error".to_owned(),
                message: err_text,
                setup_tool,
            });
        }
        Ok(())
    }

    /// Publishes the live active Android device indicator and dropdown switcher menu to the
    /// OpenIDEA Status Bar (`STATUS_DEVICE_ID`). Purely in-memory — never spawns external CLIs.
    fn sync_status_bar(&self) {
        let (item, menu) = build_device_status_bar(
            self.devices_loaded,
            self.env_error.as_ref(),
            &self.cached_devices,
            self.state.active_device_serial.as_deref(),
        );
        if host::set_status_item_menu(STATUS_DEVICE_ID, &item, &menu).is_err() {
            host::set_status_item(STATUS_DEVICE_ID, &item);
        }
    }

    /// Best-effort one-shot background device detection when opening files in an Android project,
    /// so the Status Bar immediately shows the connected device without requiring a manual click.
    fn try_auto_refresh_devices(&mut self, ctx: Option<&Invocation>) {
        if self.devices_loaded
            || self.auto_refreshed_devices
            || self.cached_project.is_none()
            || !self.granted_capabilities.contains("process:adb")
        {
            return;
        }
        self.auto_refreshed_devices = true;
        if let Ok(list) = devices::list_devices(true) {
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
            }
            self.sync_devices_view();
            self.sync_status_bar();
            self.push_logcat_context(ctx, None);
        }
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
                self.sync_devices_view();
                self.sync_status_bar();
                Ok(summary)
            }
            Err(err) => {
                self.env_error = Some(err.clone());
                self.last_status = "ADB unavailable".into();
                self.sync_devices_view();
                self.sync_status_bar();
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

    fn cmd_select_device(
        &mut self,
        ctx: Option<&Invocation>,
        arg: Option<&str>,
    ) -> Result<String, Error> {
        if let Some(serial) = arg.map(str::trim).filter(|s| !s.is_empty()) {
            validate_serial(serial).map_err(Error::from)?;
            self.ensure_loaded(ctx);
            self.set_active_device(serial);
            return Ok(format!("Active device set to {serial}"));
        }

        let _ = self.refresh_devices(ctx)?;
        let mut items: Vec<PickItem> = self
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
        items.push(
            PickItem::new("__emulator__", "▶ Launch AVD Emulator…")
                .description("Start an Android Virtual Device"),
        );
        items.push(
            PickItem::new("__wifi__", "📡 Connect Device via Wi-Fi…")
                .description("USB → TCP/IP 5555, Android 11+ Pairing, or Recent"),
        );
        items.push(
            PickItem::new("__refresh__", "↻ Refresh Devices").description("Re-run adb devices -l"),
        );

        let title = if self.cached_devices.is_empty() {
            "No Android Device Connected — Choose an Action"
        } else {
            "Select Active Android Device"
        };
        let Some(chosen) = host::pick(title, &items)? else {
            return Err(Error::Cancelled);
        };
        match chosen.as_str() {
            "__emulator__" => self.cmd_launch_emulator(ctx),
            "__wifi__" => self.cmd_wifi_menu(ctx),
            "__refresh__" => self.refresh_devices(ctx),
            _ => {
                validate_serial(&chosen).map_err(Error::from)?;
                self.set_active_device(&chosen);
                Ok(format!("Active device set to {chosen}"))
            }
        }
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
                        self.sync_devices_view();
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
        self.sync_devices_view();
        Ok(msg)
    }

    fn cmd_install_apk(
        &mut self,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<String, Error> {
        self.cmd_install_apk_with_verified_package(ctx, arg, None)
    }

    fn cmd_install_apk_with_verified_package(
        &mut self,
        ctx: &Invocation,
        arg: Option<&str>,
        verified_apk_package: Option<&str>,
    ) -> Result<String, Error> {
        self.ensure_loaded(Some(ctx));
        // Only bind `verified_apk_package` when the APK came directly from the invocation (never
        // when the user picks a different file via dialog, and never from the active project target).
        let (apk_path, effective_verified_pkg) = match extract_apk_from_invocation(ctx, arg) {
            Some(path) => (path, verified_apk_package),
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
                    Some(picked) => (picked, None),
                    None => return Err(Error::Cancelled),
                }
            }
        };
        let valid_apk = validate_apk_path(&apk_path)
            .map_err(Error::from)?
            .to_owned();

        let dev = self.resolve_active_device(Some(ctx))?;
        let res = actions::install_apk_with_recovery(
            &dev.serial,
            &valid_apk,
            effective_verified_pkg,
        )?;

        host::notify(NotificationLevel::Info, "Android OToolkit: Install APK", &res.message);
        self.last_status = res.message.clone();
        self.sync_devices_view();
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
        self.sync_devices_view();
        self.push_logcat_context(ctx, None);
        Ok(res.message)
    }

    fn cmd_app_restart(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        let dev = self.resolve_active_device(ctx)?;
        let app = self.require_target_app()?;
        let res = actions::restart_app(&dev.serial, &app.application_id, app.launcher_activity.as_deref())
            .map_err(Error::from)?;
        self.last_status = res.message.clone();
        self.sync_devices_view();
        self.push_logcat_context(ctx, None);
        Ok(res.message)
    }

    fn cmd_app_clear_data(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        let dev = self.resolve_active_device(ctx)?;
        let app = self.require_target_app()?;
        let msg = actions::clear_app_data(&dev.serial, &app.application_id).map_err(Error::from)?;
        self.last_status = msg.clone();
        host::notify(NotificationLevel::Info, "Android OToolkit", &msg);
        self.sync_devices_view();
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
        self.sync_devices_view();
        self.push_logcat_context(ctx, None);
        Ok(msg)
    }

    fn cmd_app_kill(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        let dev = self.resolve_active_device(ctx)?;
        let app = self.require_target_app()?;
        let msg = actions::kill_app(&dev.serial, &app.application_id).map_err(Error::from)?;
        self.last_status = msg.clone();
        self.sync_devices_view();
        Ok(msg)
    }

    fn cmd_app_uninstall(&mut self, ctx: Option<&Invocation>) -> Result<String, Error> {
        let dev = self.resolve_active_device(ctx)?;
        let app = self.require_target_app()?;
        let res = actions::uninstall_app(&dev.serial, &app.application_id).map_err(Error::from)?;
        host::notify(NotificationLevel::Info, "Android OToolkit: Uninstall", &res.message);
        self.last_status = res.message.clone();
        self.sync_devices_view();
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
        self.sync_devices_view();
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
        self.sync_devices_view();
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
            self.sync_devices_view();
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
            self.sync_devices_view();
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
        self.sync_devices_view();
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
        self.sync_devices_view();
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
        self.sync_devices_view();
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
        self.sync_devices_view();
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
                self.sync_devices_view();
                Ok(msg)
            }
            Err(err) => {
                // Graceful degradation for optional scrcpy capability/binary (no duplicate hint).
                let body = format_error_with_hint(&err, "scrcpy");
                host::notify(NotificationLevel::Warning, "Android OToolkit: Scrcpy Unavailable", &body);
                self.last_status = "Scrcpy unavailable".into();
                self.sync_devices_view();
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
                self.sync_devices_view();
                return Err(err.into());
            }
        };

        if avds.is_empty() {
            let msg = "No Android Virtual Devices (AVDs) found. Create an AVD via Android Studio Device Manager or `avdmanager`.";
            host::notify(NotificationLevel::Info, "Android OToolkit: Emulator", msg);
            self.last_status = "No AVDs found".into();
            self.sync_devices_view();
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
                self.sync_devices_view();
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
                self.sync_devices_view();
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
        self.sync_devices_view();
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
        self.sync_devices_view();
        Ok(msg)
    }

    fn push_files_state(&mut self, ctx: Option<&Invocation>, status_message: Option<String>) {
        self.ensure_loaded(ctx);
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
        let devices: Vec<LogcatDeviceOption> = self
            .cached_devices
            .iter()
            .map(LogcatDeviceOption::from_device)
            .collect();

        let (entries, error) = match active_device.as_ref() {
            Some(dev) => match adb_files::list_directory(&dev.serial, &self.files_mode, &self.files_path) {
                Ok((norm_path, list)) => {
                    self.files_path = norm_path;
                    (list, None)
                }
                Err(err) => (Vec::new(), Some(err.to_string())),
            },
            None => (
                Vec::new(),
                Some("No online Android device connected. Connect a device and click Refresh.".into()),
            ),
        };

        let msg = FilesHostToWebMsg::State {
            serial: active_device.map(|d| d.serial),
            package_name: target_app.map(|t| t.application_id),
            devices,
            mode: self.files_mode.clone(),
            path: self.files_path.clone(),
            entries,
            error,
            status_message,
        };
        let _ = files_bridge::post_files_message(&msg);
    }

    fn cmd_open_device_files(
        &mut self,
        explicit_serial: Option<&str>,
        sandbox: bool,
        ctx: Option<&Invocation>,
    ) -> Result<String, Error> {
        self.ensure_loaded(ctx);
        if !self.devices_loaded || self.cached_devices.is_empty() {
            let _ = self.refresh_devices_inner(ctx);
        }
        if let Some(serial) = explicit_serial
            && validate_serial(serial).is_ok()
        {
            self.set_active_device(serial);
        }

        if sandbox {
            if let Some(app) = self.resolve_target_app() {
                self.files_mode = BrowseMode::Sandbox {
                    package: app.application_id,
                };
                self.files_path = ".".into();
            } else {
                host::notify(
                    NotificationLevel::Warning,
                    "Android OToolkit: Device Files",
                    "No Android package detected. Configure target package first to browse App Sandbox.",
                );
            }
        } else {
            self.files_mode = BrowseMode::Device;
            if !self.files_path.starts_with('/') {
                self.files_path = "/sdcard".into();
            }
        }

        let _ = host::reveal_view(VIEW_FILES);
        self.push_files_state(ctx, None);
        let msg = "Opened Android Device Files".to_owned();
        self.last_status = msg.clone();
        self.sync_devices_view();
        Ok(msg)
    }

    fn handle_files_web_message(&mut self, raw: &str, ctx: &Invocation) -> Result<(), Error> {
        let Ok(msg) = files_bridge::parse_files_web_message(raw) else {
            return Ok(());
        };
        self.ensure_loaded(Some(ctx));

        match msg {
            FilesWebToHostMsg::Ready => {
                if !self.devices_loaded || self.cached_devices.is_empty() {
                    let _ = self.refresh_devices_inner(Some(ctx));
                }
                self.push_files_state(Some(ctx), None);
            }
            FilesWebToHostMsg::Refresh => {
                let _ = self.refresh_devices_inner(Some(ctx));
                self.push_files_state(Some(ctx), Some("Refreshed".into()));
            }
            FilesWebToHostMsg::SwitchDevice { serial } => {
                if validate_serial(&serial).is_ok() {
                    self.set_active_device(&serial);
                    self.push_files_state(Some(ctx), Some(format!("Switched to {serial}")));
                } else {
                    let _ = files_bridge::post_files_message(&FilesHostToWebMsg::Notice {
                        level: "error".into(),
                        message: format!("Invalid device serial: {serial}"),
                    });
                }
            }
            FilesWebToHostMsg::Navigate { mode, path } => {
                self.files_mode = mode;
                self.files_path = path;
                self.push_files_state(Some(ctx), None);
            }
            FilesWebToHostMsg::OpenFile { path } => {
                let Ok(dev) = self.resolve_active_device(Some(ctx)) else {
                    let _ = files_bridge::post_files_message(&FilesHostToWebMsg::Notice {
                        level: "error".into(),
                        message: "No online Android device available.".into(),
                    });
                    return Ok(());
                };
                match adb_files::pull_and_open(&dev.serial, &self.files_mode, &path) {
                    Ok(msg) => {
                        let _ = files_bridge::post_files_message(&FilesHostToWebMsg::Notice {
                            level: "info".into(),
                            message: msg,
                        });
                    }
                    Err(err) => {
                        let _ = files_bridge::post_files_message(&FilesHostToWebMsg::Notice {
                            level: "error".into(),
                            message: err.to_string(),
                        });
                    }
                }
            }
            FilesWebToHostMsg::DownloadFile { path, name } => {
                let Ok(dev) = self.resolve_active_device(Some(ctx)) else {
                    return Ok(());
                };
                let picked = host::pick_file(
                    "Save Device File As",
                    &FileDialog {
                        save: true,
                        name: Some(name),
                        filters: Vec::new(),
                    },
                )?;
                let Some(local_dest) = picked else {
                    return Ok(());
                };
                match adb_files::download_to_local(&dev.serial, &self.files_mode, &path, &local_dest) {
                    Ok(msg) => {
                        let _ = files_bridge::post_files_message(&FilesHostToWebMsg::Notice {
                            level: "info".into(),
                            message: msg,
                        });
                    }
                    Err(err) => {
                        let _ = files_bridge::post_files_message(&FilesHostToWebMsg::Notice {
                            level: "error".into(),
                            message: err.to_string(),
                        });
                    }
                }
            }
            FilesWebToHostMsg::UploadFile => {
                let Ok(dev) = self.resolve_active_device(Some(ctx)) else {
                    return Ok(());
                };
                let picked = host::pick_file(
                    "Select Local File to Upload to Device",
                    &FileDialog {
                        save: false,
                        name: None,
                        filters: Vec::new(),
                    },
                )?;
                let Some(local_src) = picked else {
                    return Ok(());
                };
                match adb_files::upload_local_file(
                    &dev.serial,
                    &self.files_mode,
                    &local_src,
                    &self.files_path,
                ) {
                    Ok(msg) => self.push_files_state(Some(ctx), Some(msg)),
                    Err(err) => {
                        let _ = files_bridge::post_files_message(&FilesHostToWebMsg::Notice {
                            level: "error".into(),
                            message: err.to_string(),
                        });
                    }
                }
            }
            FilesWebToHostMsg::CreateFolder => {
                let Ok(dev) = self.resolve_active_device(Some(ctx)) else {
                    return Ok(());
                };
                let Some(name) = host::input("New Folder Name", Some("folder"))? else {
                    return Ok(());
                };
                match adb_files::create_directory(
                    &dev.serial,
                    &self.files_mode,
                    &self.files_path,
                    &name,
                ) {
                    Ok(msg) => self.push_files_state(Some(ctx), Some(msg)),
                    Err(err) => {
                        let _ = files_bridge::post_files_message(&FilesHostToWebMsg::Notice {
                            level: "error".into(),
                            message: err.to_string(),
                        });
                    }
                }
            }
            FilesWebToHostMsg::DeleteEntry { path, name } => {
                let Ok(dev) = self.resolve_active_device(Some(ctx)) else {
                    return Ok(());
                };
                let confirmed = host::confirm(
                    "Delete on Android Device?",
                    &format!("Permanently delete '{name}' ({path}) on device {}?", dev.serial),
                )?;
                if !confirmed {
                    return Ok(());
                }
                match adb_files::delete_entry(&dev.serial, &self.files_mode, &path) {
                    Ok(msg) => self.push_files_state(Some(ctx), Some(msg)),
                    Err(err) => {
                        let _ = files_bridge::post_files_message(&FilesHostToWebMsg::Notice {
                            level: "error".into(),
                            message: err.to_string(),
                        });
                    }
                }
            }
        }
        Ok(())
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
            "devices.select" => self.cmd_select_device(Some(ctx), arg),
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
            "device.files" => self.cmd_open_device_files(None, false, Some(ctx)),
            "vector.svg-to-xml" => self.cmd_svg_to_vector_xml(ctx, arg),
            "vector.xml-to-svg" => self.cmd_vector_xml_to_svg(ctx, arg),
            "catalog.check-updates" => self.cmd_check_catalog_updates(ctx, arg),
            "catalog.apply-update" => self.cmd_apply_catalog_update(ctx, arg),
            _ => Err(Error::NotFound(format!("Unknown command: {id}"))),
        }
    }

    fn cmd_check_catalog_updates(
        &mut self,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<String, Error> {
        let project = ctx
            .project()
            .or_else(host::invoking_project)
            .ok_or_else(|| {
                Error::Invalid("Open an Android project to check Version Catalog updates.".into())
            })?;
        let root = project
            .root()
            .ok()
            .map(|r| state::normalize_project_root(&r));
        let generation = project.generation().unwrap_or(0);
        let catalogs = version_catalog::discover_catalogs(&project);
        if catalogs.is_empty() {
            let msg = "No Gradle Version Catalog (*.versions.toml) found in this project.".to_owned();
            host::notify(
                NotificationLevel::Warning,
                "Android OToolkit: Version Catalog",
                &msg,
            );
            return Ok(msg);
        }

        let silent = arg.map(str::trim) == Some("silent");
        let summary = if silent {
            let sum = maven_updates::check_catalogs_silent(&catalogs, root.as_deref())?;
            if !sum.denied_hosts.is_empty() && sum.outdated_count == 0 {
                host::notify(
                    NotificationLevel::Warning,
                    "Android OToolkit: Version Catalog",
                    &format!(
                        "Network permission denied for {}. Grant optional net:* permissions in Settings → Plugins to check latest versions.",
                        sum.denied_hosts.join(", ")
                    ),
                );
            } else {
                let info = if sum.outdated_count == 0 {
                    format!("Checked {} dependencies — all up to date.", sum.checked_count)
                } else {
                    format!(
                        "Found {} update(s) across {} dependencies — click any ↑ Update hint to upgrade.",
                        sum.outdated_count, sum.checked_count
                    )
                };
                host::notify(NotificationLevel::Info, "Android OToolkit: Version Catalog", &info);
            }
            sum
        } else {
            maven_updates::check_catalogs_online(&catalogs, root.as_deref())?
        };

        if let Some(root_str) = root {
            self.catalog_updates_cache = Some((root_str.clone(), summary.cache.clone()));
            self.auto_checked_catalog_gen = Some((root_str, generation));
        }
        self.refresh_recent_gradle_diagnostics(&project, &catalogs, &summary.cache);
        let status = format!(
            "Checked {} catalog entries ({} update(s))",
            summary.checked_count, summary.outdated_count
        );
        self.last_status = status.clone();
        Ok(status)
    }

    fn cmd_apply_catalog_update(
        &mut self,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<String, Error> {
        let raw = arg
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::Invalid("Missing update payload for catalog.apply-update.".into()))?;
        let payload: CatalogApplyUpdateArg = serde_json::from_str(raw)
            .map_err(|e| Error::Invalid(format!("Invalid catalog update payload: {e}")))?;

        let project = ctx
            .project()
            .or_else(|| host::project_of(&payload.catalog_path))
            .or_else(host::invoking_project)
            .ok_or_else(|| {
                Error::Invalid("Open an Android project to update Version Catalog entries.".into())
            })?;
        let root = project
            .root()
            .ok()
            .map(|r| state::normalize_project_root(&r));

        let target_norm = payload.catalog_path.replace('\\', "/");
        let focused_editor = ctx.editor().filter(|ed| ed.path().replace('\\', "/") == target_norm);
        let editor_doc = focused_editor
            .as_ref()
            .and_then(|ed| ed.document().ok());

        let original_text = if let Some(ref doc) = editor_doc {
            doc.text.clone()
        } else {
            project.read_file(&payload.catalog_path).map_err(|err| {
                Error::Failed(format!(
                    "Cannot read Version Catalog '{}': {err}",
                    payload.catalog_path
                ))
            })?
        };

        let rel_path = root
            .as_deref()
            .and_then(|r| target_norm.strip_prefix(r))
            .map(|s| s.trim_start_matches('/').to_owned())
            .unwrap_or_else(|| target_norm.clone());
        let alias = version_catalog::catalog_alias_from_path(&payload.catalog_path);
        let parsed = version_catalog::parse_version_catalog(
            &alias,
            &payload.catalog_path,
            &rel_path,
            &original_text,
        );

        let Some((display_key, target_span)) =
            resolve_update_target(&parsed, &payload.kind, &payload.key)
        else {
            return Err(Error::NotFound(format!(
                "Could not locate version declaration for '{}' in '{}'.",
                payload.key, rel_path
            )));
        };

        let updated_text = maven_updates::apply_text_span_replace(
            &original_text,
            target_span,
            &payload.latest,
        )
        .ok_or_else(|| {
            Error::Failed(format!(
                "Failed to compute in-place edit for '{}' in '{}'.",
                display_key, rel_path
            ))
        })?;

        let mut applied_via_editor = false;
        if let (Some(ed), Some(doc)) = (&focused_editor, &editor_doc) {
            let edit = TextEdit {
                range: target_span.to_range(),
                text: payload.latest.clone(),
            };
            if ed.apply_edits(doc.version, &[edit]).is_ok() {
                applied_via_editor = true;
            }
        }

        if !applied_via_editor {
            match project.write_file(&payload.catalog_path, &updated_text) {
                Ok(()) => {}
                Err(Error::Denied(cap)) => {
                    let msg = format!(
                        "Permission denied ({cap}). Grant optional project.write or editor.write in Settings → Plugins to update versions in one click."
                    );
                    host::notify(
                        NotificationLevel::Warning,
                        "Android OToolkit: Version Catalog",
                        &msg,
                    );
                    return Err(Error::Denied(cap));
                }
                Err(err) => return Err(err),
            }
        }

        // Update cached updates immediately so stale lenses/diagnostics vanish right away.
        let mut cache = if let Some(ref root_str) = root {
            if let Some((cached_root, existing)) = &self.catalog_updates_cache
                && cached_root == root_str
            {
                existing.clone()
            } else {
                state::load_catalog_updates(Some(root_str))
            }
        } else {
            maven_updates::CatalogUpdateCache::default()
        };
        cache.updates.remove(&payload.coordinate);
        cache.version_key_updates.remove(&display_key);
        cache
            .version_key_updates
            .retain(|_, v| v.coordinate != payload.coordinate);
        state::save_catalog_updates(root.as_deref(), &cache);
        if let Some(ref root_str) = root {
            self.catalog_updates_cache = Some((root_str.clone(), cache.clone()));
        }

        // Invalidate catalog AST cache and refresh diagnostics across TOML & Gradle files.
        self.catalog_cache = None;
        let mut catalogs = version_catalog::discover_catalogs(&project);
        let live_cat = version_catalog::parse_version_catalog(
            &alias,
            &payload.catalog_path,
            &rel_path,
            &updated_text,
        );
        if let Some(slot) = catalogs
            .iter_mut()
            .find(|c| c.abs_path.replace('\\', "/") == target_norm)
        {
            *slot = live_cat;
        } else {
            catalogs.push(live_cat);
        }
        maven_updates::publish_catalog_diagnostics(&catalogs, &cache);
        self.refresh_recent_gradle_diagnostics(&project, &catalogs, &cache);

        let status = format!("Updated {display_key} -> {}", payload.latest);
        self.last_status = status.clone();
        host::notify(
            NotificationLevel::Info,
            "Android OToolkit: Version Catalog",
            &status,
        );
        Ok(status)
    }

    fn auto_check_catalogs_for_path(
        &mut self,
        path: &str,
        force_refresh: bool,
        ctx: &Invocation,
    ) {
        let is_toml = version_catalog::is_version_catalog_file(path);
        let is_gradle = version_catalog::is_gradle_build_file(path);
        if !is_toml && !is_gradle {
            return;
        }
        if is_gradle {
            self.recent_gradle_files.insert(path.to_owned());
        }

        let Some(project) = ctx
            .project()
            .or_else(|| host::project_of(path))
            .or_else(host::invoking_project)
        else {
            return;
        };
        let Ok(raw_root) = project.root() else {
            return;
        };
        let root_norm = state::normalize_project_root(&raw_root);
        let generation = project.generation().unwrap_or(0);

        let already_checked = !force_refresh
            && self
                .auto_checked_catalog_gen
                .as_ref()
                .is_some_and(|(r, g)| r == &root_norm && *g == generation);

        if already_checked {
            if is_gradle {
                let catalogs = self
                    .catalog_cache
                    .as_ref()
                    .filter(|c| c.project_root == root_norm && c.generation == generation)
                    .map(|c| c.catalogs.clone())
                    .unwrap_or_else(|| version_catalog::discover_catalogs(&project));
                let cache = self
                    .catalog_updates_cache
                    .as_ref()
                    .filter(|(r, _)| r == &root_norm)
                    .map(|(_, c)| c.clone())
                    .unwrap_or_else(|| state::load_catalog_updates(Some(&root_norm)));
                if let Ok(text) = project.read_file(path) {
                    maven_updates::publish_gradle_diagnostics(path, &text, &catalogs, &cache);
                }
            }
            return;
        }

        let catalogs = version_catalog::discover_catalogs(&project);
        if catalogs.is_empty() {
            return;
        }
        self.catalog_cache = Some(CatalogWorkspaceCache {
            project_root: root_norm.clone(),
            generation,
            catalogs: catalogs.clone(),
        });

        if let Ok(summary) = maven_updates::check_catalogs_silent(&catalogs, Some(&root_norm)) {
            self.catalog_updates_cache = Some((root_norm.clone(), summary.cache.clone()));
            self.auto_checked_catalog_gen = Some((root_norm, generation));
            self.refresh_recent_gradle_diagnostics(&project, &catalogs, &summary.cache);
        }
    }

    fn refresh_recent_gradle_diagnostics(
        &self,
        project: &openidea_plugin::Project,
        catalogs: &[VersionCatalog],
        cache: &maven_updates::CatalogUpdateCache,
    ) {
        for gradle_path in &self.recent_gradle_files {
            if let Ok(text) = project.read_file(gradle_path) {
                maven_updates::publish_gradle_diagnostics(gradle_path, &text, catalogs, cache);
            }
        }
    }

    fn catalogs_for_document(&mut self, doc: &Document) -> Vec<VersionCatalog> {
        let Some(project) = host::project_of(&doc.path) else {
            if version_catalog::is_version_catalog_file(&doc.path) {
                let alias = version_catalog::catalog_alias_from_path(&doc.path);
                return vec![version_catalog::parse_version_catalog(
                    &alias,
                    &doc.path,
                    &doc.path,
                    &doc.text,
                )];
            }
            return Vec::new();
        };
        let Ok(raw_root) = project.root() else {
            return Vec::new();
        };
        let root_norm = state::normalize_project_root(&raw_root);
        let generation = project.generation().unwrap_or(0);

        let needs_refresh = match &self.catalog_cache {
            Some(c) => c.project_root != root_norm || c.generation != generation,
            None => true,
        };
        if needs_refresh {
            let catalogs = version_catalog::discover_catalogs(&project);
            self.catalog_cache = Some(CatalogWorkspaceCache {
                project_root: root_norm.clone(),
                generation,
                catalogs,
            });
        }

        let mut catalogs = self
            .catalog_cache
            .as_ref()
            .map(|c| c.catalogs.clone())
            .unwrap_or_default();

        // If the open document itself is a *.versions.toml, override its entry with live unsaved text.
        if version_catalog::is_version_catalog_file(&doc.path) {
            let doc_norm = doc.path.replace('\\', "/");
            let rel = doc_norm
                .strip_prefix(&root_norm)
                .map(|r| r.trim_start_matches('/').to_owned())
                .unwrap_or_else(|| doc_norm.clone());
            let existing_alias = catalogs
                .iter()
                .find(|c| c.abs_path.replace('\\', "/") == doc_norm || c.rel_path == rel)
                .map(|c| c.alias.clone())
                .unwrap_or_else(|| version_catalog::catalog_alias_from_path(&doc.path));
            let live = version_catalog::parse_version_catalog(
                &existing_alias,
                &doc.path,
                &rel,
                &doc.text,
            );
            if let Some(slot) = catalogs
                .iter_mut()
                .find(|c| c.abs_path.replace('\\', "/") == doc_norm || c.rel_path == rel)
            {
                *slot = live;
            } else {
                catalogs.push(live);
            }
        }
        catalogs
    }

    fn cached_updates_for_document(&mut self, doc: &Document) -> maven_updates::CatalogUpdateCache {
        let root_norm = host::project_of(&doc.path)
            .and_then(|p| p.root().ok())
            .map(|r| state::normalize_project_root(&r));
        let Some(root_str) = root_norm else {
            return maven_updates::CatalogUpdateCache::default();
        };
        if let Some((cached_root, cache)) = &self.catalog_updates_cache
            && cached_root == &root_str
        {
            return cache.clone();
        }
        let loaded = state::load_catalog_updates(Some(&root_str));
        self.catalog_updates_cache = Some((root_str, loaded.clone()));
        loaded
    }

    fn resources_for_document(&mut self, doc: &Document) -> Option<ResourceWorkspaceIndex> {
        let is_code = android_resources::is_android_code_file(&doc.path);
        let is_xml = android_resources::is_android_xml_file(&doc.path);
        if !is_code && !is_xml {
            return None;
        }

        let Some(project) = host::project_of(&doc.path) else {
            if is_xml {
                let mut single = ResourceWorkspaceIndex::default();
                single.overlay_xml_document(&doc.path, &doc.path, &doc.text);
                return Some(single);
            }
            return None;
        };
        let Ok(raw_root) = project.root() else {
            return None;
        };
        let root_norm = state::normalize_project_root(&raw_root);
        let generation = project.generation().unwrap_or(0);

        let needs_refresh = match &self.resource_cache {
            Some(c) => c.project_root != root_norm || c.generation != generation,
            None => true,
        };
        if needs_refresh {
            let discovered = android_resources::discover_resources(&project);
            self.resource_cache = Some(discovered);
        }

        let mut idx = self.resource_cache.clone()?;
        if is_xml {
            let doc_norm = doc.path.replace('\\', "/");
            let rel = doc_norm
                .strip_prefix(&root_norm)
                .map(|r| r.trim_start_matches('/').to_owned())
                .unwrap_or(doc_norm);
            idx.overlay_xml_document(&doc.path, &rel, &doc.text);
        }
        Some(idx)
    }

    fn resource_definition(&mut self, doc: &Document, at: Position) -> Vec<Location> {
        let is_code = android_resources::is_android_code_file(&doc.path);
        let is_xml = android_resources::is_android_xml_file(&doc.path);
        if !is_code && !is_xml {
            return Vec::new();
        }
        let Some(index) = self.resources_for_document(doc) else {
            return Vec::new();
        };
        let refs = if is_code {
            android_resources::extract_code_resource_refs(&doc.text, at.line, at.line)
        } else {
            android_resources::extract_xml_resource_refs(&doc.text, at.line, at.line)
        };
        for r in refs {
            if !r.span.contains(at) {
                continue;
            }
            let entries = index.lookup(r.res_type, &r.name);
            if !entries.is_empty() {
                return entries
                    .iter()
                    .map(|e| Location {
                        path: e.abs_path.clone(),
                        range: e.span.to_range(),
                    })
                    .collect();
            }
        }
        Vec::new()
    }

    fn resource_completion(&mut self, doc: &Document, at: Position) -> Vec<CompletionItem> {
        let is_code = android_resources::is_android_code_file(&doc.path);
        let is_xml = android_resources::is_android_xml_file(&doc.path);
        if !is_code && !is_xml {
            return Vec::new();
        }
        let ctx_kind = if is_code {
            android_resources::find_code_resource_completion(&doc.text, at)
        } else {
            android_resources::find_xml_resource_completion(&doc.text, at)
        };
        let Some(ctx_kind) = ctx_kind else {
            return Vec::new();
        };
        let Some(index) = self.resources_for_document(doc) else {
            return Vec::new();
        };

        let mut items = Vec::new();
        match ctx_kind {
            ResourceCompletionContext::CodeType {
                typed_prefix,
                replace_range,
            } => {
                let pl = typed_prefix.to_ascii_lowercase();
                for rt in ResourceType::ALL {
                    let label = rt.as_str();
                    if !pl.is_empty() && !label.starts_with(&pl) {
                        continue;
                    }
                    let count = index.all_of_type(*rt).len();
                    if count == 0 && !matches!(rt, ResourceType::String | ResourceType::Color | ResourceType::Drawable | ResourceType::Layout | ResourceType::Id | ResourceType::Dimen) {
                        continue;
                    }
                    let mut ci = CompletionItem::new(label, CompletionKind::Module);
                    ci.detail = Some(format!("{count} Android resource(s)"));
                    ci.insert_text = format!("{label}.");
                    ci.sort_text = Some(format!("{}_{label}", if count > 0 { 0 } else { 1 }));
                    ci.replace = Some(replace_range);
                    items.push(ci);
                }
            }
            ResourceCompletionContext::CodeName {
                res_type,
                typed_prefix,
                replace_range,
            } => {
                let pl = typed_prefix.to_ascii_lowercase();
                for (name, entry) in index.all_of_type(res_type) {
                    if !pl.is_empty() && !name.to_ascii_lowercase().starts_with(&pl) {
                        continue;
                    }
                    let mut ci = CompletionItem::new(name, resource_completion_kind(res_type));
                    ci.detail = resource_completion_detail(&index, entry);
                    ci.replace = Some(replace_range);
                    items.push(ci);
                }
            }
            ResourceCompletionContext::XmlType {
                typed_prefix,
                replace_range,
            } => {
                let pl = typed_prefix.to_ascii_lowercase();
                for rt in ResourceType::ALL {
                    let label = rt.as_str();
                    if !pl.is_empty() && !label.starts_with(&pl) {
                        continue;
                    }
                    let count = index.all_of_type(*rt).len();
                    if count == 0 && !matches!(rt, ResourceType::String | ResourceType::Color | ResourceType::Drawable | ResourceType::Layout | ResourceType::Id | ResourceType::Dimen | ResourceType::Style) {
                        continue;
                    }
                    let mut ci = CompletionItem::new(label, CompletionKind::Module);
                    ci.detail = Some(format!("{count} Android resource(s)"));
                    ci.insert_text = format!("{label}/");
                    ci.sort_text = Some(format!("{}_{label}", if count > 0 { 0 } else { 1 }));
                    ci.replace = Some(replace_range);
                    items.push(ci);
                }
            }
            ResourceCompletionContext::XmlName {
                res_type,
                typed_prefix,
                replace_range,
            } => {
                let pl = typed_prefix.to_ascii_lowercase();
                for (name, entry) in index.all_of_type(res_type) {
                    if !pl.is_empty() && !name.to_ascii_lowercase().starts_with(&pl) {
                        continue;
                    }
                    let mut ci = CompletionItem::new(name, resource_completion_kind(res_type));
                    ci.detail = resource_completion_detail(&index, entry);
                    ci.replace = Some(replace_range);
                    items.push(ci);
                }
            }
        }
        items
    }

    fn resource_hover(&mut self, doc: &Document, at: Position) -> Option<Hover> {
        let is_code = android_resources::is_android_code_file(&doc.path);
        let is_xml = android_resources::is_android_xml_file(&doc.path);
        if !is_code && !is_xml {
            return None;
        }
        let index = self.resources_for_document(doc)?;
        let refs = if is_code {
            android_resources::extract_code_resource_refs(&doc.text, at.line, at.line)
        } else {
            android_resources::extract_xml_resource_refs(&doc.text, at.line, at.line)
        };
        for r in refs {
            if !r.span.contains(at) {
                continue;
            }
            let entries = index.lookup(r.res_type, &r.name);
            if entries.is_empty() {
                continue;
            }
            let md = format_resource_hover_markdown(&index, r.res_type, &r.name, entries);
            return Some(Hover::new(md).range(r.span.to_range()));
        }
        None
    }

    fn resource_inlay_hints(&mut self, doc: &Document, range: Range) -> Vec<InlayHint> {
        let is_code = android_resources::is_android_code_file(&doc.path);
        let is_xml = android_resources::is_android_xml_file(&doc.path);
        if !is_code && !is_xml {
            return Vec::new();
        }
        let Some(index) = self.resources_for_document(doc) else {
            return Vec::new();
        };
        let refs = if is_code {
            android_resources::extract_code_resource_refs(&doc.text, range.start.line, range.end.line)
        } else {
            android_resources::extract_xml_resource_refs(&doc.text, range.start.line, range.end.line)
        };
        let mut hints = Vec::new();
        for r in refs {
            let entries = index.lookup(r.res_type, &r.name);
            let Some(primary) = entries.first() else {
                continue;
            };
            let label = match r.res_type {
                ResourceType::String => {
                    let Some(val) = primary.value.as_deref() else {
                        continue;
                    };
                    format!(": \"{}\"", android_resources::truncate_preview(val, 32))
                }
                ResourceType::Color => {
                    if let Some((rgba, _)) = index.resolve_color(&r.name) {
                        format!(": {}", rgba.to_hex())
                    } else if let Some(val) = primary.value.as_deref() {
                        format!(": {val}")
                    } else {
                        continue;
                    }
                }
                ResourceType::Dimen | ResourceType::Bool | ResourceType::Integer => {
                    let Some(val) = primary.value.as_deref() else {
                        continue;
                    };
                    format!(": {val}")
                }
                _ => continue,
            };
            hints.push(
                InlayHint::new(Position::new(r.span.line, r.span.end_col), label)
                    .kind(InlayKind::Type)
                    .tooltip(primary.rel_path.clone())
                    .padding_left(),
            );
        }
        hints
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
        self.sync_devices_view();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogApplyUpdateArg {
    catalog_path: String,
    kind: String,
    key: String,
    latest: String,
    coordinate: String,
}

fn resolve_update_target(cat: &VersionCatalog, kind: &str, key: &str) -> Option<(String, TextSpan)> {
    match kind {
        "version" => cat
            .find_version_by_key(key)
            .map(|v| (v.key.clone(), v.value_span)),
        "library" => {
            let lib = cat.find_library_by_key(key)?;
            match &lib.version {
                VersionSpec::Ref(rk) => cat
                    .find_version_by_key(rk)
                    .map(|v| (v.key.clone(), v.value_span)),
                _ => lib.inline_version_span.map(|span| (lib.key.clone(), span)),
            }
        }
        "plugin" => {
            let p = cat.find_plugin_by_key(key)?;
            match &p.version {
                VersionSpec::Ref(rk) => cat
                    .find_version_by_key(rk)
                    .map(|v| (v.key.clone(), v.value_span)),
                _ => p.inline_version_span.map(|span| (p.key.clone(), span)),
            }
        }
        _ => None,
    }
}

fn make_apply_update_arg(
    catalog_path: &str,
    kind: &str,
    key: &str,
    latest: &str,
    coordinate: &str,
) -> Option<String> {
    serde_json::to_string(&CatalogApplyUpdateArg {
        catalog_path: catalog_path.to_owned(),
        kind: kind.to_owned(),
        key: key.to_owned(),
        latest: latest.to_owned(),
        coordinate: coordinate.to_owned(),
    })
    .ok()
}

fn resource_completion_kind(res_type: ResourceType) -> CompletionKind {
    match res_type {
        ResourceType::Color => CompletionKind::Color,
        ResourceType::String | ResourceType::Dimen | ResourceType::Bool | ResourceType::Integer => {
            CompletionKind::Value
        }
        ResourceType::Drawable
        | ResourceType::Mipmap
        | ResourceType::Layout
        | ResourceType::Menu
        | ResourceType::Xml
        | ResourceType::Raw
        | ResourceType::Anim
        | ResourceType::Animator
        | ResourceType::Font
        | ResourceType::Navigation => CompletionKind::File,
        ResourceType::Style => CompletionKind::Class,
        _ => CompletionKind::Constant,
    }
}

fn resource_completion_detail(
    index: &ResourceWorkspaceIndex,
    entry: &android_resources::ResourceEntry,
) -> Option<String> {
    match entry.res_type {
        ResourceType::Color => {
            if let Some((rgba, _)) = index.resolve_color(&entry.name) {
                Some(rgba.to_hex())
            } else {
                entry.value.clone().or_else(|| Some(entry.rel_path.clone()))
            }
        }
        ResourceType::String => entry
            .value
            .as_deref()
            .map(|v| format!("\"{}\"", android_resources::truncate_preview(v, 48)))
            .or_else(|| Some(entry.rel_path.clone())),
        _ => entry.value.clone().or_else(|| Some(entry.rel_path.clone())),
    }
}

fn format_resource_hover_markdown(
    index: &ResourceWorkspaceIndex,
    res_type: ResourceType,
    name: &str,
    entries: &[android_resources::ResourceEntry],
) -> String {
    let type_str = res_type.as_str();
    let mut md = format!("**Android Resource** `@{type_str}/{name}`");
    match res_type {
        ResourceType::Color => {
            if let Some((rgba, chain)) = index.resolve_color(name) {
                let resolved_hex = rgba.to_hex();
                if chain.len() > 1 {
                    md.push_str(&format!("\n\nResolved: **`{resolved_hex}`** (`{}`)", chain.join(" -> ")));
                } else {
                    md.push_str(&format!("\n\nColor: **`{resolved_hex}`**"));
                }
            } else if let Some(val) = entries.first().and_then(|e| e.value.as_deref()) {
                md.push_str(&format!("\n\nValue: `{val}`"));
            }
            if entries.len() == 1 {
                md.push_str(&format!("\n\nDefined in `{}`", entries[0].rel_path));
            } else {
                md.push_str("\n\n| Qualifier | Value | File |\n| :--- | :--- | :--- |");
                for e in entries {
                    let q = if e.qualifier.is_empty() { "default" } else { &e.qualifier };
                    let v = e.value.as_deref().unwrap_or("");
                    md.push_str(&format!("\n| `{q}` | `{v}` | `{}` |", e.rel_path));
                }
            }
        }
        ResourceType::String => {
            if entries.len() == 1 {
                if let Some(val) = entries[0].value.as_deref() {
                    md.push_str(&format!("\n\n`{val}`"));
                }
                md.push_str(&format!("\n\nDefined in `{}`", entries[0].rel_path));
            } else {
                md.push_str("\n\n| Locale / Qualifier | Value |\n| :--- | :--- |");
                for e in entries {
                    let q = if e.qualifier.is_empty() { "default" } else { &e.qualifier };
                    let v = e.value.as_deref().unwrap_or("").replace('|', "\\|");
                    md.push_str(&format!("\n| `{q}` | {v} |"));
                }
            }
        }
        ResourceType::Dimen
        | ResourceType::Bool
        | ResourceType::Integer
        | ResourceType::Style
        | ResourceType::Array
        | ResourceType::Plurals => {
            if let Some(val) = entries.first().and_then(|e| e.value.as_deref()) {
                md.push_str(&format!("\n\n`{val}`"));
            }
            if entries.len() == 1 {
                md.push_str(&format!("\n\nDefined in `{}`", entries[0].rel_path));
            } else {
                md.push_str("\n\nVariants:");
                for e in entries {
                    let q = if e.qualifier.is_empty() { "default" } else { &e.qualifier };
                    let v = e.value.as_deref().unwrap_or("");
                    md.push_str(&format!("\n- `{q}`: `{v}` (`{}`)", e.rel_path));
                }
            }
        }
        _ => {
            if entries.len() == 1 {
                md.push_str(&format!("\n\nFile: `{}`", entries[0].rel_path));
            } else {
                md.push_str(&format!("\n\n{} variant(s):", entries.len()));
                for e in entries {
                    let q = if e.qualifier.is_empty() { "default" } else { &e.qualifier };
                    md.push_str(&format!("\n- `{q}`: `{}`", e.rel_path));
                }
            }
        }
    }
    md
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

fn is_allowed_setup_url(url: &str) -> bool {
    matches!(
        url.trim(),
        "https://developer.android.com/tools/releases/platform-tools"
            | "https://developer.android.com/studio"
            | "https://github.com/Genymobile/scrcpy/releases"
            | "https://gradle.org/install/"
    )
}

fn infer_setup_tool_from_error(msg: &str) -> Option<String> {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("scrcpy") {
        Some("scrcpy".to_owned())
    } else if lower.contains("emulator") || lower.contains("avd") {
        Some("emulator".to_owned())
    } else if lower.contains("gradle") {
        Some("gradle".to_owned())
    } else if lower.contains("adb")
        || lower.contains("platform-tools")
        || lower.contains("no program was confirmed")
    {
        Some("adb".to_owned())
    } else {
        None
    }
}

fn truncate_utf8_bytes(input: &str, max_bytes: usize) -> String {
    if input.len() <= max_bytes {
        return input.to_owned();
    }
    let ellipsis = "…";
    if max_bytes <= ellipsis.len() {
        return String::new();
    }
    let limit = max_bytes - ellipsis.len();
    let mut end = 0;
    for (idx, ch) in input.char_indices() {
        let next = idx + ch.len_utf8();
        if next > limit {
            break;
        }
        end = next;
    }
    format!("{}{}", &input[..end], ellipsis)
}

fn device_state_badge(state: &DeviceState) -> &'static str {
    match state {
        DeviceState::Device => "",
        DeviceState::Unauthorized => " [Unauthorized]",
        DeviceState::Offline => " [Offline]",
        DeviceState::Recovery => " [Recovery]",
        DeviceState::NoPermissions => " [No Permissions]",
        DeviceState::Unknown(_) => " [Unknown]",
    }
}

/// Builds the Status Bar item and native dropdown menu for the active Android device.
pub fn build_device_status_bar(
    devices_loaded: bool,
    env_error: Option<&OToolkitError>,
    devices: &[Device],
    active_serial: Option<&str>,
) -> (StatusItem, Vec<StatusMenuEntry>) {
    let online_count = devices.iter().filter(|d| d.state.is_online()).count();
    let active_device = active_serial.and_then(|s| devices.iter().find(|d| d.serial == s));

    let (raw_text, raw_tooltip) = if let Some(err) = env_error {
        (
            "⚠ ADB Unavailable".to_owned(),
            format!("Android OToolkit — {err}. Click to retry or configure ADB."),
        )
    } else if devices_loaded {
        if let Some(dev) = active_device {
            if dev.state.is_online() {
                (
                    format!("📱 {} · {}", dev.display_name(), dev.transport_label()),
                    format!(
                        "Android Active Device: {} ({}) · {} ({} online) — Click to switch",
                        dev.display_name(),
                        dev.serial,
                        dev.transport_label(),
                        online_count
                    ),
                )
            } else {
                (
                    format!("⚠ {}{}", dev.display_name(), device_state_badge(&dev.state)),
                    format!(
                        "Android Device {} ({}) is {:?} — Click to switch or refresh",
                        dev.display_name(),
                        dev.serial,
                        dev.state
                    ),
                )
            }
        } else if online_count > 0 {
            (
                format!("📱 {online_count} Device(s) — Select"),
                format!(
                    "Android OToolkit — {online_count} online device(s) connected. Click to choose active device."
                ),
            )
        } else if !devices.is_empty() {
            (
                format!("⚠ {} Device(s) Offline", devices.len()),
                "Android OToolkit — Connected device(s) are offline or unauthorized. Click to refresh."
                    .to_owned(),
            )
        } else {
            (
                "📱 No Android Device".to_owned(),
                "Android OToolkit — No Android device connected. Click to refresh, connect Wi-Fi, or launch AVD."
                    .to_owned(),
            )
        }
    } else if let Some(serial) = active_serial {
        (
            format!("📱 {serial}"),
            format!("Android OToolkit — Last active device {serial}. Click to refresh or switch."),
        )
    } else {
        (
            "📱 Android: Click to detect".to_owned(),
            "Android OToolkit — Click to detect or switch Android devices.".to_owned(),
        )
    };

    let item = StatusItem {
        text: truncate_utf8_bytes(&raw_text, 128),
        tooltip: Some(truncate_utf8_bytes(&raw_tooltip, 1024)),
        command: Some("devices.select".to_owned()),
    };

    let mut menu = Vec::new();
    let header = if devices_loaded {
        format!("Android Devices ({online_count} online)")
    } else {
        "Android Devices".to_owned()
    };
    menu.push(StatusMenuEntry::Header(header));

    if devices.is_empty() {
        if !devices_loaded {
            menu.push(
                StatusMenuEntry::action("↻ Detect Connected Devices…", "devices.refresh")
                    .with_description("adb devices -l"),
            );
        } else {
            menu.push(StatusMenuEntry::Header("No devices connected".to_owned()));
        }
    } else {
        for d in devices {
            let is_active = active_serial == Some(d.serial.as_str());
            let prefix = if is_active { "✓ " } else { "  " };
            let badge = device_state_badge(&d.state);
            let label = format!("{prefix}{}{badge}", d.display_name());
            let desc = format!("{} · {}", d.transport_label(), d.serial);
            menu.push(
                StatusMenuEntry::action(label, "devices.select")
                    .with_description(desc)
                    .with_argument(&d.serial),
            );
        }
    }

    menu.push(StatusMenuEntry::Separator);
    menu.push(StatusMenuEntry::Header("Quick Actions".to_owned()));
    menu.push(
        StatusMenuEntry::action("↻ Refresh Devices", "devices.refresh")
            .with_description("adb devices -l"),
    );
    menu.push(
        StatusMenuEntry::action("📱 Select Active Device…", "devices.select")
            .with_description("Quick Pick"),
    );
    menu.push(StatusMenuEntry::action(
        "▶ Launch AVD Emulator…",
        "emulator.launch",
    ));
    menu.push(StatusMenuEntry::action(
        "📡 Connect via Wi-Fi (USB → TCP/IP)",
        "wifi.connect-usb",
    ));
    menu.push(StatusMenuEntry::action(
        "🔗 Pair via Wi-Fi (Android 11+)",
        "wifi.pair",
    ));
    menu.push(StatusMenuEntry::Separator);
    menu.push(StatusMenuEntry::action(
        "🔨 Build, Install & Run",
        "app.build-and-run",
    ));
    menu.push(StatusMenuEntry::action("📜 Open Logcat", "device.logcat"));
    menu.push(StatusMenuEntry::action(
        "📂 Open Device Files",
        "device.files",
    ));
    menu.push(StatusMenuEntry::action(
        "⚡ ADB Idea Quick Menu…",
        "adb.quick-menu",
    ));

    (item, menu)
}

impl Plugin for AndroidOToolkit {
    fn activate(&mut self, ctx: &Context) -> Result<(), Error> {
        self.granted_capabilities = ctx.capabilities.iter().cloned().collect();
        // Fast storage-only hydration during activate (zero external CLI calls).
        self.state = state::load_state(self.cached_project_root.as_deref());
        if let Some(serial) = &self.state.active_device_serial {
            self.expanded_nodes.insert(device_key(serial));
        }
        self.sync_status_bar();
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
            match event {
                Event::FileOpened(path) => {
                    self.try_auto_refresh_devices(Some(ctx));
                    self.auto_check_catalogs_for_path(path, false, ctx);
                    continue;
                }
                Event::FileSaved(path) => {
                    let force = version_catalog::is_version_catalog_file(path);
                    self.auto_check_catalogs_for_path(path, force, ctx);
                    continue;
                }
                _ => {}
            }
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
                    self.sync_devices_view();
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
                self.sync_devices_view();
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
        if view == VIEW_FILES {
            if let ViewEvent::Message(raw) = event {
                self.handle_files_web_message(&raw, ctx)?;
            }
            return Ok(());
        }
        if view == VIEW_APK_ANALYZER {
            if let ViewEvent::Message(raw) = event
                && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
                && val.get("type").and_then(|v| v.as_str()) == Some("installApk")
            {
                let verified_pkg = val
                    .get("packageName")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let (ok, message) = match self.cmd_install_apk_with_verified_package(
                    ctx,
                    None,
                    verified_pkg,
                ) {
                    Ok(msg) => (true, msg),
                    Err(err) => (false, err.to_string()),
                };
                if let Ok(payload) = serde_json::to_string(&serde_json::json!({
                    "type": "installResult",
                    "ok": ok,
                    "message": message,
                })) {
                    let _ = host::post_view_message(VIEW_APK_ANALYZER, &payload);
                }
            }
            return Ok(());
        }
        if view != VIEW_DEVICES {
            return Ok(());
        }

        match event {
            ViewEvent::Message(raw) => {
                self.handle_devices_web_message(&raw, ctx)?;
            }
            ViewEvent::Expand(key) => {
                self.expanded_nodes.insert(key);
                self.sync_devices_view();
            }
            ViewEvent::Collapse(key) => {
                self.expanded_nodes.remove(&key);
                self.sync_devices_view();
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
                    TreeAction::DeviceAction { serial, action } => {
                        self.execute_device_action(&serial, action, ctx)?;
                    }
                    TreeAction::AppAction(app_act) => {
                        self.execute_app_action(app_act, ctx)?;
                    }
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

impl Providers for AndroidOToolkit {
    fn definition(&mut self, doc: &Document, at: Position) -> Vec<Location> {
        let is_gradle = version_catalog::is_gradle_build_file(&doc.path);
        let is_catalog = version_catalog::is_version_catalog_file(&doc.path);
        if !is_gradle && !is_catalog {
            return self.resource_definition(doc, at);
        }

        let catalogs = self.catalogs_for_document(doc);
        if catalogs.is_empty() {
            return Vec::new();
        }

        if is_gradle {
            let aliases: Vec<&str> = catalogs.iter().map(|c| c.alias.as_str()).collect();
            let refs = version_catalog::extract_gradle_catalog_refs(&doc.text, &aliases, at.line, at.line);
            for r in refs {
                if !r.span.contains(at) {
                    continue;
                }
                if let Some(resolved) = version_catalog::resolve_gradle_ref(&catalogs, &r) {
                    let (abs_path, range) = match resolved {
                        ResolvedCatalogEntry::Library(cat, lib) => (&cat.abs_path, lib.key_span.to_range()),
                        ResolvedCatalogEntry::Plugin(cat, p) => (&cat.abs_path, p.key_span.to_range()),
                        ResolvedCatalogEntry::Bundle(cat, b) => (&cat.abs_path, b.key_span.to_range()),
                        ResolvedCatalogEntry::Version(cat, v) => (&cat.abs_path, v.key_span.to_range()),
                    };
                    return vec![Location {
                        path: abs_path.clone(),
                        range,
                    }];
                }
            }
            return Vec::new();
        }

        let doc_norm = doc.path.replace('\\', "/");
        let Some(cat) = catalogs
            .iter()
            .find(|c| c.abs_path.replace('\\', "/") == doc_norm)
            .or_else(|| catalogs.first())
        else {
            return Vec::new();
        };
        match version_catalog::find_toml_cursor_hit(cat, at) {
            Some(TomlCursorHit::VersionRef {
                target: Some(ver), ..
            }) => vec![Location {
                path: cat.abs_path.clone(),
                range: ver.key_span.to_range(),
            }],
            Some(TomlCursorHit::BundleMember {
                target: Some(lib), ..
            }) => vec![Location {
                path: cat.abs_path.clone(),
                range: lib.key_span.to_range(),
            }],
            _ => Vec::new(),
        }
    }

    fn completion(
        &mut self,
        doc: &Document,
        at: Position,
        _trigger: Option<&str>,
    ) -> Vec<CompletionItem> {
        let is_gradle = version_catalog::is_gradle_build_file(&doc.path);
        let is_catalog = version_catalog::is_version_catalog_file(&doc.path);
        if !is_gradle && !is_catalog {
            return self.resource_completion(doc, at);
        }

        let catalogs = self.catalogs_for_document(doc);

        if is_gradle {
            let aliases: Vec<&str> = catalogs.iter().map(|c| c.alias.as_str()).collect();
            let Some(ctx_kind) =
                version_catalog::find_gradle_completion_context(&doc.text, at, &aliases)
            else {
                return Vec::new();
            };
            if let CatalogCompletionContext::GradleDslKeyword {
                block,
                typed_prefix,
                replace_range,
            } = ctx_kind
            {
                let pl = typed_prefix.to_ascii_lowercase();
                let mut items = Vec::new();
                let entries: &[(&str, &str, &str)] = match block {
                    GradleBlockKind::Dependencies => &[
                        ("implementation", "implementation($1)$0", "Add implementation dependency"),
                        ("testImplementation", "testImplementation($1)$0", "Add unit test dependency"),
                        ("androidTestImplementation", "androidTestImplementation($1)$0", "Add instrumented test dependency"),
                        ("api", "api($1)$0", "Add exported API dependency"),
                        ("compileOnly", "compileOnly($1)$0", "Add compile-only dependency"),
                        ("runtimeOnly", "runtimeOnly($1)$0", "Add runtime-only dependency"),
                        ("debugImplementation", "debugImplementation($1)$0", "Add debug-only dependency"),
                        ("releaseImplementation", "releaseImplementation($1)$0", "Add release-only dependency"),
                        ("ksp", "ksp($1)$0", "Add Kotlin Symbol Processing processor"),
                        ("kapt", "kapt($1)$0", "Add Kotlin Annotation Processor"),
                        ("annotationProcessor", "annotationProcessor($1)$0", "Add Java Annotation Processor"),
                        ("platform", "platform($1)$0", "Import BOM platform"),
                    ],
                    GradleBlockKind::Plugins => &[
                        ("alias", "alias($1)$0", "Apply Version Catalog plugin alias"),
                        ("id", "id(\"$1\")$0", "Apply Gradle plugin by ID"),
                    ],
                    GradleBlockKind::Other => &[],
                };
                for (idx, (label, snippet, desc)) in entries.iter().enumerate() {
                    if !pl.is_empty() && !label.to_ascii_lowercase().starts_with(&pl) {
                        continue;
                    }
                    let mut ci = CompletionItem::new(label, CompletionKind::Function);
                    ci.detail = Some((*desc).into());
                    ci.insert_text = (*snippet).into();
                    ci.snippet = true;
                    ci.sort_text = Some(format!("0_{idx:02}_{label}"));
                    ci.replace = Some(replace_range);
                    items.push(ci);
                }
                return items;
            }
            if catalogs.is_empty() {
                return Vec::new();
            }
            if let CatalogCompletionContext::GradleAlias {
                typed_prefix,
                replace_range,
                inside_plugins_call,
                needs_closing_paren,
            } = ctx_kind
            {
                let pl = typed_prefix.to_ascii_lowercase();
                let close = if needs_closing_paren { ")" } else { "" };
                let mut items = Vec::new();
                for cat in &catalogs {
                    if pl.is_empty() || cat.alias.to_ascii_lowercase().starts_with(&pl) {
                        let mut root_ci = CompletionItem::new(&cat.alias, CompletionKind::Module);
                        root_ci.detail = Some(format!("Version Catalog ({})", cat.rel_path));
                        root_ci.insert_text = format!("{}.", cat.alias);
                        root_ci.sort_text = Some(format!("2_{}", cat.alias));
                        root_ci.replace = Some(replace_range);
                        items.push(root_ci);
                    }
                    if inside_plugins_call {
                        for p in &cat.plugins {
                            let full = format!("{}.plugins.{}", cat.alias, p.accessor);
                            if !pl.is_empty() && !full.to_ascii_lowercase().starts_with(&pl) {
                                continue;
                            }
                            let ver = cat.resolve_version(&p.version).unwrap_or("unversioned");
                            let mut ci = CompletionItem::new(&full, CompletionKind::Interface);
                            ci.detail = Some(format!("{}:{ver}", p.id));
                            ci.insert_text = format!("{full}{close}");
                            ci.sort_text = Some(format!("0_{full}"));
                            ci.replace = Some(replace_range);
                            items.push(ci);
                        }
                    } else {
                        for lib in &cat.libraries {
                            let full = format!("{}.{}", cat.alias, lib.accessor);
                            if !pl.is_empty() && !full.to_ascii_lowercase().starts_with(&pl) {
                                continue;
                            }
                            let ver = cat.resolve_version(&lib.version).unwrap_or("unversioned");
                            let mut ci = CompletionItem::new(&full, CompletionKind::Constant);
                            ci.detail = Some(format!("{}:{}:{ver}", lib.group, lib.artifact));
                            ci.insert_text = format!("{full}{close}");
                            ci.sort_text = Some(format!("0_{full}"));
                            ci.replace = Some(replace_range);
                            items.push(ci);
                        }
                        for b in &cat.bundles {
                            let full = format!("{}.bundles.{}", cat.alias, b.accessor);
                            if !pl.is_empty() && !full.to_ascii_lowercase().starts_with(&pl) {
                                continue;
                            }
                            let mut ci = CompletionItem::new(&full, CompletionKind::Folder);
                            ci.detail = Some(format!("{} library(ies)", b.members.len()));
                            ci.insert_text = format!("{full}{close}");
                            ci.sort_text = Some(format!("1_{full}"));
                            ci.replace = Some(replace_range);
                            items.push(ci);
                        }
                    }
                }
                return items;
            }
            let CatalogCompletionContext::Gradle {
                catalog_alias,
                section,
                typed_prefix,
                dotted_prefix,
                segment_prefix,
                replace_range,
                block,
                needs_closing_paren,
            } = ctx_kind
            else {
                return Vec::new();
            };
            let Some(cat) = catalogs.iter().find(|c| c.alias == catalog_alias) else {
                return Vec::new();
            };
            let prefix_lower = typed_prefix.to_ascii_lowercase();
            let dotted_lower = dotted_prefix.to_ascii_lowercase();
            let seg_lower = segment_prefix.to_ascii_lowercase();
            let close = if needs_closing_paren { ")" } else { "" };
            let mut items = Vec::new();

            if section.is_none() && dotted_prefix.is_empty() {
                let ns_order: &[(&str, &str, &str)] = if block == GradleBlockKind::Plugins {
                    &[
                        ("plugins", "Version Catalog [plugins]", "0_plugins"),
                        ("bundles", "Version Catalog [bundles]", "2_bundles"),
                        ("versions", "Version Catalog [versions]", "2_versions"),
                    ]
                } else {
                    &[
                        ("bundles", "Version Catalog [bundles]", "1_bundles"),
                        ("plugins", "Version Catalog [plugins]", "2_plugins"),
                        ("versions", "Version Catalog [versions]", "2_versions"),
                    ]
                };
                for (ns, desc, sort) in ns_order {
                    if ns.starts_with(&seg_lower) {
                        let mut ci = CompletionItem::new(ns, CompletionKind::Module);
                        ci.detail = Some((*desc).into());
                        ci.insert_text = format!("{ns}.");
                        ci.sort_text = Some((*sort).into());
                        ci.replace = Some(replace_range);
                        items.push(ci);
                    }
                }
            }

            let suffix_for = |accessor: &str| -> Option<String> {
                let acc_lower = accessor.to_ascii_lowercase();
                if !acc_lower.starts_with(&prefix_lower) {
                    return None;
                }
                if dotted_lower.is_empty() {
                    Some(accessor.to_owned())
                } else if acc_lower.starts_with(&dotted_lower) {
                    Some(accessor[dotted_prefix.len()..].to_owned())
                } else {
                    None
                }
            };

            if section.is_none() || section == Some(CatalogRefSection::Library) {
                for lib in &cat.libraries {
                    let Some(rem) = suffix_for(&lib.accessor) else {
                        continue;
                    };
                    let ver = cat.resolve_version(&lib.version).unwrap_or("unversioned");
                    let mut ci = CompletionItem::new(&rem, CompletionKind::Constant);
                    ci.detail = Some(format!("{}:{}:{}", lib.group, lib.artifact, ver));
                    ci.insert_text = format!("{rem}{close}");
                    ci.sort_text = Some(format!("0_{rem}"));
                    ci.replace = Some(replace_range);
                    items.push(ci);
                }
            }
            if section == Some(CatalogRefSection::Plugin) {
                for p in &cat.plugins {
                    let Some(rem) = suffix_for(&p.accessor) else {
                        continue;
                    };
                    let ver = cat.resolve_version(&p.version).unwrap_or("unversioned");
                    let mut ci = CompletionItem::new(&rem, CompletionKind::Interface);
                    ci.detail = Some(format!("{}:{}", p.id, ver));
                    ci.insert_text = format!("{rem}{close}");
                    ci.sort_text = Some(format!("0_{rem}"));
                    ci.replace = Some(replace_range);
                    items.push(ci);
                }
            }
            if section == Some(CatalogRefSection::Bundle) {
                for b in &cat.bundles {
                    let Some(rem) = suffix_for(&b.accessor) else {
                        continue;
                    };
                    let mut ci = CompletionItem::new(&rem, CompletionKind::Folder);
                    ci.detail = Some(format!("{} library(ies)", b.members.len()));
                    ci.insert_text = format!("{rem}{close}");
                    ci.sort_text = Some(format!("0_{rem}"));
                    ci.replace = Some(replace_range);
                    items.push(ci);
                }
            }
            if section == Some(CatalogRefSection::Version) {
                for v in &cat.versions {
                    let Some(rem) = suffix_for(&v.accessor) else {
                        continue;
                    };
                    let mut ci = CompletionItem::new(&rem, CompletionKind::Value);
                    ci.detail = Some(v.value.clone());
                    ci.insert_text = format!("{rem}{close}");
                    ci.sort_text = Some(format!("0_{rem}"));
                    ci.replace = Some(replace_range);
                    items.push(ci);
                }
            }
            return items;
        }

        if catalogs.is_empty() {
            return Vec::new();
        }

        let doc_norm = doc.path.replace('\\', "/");
        let Some(cat) = catalogs
            .iter()
            .find(|c| c.abs_path.replace('\\', "/") == doc_norm)
            .or_else(|| catalogs.first())
        else {
            return Vec::new();
        };
        match version_catalog::find_toml_completion_context(&doc.text, at) {
            Some(CatalogCompletionContext::TomlVersionRef {
                typed_prefix,
                replace_range,
            }) => {
                let pl = typed_prefix.to_ascii_lowercase();
                cat.versions
                    .iter()
                    .filter(|v| v.key.to_ascii_lowercase().starts_with(&pl))
                    .map(|v| {
                        let mut ci = CompletionItem::new(&v.key, CompletionKind::Value);
                        ci.detail = Some(v.value.clone());
                        ci.replace = Some(replace_range);
                        ci
                    })
                    .collect()
            }
            Some(CatalogCompletionContext::TomlBundleMember {
                typed_prefix,
                replace_range,
            }) => {
                let pl = typed_prefix.to_ascii_lowercase();
                cat.libraries
                    .iter()
                    .filter(|l| l.key.to_ascii_lowercase().starts_with(&pl))
                    .map(|l| {
                        let ver = cat.resolve_version(&l.version).unwrap_or("");
                        let mut ci = CompletionItem::new(&l.key, CompletionKind::Constant);
                        ci.detail = Some(if ver.is_empty() {
                            format!("{}:{}", l.group, l.artifact)
                        } else {
                            format!("{}:{}:{}", l.group, l.artifact, ver)
                        });
                        ci.replace = Some(replace_range);
                        ci
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    fn code_actions(&mut self, doc: &Document, selection: Range) -> Vec<CodeAction> {
        let is_gradle = version_catalog::is_gradle_build_file(&doc.path);
        let is_catalog = version_catalog::is_version_catalog_file(&doc.path);
        if !is_gradle && !is_catalog {
            return Vec::new();
        }

        let catalogs = self.catalogs_for_document(doc);
        if catalogs.is_empty() {
            return Vec::new();
        }
        let updates = self.cached_updates_for_document(doc);
        if updates.updates.is_empty() && updates.version_key_updates.is_empty() {
            return Vec::new();
        }

        let mut actions = Vec::new();
        let mut seen_targets: HashSet<(String, u32, u32, u32)> = HashSet::new();
        let mut push_fix = |abs_path: &str, display_key: &str, target_span: TextSpan, latest: &str| {
            let dedup = (
                abs_path.to_owned(),
                target_span.line,
                target_span.start_col,
                target_span.end_col,
            );
            if !seen_targets.insert(dedup) {
                return;
            }
            actions.push(CodeAction {
                title: format!("Update '{display_key}' to {latest}"),
                kind: Some("quickfix".into()),
                preferred: true,
                edits: vec![(
                    abs_path.to_owned(),
                    vec![TextEdit {
                        range: target_span.to_range(),
                        text: latest.to_owned(),
                    }],
                )],
                data: None,
            });
        };

        let sel_start = selection.start.line;
        let sel_end = selection.end.line;

        if is_gradle {
            let aliases: Vec<&str> = catalogs.iter().map(|c| c.alias.as_str()).collect();
            let refs =
                version_catalog::extract_gradle_catalog_refs(&doc.text, &aliases, sel_start, sel_end);
            for r in refs {
                let Some(resolved) = version_catalog::resolve_gradle_ref(&catalogs, &r) else {
                    continue;
                };
                match resolved {
                    ResolvedCatalogEntry::Library(cat, lib) => {
                        let coord = format!("{}:{}", lib.group, lib.artifact);
                        if let Some(upd) = updates.updates.get(&coord)
                            && let Some((display_key, span)) =
                                resolve_update_target(cat, "library", &lib.key)
                        {
                            push_fix(&cat.abs_path, &display_key, span, &upd.latest);
                        }
                    }
                    ResolvedCatalogEntry::Plugin(cat, p) => {
                        let coord = format!("plugin:{}", p.id);
                        if let Some(upd) = updates.updates.get(&coord)
                            && let Some((display_key, span)) =
                                resolve_update_target(cat, "plugin", &p.key)
                        {
                            push_fix(&cat.abs_path, &display_key, span, &upd.latest);
                        }
                    }
                    ResolvedCatalogEntry::Version(cat, v) => {
                        if let Some(upd) = updates.version_key_updates.get(&v.key) {
                            push_fix(&cat.abs_path, &v.key, v.value_span, &upd.latest);
                        }
                    }
                    ResolvedCatalogEntry::Bundle(_, _) => {}
                }
            }
            return actions;
        }

        let doc_norm = doc.path.replace('\\', "/");
        let Some(cat) = catalogs
            .iter()
            .find(|c| c.abs_path.replace('\\', "/") == doc_norm)
            .or_else(|| catalogs.first())
        else {
            return Vec::new();
        };

        for ver in &cat.versions {
            if ver.value_span.line < sel_start || ver.value_span.line > sel_end {
                continue;
            }
            if let Some(upd) = updates.version_key_updates.get(&ver.key) {
                push_fix(&cat.abs_path, &ver.key, ver.value_span, &upd.latest);
            }
        }
        for lib in &cat.libraries {
            if lib.value_span.line < sel_start || lib.value_span.line > sel_end {
                continue;
            }
            let coord = format!("{}:{}", lib.group, lib.artifact);
            if let Some(upd) = updates.updates.get(&coord)
                && let Some((display_key, span)) = resolve_update_target(cat, "library", &lib.key)
            {
                push_fix(&cat.abs_path, &display_key, span, &upd.latest);
            }
        }
        for p in &cat.plugins {
            if p.value_span.line < sel_start || p.value_span.line > sel_end {
                continue;
            }
            let coord = format!("plugin:{}", p.id);
            if let Some(upd) = updates.updates.get(&coord)
                && let Some((display_key, span)) = resolve_update_target(cat, "plugin", &p.key)
            {
                push_fix(&cat.abs_path, &display_key, span, &upd.latest);
            }
        }
        actions
    }
}

impl HoverProvider for AndroidOToolkit {
    fn hover(&mut self, doc: &Document, at: Position) -> Option<Hover> {
        let is_gradle = version_catalog::is_gradle_build_file(&doc.path);
        let is_catalog = version_catalog::is_version_catalog_file(&doc.path);
        if !is_gradle && !is_catalog {
            return self.resource_hover(doc, at);
        }

        let catalogs = self.catalogs_for_document(doc);
        if catalogs.is_empty() {
            return None;
        }
        let updates = self.cached_updates_for_document(doc);

        if is_gradle {
            let aliases: Vec<&str> = catalogs.iter().map(|c| c.alias.as_str()).collect();
            let refs =
                version_catalog::extract_gradle_catalog_refs(&doc.text, &aliases, at.line, at.line);
            for r in refs {
                if !r.span.contains(at) {
                    continue;
                }
                let resolved = version_catalog::resolve_gradle_ref(&catalogs, &r)?;
                let md = match resolved {
                    ResolvedCatalogEntry::Library(cat, lib) => {
                        let coord = format!("{}:{}", lib.group, lib.artifact);
                        let ver = cat.resolve_version(&lib.version);
                        let mut text = match ver {
                            Some(v) => format!("**Version Catalog Library** (`{}`)\n\n`{coord}:{v}`", cat.rel_path),
                            None => format!("**Version Catalog Library** (`{}`)\n\n`{coord}`", cat.rel_path),
                        };
                        if let VersionSpec::Ref(ref_key) = &lib.version {
                            text.push_str(&format!("\n\nVersion ref: `[versions] {ref_key}`"));
                        }
                        if let Some(upd) = updates.updates.get(&coord) {
                            text.push_str(&format!(
                                "\n\nUpdate available: `{}` -> **`{}`** ({})",
                                upd.current, upd.latest, upd.repository
                            ));
                        }
                        text
                    }
                    ResolvedCatalogEntry::Plugin(cat, p) => {
                        let coord = format!("plugin:{}", p.id);
                        let ver = cat.resolve_version(&p.version);
                        let mut text = match ver {
                            Some(v) => format!("**Version Catalog Plugin** (`{}`)\n\n`{}:{v}`", cat.rel_path, p.id),
                            None => format!("**Version Catalog Plugin** (`{}`)\n\n`{}`", cat.rel_path, p.id),
                        };
                        if let VersionSpec::Ref(ref_key) = &p.version {
                            text.push_str(&format!("\n\nVersion ref: `[versions] {ref_key}`"));
                        }
                        if let Some(upd) = updates.updates.get(&coord) {
                            text.push_str(&format!(
                                "\n\nUpdate available: `{}` -> **`{}`** ({})",
                                upd.current, upd.latest, upd.repository
                            ));
                        }
                        text
                    }
                    ResolvedCatalogEntry::Bundle(cat, b) => {
                        let mut text = format!(
                            "**Version Catalog Bundle** (`{}` · {} libraries)\n",
                            cat.rel_path,
                            b.members.len()
                        );
                        for (member_key, _) in &b.members {
                            if let Some(lib) = cat.find_library_by_key(member_key) {
                                let v = cat.resolve_version(&lib.version).unwrap_or("");
                                if v.is_empty() {
                                    text.push_str(&format!("\n- `{}:{}`", lib.group, lib.artifact));
                                } else {
                                    text.push_str(&format!(
                                        "\n- `{}:{}:{v}`",
                                        lib.group, lib.artifact
                                    ));
                                }
                            } else {
                                text.push_str(&format!("\n- `{member_key}` (unresolved)"));
                            }
                        }
                        text
                    }
                    ResolvedCatalogEntry::Version(cat, v) => {
                        let mut text = format!(
                            "**Version Catalog Version** (`{}`)\n\n`{} = \"{}\"`",
                            cat.rel_path, v.key, v.value
                        );
                        if let Some(upd) = updates.version_key_updates.get(&v.key) {
                            text.push_str(&format!(
                                "\n\nUpdate available for `{}`: `{}` -> **`{}`** ({})",
                                upd.coordinate, upd.current, upd.latest, upd.repository
                            ));
                        }
                        text
                    }
                };
                return Some(Hover::new(md).range(r.span.to_range()));
            }
            return None;
        }

        let doc_norm = doc.path.replace('\\', "/");
        let cat = catalogs
            .iter()
            .find(|c| c.abs_path.replace('\\', "/") == doc_norm)
            .or_else(|| catalogs.first())?;
        match version_catalog::find_toml_cursor_hit(cat, at)? {
            TomlCursorHit::VersionRef {
                key,
                ref_span,
                target,
            } => {
                let mut md = match target {
                    Some(v) => format!("**Version Reference** `[versions] {key}` = **`{}`**", v.value),
                    None => format!("**Unresolved Version Reference** `{key}`"),
                };
                if let Some(upd) = updates.version_key_updates.get(key) {
                    md.push_str(&format!(
                        "\n\nUpdate available: `{}` -> **`{}`** ({})",
                        upd.current, upd.latest, upd.repository
                    ));
                }
                Some(Hover::new(md).range(ref_span.to_range()))
            }
            TomlCursorHit::BundleMember {
                key,
                member_span,
                target,
            } => {
                let md = match target {
                    Some(lib) => {
                        let v = cat.resolve_version(&lib.version).unwrap_or("unversioned");
                        format!("**Bundle Library** `{key}`\n\n`{}:{}:{v}`", lib.group, lib.artifact)
                    }
                    None => format!("**Unresolved Bundle Library** `{key}`"),
                };
                Some(Hover::new(md).range(member_span.to_range()))
            }
            TomlCursorHit::VersionDecl(v) => {
                let upd = updates.version_key_updates.get(&v.key)?;
                let md = format!(
                    "**Version Update Available** (`{}`)\n\n`{}` -> **`{}`** ({})",
                    upd.coordinate, upd.current, upd.latest, upd.repository
                );
                Some(Hover::new(md).range(v.value_span.to_range()))
            }
            TomlCursorHit::LibraryDecl(lib) => {
                let coord = format!("{}:{}", lib.group, lib.artifact);
                let upd = updates.updates.get(&coord)?;
                let md = format!(
                    "**Library Update Available** (`{coord}`)\n\n`{}` -> **`{}`** ({})",
                    upd.current, upd.latest, upd.repository
                );
                Some(Hover::new(md).range(lib.key_span.to_range()))
            }
            TomlCursorHit::PluginDecl(p) => {
                let coord = format!("plugin:{}", p.id);
                let upd = updates.updates.get(&coord)?;
                let md = format!(
                    "**Plugin Update Available** (`{}`)\n\n`{}` -> **`{}`** ({})",
                    p.id, upd.current, upd.latest, upd.repository
                );
                Some(Hover::new(md).range(p.key_span.to_range()))
            }
        }
    }
}

impl InlayHints for AndroidOToolkit {
    fn inlay_hints(&mut self, doc: &Document, range: Range) -> Vec<InlayHint> {
        let is_gradle = version_catalog::is_gradle_build_file(&doc.path);
        let is_catalog = version_catalog::is_version_catalog_file(&doc.path);
        if !is_gradle && !is_catalog {
            return self.resource_inlay_hints(doc, range);
        }

        let catalogs = self.catalogs_for_document(doc);
        if catalogs.is_empty() {
            return Vec::new();
        }
        let updates = self.cached_updates_for_document(doc);
        let mut hints = Vec::new();

        if is_gradle {
            let aliases: Vec<&str> = catalogs.iter().map(|c| c.alias.as_str()).collect();
            let refs = version_catalog::extract_gradle_catalog_refs(
                &doc.text,
                &aliases,
                range.start.line,
                range.end.line,
            );
            for r in refs {
                let Some(resolved) = version_catalog::resolve_gradle_ref(&catalogs, &r) else {
                    continue;
                };
                let end_pos = Position::new(r.span.line, r.span.end_col);
                let hint = match resolved {
                    ResolvedCatalogEntry::Library(cat, lib) => {
                        let coord = format!("{}:{}", lib.group, lib.artifact);
                        let ver = cat.resolve_version(&lib.version);
                        let label = match (ver, updates.updates.get(&coord)) {
                            (Some(v), Some(u)) => format!(": {v} ↑ {}", u.latest),
                            (Some(v), None) => format!(": {v}"),
                            (None, _) => continue,
                        };
                        InlayHint::new(end_pos, label)
                            .kind(InlayKind::Type)
                            .tooltip(coord)
                            .padding_left()
                    }
                    ResolvedCatalogEntry::Plugin(cat, p) => {
                        let coord = format!("plugin:{}", p.id);
                        let ver = cat.resolve_version(&p.version);
                        let label = match (ver, updates.updates.get(&coord)) {
                            (Some(v), Some(u)) => format!(": {v} ↑ {}", u.latest),
                            (Some(v), None) => format!(": {v}"),
                            (None, _) => continue,
                        };
                        InlayHint::new(end_pos, label)
                            .kind(InlayKind::Type)
                            .tooltip(p.id.clone())
                            .padding_left()
                    }
                    ResolvedCatalogEntry::Bundle(_, b) => InlayHint::new(
                        end_pos,
                        format!(": {} libs", b.members.len()),
                    )
                    .kind(InlayKind::Type)
                    .padding_left(),
                    ResolvedCatalogEntry::Version(_, v) => {
                        let label = match updates.version_key_updates.get(&v.key) {
                            Some(u) => format!(": {} ↑ {}", v.value, u.latest),
                            None => format!(": {}", v.value),
                        };
                        InlayHint::new(end_pos, label)
                            .kind(InlayKind::Type)
                            .padding_left()
                    }
                };
                hints.push(hint);
            }
            return hints;
        }

        let doc_norm = doc.path.replace('\\', "/");
        let Some(cat) = catalogs
            .iter()
            .find(|c| c.abs_path.replace('\\', "/") == doc_norm)
            .or_else(|| catalogs.first())
        else {
            return Vec::new();
        };

        for ver in &cat.versions {
            if ver.value_span.line < range.start.line || ver.value_span.line > range.end.line {
                continue;
            }
            if let Some(upd) = updates.version_key_updates.get(&ver.key) {
                hints.push(
                    InlayHint::new(
                        Position::new(ver.value_span.line, ver.value_span.end_col + 1),
                        format!("↑ {}", upd.latest),
                    )
                    .kind(InlayKind::Other)
                    .tooltip(format!(
                        "{}: {} -> {} ({})",
                        upd.coordinate, upd.current, upd.latest, upd.repository
                    ))
                    .padding_left(),
                );
            }
        }
        for lib in &cat.libraries {
            if lib.value_span.line < range.start.line || lib.value_span.line > range.end.line {
                continue;
            }
            if let (VersionSpec::Ref(vref), Some(span)) = (&lib.version, lib.version_ref_span) {
                if let Some(resolved) = cat.find_version_by_key(vref) {
                    let coord = format!("{}:{}", lib.group, lib.artifact);
                    let label = match updates
                        .updates
                        .get(&coord)
                        .or_else(|| updates.version_key_updates.get(vref))
                    {
                        Some(upd) => format!("= {} ↑ {}", resolved.value, upd.latest),
                        None => format!("= {}", resolved.value),
                    };
                    hints.push(
                        InlayHint::new(Position::new(span.line, span.end_col + 1), label)
                            .kind(InlayKind::Type)
                            .padding_left(),
                    );
                }
            } else {
                let coord = format!("{}:{}", lib.group, lib.artifact);
                if let Some(upd) = updates.updates.get(&coord) {
                    hints.push(
                        InlayHint::new(
                            Position::new(lib.value_span.line, lib.value_span.end_col),
                            format!("↑ {}", upd.latest),
                        )
                        .kind(InlayKind::Other)
                        .padding_left(),
                    );
                }
            }
        }
        for plugin in &cat.plugins {
            if plugin.value_span.line < range.start.line || plugin.value_span.line > range.end.line
            {
                continue;
            }
            if let (VersionSpec::Ref(vref), Some(span)) =
                (&plugin.version, plugin.version_ref_span)
            {
                if let Some(resolved) = cat.find_version_by_key(vref) {
                    let coord = format!("plugin:{}", plugin.id);
                    let label = match updates
                        .updates
                        .get(&coord)
                        .or_else(|| updates.version_key_updates.get(vref))
                    {
                        Some(upd) => format!("= {} ↑ {}", resolved.value, upd.latest),
                        None => format!("= {}", resolved.value),
                    };
                    hints.push(
                        InlayHint::new(Position::new(span.line, span.end_col + 1), label)
                            .kind(InlayKind::Type)
                            .padding_left(),
                    );
                }
            } else {
                let coord = format!("plugin:{}", plugin.id);
                if let Some(upd) = updates.updates.get(&coord) {
                    hints.push(
                        InlayHint::new(
                            Position::new(plugin.value_span.line, plugin.value_span.end_col),
                            format!("↑ {}", upd.latest),
                        )
                        .kind(InlayKind::Other)
                        .padding_left(),
                    );
                }
            }
        }
        hints
    }
}

impl LanguageFeatures for AndroidOToolkit {
    fn code_lenses(&mut self, doc: &Document) -> Vec<CodeLens> {
        let is_gradle = version_catalog::is_gradle_build_file(&doc.path);
        let is_catalog = version_catalog::is_version_catalog_file(&doc.path);
        if !is_gradle && !is_catalog {
            return Vec::new();
        }

        let catalogs = self.catalogs_for_document(doc);
        if catalogs.is_empty() {
            return Vec::new();
        }
        let updates = self.cached_updates_for_document(doc);
        let mut lenses = Vec::new();

        if is_gradle {
            if updates.updates.is_empty() && updates.version_key_updates.is_empty() {
                return lenses;
            }
            let aliases: Vec<&str> = catalogs.iter().map(|c| c.alias.as_str()).collect();
            let refs = version_catalog::extract_gradle_catalog_refs(&doc.text, &aliases, 0, u32::MAX);
            for r in refs {
                let Some(resolved) = version_catalog::resolve_gradle_ref(&catalogs, &r) else {
                    continue;
                };
                match resolved {
                    ResolvedCatalogEntry::Library(cat, lib) => {
                        let coord = format!("{}:{}", lib.group, lib.artifact);
                        if let Some(upd) = updates.updates.get(&coord)
                            && resolve_update_target(cat, "library", &lib.key).is_some()
                        {
                            lenses.push(CodeLens {
                                range: r.span.to_range(),
                                title: format!("↑ Update to {}", upd.latest),
                                command: "catalog.apply-update".into(),
                                argument: make_apply_update_arg(
                                    &cat.abs_path,
                                    "library",
                                    &lib.key,
                                    &upd.latest,
                                    &coord,
                                ),
                            });
                        }
                    }
                    ResolvedCatalogEntry::Plugin(cat, p) => {
                        let coord = format!("plugin:{}", p.id);
                        if let Some(upd) = updates.updates.get(&coord)
                            && resolve_update_target(cat, "plugin", &p.key).is_some()
                        {
                            lenses.push(CodeLens {
                                range: r.span.to_range(),
                                title: format!("↑ Update to {}", upd.latest),
                                command: "catalog.apply-update".into(),
                                argument: make_apply_update_arg(
                                    &cat.abs_path,
                                    "plugin",
                                    &p.key,
                                    &upd.latest,
                                    &coord,
                                ),
                            });
                        }
                    }
                    ResolvedCatalogEntry::Version(cat, v) => {
                        if let Some(upd) = updates.version_key_updates.get(&v.key) {
                            lenses.push(CodeLens {
                                range: r.span.to_range(),
                                title: format!("↑ Update to {}", upd.latest),
                                command: "catalog.apply-update".into(),
                                argument: make_apply_update_arg(
                                    &cat.abs_path,
                                    "version",
                                    &v.key,
                                    &upd.latest,
                                    &upd.coordinate,
                                ),
                            });
                        }
                    }
                    ResolvedCatalogEntry::Bundle(_, _) => {}
                }
            }
            return lenses;
        }

        let doc_norm = doc.path.replace('\\', "/");
        let Some(cat) = catalogs
            .iter()
            .find(|c| c.abs_path.replace('\\', "/") == doc_norm)
            .or_else(|| catalogs.first())
        else {
            return Vec::new();
        };

        if updates.updates.is_empty()
            && updates.version_key_updates.is_empty()
            && (!cat.libraries.is_empty() || !cat.plugins.is_empty())
        {
            lenses.push(CodeLens {
                range: Range::new(Position::new(0, 0), Position::new(0, 0)),
                title: "⟳ Check latest versions".into(),
                command: "catalog.check-updates".into(),
                argument: Some("silent".into()),
            });
            return lenses;
        }

        for ver in &cat.versions {
            if let Some(upd) = updates.version_key_updates.get(&ver.key) {
                lenses.push(CodeLens {
                    range: ver.key_span.to_range(),
                    title: format!("↑ Update to {} ({})", upd.latest, upd.repository),
                    command: "catalog.apply-update".into(),
                    argument: make_apply_update_arg(
                        &cat.abs_path,
                        "version",
                        &ver.key,
                        &upd.latest,
                        &upd.coordinate,
                    ),
                });
            }
        }
        for lib in &cat.libraries {
            let coord = format!("{}:{}", lib.group, lib.artifact);
            if let Some(upd) = updates.updates.get(&coord)
                && resolve_update_target(cat, "library", &lib.key).is_some()
            {
                lenses.push(CodeLens {
                    range: lib.key_span.to_range(),
                    title: format!("↑ Update to {} ({})", upd.latest, upd.repository),
                    command: "catalog.apply-update".into(),
                    argument: make_apply_update_arg(
                        &cat.abs_path,
                        "library",
                        &lib.key,
                        &upd.latest,
                        &coord,
                    ),
                });
            }
        }
        for p in &cat.plugins {
            let coord = format!("plugin:{}", p.id);
            if let Some(upd) = updates.updates.get(&coord)
                && resolve_update_target(cat, "plugin", &p.key).is_some()
            {
                lenses.push(CodeLens {
                    range: p.key_span.to_range(),
                    title: format!("↑ Update to {} ({})", upd.latest, upd.repository),
                    command: "catalog.apply-update".into(),
                    argument: make_apply_update_arg(
                        &cat.abs_path,
                        "plugin",
                        &p.key,
                        &upd.latest,
                        &coord,
                    ),
                });
            }
        }
        lenses
    }

    fn colors(&mut self, doc: &Document) -> Vec<ColorInfo> {
        let is_xml = android_resources::is_android_xml_file(&doc.path);
        let is_code = android_resources::is_android_code_file(&doc.path);
        if !is_xml && !is_code {
            return Vec::new();
        }
        let index = self.resources_for_document(doc);
        android_resources::extract_color_infos(&doc.path, &doc.text, index.as_ref())
    }

    fn color_presentations(&mut self, doc: &Document, color: ColorInfo) -> Vec<String> {
        let Some(original) = android_resources::slice_text_range(&doc.text, color.range) else {
            return Vec::new();
        };
        android_resources::format_color_presentations(original, &color)
    }
}

register_plugin!(
    AndroidOToolkit,
    views,
    run_configurations,
    providers,
    hover,
    inlay_hints,
    language_features
);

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
    fn apk_install_conflict_uninstalls_conflicting_apk_package_not_open_project() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let mock =
            MockHost::install().with_capabilities(&["project.read", "storage", "process:adb"]);
        mock.set_project_root(Some("/work/project"));
        mock.add_file("settings.gradle.kts", r#"include(":app")"#);
        mock.add_file(
            "app/build.gradle.kts",
            r#"
            plugins { id("com.android.application") }
            android {
                namespace = "com.example.project"
                defaultConfig { applicationId = "com.example.project" }
            }
            "#,
        );
        mock.select_paths(&["/work/external-tool.apk"]);
        mock.answer_next_prompt(Some(&["uninstall_reinstall"]));

        let uninstalled_external = Arc::new(AtomicBool::new(false));
        let uninstalled_flag = Arc::clone(&uninstalled_external);
        mock.on_process("adb", move |args, _| {
            if args == ["devices", "-l"] {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "List of devices attached\nemulator-5554 device model:Pixel_8\n".into(),
                    stderr: String::new(),
                });
            }
            if args == ["-s", "emulator-5554", "uninstall", "com.external.tool"] {
                uninstalled_flag.store(true, Ordering::SeqCst);
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "Success\n".into(),
                    stderr: String::new(),
                });
            }
            if args.iter().any(|a| a == "install") {
                if uninstalled_flag.load(Ordering::SeqCst) {
                    return Ok(ProcessOutput {
                        status: Some(0),
                        stdout: "Performing Streamed Install\nSuccess\n".into(),
                        stderr: String::new(),
                    });
                }
                return Ok(ProcessOutput {
                    status: Some(1),
                    stdout: "adb: failed to install /work/external-tool.apk: Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: Existing package com.external.tool signatures do not match newer version; ignoring!]\n".into(),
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
            .expect("apk.install should recover using conflicting package")
            .expect("some");
        assert!(msg.contains("com.external.tool"));

        let runs = mock.process_runs();
        let uninstalls: Vec<&Vec<String>> = runs
            .iter()
            .filter(|r| r.args.iter().any(|a| a == "uninstall"))
            .map(|r| &r.args)
            .collect();
        assert_eq!(
            uninstalls,
            vec![&vec![
                "-s".to_owned(),
                "emulator-5554".to_owned(),
                "uninstall".to_owned(),
                "com.external.tool".to_owned(),
            ]],
            "must uninstall ONLY the conflicting package com.external.tool and never com.example.project"
        );
    }

    #[test]
    fn apk_install_conflict_without_package_identity_never_uninstalls_open_project() {
        // 1. Bare INSTALL_FAILED_UPDATE_INCOMPATIBLE without package name + user cancels input.
        {
            let mock = MockHost::install().with_capabilities(&[
                "project.read",
                "storage",
                "process:adb",
            ]);
            mock.set_project_root(Some("/work/project"));
            mock.add_file("settings.gradle.kts", r#"include(":app")"#);
            mock.add_file(
                "app/build.gradle.kts",
                r#"
                plugins { id("com.android.application") }
                android {
                    namespace = "com.example.project"
                    defaultConfig { applicationId = "com.example.project" }
                }
                "#,
            );
            mock.select_paths(&["/work/external-tool.apk"]);
            mock.answer_next_prompt(Some(&["uninstall_reinstall"]));
            mock.answer_next_prompt(None); // cancel package input

            mock.on_process("adb", |args, _| {
                if args == ["devices", "-l"] {
                    return Ok(ProcessOutput {
                        status: Some(0),
                        stdout: "List of devices attached\nemulator-5554 device model:Pixel_8\n"
                            .into(),
                        stderr: String::new(),
                    });
                }
                Ok(ProcessOutput {
                    status: Some(1),
                    stdout: "Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE]\n".into(),
                    stderr: String::new(),
                })
            });

            let inv = mock.invocation();
            let mut plugin = AndroidOToolkit::default();
            plugin
                .activate(&mock.context("owliao.android-otoolkit"))
                .expect("activate");
            let err = plugin
                .run_command("apk.install", &inv, None)
                .expect_err("cancelling package input should abort");
            assert!(matches!(err, Error::Cancelled));
            assert!(
                !mock
                    .process_runs()
                    .iter()
                    .any(|r| r.args.iter().any(|a| a == "uninstall")),
                "must never uninstall any package when identity is unavailable and unconfirmed"
            );
        }

        // 2. Cancel control on conflict performs zero uninstalls.
        {
            let mock = MockHost::install().with_capabilities(&[
                "project.read",
                "storage",
                "process:adb",
            ]);
            mock.set_project_root(Some("/work/project"));
            mock.add_file("settings.gradle.kts", r#"include(":app")"#);
            mock.add_file(
                "app/build.gradle.kts",
                r#"
                plugins { id("com.android.application") }
                android {
                    namespace = "com.example.project"
                    defaultConfig { applicationId = "com.example.project" }
                }
                "#,
            );
            mock.select_paths(&["/work/external-tool.apk"]);
            mock.answer_next_prompt(Some(&["cancel"]));

            mock.on_process("adb", |args, _| {
                if args == ["devices", "-l"] {
                    return Ok(ProcessOutput {
                        status: Some(0),
                        stdout: "List of devices attached\nemulator-5554 device model:Pixel_8\n"
                            .into(),
                        stderr: String::new(),
                    });
                }
                Ok(ProcessOutput {
                    status: Some(1),
                    stdout: "Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: Existing package com.external.tool signatures do not match]\n".into(),
                    stderr: String::new(),
                })
            });

            let inv = mock.invocation();
            let mut plugin = AndroidOToolkit::default();
            plugin
                .activate(&mock.context("owliao.android-otoolkit"))
                .expect("activate");
            let err = plugin
                .run_command("apk.install", &inv, None)
                .expect_err("cancel should abort");
            assert!(matches!(err, Error::Cancelled));
            assert!(
                !mock
                    .process_runs()
                    .iter()
                    .any(|r| r.args.iter().any(|a| a == "uninstall")),
                "cancel must never uninstall"
            );
        }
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

    #[test]
    fn version_catalog_providers_and_online_update_check_work_end_to_end() {
        use openidea_plugin::{HttpResponse, Severity};

        let mock = MockHost::install().with_capabilities(&[
            "project.read",
            "storage",
            "process:adb",
            "net:dl.google.com",
            "net:repo1.maven.org",
            "net:plugins.gradle.org",
        ]);
        mock.set_project_root(Some("/work/shop"));
        let toml_text = r#"[versions]
agp = "8.7.2"
coreKtx = "1.13.1"

[libraries]
androidx-core-ktx = { group = "androidx.core", name = "core-ktx", version.ref = "coreKtx" }

[plugins]
android-application = { id = "com.android.application", version.ref = "agp" }
"#;
        mock.add_file("gradle/libs.versions.toml", toml_text);
        let gradle_text =
            "plugins {\n    alias(libs.plugins.android.application)\n}\ndependencies {\n    implementation(libs.androidx.core.ktx)\n}\n";
        mock.add_file("app/build.gradle.kts", gradle_text);

        mock.on_fetch(|req| {
            if req.url.contains("androidx/core/core-ktx") {
                Ok(HttpResponse {
                    status: 200,
                    headers: vec![],
                    body: b"<metadata><versioning><versions><version>1.13.1</version><version>1.15.0</version><version>1.16.0-alpha01</version></versions></versioning></metadata>".to_vec(),
                })
            } else {
                Ok(HttpResponse {
                    status: 200,
                    headers: vec![],
                    body: b"<metadata><versioning><versions><version>8.7.2</version></versions></versioning></metadata>".to_vec(),
                })
            }
        });

        let inv = mock.invocation();
        let mut plugin = AndroidOToolkit::default();
        plugin
            .activate(&mock.context("owliao.android-otoolkit"))
            .expect("activate");

        // Non-gradle Kotlin file short-circuits cleanly
        let non_gradle = Document {
            path: "/work/shop/app/src/main/java/MainActivity.kt".into(),
            language: "kotlin".into(),
            version: 1,
            text: "val x = libs.androidx.core.ktx".into(),
        };
        assert!(plugin.definition(&non_gradle, Position::new(0, 12)).is_empty());

        // Definition & Hover & InlayHints on build.gradle.kts
        let gradle_doc = Document {
            path: "/work/shop/app/build.gradle.kts".into(),
            language: "kotlin".into(),
            version: 1,
            text: gradle_text.into(),
        };
        let defs = plugin.definition(&gradle_doc, Position::new(4, 24));
        assert_eq!(defs.len(), 1);
        assert!(defs[0].path.ends_with("gradle/libs.versions.toml"));
        assert_eq!(defs[0].range.start.line, 5);

        let hover = plugin
            .hover(&gradle_doc, Position::new(4, 24))
            .expect("hover on libs.androidx.core.ktx");
        assert!(hover.markdown.contains("androidx.core:core-ktx:1.13.1"));

        let hints = plugin.inlay_hints(
            &gradle_doc,
            Range::new(Position::new(0, 0), Position::new(10, 0)),
        );
        assert!(hints.iter().any(|h| h.label.contains("1.13.1")));
        assert!(hints.iter().any(|h| h.label.contains("8.7.2")));

        // Completion on `libs.androidx.` (already has closing `)`) -> segment-aligned `core.ktx` without duplicate `)`
        let comp_doc = Document {
            path: "/work/shop/app/build.gradle.kts".into(),
            language: "kotlin".into(),
            version: 2,
            text: "implementation(libs.androidx.)".into(),
        };
        let items = plugin.completion(&comp_doc, Position::new(0, 29), Some("."));
        assert!(items.iter().any(|i| i.label == "core.ktx" && i.insert_text == "core.ktx"));

        // Completion on `implementation(libs.` without closing `)` auto-appends `)`
        let comp_open = Document {
            path: "/work/shop/app/build.gradle.kts".into(),
            language: "kotlin".into(),
            version: 3,
            text: "dependencies {\n    implementation(libs.\n}".into(),
        };
        let items_open = plugin.completion(&comp_open, Position::new(1, 24), Some("."));
        assert!(items_open
            .iter()
            .any(|i| i.label == "androidx.core.ktx" && i.insert_text == "androidx.core.ktx)"));

        // Gradle DSL keyword completion inside `dependencies { ... }` suggests `implementation($1)$0`
        let comp_dsl = Document {
            path: "/work/shop/app/build.gradle.kts".into(),
            language: "kotlin".into(),
            version: 4,
            text: "dependencies {\n    imp\n}".into(),
        };
        let items_dsl = plugin.completion(&comp_dsl, Position::new(1, 7), None);
        assert!(items_dsl
            .iter()
            .any(|i| i.label == "implementation" && i.snippet && i.insert_text == "implementation($1)$0"));

        // On-demand online check fetches updates, publishes Hint diagnostic, and enriches Hover/InlayHints
        let msg = plugin
            .run_command("catalog.check-updates", &inv, None)
            .expect("check-updates")
            .expect("some");
        assert!(msg.contains("1 update(s)"));

        let diags = mock.diagnostics();
        let toml_diags = diags
            .get("/work/shop/gradle/libs.versions.toml")
            .expect("toml diagnostics");
        assert!(toml_diags.len() >= 2);
        assert!(toml_diags.iter().all(|d| d.severity == Severity::Info));
        assert!(toml_diags.iter().any(|d| d.message.contains("1.15.0")));

        let hover_after = plugin
            .hover(&gradle_doc, Position::new(4, 24))
            .expect("hover after check");
        assert!(hover_after.markdown.contains("1.15.0"));

        let toml_doc = Document {
            path: "/work/shop/gradle/libs.versions.toml".into(),
            language: "toml".into(),
            version: 1,
            text: toml_text.into(),
        };
        let toml_hints = plugin.inlay_hints(
            &toml_doc,
            Range::new(Position::new(0, 0), Position::new(12, 0)),
        );
        assert!(toml_hints.iter().any(|h| h.label.contains("↑ 1.15.0")));
        assert!(toml_hints.iter().any(|h| h.label.contains("= 1.13.1 ↑ 1.15.0")));
    }

    #[test]
    fn version_catalog_auto_check_code_lens_quick_fix_and_apply_update_work() {
        use openidea_plugin::{HttpResponse, Severity};

        let mock = MockHost::install().with_capabilities(&[
            "project.read",
            "project.write",
            "events",
            "storage",
            "process:adb",
            "net:dl.google.com",
            "net:repo1.maven.org",
            "net:plugins.gradle.org",
        ]);
        mock.set_project_root(Some("/work/shop"));
        let toml_text = r#"[versions]
coreKtx = "1.13.1"

[libraries]
androidx-core-ktx = { group = "androidx.core", name = "core-ktx", version.ref = "coreKtx" }
okhttp = "com.squareup.okhttp3:okhttp:4.11.0"
"#;
        mock.add_file("gradle/libs.versions.toml", toml_text);
        let gradle_text = "dependencies {\n    implementation(libs.androidx.core.ktx)\n    implementation(libs.okhttp)\n}\n";
        mock.add_file("app/build.gradle.kts", gradle_text);

        mock.on_fetch(|req| {
            if req.url.contains("androidx/core/core-ktx") {
                Ok(HttpResponse {
                    status: 200,
                    headers: vec![],
                    body: b"<metadata><versioning><versions><version>1.13.1</version><version>1.15.0</version></versions></versioning></metadata>".to_vec(),
                })
            } else {
                Ok(HttpResponse {
                    status: 200,
                    headers: vec![],
                    body: b"<metadata><versioning><versions><version>4.11.0</version><version>4.12.0</version></versions></versioning></metadata>".to_vec(),
                })
            }
        });

        let inv = mock.invocation();
        let mut plugin = AndroidOToolkit::default();
        plugin
            .activate(&mock.context("owliao.android-otoolkit"))
            .expect("activate");

        let toml_doc = Document {
            path: "/work/shop/gradle/libs.versions.toml".into(),
            language: "toml".into(),
            version: 1,
            text: toml_text.into(),
        };
        let gradle_doc = Document {
            path: "/work/shop/app/build.gradle.kts".into(),
            language: "kotlin".into(),
            version: 1,
            text: gradle_text.into(),
        };

        // Before auto-check, line 0 of libs.versions.toml offers a 1-click refresh CodeLens.
        let initial_lenses = plugin.code_lenses(&toml_doc);
        assert_eq!(initial_lenses.len(), 1);
        assert_eq!(initial_lenses[0].command, "catalog.check-updates");
        assert_eq!(initial_lenses[0].argument.as_deref(), Some("silent"));

        // Opening build.gradle.kts triggers silent auto-discovery (no report tab opened).
        plugin.handle_events(&[Event::FileOpened("/work/shop/app/build.gradle.kts".into())], &inv);

        // Info diagnostics are published for BOTH libs.versions.toml and build.gradle.kts
        // so OpenIDEA hover tooltips show clickable Quick Fix links on every dependency.
        let diags = mock.diagnostics();
        let gradle_diags = diags
            .get("/work/shop/app/build.gradle.kts")
            .expect("gradle diagnostics");
        assert_eq!(gradle_diags.len(), 2);
        assert!(gradle_diags.iter().all(|d| d.severity == Severity::Info));

        // CodeLenses appear on every outdated dependency in both Gradle and TOML.
        let gradle_lenses = plugin.code_lenses(&gradle_doc);
        assert_eq!(gradle_lenses.len(), 2);
        assert!(gradle_lenses.iter().any(|l| l.title == "↑ Update to 1.15.0"));
        assert!(gradle_lenses.iter().any(|l| l.title == "↑ Update to 4.12.0"));

        let toml_lenses = plugin.code_lenses(&toml_doc);
        assert!(toml_lenses.iter().any(|l| l.title.contains("1.15.0")));
        assert!(toml_lenses.iter().any(|l| l.title.contains("4.12.0")));

        // Preferred Quick Fix CodeAction works on build.gradle.kts line 1 (libs.androidx.core.ktx)
        let actions = plugin.code_actions(
            &gradle_doc,
            Range::new(Position::new(1, 19), Position::new(1, 41)),
        );
        assert_eq!(actions.len(), 1);
        assert!(actions[0].preferred);
        assert_eq!(actions[0].kind.as_deref(), Some("quickfix"));
        assert_eq!(actions[0].edits[0].0, "/work/shop/gradle/libs.versions.toml");
        assert_eq!(actions[0].edits[0].1[0].text, "1.15.0");

        // Clicking the CodeLens for core-ktx updates `coreKtx = "1.13.1"` -> `"1.15.0"` in-place.
        let core_lens = gradle_lenses
            .iter()
            .find(|l| l.title == "↑ Update to 1.15.0")
            .expect("core-ktx lens");
        let msg = plugin
            .run_command(&core_lens.command, &inv, core_lens.argument.as_deref())
            .expect("apply update coreKtx")
            .expect("some");
        assert!(msg.contains("1.15.0"));

        // Clicking the CodeLens for inline okhttp updates `"com.squareup.okhttp3:okhttp:4.11.0"` -> `:4.12.0"`.
        let okhttp_lens = gradle_lenses
            .iter()
            .find(|l| l.title == "↑ Update to 4.12.0")
            .expect("okhttp lens");
        let msg2 = plugin
            .run_command(&okhttp_lens.command, &inv, okhttp_lens.argument.as_deref())
            .expect("apply update okhttp")
            .expect("some");
        assert!(msg2.contains("4.12.0"));

        let updated_toml = inv
            .project()
            .expect("project")
            .read_file("gradle/libs.versions.toml")
            .expect("read updated toml");
        assert!(updated_toml.contains(r#"coreKtx = "1.15.0""#));
        assert!(updated_toml.contains(r#"okhttp = "com.squareup.okhttp3:okhttp:4.12.0""#));

        // After applying both updates, Gradle lenses are completely cleared.
        assert!(plugin.code_lenses(&gradle_doc).is_empty());
    }

    #[test]
    fn version_catalog_update_check_degrades_gracefully_when_net_denied() {
        let mock =
            MockHost::install().with_capabilities(&["project.read", "storage", "process:adb"]);
        mock.set_project_root(Some("/work/shop"));
        mock.add_file(
            "gradle/libs.versions.toml",
            "[libraries]\nokhttp = \"com.squareup.okhttp3:okhttp:4.11.0\"\n",
        );

        let inv = mock.invocation();
        let mut plugin = AndroidOToolkit::default();
        plugin
            .activate(&mock.context("owliao.android-otoolkit"))
            .expect("activate");

        let msg = plugin
            .run_command("catalog.check-updates", &inv, None)
            .expect("graceful degradation")
            .expect("some");
        assert!(msg.contains("0 update(s)"));
    }

    #[test]
    fn android_resources_navigation_hover_inlay_completion_and_colors_work() {
        let mock =
            MockHost::install().with_capabilities(&["project.read", "storage", "process:adb"]);
        mock.set_project_root(Some("/work/shop"));
        mock.add_file(
            "app/src/main/res/values/strings.xml",
            r#"<resources>
    <string name="app_name">Shop Demo</string>
</resources>
"#,
        );
        mock.add_file(
            "app/src/main/res/values-zh-rCN/strings.xml",
            r#"<resources>
    <string name="app_name">商店示例</string>
</resources>
"#,
        );
        mock.add_file(
            "app/src/main/res/values/colors.xml",
            r#"<resources>
    <color name="purple_500">#FF6200EE</color>
    <color name="brand_primary">@color/purple_500</color>
</resources>
"#,
        );
        mock.add_file(
            "app/src/main/res/drawable/ic_logo.xml",
            r#"<vector xmlns:android="http://schemas.android.com/apk/res/android" android:width="24dp" android:height="24dp" android:viewportWidth="24" android:viewportHeight="24"/>"#,
        );
        mock.add_file(
            "app/src/main/res/layout/activity_main.xml",
            r#"<LinearLayout xmlns:android="http://schemas.android.com/apk/res/android">
    <TextView android:id="@+id/tv_title" android:text="@string/app_name" android:textColor="@color/brand_primary" />
</LinearLayout>
"#,
        );

        let mut plugin = AndroidOToolkit::default();
        plugin
            .activate(&mock.context("owliao.android-otoolkit"))
            .expect("activate");

        let kt_text = "class MainActivity {\n    val t = R.string.app_name\n    val c = R.color.brand_primary\n    val i = R.id.tv_title\n    val d = R.drawable.ic_logo\n    val compose = Color(0xFF4C8BF5)\n}\n";
        let kt_doc = Document {
            path: "/work/shop/app/src/main/java/com/shop/MainActivity.kt".into(),
            language: "kotlin".into(),
            version: 1,
            text: kt_text.into(),
        };

        // Definition on R.string.app_name returns both default and zh-rCN (default first)
        let str_defs = plugin.definition(&kt_doc, Position::new(1, 20));
        assert_eq!(str_defs.len(), 2);
        assert!(str_defs[0].path.ends_with("values/strings.xml"));
        assert!(str_defs[1].path.ends_with("values-zh-rCN/strings.xml"));

        // Definition on R.id.tv_title jumps into layout/activity_main.xml line 1
        let id_defs = plugin.definition(&kt_doc, Position::new(3, 18));
        assert_eq!(id_defs.len(), 1);
        assert!(id_defs[0].path.ends_with("layout/activity_main.xml"));
        assert_eq!(id_defs[0].range.start.line, 1);

        // Definition on R.drawable.ic_logo jumps to drawable/ic_logo.xml
        let draw_defs = plugin.definition(&kt_doc, Position::new(4, 24));
        assert_eq!(draw_defs.len(), 1);
        assert!(draw_defs[0].path.ends_with("drawable/ic_logo.xml"));

        // Hover on R.string.app_name shows multi-locale table
        let str_hover = plugin
            .hover(&kt_doc, Position::new(1, 20))
            .expect("string hover");
        assert!(str_hover.markdown.contains("Shop Demo"));
        assert!(str_hover.markdown.contains("商店示例"));

        // Hover on R.color.brand_primary shows alias chain & resolved hex
        let color_hover = plugin
            .hover(&kt_doc, Position::new(2, 20))
            .expect("color hover");
        assert!(color_hover.markdown.contains("#6200EE"));
        assert!(color_hover.markdown.contains("@color/purple_500"));

        // Inlay hints show string preview and resolved hex color
        let hints = plugin.inlay_hints(
            &kt_doc,
            Range::new(Position::new(0, 0), Position::new(10, 0)),
        );
        assert!(hints.iter().any(|h| h.label.contains("\"Shop Demo\"")));
        assert!(hints.iter().any(|h| h.label.contains("#6200EE")));

        // Completion on R.string.app and XML @color/br
        let kt_comp_doc = Document {
            path: "/work/shop/app/src/main/java/com/shop/MainActivity.kt".into(),
            language: "kotlin".into(),
            version: 2,
            text: "val x = R.string.app".into(),
        };
        let kt_items = plugin.completion(&kt_comp_doc, Position::new(0, 20), None);
        assert!(kt_items.iter().any(|i| i.label == "app_name"));

        let xml_comp_doc = Document {
            path: "/work/shop/app/src/main/res/layout/activity_main.xml".into(),
            language: "xml".into(),
            version: 2,
            text: r#"<View android:background="@color/br" />"#.into(),
        };
        let xml_items = plugin.completion(&xml_comp_doc, Position::new(0, 35), None);
        assert!(xml_items.iter().any(|i| i.label == "brand_primary"));

        // Gutter colors in Kotlin: R.color.brand_primary (read-only) + Color(0xFF4C8BF5) (editable)
        let kt_colors = plugin.colors(&kt_doc);
        assert_eq!(kt_colors.len(), 2);
        let r_color = kt_colors
            .iter()
            .find(|c| c.range.start.line == 2)
            .expect("R.color swatch");
        assert!(plugin.color_presentations(&kt_doc, r_color.clone()).is_empty());

        let compose_color = kt_colors
            .iter()
            .find(|c| c.range.start.line == 5)
            .expect("Compose Color swatch");
        let pres = plugin.color_presentations(&kt_doc, compose_color.clone());
        assert_eq!(pres, vec!["0xFF4C8BF5"]);

        // Gutter colors in colors.xml: #FF6200EE (editable) + @color/purple_500 (read-only)
        let colors_xml_doc = Document {
            path: "/work/shop/app/src/main/res/values/colors.xml".into(),
            language: "xml".into(),
            version: 1,
            text: "<resources>\n    <color name=\"purple_500\">#FF6200EE</color>\n    <color name=\"brand_primary\">@color/purple_500</color>\n</resources>\n".into(),
        };
        let xml_colors = plugin.colors(&colors_xml_doc);
        assert_eq!(xml_colors.len(), 2);
        let hex_color = xml_colors
            .iter()
            .find(|c| c.range.start.line == 1)
            .expect("hex swatch");
        assert_eq!(
            plugin.color_presentations(&colors_xml_doc, hex_color.clone()),
            vec!["#FF6200EE"]
        );
        let alias_color = xml_colors
            .iter()
            .find(|c| c.range.start.line == 2)
            .expect("alias swatch");
        assert!(plugin.color_presentations(&colors_xml_doc, alias_color.clone()).is_empty());
    }

    #[test]
    fn device_file_explorer_browses_standard_and_sandbox_and_runs_file_ops() {
        let mock =
            MockHost::install().with_capabilities(&["project.read", "storage", "process:adb"]);
        mock.set_project_root(Some("/work/demo"));
        mock.add_file("settings.gradle.kts", "include(\":app\")\n");
        mock.add_file(
            "app/build.gradle.kts",
            "plugins { id(\"com.android.application\") }\nandroid { applicationId = \"com.owliao.demo\" }\n",
        );

        mock.on_process("adb", |args, _| {
            if args == ["devices", "-l"] {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "List of devices attached\nemulator-5554 device model:Pixel_8\n".into(),
                    stderr: String::new(),
                });
            }
            if args.get(2).map(String::as_str) == Some("shell") {
                let cmd = args.get(3).map(String::as_str).unwrap_or("");
                if cmd.starts_with("getprop") {
                    return Ok(ProcessOutput {
                        status: Some(0),
                        stdout: "14\n".into(),
                        stderr: String::new(),
                    });
                }
                if cmd.starts_with("ls -la") {
                    return Ok(ProcessOutput {
                        status: Some(0),
                        stdout: "total 8\ndrwxrwx--- 2 root sdcard_rw 4096 2026-11-30 12:00 Download\n-rw-rw---- 1 root sdcard_rw 256 2026-11-30 12:01 notes.txt\n".into(),
                        stderr: String::new(),
                    });
                }
                if cmd.starts_with("run-as com.owliao.demo ls -la") {
                    return Ok(ProcessOutput {
                        status: Some(0),
                        stdout: "total 4\n-rw-rw---- 1 u0_a1 u0_a1 120 2026-11-30 12:02 prefs.xml\n"
                            .into(),
                        stderr: String::new(),
                    });
                }
                if cmd.starts_with("run-as com.owliao.demo cat") {
                    return Ok(ProcessOutput {
                        status: Some(0),
                        stdout: "<map><string name=\"k\">v</string></map>".into(),
                        stderr: String::new(),
                    });
                }
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: String::new(),
                    stderr: String::new(),
                });
            }
            Ok(ProcessOutput {
                status: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            })
        });

        let inv = mock.invocation();
        let mut plugin = AndroidOToolkit::default();
        plugin
            .activate(&mock.context("owliao.android-otoolkit"))
            .expect("activate");

        // 1. Open Device File Explorer via command
        let opened = plugin
            .run_command("device.files", &inv, None)
            .expect("device.files")
            .expect("some");
        assert!(opened.contains("Device Files"));

        // 2. WebView Ready triggers listing of /sdcard
        plugin
            .handle(VIEW_FILES, ViewEvent::Message(r#"{"type":"ready"}"#.into()), &inv)
            .expect("ready");
        assert!(mock.process_runs().iter().any(|r| {
            r.args
                .get(3)
                .is_some_and(|c| c.contains("ls -la '/sdcard'/"))
        }));

        // 3. Navigate to App Sandbox (`run-as`) & open XML file
        plugin
            .handle(
                VIEW_FILES,
                ViewEvent::Message(
                    r#"{"type":"navigate","mode":{"kind":"sandbox","package":"com.owliao.demo"},"path":"shared_prefs"}"#
                        .into(),
                ),
                &inv,
            )
            .expect("navigate sandbox");
        plugin
            .handle(
                VIEW_FILES,
                ViewEvent::Message(r#"{"type":"openFile","path":"shared_prefs/prefs.xml"}"#.into()),
                &inv,
            )
            .expect("open sandbox xml");
        assert!(mock.process_runs().iter().any(|r| {
            r.args
                .get(3)
                .is_some_and(|c| c.contains("run-as com.owliao.demo cat 'shared_prefs/prefs.xml'"))
        }));

        // 4. Upload to sandbox pushes to /data/local/tmp relay, copies via run-as, and cleans up relay
        mock.answer_next_prompt(Some(&["/tmp/local_upload.json"]));
        plugin
            .handle(
                VIEW_FILES,
                ViewEvent::Message(r#"{"type":"uploadFile"}"#.into()),
                &inv,
            )
            .expect("upload sandbox");
        let runs = mock.process_runs();
        assert!(runs.iter().any(|r| r.args.get(2).map(String::as_str) == Some("push")));
        assert!(runs.iter().any(|r| {
            r.args
                .get(3)
                .is_some_and(|c| c.contains("run-as com.owliao.demo cp"))
        }));
        assert!(runs.iter().any(|r| {
            r.args
                .get(3)
                .is_some_and(|c| c.starts_with("rm -f '/data/local/tmp/oi_push_"))
        }));

        // 5. Create folder & confirm-gated Delete inside sandbox
        mock.answer_next_prompt(Some(&["exports"]));
        plugin
            .handle(
                VIEW_FILES,
                ViewEvent::Message(r#"{"type":"createFolder"}"#.into()),
                &inv,
            )
            .expect("mkdir");
        assert!(mock.process_runs().iter().any(|r| {
            r.args
                .get(3)
                .is_some_and(|c| c.contains("run-as com.owliao.demo mkdir -p 'shared_prefs/exports'"))
        }));

        mock.answer_next_prompt(Some(&["yes"]));
        plugin
            .handle(
                VIEW_FILES,
                ViewEvent::Message(
                    r#"{"type":"deleteEntry","path":"shared_prefs/prefs.xml","name":"prefs.xml"}"#
                        .into(),
                ),
                &inv,
            )
            .expect("delete");
        assert!(mock.process_runs().iter().any(|r| {
            r.args
                .get(3)
                .is_some_and(|c| c.contains("run-as com.owliao.demo rm -rf 'shared_prefs/prefs.xml'"))
        }));
    }

    #[test]
    fn apk_analyzer_webview_install_message_installs_open_apk() {
        let mock =
            MockHost::install().with_capabilities(&["project.read", "storage", "process:adb"]);
        mock.set_project_root(Some("/work/demo"));
        mock.open_editor(
            "/work/demo/app/build/outputs/apk/debug/app-debug.apk",
            "binary",
            "",
            &[],
        );
        mock.on_process("adb", |args, _| {
            if args == ["devices", "-l"] {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "List of devices attached\nemulator-5554 device model:Pixel_8\n".into(),
                    stderr: String::new(),
                });
            }
            if args.get(2).map(String::as_str) == Some("install") {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "Performing Streamed Install\nSuccess\n".into(),
                    stderr: String::new(),
                });
            }
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "14\n".into(),
                stderr: String::new(),
            })
        });

        let inv = mock.invocation();
        let mut plugin = AndroidOToolkit::default();
        plugin
            .activate(&mock.context("owliao.android-otoolkit"))
            .expect("activate");

        plugin
            .handle(
                VIEW_APK_ANALYZER,
                ViewEvent::Message(r#"{"type":"installApk"}"#.into()),
                &inv,
            )
            .expect("installApk message");
        assert!(mock.process_runs().iter().any(|r| {
            r.args.get(2).map(String::as_str) == Some("install")
                && r.args.iter().any(|a| a.ends_with("app-debug.apk"))
        }));
    }

    #[test]
    fn status_bar_syncs_active_device_and_switches_directly_from_dropdown_menu() {
        let mock = MockHost::install().with_capabilities(&["project.read", "storage", "process:adb"]);
        mock.set_project_root(Some("/work/status-demo"));
        mock.on_process("adb", |args, _| {
            if args == ["devices", "-l"] {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "List of devices attached\nR58M1234 device model:Pixel_8\nemulator-5554 device model:sdk_gphone64_arm64\n".into(),
                    stderr: String::new(),
                });
            }
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "14\n".into(),
                stderr: String::new(),
            })
        });

        let inv = mock.invocation();
        let mut plugin = AndroidOToolkit::default();
        plugin
            .activate(&mock.context("owliao.android-otoolkit"))
            .expect("activate");

        // On cold activation before ADB runs, status bar is immediately registered with dropdown menu.
        let initial = mock
            .status_items()
            .get(STATUS_DEVICE_ID)
            .cloned()
            .expect("initial status item");
        assert!(initial.text.contains("Click to detect"));
        assert!(!mock.status_menu(STATUS_DEVICE_ID).is_empty());

        // Refreshing with 2 online devices lists both in dropdown menu and prompts selection.
        plugin
            .run_command("devices.refresh", &inv, None)
            .expect("refresh");
        let after_refresh = mock
            .status_items()
            .get(STATUS_DEVICE_ID)
            .cloned()
            .expect("after refresh");
        assert!(after_refresh.text.contains("2 Device(s)"));

        let menu = mock.status_menu(STATUS_DEVICE_ID);
        assert!(menu.iter().any(|e| matches!(
            e,
            StatusMenuEntry::Action { command, argument: Some(arg), .. }
            if command == "devices.select" && arg == "R58M1234"
        )));
        assert!(menu.iter().any(|e| matches!(
            e,
            StatusMenuEntry::Action { command, argument: Some(arg), .. }
            if command == "devices.select" && arg == "emulator-5554"
        )));

        // Clicking a device directly in the Status Bar dropdown passes its serial as `arg`.
        let msg = plugin
            .run_command("devices.select", &inv, Some("R58M1234"))
            .expect("direct select")
            .expect("msg");
        assert!(msg.contains("R58M1234"));
        let active_item = mock
            .status_items()
            .get(STATUS_DEVICE_ID)
            .cloned()
            .expect("active status item");
        assert_eq!(active_item.text, "📱 Pixel 8 · USB");

        // Clicking the other device switches cleanly to Emulator.
        plugin
            .run_command("devices.select", &inv, Some("emulator-5554"))
            .expect("switch to emulator");
        let emu_item = mock
            .status_items()
            .get(STATUS_DEVICE_ID)
            .cloned()
            .expect("emu status item");
        assert_eq!(emu_item.text, "📱 sdk gphone64 arm64 · Emulator");
    }

    #[test]
    fn main_toolbar_device_selector_handles_pick_and_empty_device_fallback() {
        let mock = MockHost::install().with_capabilities(&["project.read", "storage", "process:adb"]);
        mock.set_project_root(Some("/work/toolbar-demo"));
        mock.on_process("adb", |args, _| {
            if args == ["devices", "-l"] {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "List of devices attached\n".into(),
                    stderr: String::new(),
                });
            }
            Ok(ProcessOutput {
                status: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            })
        });

        let inv = mock.invocation();
        let mut plugin = AndroidOToolkit::default();
        plugin
            .activate(&mock.context("owliao.android-otoolkit"))
            .expect("activate");

        // When 0 devices are connected, clicking mainToolbar `devices.select` still opens Quick Pick
        // offering Refresh / Launch AVD / Wi-Fi instead of erroring out.
        mock.answer_next_prompt(Some(&["__refresh__"]));
        let out = plugin
            .run_command("devices.select", &inv, None)
            .expect("toolbar select fallback")
            .expect("summary");
        assert!(out.contains("0 device(s)"));
        let item = mock
            .status_items()
            .get(STATUS_DEVICE_ID)
            .cloned()
            .expect("status item");
        assert_eq!(item.text, "📱 No Android Device");
    }

    #[test]
    fn file_opened_auto_detects_connected_device_for_status_bar_and_truncates_long_names() {
        let mock = MockHost::install().with_capabilities(&["project.read", "storage", "process:adb"]);
        mock.set_project_root(Some("/work/auto-detect"));
        mock.add_file("settings.gradle.kts", "include(\":app\")\n");
        mock.add_file(
            "app/build.gradle.kts",
            "plugins { id(\"com.android.application\") }\nandroid { namespace = \"com.demo\" }\n",
        );
        mock.on_process("adb", |args, _| {
            if args == ["devices", "-l"] {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "List of devices attached\n192.168.1.50:5555 device model:Pixel_9_Pro_XL\n".into(),
                    stderr: String::new(),
                });
            }
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "15\n".into(),
                stderr: String::new(),
            })
        });

        let inv = mock.invocation();
        let mut plugin = AndroidOToolkit::default();
        plugin
            .activate(&mock.context("owliao.android-otoolkit"))
            .expect("activate");

        plugin.handle_events(
            &[Event::FileOpened("/work/auto-detect/app/build.gradle.kts".into())],
            &inv,
        );
        let item = mock
            .status_items()
            .get(STATUS_DEVICE_ID)
            .cloned()
            .expect("auto-detected status item");
        assert_eq!(item.text, "📱 Pixel 9 Pro XL · Wi-Fi");

        // Verify UTF-8 byte cap <= 128 bytes for very long model names.
        let long_model = "超长设备名称".repeat(20);
        let long_dev = Device {
            serial: "USB123".into(),
            state: DeviceState::Device,
            transport: DeviceTransport::Usb,
            model: Some(long_model),
            product: None,
            device_name: None,
            transport_id: None,
            android_version: None,
        };
        let (capped, _) = build_device_status_bar(true, None, &[long_dev], Some("USB123"));
        assert!(capped.text.len() <= 128);
        assert!(capped.text.ends_with('…'));
    }

    #[test]
    fn devices_dashboard_webview_hydrates_switches_devices_and_dispatches_actions() {
        let mock = MockHost::install().with_capabilities(&["project.read", "storage", "process:adb"]);
        mock.set_project_root(Some("/work/dashboard-demo"));
        mock.add_file("settings.gradle.kts", "include(\":app\")\n");
        mock.add_file(
            "app/build.gradle.kts",
            "plugins { id(\"com.android.application\") }\nandroid { namespace = \"com.demo.ui\"\n defaultConfig { applicationId = \"com.demo.ui\" } }\n",
        );
        mock.add_file(
            "app/src/main/AndroidManifest.xml",
            r#"<manifest package="com.demo.ui"><application><activity android:name=".MainActivity"><intent-filter><action android:name="android.intent.action.MAIN"/><category android:name="android.intent.category.LAUNCHER"/></intent-filter></activity></application></manifest>"#,
        );
        mock.on_process("adb", |args, _| {
            if args == ["devices", "-l"] {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "List of devices attached\nUSB-01 device model:Pixel_8\n192.168.1.9:5555 device model:Pixel_9\n".into(),
                    stderr: String::new(),
                });
            }
            if args.iter().any(|a| a == "am") {
                return Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "Starting: Intent { cmp=com.demo.ui/.MainActivity }\n".into(),
                    stderr: String::new(),
                });
            }
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "15\n".into(),
                stderr: String::new(),
            })
        });

        let inv = mock.invocation();
        let mut plugin = AndroidOToolkit::default();
        plugin
            .activate(&mock.context("owliao.android-otoolkit"))
            .expect("activate");

        // 1. WebView Ready triggers auto-refresh and posts DevicesHostToWebMsg::State
        plugin
            .handle(VIEW_DEVICES, ViewEvent::Message(r#"{"type":"ready"}"#.into()), &inv)
            .expect("ready");
        let last_state: DevicesHostToWebMsg = mock
            .view_messages()
            .into_iter()
            .filter(|(v, _)| v == VIEW_DEVICES)
            .filter_map(|(_, raw)| serde_json::from_str::<DevicesHostToWebMsg>(&raw).ok())
            .next_back()
            .expect("dashboard state message");
        match last_state {
            DevicesHostToWebMsg::State {
                devices_loaded,
                devices,
                app,
                ..
            } => {
                assert!(devices_loaded);
                assert_eq!(devices.len(), 2);
                assert_eq!(app.as_ref().map(|a| a.application_id.as_str()), Some("com.demo.ui"));
            }
            other => panic!("expected State, got {other:?}"),
        }

        // 2. Selecting a device card updates active serial in both dashboard and status bar
        plugin
            .handle(
                VIEW_DEVICES,
                ViewEvent::Message(r#"{"type":"selectDevice","serial":"192.168.1.9:5555"}"#.into()),
                &inv,
            )
            .expect("select device");
        assert_eq!(
            plugin.state.active_device_serial.as_deref(),
            Some("192.168.1.9:5555")
        );
        assert_eq!(
            mock.status_items().get(STATUS_DEVICE_ID).map(|s| s.text.as_str()),
            Some("📱 Pixel 9 · Wi-Fi")
        );

        // 3. Clicking Start App tile dispatches adb am start cleanly
        plugin
            .handle(
                VIEW_DEVICES,
                ViewEvent::Message(r#"{"type":"appAction","action":"start"}"#.into()),
                &inv,
            )
            .expect("start app");
        assert!(mock.process_runs().iter().any(|r| r.args.iter().any(|a| a == "am")));

        // 4. Setup guide openUrl allows official download pages and rejects untrusted URLs
        plugin
            .handle(
                VIEW_DEVICES,
                ViewEvent::Message(
                    r#"{"type":"openUrl","url":"https://github.com/Genymobile/scrcpy/releases"}"#
                        .into(),
                ),
                &inv,
            )
            .expect("allowed url");
        plugin
            .handle(
                VIEW_DEVICES,
                ViewEvent::Message(r#"{"type":"openUrl","url":"https://evil.example.com"}"#.into()),
                &inv,
            )
            .expect("blocked url handled as notice");
        let last_notice: DevicesHostToWebMsg = mock
            .view_messages()
            .into_iter()
            .filter(|(v, _)| v == VIEW_DEVICES)
            .filter_map(|(_, raw)| serde_json::from_str::<DevicesHostToWebMsg>(&raw).ok())
            .next_back()
            .expect("notice");
        assert!(matches!(
            last_notice,
            DevicesHostToWebMsg::Notice { ref level, ref message, .. }
            if level == "error" && message.contains("non-allowlisted")
        ));
        assert_eq!(infer_setup_tool_from_error("scrcpy not found"), Some("scrcpy".into()));
        assert_eq!(infer_setup_tool_from_error("no program was confirmed for adb"), Some("adb".into()));
    }
}
