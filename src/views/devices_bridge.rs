//! Typed JSON bridge between the Rust WASM plugin and the `android.devices` Dashboard WebView.

use openidea_plugin::{Error, host};
use serde::{Deserialize, Serialize};

use crate::VIEW_DEVICES;
use crate::models::{Device, DeviceState, DeviceTransport};
use crate::views::ResolvedAppSummary;

/// Device card payload sent to `web/devices/app.js`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardDeviceItem {
    pub serial: String,
    pub display_name: String,
    pub transport: String,
    pub state: String,
    pub is_online: bool,
    pub is_active: bool,
    pub is_usb: bool,
    pub is_wifi: bool,
    pub android_version: Option<String>,
}

impl DashboardDeviceItem {
    pub fn from_device(dev: &Device, active_serial: Option<&str>) -> Self {
        let state = match &dev.state {
            DeviceState::Device => "online".to_owned(),
            DeviceState::Unauthorized => "unauthorized".to_owned(),
            DeviceState::Offline => "offline".to_owned(),
            DeviceState::Recovery => "recovery".to_owned(),
            DeviceState::NoPermissions => "no_permissions".to_owned(),
            DeviceState::Unknown(s) => s.clone(),
        };
        Self {
            serial: dev.serial.clone(),
            display_name: dev.display_name().to_owned(),
            transport: dev.transport_label().to_owned(),
            state,
            is_online: dev.state.is_online(),
            is_active: active_serial == Some(dev.serial.as_str()),
            is_usb: matches!(dev.transport, DeviceTransport::Usb),
            is_wifi: matches!(dev.transport, DeviceTransport::Wifi { .. }),
            android_version: dev.android_version.clone(),
        }
    }
}

/// Target application card payload sent to `web/devices/app.js`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardAppSummary {
    pub application_id: String,
    pub subtitle: String,
    pub launcher_short: Option<String>,
    pub permission_count: usize,
}

impl From<&ResolvedAppSummary> for DashboardAppSummary {
    fn from(s: &ResolvedAppSummary) -> Self {
        Self {
            application_id: s.application_id.clone(),
            subtitle: s.subtitle.clone(),
            launcher_short: s.launcher_short.clone(),
            permission_count: s.permission_count,
        }
    }
}

/// Environment tool readiness / capability status pushed to `web/devices/app.js`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardToolStatus {
    pub adb_ready: bool,
    pub gradle_granted: bool,
    pub emulator_granted: bool,
    pub scrcpy_granted: bool,
}

/// Messages pushed from Rust WASM to `web/devices/app.js` via `host::post_view_message`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DevicesHostToWebMsg {
    #[serde(rename_all = "camelCase")]
    State {
        devices_loaded: bool,
        env_error: Option<String>,
        devices: Vec<DashboardDeviceItem>,
        active_serial: Option<String>,
        app: Option<DashboardAppSummary>,
        recent_wifi: Vec<String>,
        recent_deep_links: Vec<String>,
        status_message: String,
        tools: DashboardToolStatus,
    },
    #[serde(rename_all = "camelCase")]
    Notice {
        level: String,
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        setup_tool: Option<String>,
    },
}

/// Messages sent from `web/devices/app.js` to Rust WASM via `openidea.postMessage`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DevicesWebToHostMsg {
    Ready,
    Refresh,
    EnvWarning,
    WifiMenu,
    QuickMenu,
    LaunchEmulator,
    OpenLogcat,
    OpenUrl {
        url: String,
    },
    SelectDevice {
        serial: String,
    },
    #[serde(rename_all = "camelCase")]
    DeviceAction {
        serial: String,
        action: String,
    },
    #[serde(rename_all = "camelCase")]
    AppAction {
        action: String,
    },
    #[serde(rename_all = "camelCase")]
    RecentWifi {
        index: usize,
    },
    #[serde(rename_all = "camelCase")]
    RecentDeepLink {
        index: usize,
    },
}

/// Serializes and posts a typed [`DevicesHostToWebMsg`] to the `android.devices` WebView.
pub fn post_devices_message(msg: &DevicesHostToWebMsg) -> Result<(), Error> {
    let payload = serde_json::to_string(msg)
        .map_err(|e| Error::Failed(format!("Failed to serialize devices dashboard message: {e}")))?;
    host::post_view_message(VIEW_DEVICES, &payload)
}

/// Parses an incoming JSON command from `web/devices/app.js`.
pub fn parse_devices_web_message(raw: &str) -> Result<DevicesWebToHostMsg, Error> {
    serde_json::from_str(raw)
        .map_err(|e| Error::Invalid(format!("Invalid devices dashboard message: {e}")))
}
