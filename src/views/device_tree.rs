use std::collections::HashSet;

use openidea_plugin::views::{Body, Button, TreeItem, View};

use crate::error::OToolkitError;
use crate::models::{Device, DeviceState, DeviceTransport};

/// Toolbar button IDs for `android.devices`.
pub const BTN_REFRESH: &str = "btn:refresh";
pub const BTN_WIFI: &str = "btn:wifi";
pub const BTN_QUICK_MENU: &str = "btn:quick_menu";
pub const BTN_LOGCAT: &str = "btn:logcat";

/// Top-level section tree keys.
pub const SECTION_ENV_WARNING: &str = "section:env_warning";
pub const SECTION_DEVICES: &str = "section:devices";
pub const SECTION_APP: &str = "section:app";
pub const SECTION_RECENT: &str = "section:recent";

/// Non-action placeholder keys.
pub const HINT_LOAD_DEVICES: &str = "hint:load_devices";
pub const HINT_NO_DEVICES: &str = "hint:no_devices";
pub const HINT_NO_RECENT: &str = "hint:no_recent";
/// Device section action to launch an Android Virtual Device (AVD).
pub const ACT_LAUNCH_EMULATOR: &str = "act:launch_emulator";

/// Per-device child action identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceActionKind {
    Activate,
    Scrcpy,
    LogcatApp,
    LogcatAll,
    Shell,
    Screenshot,
    Files,
    WifiSwitch,
    WifiDisconnect,
    FixStatus,
}

impl DeviceActionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Activate => "activate",
            Self::Scrcpy => "scrcpy",
            Self::LogcatApp => "logcat_app",
            Self::LogcatAll => "logcat_all",
            Self::Shell => "shell",
            Self::Screenshot => "screenshot",
            Self::Files => "files",
            Self::WifiSwitch => "wifi_switch",
            Self::WifiDisconnect => "wifi_disconn",
            Self::FixStatus => "fix_status",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "activate" => Some(Self::Activate),
            "scrcpy" => Some(Self::Scrcpy),
            "logcat_app" => Some(Self::LogcatApp),
            "logcat_all" => Some(Self::LogcatAll),
            "shell" => Some(Self::Shell),
            "screenshot" => Some(Self::Screenshot),
            "files" => Some(Self::Files),
            "wifi_switch" => Some(Self::WifiSwitch),
            "wifi_disconn" => Some(Self::WifiDisconnect),
            "fix_status" => Some(Self::FixStatus),
            _ => None,
        }
    }
}

/// App section action identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppActionKind {
    SwitchTarget,
    BuildRun,
    Start,
    Restart,
    ClearRestart,
    Clear,
    Kill,
    Uninstall,
    Permissions,
    DeepLink,
    LayoutBounds,
    SandboxFiles,
}

impl AppActionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SwitchTarget => "switch_target",
            Self::BuildRun => "build_run",
            Self::Start => "start",
            Self::Restart => "restart",
            Self::ClearRestart => "clear_restart",
            Self::Clear => "clear",
            Self::Kill => "kill",
            Self::Uninstall => "uninstall",
            Self::Permissions => "permissions",
            Self::DeepLink => "deeplink",
            Self::LayoutBounds => "layout_bounds",
            Self::SandboxFiles => "sandbox_files",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "switch_target" => Some(Self::SwitchTarget),
            "build_run" => Some(Self::BuildRun),
            "start" => Some(Self::Start),
            "restart" => Some(Self::Restart),
            "clear_restart" => Some(Self::ClearRestart),
            "clear" => Some(Self::Clear),
            "kill" => Some(Self::Kill),
            "uninstall" => Some(Self::Uninstall),
            "permissions" => Some(Self::Permissions),
            "deeplink" => Some(Self::DeepLink),
            "layout_bounds" => Some(Self::LayoutBounds),
            "sandbox_files" => Some(Self::SandboxFiles),
            _ => None,
        }
    }
}

/// Parsed semantic action from a `Body::Tree` item activation key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeAction {
    EnvWarning,
    RefreshDevices,
    LaunchEmulator,
    SelectDevice(String),
    DeviceAction {
        serial: String,
        action: DeviceActionKind,
    },
    AppAction(AppActionKind),
    RecentWifi(usize),
    RecentDeepLink(usize),
}

/// Constructs `dev:<serial>`.
pub fn device_key(serial: &str) -> String {
    format!("dev:{serial}")
}

/// Constructs `dev_act:<serial>:<action>`.
pub fn device_action_key(serial: &str, action: DeviceActionKind) -> String {
    format!("dev_act:{serial}:{}", action.as_str())
}

/// Constructs `app_act:<action>`.
pub fn app_action_key(action: AppActionKind) -> String {
    format!("app_act:{}", action.as_str())
}

/// Constructs `recent_wifi:<index>`.
pub fn recent_wifi_key(index: usize) -> String {
    format!("recent_wifi:{index}")
}

/// Constructs `recent_link:<index>`.
pub fn recent_link_key(index: usize) -> String {
    format!("recent_link:{index}")
}

/// Parses any `android.devices` `TreeItem` key into a [`TreeAction`].
///
/// Uses `rsplit_once(':')` for `dev_act:<serial>:<action>` so Wi-Fi serials containing `:`
/// (such as `192.168.1.23:5555`) are decoded unambiguously.
pub fn parse_tree_key(key: &str) -> Option<TreeAction> {
    if key == SECTION_ENV_WARNING {
        return Some(TreeAction::EnvWarning);
    }
    if key == HINT_LOAD_DEVICES || key == HINT_NO_DEVICES {
        return Some(TreeAction::RefreshDevices);
    }
    if key == ACT_LAUNCH_EMULATOR {
        return Some(TreeAction::LaunchEmulator);
    }
    if let Some(serial) = key.strip_prefix("dev:") {
        if !serial.is_empty() {
            return Some(TreeAction::SelectDevice(serial.to_owned()));
        }
        return None;
    }
    if let Some(rest) = key.strip_prefix("dev_act:") {
        let (serial, action_str) = rest.rsplit_once(':')?;
        if serial.is_empty() {
            return None;
        }
        let action = DeviceActionKind::parse(action_str)?;
        return Some(TreeAction::DeviceAction {
            serial: serial.to_owned(),
            action,
        });
    }
    if let Some(action_str) = key.strip_prefix("app_act:") {
        return AppActionKind::parse(action_str).map(TreeAction::AppAction);
    }
    if let Some(idx_str) = key.strip_prefix("recent_wifi:") {
        return idx_str.parse::<usize>().ok().map(TreeAction::RecentWifi);
    }
    if let Some(idx_str) = key.strip_prefix("recent_link:") {
        return idx_str.parse::<usize>().ok().map(TreeAction::RecentDeepLink);
    }
    None
}

/// Read-only summary of the resolved target application rendered in `section:app`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAppSummary {
    pub application_id: String,
    pub subtitle: String,
    pub launcher_short: Option<String>,
    pub permission_count: usize,
}

/// Pure in-memory snapshot consumed by [`render_device_tree`] (zero I/O, `< 5ms`).
pub struct DeviceTreeSnapshot<'a> {
    pub initialized: bool,
    pub devices_loaded: bool,
    pub env_error: Option<&'a OToolkitError>,
    pub devices: &'a [Device],
    pub active_serial: Option<&'a str>,
    pub app_summary: Option<&'a ResolvedAppSummary>,
    pub recent_wifi: &'a [String],
    pub recent_deep_links: &'a [String],
    pub expanded_nodes: &'a HashSet<String>,
    pub last_status: &'a str,
}

/// Renders the `android.devices` `Body::Tree` view strictly from in-memory state.
pub fn render_device_tree(snapshot: &DeviceTreeSnapshot<'_>) -> View {
    let mut items = Vec::new();

    // 1. Environment diagnostic card (only shown on error).
    if let Some(err) = snapshot.env_error {
        let detail = err.to_string();
        items.push(
            TreeItem::new(
                SECTION_ENV_WARNING,
                "⚠ ADB Unavailable — Click for Setup Guide & Retry",
            )
            .detail(&detail),
        );
    }

    // 2. Devices section.
    let devices_expanded = snapshot.expanded_nodes.contains(SECTION_DEVICES);
    let devices_label = format!("📱 Devices ({})", snapshot.devices.len());
    items.push(TreeItem::new(SECTION_DEVICES, &devices_label).expandable(devices_expanded));

    if devices_expanded {
        if snapshot.devices.is_empty() {
            if !snapshot.initialized || !snapshot.devices_loaded {
                items.push(
                    TreeItem::new(HINT_LOAD_DEVICES, "Click Refresh to scan ADB devices")
                        .parent(SECTION_DEVICES),
                );
            } else {
                items.push(
                    TreeItem::new(
                        HINT_NO_DEVICES,
                        "No devices found — Connect USB, pair Wi-Fi, or click Refresh",
                    )
                    .parent(SECTION_DEVICES),
                );
            }
        } else {
            for dev in snapshot.devices {
                push_device_subtree(&mut items, dev, snapshot.active_serial, snapshot.expanded_nodes);
            }
        }
        items.push(
            TreeItem::new(ACT_LAUNCH_EMULATOR, "▶ Launch AVD Emulator…")
                .parent(SECTION_DEVICES)
                .detail("Android Emulator"),
        );
    }

    // 3. Target App & ADB Idea actions section.
    let app_expanded = snapshot.expanded_nodes.contains(SECTION_APP);
    let (app_label, app_detail) = match snapshot.app_summary {
        Some(app) => (
            format!("📦 App: {}", app.application_id),
            Some(app.subtitle.as_str()),
        ),
        None => (
            "📦 App: Not Detected".to_owned(),
            Some("Configure Target Package / Activity"),
        ),
    };
    let mut app_section = TreeItem::new(SECTION_APP, &app_label).expandable(app_expanded);
    if let Some(detail) = app_detail
        && !detail.is_empty()
    {
        app_section = app_section.detail(detail);
    }
    items.push(app_section);

    if app_expanded {
        push_app_subtree(&mut items, snapshot.app_summary);
    }

    // 4. Recent Wi-Fi & Deep Links section.
    let recent_expanded = snapshot.expanded_nodes.contains(SECTION_RECENT);
    let recent_count = snapshot.recent_wifi.len() + snapshot.recent_deep_links.len();
    let recent_label = if recent_count > 0 {
        format!("🕘 Recent Wi-Fi & Deep Links ({recent_count})")
    } else {
        "🕘 Recent Wi-Fi & Deep Links".to_owned()
    };
    items.push(TreeItem::new(SECTION_RECENT, &recent_label).expandable(recent_expanded));

    if recent_expanded {
        if recent_count == 0 {
            items.push(
                TreeItem::new(HINT_NO_RECENT, "No recent Wi-Fi endpoints or Deep Links yet")
                    .parent(SECTION_RECENT),
            );
        } else {
            for (idx, endpoint) in snapshot.recent_wifi.iter().enumerate() {
                items.push(
                    TreeItem::new(&recent_wifi_key(idx), &format!("📶 Reconnect {endpoint}"))
                        .parent(SECTION_RECENT)
                        .detail("Wi-Fi ADB"),
                );
            }
            for (idx, uri) in snapshot.recent_deep_links.iter().enumerate() {
                items.push(
                    TreeItem::new(&recent_link_key(idx), &format!("🔗 {uri}"))
                        .parent(SECTION_RECENT)
                        .detail("Deep Link"),
                );
            }
        }
    }

    let mut view = View::new(Body::Tree(items))
        .button(Button::new(BTN_REFRESH, "Refresh").icon("refresh"))
        .button(Button::new(BTN_WIFI, "Wi-Fi").icon("add"))
        .button(Button::new(BTN_QUICK_MENU, "ADB Idea").icon("settings"))
        .button(Button::new(BTN_LOGCAT, "Logcat").icon("run"));

    if !snapshot.last_status.trim().is_empty() {
        view = view.status(snapshot.last_status.trim());
    }
    view
}

fn push_device_subtree(
    items: &mut Vec<TreeItem>,
    dev: &Device,
    active_serial: Option<&str>,
    expanded_nodes: &HashSet<String>,
) {
    let key = device_key(&dev.serial);
    let is_active = active_serial == Some(dev.serial.as_str());
    let is_expanded = expanded_nodes.contains(&key);

    let active_mark = if is_active { "★ " } else { "" };
    let os_part = match &dev.android_version {
        Some(ver) if !ver.trim().is_empty() => format!(" · Android {}", ver.trim()),
        _ => String::new(),
    };
    let label = format!("{active_mark}{}{os_part}", dev.display_name());
    let detail = format!(
        "{} · {} · {}",
        dev.transport_label(),
        dev.serial,
        device_state_label(&dev.state)
    );

    items.push(
        TreeItem::new(&key, &label)
            .parent(SECTION_DEVICES)
            .detail(&detail)
            .expandable(is_expanded),
    );

    if !is_expanded {
        return;
    }

    if !dev.state.is_online() {
        let hint_label = match &dev.state {
            DeviceState::Unauthorized => {
                "⚠ Unauthorized — Tap 'Always allow' on phone, then click to Refresh"
            }
            DeviceState::NoPermissions => {
                "⚠ No USB Permissions — Click for Linux android-udev-rules guide"
            }
            DeviceState::Offline => "⚠ Device Offline — Click to Reconnect / Refresh",
            DeviceState::Recovery => "ℹ Device in Recovery mode — Click to Refresh",
            DeviceState::Unknown(_) => "ℹ Device unavailable — Click to Refresh",
            DeviceState::Device => "",
        };
        items.push(
            TreeItem::new(
                &device_action_key(&dev.serial, DeviceActionKind::FixStatus),
                hint_label,
            )
            .parent(&key),
        );
        if matches!(dev.transport, DeviceTransport::Wifi { .. }) {
            items.push(
                TreeItem::new(
                    &device_action_key(&dev.serial, DeviceActionKind::WifiDisconnect),
                    "✕ Disconnect Wi-Fi",
                )
                .parent(&key),
            );
        }
        return;
    }

    if !is_active {
        items.push(
            TreeItem::new(
                &device_action_key(&dev.serial, DeviceActionKind::Activate),
                "✓ Set as Active Device",
            )
            .parent(&key),
        );
    }

    items.push(
        TreeItem::new(
            &device_action_key(&dev.serial, DeviceActionKind::Scrcpy),
            "▶ Launch Scrcpy",
        )
        .parent(&key),
    );
    items.push(
        TreeItem::new(
            &device_action_key(&dev.serial, DeviceActionKind::LogcatApp),
            "🪵 Logcat (Current App)",
        )
        .parent(&key),
    );
    items.push(
        TreeItem::new(
            &device_action_key(&dev.serial, DeviceActionKind::LogcatAll),
            "🪵 Logcat (All)",
        )
        .parent(&key),
    );
    items.push(
        TreeItem::new(
            &device_action_key(&dev.serial, DeviceActionKind::Shell),
            "💻 Open ADB Shell",
        )
        .parent(&key),
    );
    items.push(
        TreeItem::new(
            &device_action_key(&dev.serial, DeviceActionKind::Screenshot),
            "📷 Take Screenshot",
        )
        .parent(&key),
    );
    items.push(
        TreeItem::new(
            &device_action_key(&dev.serial, DeviceActionKind::Files),
            "📂 Browse Device Files",
        )
        .parent(&key),
    );

    match dev.transport {
        DeviceTransport::Usb => {
            items.push(
                TreeItem::new(
                    &device_action_key(&dev.serial, DeviceActionKind::WifiSwitch),
                    "📶 Switch to Wi-Fi (USB → tcpip:5555)",
                )
                .parent(&key),
            );
        }
        DeviceTransport::Wifi { .. } => {
            items.push(
                TreeItem::new(
                    &device_action_key(&dev.serial, DeviceActionKind::WifiDisconnect),
                    "✕ Disconnect Wi-Fi",
                )
                .parent(&key),
            );
        }
        DeviceTransport::Emulator => {}
    }
}

fn push_app_subtree(items: &mut Vec<TreeItem>, app_summary: Option<&ResolvedAppSummary>) {
    items.push(
        TreeItem::new(
            &app_action_key(AppActionKind::SwitchTarget),
            "⚙ Switch Module / Variant / Override Package…",
        )
        .parent(SECTION_APP),
    );
    items.push(
        TreeItem::new(
            &app_action_key(AppActionKind::BuildRun),
            "🔨 Build, Install & Run (Gradle)",
        )
        .parent(SECTION_APP),
    );

    let start_label = match app_summary.and_then(|s| s.launcher_short.as_deref()) {
        Some(act) => format!("▶ Start App ({act})"),
        None => "▶ Start App".to_owned(),
    };
    items.push(TreeItem::new(&app_action_key(AppActionKind::Start), &start_label).parent(SECTION_APP));
    items.push(
        TreeItem::new(&app_action_key(AppActionKind::Restart), "🔄 Restart App").parent(SECTION_APP),
    );
    items.push(
        TreeItem::new(
            &app_action_key(AppActionKind::ClearRestart),
            "🧹 Clear Data & Restart",
        )
        .parent(SECTION_APP),
    );
    items.push(
        TreeItem::new(&app_action_key(AppActionKind::Clear), "🧽 Clear App Data")
            .parent(SECTION_APP),
    );
    items.push(
        TreeItem::new(&app_action_key(AppActionKind::Kill), "⏹ Force Stop").parent(SECTION_APP),
    );
    items.push(
        TreeItem::new(&app_action_key(AppActionKind::Uninstall), "🗑 Uninstall").parent(SECTION_APP),
    );

    let perm_label = match app_summary.map(|s| s.permission_count).unwrap_or(0) {
        0 => "🔐 Manage Runtime Permissions…".to_owned(),
        n => format!("🔐 Manage Runtime Permissions ({n})"),
    };
    items.push(
        TreeItem::new(&app_action_key(AppActionKind::Permissions), &perm_label).parent(SECTION_APP),
    );
    items.push(
        TreeItem::new(
            &app_action_key(AppActionKind::DeepLink),
            "🔗 Send Deep Link / Intent…",
        )
        .parent(SECTION_APP),
    );
    items.push(
        TreeItem::new(
            &app_action_key(AppActionKind::LayoutBounds),
            "📐 Toggle Layout Bounds",
        )
        .parent(SECTION_APP),
    );
    items.push(
        TreeItem::new(
            &app_action_key(AppActionKind::SandboxFiles),
            "📂 Browse App Sandbox (run-as)",
        )
        .parent(SECTION_APP),
    );
}

fn device_state_label(state: &DeviceState) -> &str {
    match state {
        DeviceState::Device => "online",
        DeviceState::Unauthorized => "unauthorized",
        DeviceState::Offline => "offline",
        DeviceState::Recovery => "recovery",
        DeviceState::NoPermissions => "no permissions",
        DeviceState::Unknown(other) => other.as_str(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_roundtrip_handles_wifi_serial_with_colons() {
        let wifi_serial = "192.168.1.23:5555";
        for kind in [
            DeviceActionKind::Activate,
            DeviceActionKind::Scrcpy,
            DeviceActionKind::LogcatApp,
            DeviceActionKind::LogcatAll,
            DeviceActionKind::Shell,
            DeviceActionKind::Screenshot,
            DeviceActionKind::WifiSwitch,
            DeviceActionKind::WifiDisconnect,
            DeviceActionKind::FixStatus,
        ] {
            let encoded = device_action_key(wifi_serial, kind);
            let parsed = parse_tree_key(&encoded).expect("wifi action key must parse");
            assert_eq!(
                parsed,
                TreeAction::DeviceAction {
                    serial: wifi_serial.to_owned(),
                    action: kind
                }
            );
        }

        assert_eq!(
            parse_tree_key(&device_key(wifi_serial)),
            Some(TreeAction::SelectDevice(wifi_serial.to_owned()))
        );
        assert_eq!(
            parse_tree_key(&app_action_key(AppActionKind::ClearRestart)),
            Some(TreeAction::AppAction(AppActionKind::ClearRestart))
        );
        assert_eq!(parse_tree_key(&recent_wifi_key(3)), Some(TreeAction::RecentWifi(3)));
        assert_eq!(parse_tree_key(&recent_link_key(7)), Some(TreeAction::RecentDeepLink(7)));
        assert_eq!(parse_tree_key(SECTION_ENV_WARNING), Some(TreeAction::EnvWarning));
    }

    #[test]
    fn render_applies_conditional_actions_and_env_warning() {
        let usb = Device {
            serial: "3A121FDH300012".into(),
            state: DeviceState::Device,
            transport: DeviceTransport::Usb,
            model: Some("Pixel 8 Pro".into()),
            product: None,
            device_name: None,
            transport_id: None,
            android_version: Some("14".into()),
        };
        let wifi = Device {
            serial: "192.168.1.23:5555".into(),
            state: DeviceState::Device,
            transport: DeviceTransport::Wifi {
                host: "192.168.1.23".into(),
                port: 5555,
            },
            model: Some("Galaxy S24".into()),
            product: None,
            device_name: None,
            transport_id: None,
            android_version: None,
        };
        let devices = vec![usb, wifi];
        let mut expanded = HashSet::new();
        expanded.insert(SECTION_DEVICES.into());
        expanded.insert(SECTION_APP.into());
        expanded.insert(SECTION_RECENT.into());
        expanded.insert(device_key("3A121FDH300012"));
        expanded.insert(device_key("192.168.1.23:5555"));

        let err = OToolkitError::BinaryNotFound {
            program: "adb",
            hint: "Add platform-tools".into(),
        };
        let app = ResolvedAppSummary {
            application_id: "com.example.demo.debug".into(),
            subtitle: ":app / debug".into(),
            launcher_short: Some(".MainActivity".into()),
            permission_count: 3,
        };
        let recent_wifi = vec!["192.168.1.23:5555".to_owned()];
        let recent_links = vec!["myapp://product/10086".to_owned()];

        let view = render_device_tree(&DeviceTreeSnapshot {
            initialized: true,
            devices_loaded: true,
            env_error: Some(&err),
            devices: &devices,
            active_serial: Some("3A121FDH300012"),
            app_summary: Some(&app),
            recent_wifi: &recent_wifi,
            recent_deep_links: &recent_links,
            expanded_nodes: &expanded,
            last_status: "Ready",
        });

        assert_eq!(view.toolbar.len(), 4);
        let Body::Tree(items) = view.body else {
            panic!("expected Body::Tree");
        };
        let keys: Vec<&str> = items.iter().map(|i| i.key.as_str()).collect();

        assert!(keys.contains(&SECTION_ENV_WARNING));
        // Active USB device: has wifi_switch, no activate, no wifi_disconn.
        assert!(keys.contains(&"dev_act:3A121FDH300012:wifi_switch"));
        assert!(!keys.contains(&"dev_act:3A121FDH300012:activate"));
        assert!(!keys.contains(&"dev_act:3A121FDH300012:wifi_disconn"));
        // Inactive Wi-Fi device: has activate + wifi_disconn, no wifi_switch.
        assert!(keys.contains(&"dev_act:192.168.1.23:5555:activate"));
        assert!(keys.contains(&"dev_act:192.168.1.23:5555:wifi_disconn"));
        assert!(!keys.contains(&"dev_act:192.168.1.23:5555:wifi_switch"));
        // Recent items rendered.
        assert!(keys.contains(&"recent_wifi:0"));
        assert!(keys.contains(&"recent_link:0"));
    }
}
