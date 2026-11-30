//! Typed JSON bridge between the Rust WASM plugin and the `android.files` Device File Explorer WebView.

use openidea_plugin::{Error, host};
use serde::{Deserialize, Serialize};

use crate::adb::files::{BrowseMode, DeviceFileEntry};
use crate::views::LogcatDeviceOption;

/// View ID declared in `plugin.toml` (`[[contributes.views]]`).
pub const VIEW_FILES: &str = "android.files";

/// Messages pushed from Rust WASM to `web/files/app.js` via `host::post_view_message`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum FilesHostToWebMsg {
    #[serde(rename_all = "camelCase")]
    State {
        serial: Option<String>,
        package_name: Option<String>,
        devices: Vec<LogcatDeviceOption>,
        mode: BrowseMode,
        path: String,
        entries: Vec<DeviceFileEntry>,
        error: Option<String>,
        status_message: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Notice {
        level: String,
        message: String,
    },
}

/// Messages sent from `web/files/app.js` to Rust WASM via `openidea.postMessage`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum FilesWebToHostMsg {
    Ready,
    Refresh,
    SwitchDevice {
        serial: String,
    },
    #[serde(rename_all = "camelCase")]
    Navigate {
        mode: BrowseMode,
        path: String,
    },
    #[serde(rename_all = "camelCase")]
    OpenFile {
        path: String,
    },
    #[serde(rename_all = "camelCase")]
    DownloadFile {
        path: String,
        name: String,
    },
    UploadFile,
    CreateFolder,
    #[serde(rename_all = "camelCase")]
    DeleteEntry {
        path: String,
        name: String,
    },
}

/// Serializes and posts a typed [`FilesHostToWebMsg`] to the `android.files` WebView.
pub fn post_files_message(msg: &FilesHostToWebMsg) -> Result<(), Error> {
    let payload = serde_json::to_string(msg)
        .map_err(|e| Error::Failed(format!("Failed to serialize files view message: {e}")))?;
    host::post_view_message(VIEW_FILES, &payload)
}

/// Parses an incoming JSON command from `web/files/app.js`.
pub fn parse_files_web_message(raw: &str) -> Result<FilesWebToHostMsg, Error> {
    serde_json::from_str(raw)
        .map_err(|e| Error::Invalid(format!("Invalid files webview message: {e}")))
}
