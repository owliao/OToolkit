use serde::{Deserialize, Serialize};

/// Connection/authorization status reported by `adb devices -l`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceState {
    Device,
    Unauthorized,
    Offline,
    Recovery,
    /// Linux udev missing rules (`no permissions (...)`).
    NoPermissions,
    Unknown(String),
}

impl DeviceState {
    /// Returns `true` only when the device is ready to execute ADB commands.
    pub fn is_online(&self) -> bool {
        matches!(self, Self::Device)
    }
}

/// Transport channel inferred from the ADB device serial.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceTransport {
    Usb,
    Wifi { host: String, port: u16 },
    Emulator,
}

/// Normalized Android device descriptor parsed from `adb devices -l`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub serial: String,
    pub state: DeviceState,
    pub transport: DeviceTransport,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub product: Option<String>,
    #[serde(default)]
    pub device_name: Option<String>,
    #[serde(default)]
    pub transport_id: Option<String>,
    #[serde(default)]
    pub android_version: Option<String>,
}

impl Device {
    /// Human-readable device name (`model` when available, otherwise `serial`).
    pub fn display_name(&self) -> &str {
        self.model
            .as_deref()
            .filter(|m| !m.trim().is_empty())
            .unwrap_or(&self.serial)
    }

    /// Short transport badge label for UI display.
    pub fn transport_label(&self) -> &'static str {
        match self.transport {
            DeviceTransport::Usb => "USB",
            DeviceTransport::Wifi { .. } => "Wi-Fi",
            DeviceTransport::Emulator => "Emulator",
        }
    }
}

/// Aggregated static model of an Android Gradle workspace.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AndroidProject {
    pub root_path: String,
    pub modules: Vec<AndroidModule>,
    pub has_gradlew: bool,
}

/// Application module discovered from `settings.gradle(.kts)` + `build.gradle(.kts)` + `AndroidManifest.xml`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AndroidModule {
    /// Gradle path such as `":app"`.
    pub gradle_path: String,
    /// Normalized `/`-separated project-relative directory such as `"app"`.
    pub dir_rel: String,
    pub base_application_id: Option<String>,
    pub namespace: Option<String>,
    /// Fully qualified launcher activity or `<activity-alias>` class name.
    pub launcher_activity: Option<String>,
    pub permissions: Vec<String>,
    pub variants: Vec<BuildVariant>,
}

/// Single buildable Android variant (`productFlavors` Cartesian product × `buildType`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildVariant {
    /// Camel-case variant name such as `"debug"` or `"freeStagingDebug"`.
    pub name: String,
    /// Ordered flavor names across `flavorDimensions`, e.g. `["free", "staging"]`.
    pub flavors: Vec<String>,
    /// Build type name such as `"debug"` or `"release"`.
    pub build_type: String,
    /// Effective applicationId after applying flavor & buildType overrides/suffixes.
    pub application_id: Option<String>,
    /// Gradle assemble task such as `":app:assembleFreeStagingDebug"`.
    pub assemble_task: String,
}

/// Manual target override persisted per project when Gradle DSL is dynamic or customized.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AppTargetOverride {
    pub module_path: Option<String>,
    pub variant_name: Option<String>,
    pub application_id: Option<String>,
    pub launcher_activity: Option<String>,
    pub custom_apk_path: Option<String>,
}

/// Pending Gradle build → ADB install → launch pipeline tracked per module.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingDeployPipeline {
    pub run_id: String,
    pub module_gradle_path: String,
    pub module_dir_rel: String,
    pub variant: BuildVariant,
    pub device_serial: String,
    #[serde(default)]
    pub launcher_activity: Option<String>,
    #[serde(default)]
    pub auto_open_logcat: bool,
}

fn default_scrcpy_max_size() -> u32 {
    1080
}

fn default_scrcpy_bit_rate() -> String {
    "8M".to_owned()
}

fn default_scrcpy_stay_awake() -> bool {
    true
}

/// Scrcpy launch options, matching `settings.schema.json` defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScrcpyOptions {
    #[serde(default = "default_scrcpy_max_size")]
    pub max_size: u32,
    #[serde(default = "default_scrcpy_bit_rate")]
    pub bit_rate: String,
    #[serde(default)]
    pub turn_screen_off: bool,
    #[serde(default)]
    pub always_on_top: bool,
    #[serde(default = "default_scrcpy_stay_awake")]
    pub stay_awake: bool,
}

impl Default for ScrcpyOptions {
    fn default() -> Self {
        Self {
            max_size: default_scrcpy_max_size(),
            bit_rate: default_scrcpy_bit_rate(),
            turn_screen_off: false,
            always_on_top: false,
            stay_awake: default_scrcpy_stay_awake(),
        }
    }
}

/// Persistent plugin state hydrated on cold start from `host::storage`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedState {
    pub active_device_serial: Option<String>,
    pub target_override: Option<AppTargetOverride>,
    /// Recent Wi-Fi `host:port` endpoints (LRU, max 8).
    pub recent_wifi_hosts: Vec<String>,
    /// Recent Deep Link URIs (LRU, max 10).
    pub recent_deep_links: Vec<String>,
    pub scrcpy_options: ScrcpyOptions,
}

/// AGP `output-metadata.json` schema used to locate built APK files.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OutputMetadata {
    pub version: Option<u32>,
    pub application_id: Option<String>,
    pub variant_name: Option<String>,
    pub elements: Vec<OutputElement>,
}

/// Single APK artifact entry inside AGP `output-metadata.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OutputElement {
    pub output_file: String,
    pub filters: Vec<serde_json::Value>,
    pub version_code: Option<u64>,
    pub version_name: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persisted_state_defaults_from_empty_json() {
        let state: PersistedState = serde_json::from_str("{}").expect("empty object should parse");
        assert_eq!(state.active_device_serial, None);
        assert_eq!(state.target_override, None);
        assert!(state.recent_wifi_hosts.is_empty());
        assert!(state.recent_deep_links.is_empty());
        assert_eq!(state.scrcpy_options, ScrcpyOptions::default());
        assert_eq!(state.scrcpy_options.max_size, 1080);
        assert_eq!(state.scrcpy_options.bit_rate, "8M");
        assert!(!state.scrcpy_options.turn_screen_off);
        assert!(!state.scrcpy_options.always_on_top);
        assert!(state.scrcpy_options.stay_awake);
    }

    #[test]
    fn scrcpy_options_partial_json_preserves_nonzero_defaults() {
        let opts: ScrcpyOptions =
            serde_json::from_str(r#"{"max_size": 720, "always_on_top": true}"#)
                .expect("partial ScrcpyOptions should parse");
        assert_eq!(opts.max_size, 720);
        assert_eq!(opts.bit_rate, "8M");
        assert!(!opts.turn_screen_off);
        assert!(opts.always_on_top);
        assert!(opts.stay_awake);
    }

    #[test]
    fn target_override_defaults_and_roundtrips() {
        let empty: AppTargetOverride =
            serde_json::from_str("{}").expect("empty override should parse");
        assert_eq!(empty, AppTargetOverride::default());

        let populated = AppTargetOverride {
            module_path: Some(":app".into()),
            variant_name: Some("freeDebug".into()),
            application_id: Some("com.example.free.debug".into()),
            launcher_activity: Some("com.example.MainActivity".into()),
            custom_apk_path: Some("app/build/outputs/apk/free/debug/app.apk".into()),
        };
        let encoded = serde_json::to_string(&populated).expect("serialize override");
        let decoded: AppTargetOverride = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(decoded, populated);
    }

    #[test]
    fn device_state_online_check() {
        assert!(DeviceState::Device.is_online());
        assert!(!DeviceState::Unauthorized.is_online());
        assert!(!DeviceState::Offline.is_online());
        assert!(!DeviceState::Recovery.is_online());
        assert!(!DeviceState::NoPermissions.is_online());
        assert!(!DeviceState::Unknown("sideload".into()).is_online());
    }
}
