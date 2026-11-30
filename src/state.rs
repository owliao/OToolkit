use openidea_plugin::host;

use crate::models::{AppTargetOverride, PersistedState, ScrcpyOptions};

/// Global storage key for the last active Android device serial.
pub const KEY_ACTIVE_DEVICE: &str = "android.active_device";
/// Project-scoped storage key prefix for [`AppTargetOverride`].
pub const KEY_TARGET_OVERRIDE: &str = "android.target_override";
/// Global storage key for recent Wi-Fi `host:port` endpoints (LRU, max 8).
pub const KEY_RECENT_WIFI: &str = "android.recent_wifi";
/// Project-scoped storage key prefix for recent Deep Link URIs (LRU, max 10).
pub const KEY_RECENT_DEEPLINKS: &str = "android.recent_deeplinks";
/// Global storage key for persisted [`ScrcpyOptions`].
pub const KEY_SCRCPY_OPTS: &str = "android.scrcpy_opts";
/// Project-scoped storage key prefix for cached Version Catalog remote updates.
pub const KEY_CATALOG_UPDATES: &str = "android.catalog_updates";

/// Maximum number of recent Wi-Fi endpoints retained in LRU order.
pub const MAX_RECENT_WIFI: usize = 8;
/// Maximum number of recent Deep Link URIs retained per project in LRU order.
pub const MAX_RECENT_DEEPLINKS: usize = 10;

/// Effective plugin settings read from OpenIDEA (`settings.schema.json` + `.openidea/settings.toml`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginSettings {
    pub default_package_name: Option<String>,
    pub default_launch_activity: Option<String>,
    pub gradle_mode: String,
    pub logcat_default_level: String,
    pub logcat_max_lines: usize,
    pub screenshot_dir: String,
    pub scrcpy: ScrcpyOptions,
}

impl Default for PluginSettings {
    fn default() -> Self {
        Self {
            default_package_name: None,
            default_launch_activity: None,
            gradle_mode: "gradle".to_owned(),
            logcat_default_level: "D".to_owned(),
            logcat_max_lines: 10_000,
            screenshot_dir: String::new(),
            scrcpy: ScrcpyOptions::default(),
        }
    }
}

/// Normalizes a workspace root path for cross-platform key hashing (`\` -> `/`, no trailing `/`).
pub fn normalize_project_root(root: &str) -> String {
    let replaced = root.trim().replace('\\', "/");
    if replaced == "/" {
        return replaced;
    }
    replaced.trim_end_matches('/').to_owned()
}

/// Computes a deterministic 64-bit FNV-1a hash of a normalized path.
fn fnv1a_64(input: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in input.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x00000100000001b3);
    }
    hash
}

/// Derives a project-scoped storage key when a project root is available, or returns `base_key`
/// directly when operating outside any open project.
pub fn scoped_project_key(base_key: &str, project_root: Option<&str>) -> String {
    match project_root.map(normalize_project_root) {
        Some(norm) if !norm.is_empty() => format!("{base_key}.{:016x}", fnv1a_64(&norm)),
        _ => base_key.to_owned(),
    }
}

/// Inserts `item` at the front of `list`, removing any existing duplicates and enforcing `max_len`.
///
/// Returns `true` if `item` was non-empty and inserted.
pub fn push_lru(list: &mut Vec<String>, item: &str, max_len: usize) -> bool {
    let trimmed = item.trim();
    if trimmed.is_empty() || max_len == 0 {
        return false;
    }
    list.retain(|existing| existing != trimmed);
    list.insert(0, trimmed.to_owned());
    list.truncate(max_len);
    true
}

/// Hydrates [`PersistedState`] from `host::storage` (cold-start safe; corrupt JSON falls back to defaults).
pub fn load_state(project_root: Option<&str>) -> PersistedState {
    let active_device_serial = host::storage::get(KEY_ACTIVE_DEVICE)
        .ok()
        .flatten()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());

    let override_key = scoped_project_key(KEY_TARGET_OVERRIDE, project_root);
    let target_override = host::storage::get(&override_key)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<AppTargetOverride>(&raw).ok());

    let mut recent_wifi_hosts = host::storage::get(KEY_RECENT_WIFI)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
        .unwrap_or_default();
    recent_wifi_hosts.truncate(MAX_RECENT_WIFI);

    let deeplinks_key = scoped_project_key(KEY_RECENT_DEEPLINKS, project_root);
    let mut recent_deep_links = host::storage::get(&deeplinks_key)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
        .unwrap_or_default();
    recent_deep_links.truncate(MAX_RECENT_DEEPLINKS);

    let scrcpy_options = host::storage::get(KEY_SCRCPY_OPTS)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<ScrcpyOptions>(&raw).ok())
        .unwrap_or_default();

    PersistedState {
        active_device_serial,
        target_override,
        recent_wifi_hosts,
        recent_deep_links,
        scrcpy_options,
    }
}

/// Persists or clears the active Android device serial (`android.active_device`).
pub fn save_active_device(serial: Option<&str>) {
    match serial.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => {
            let _ = host::storage::set(KEY_ACTIVE_DEVICE, s);
        }
        None => {
            let _ = host::storage::delete(KEY_ACTIVE_DEVICE);
        }
    }
}

/// Persists or clears the project-scoped [`AppTargetOverride`] (`android.target_override`).
pub fn save_target_override(project_root: Option<&str>, target: Option<&AppTargetOverride>) {
    let key = scoped_project_key(KEY_TARGET_OVERRIDE, project_root);
    match target {
        Some(cfg) => {
            if let Ok(encoded) = serde_json::to_string(cfg) {
                let _ = host::storage::set(&key, &encoded);
            }
        }
        None => {
            let _ = host::storage::delete(&key);
        }
    }
}

/// Records a Wi-Fi `host:port` endpoint into the global LRU (cap 8) and persists it.
pub fn record_recent_wifi(state: &mut PersistedState, endpoint: &str) {
    if push_lru(&mut state.recent_wifi_hosts, endpoint, MAX_RECENT_WIFI)
        && let Ok(encoded) = serde_json::to_string(&state.recent_wifi_hosts)
    {
        let _ = host::storage::set(KEY_RECENT_WIFI, &encoded);
    }
}

/// Records a Deep Link URI into the project-scoped LRU (cap 10) and persists it.
pub fn record_recent_deep_link(
    state: &mut PersistedState,
    project_root: Option<&str>,
    uri: &str,
) {
    if push_lru(&mut state.recent_deep_links, uri, MAX_RECENT_DEEPLINKS)
        && let Ok(encoded) = serde_json::to_string(&state.recent_deep_links)
    {
        let key = scoped_project_key(KEY_RECENT_DEEPLINKS, project_root);
        let _ = host::storage::set(&key, &encoded);
    }
}

/// Persists [`ScrcpyOptions`] (`android.scrcpy_opts`).
pub fn save_scrcpy_options(opts: &ScrcpyOptions) {
    if let Ok(encoded) = serde_json::to_string(opts) {
        let _ = host::storage::set(KEY_SCRCPY_OPTS, &encoded);
    }
}

/// Loads cached remote Version Catalog update results for `project_root`.
pub fn load_catalog_updates(
    project_root: Option<&str>,
) -> crate::tools::maven_updates::CatalogUpdateCache {
    let key = scoped_project_key(KEY_CATALOG_UPDATES, project_root);
    host::storage::get(&key)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// Persists remote Version Catalog update results for `project_root`.
pub fn save_catalog_updates(
    project_root: Option<&str>,
    cache: &crate::tools::maven_updates::CatalogUpdateCache,
) {
    if let Ok(encoded) = serde_json::to_string(cache) {
        let key = scoped_project_key(KEY_CATALOG_UPDATES, project_root);
        let _ = host::storage::set(&key, &encoded);
    }
}

/// Reads effective plugin settings from OpenIDEA (`host::setting_*`), falling back to `stored_scrcpy`
/// when individual settings are unset.
pub fn read_plugin_settings(stored_scrcpy: &ScrcpyOptions) -> PluginSettings {
    let default_package_name = host::setting_string("android.defaultPackageName")
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());

    let default_launch_activity = host::setting_string("android.defaultLaunchActivity")
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());

    let gradle_mode = host::setting_string("android.gradleMode")
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| matches!(s.as_str(), "auto" | "gradle" | "gradlew" | "terminal"))
        .unwrap_or_else(|| "gradle".to_owned());

    let logcat_default_level = host::setting_string("android.logcat.defaultLevel")
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| matches!(s.as_str(), "V" | "D" | "I" | "W" | "E"))
        .unwrap_or_else(|| "D".to_owned());

    let logcat_max_lines = host::setting_number("android.logcat.maxLines")
        .filter(|n| n.is_finite() && *n >= 500.0)
        .map(|n| (n as usize).clamp(500, 100_000))
        .unwrap_or(10_000);

    let screenshot_dir = host::setting_string("android.screenshotDir")
        .map(|s| s.trim().to_owned())
        .unwrap_or_default();

    let max_size = host::setting_number("android.scrcpy.maxSize")
        .filter(|n| n.is_finite() && *n >= 0.0)
        .map(|n| n as u32)
        .unwrap_or(stored_scrcpy.max_size);

    let bit_rate = host::setting_string("android.scrcpy.bitRate")
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|| stored_scrcpy.bit_rate.clone());

    let turn_screen_off = host::setting_bool("android.scrcpy.turnScreenOff")
        .unwrap_or(stored_scrcpy.turn_screen_off);

    let always_on_top =
        host::setting_bool("android.scrcpy.alwaysOnTop").unwrap_or(stored_scrcpy.always_on_top);

    let stay_awake =
        host::setting_bool("android.scrcpy.stayAwake").unwrap_or(stored_scrcpy.stay_awake);

    PluginSettings {
        default_package_name,
        default_launch_activity,
        gradle_mode,
        logcat_default_level,
        logcat_max_lines,
        screenshot_dir,
        scrcpy: ScrcpyOptions {
            max_size,
            bit_rate,
            turn_screen_off,
            always_on_top,
            stay_awake,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    #[test]
    fn push_lru_deduplicates_moves_to_front_and_caps() {
        let mut items = Vec::new();
        for i in 1..=12 {
            assert!(push_lru(&mut items, &format!("192.168.1.{i}:5555"), MAX_RECENT_WIFI));
        }
        assert_eq!(items.len(), MAX_RECENT_WIFI);
        assert_eq!(items[0], "192.168.1.12:5555");
        assert_eq!(items[7], "192.168.1.5:5555");

        // Re-inserting an existing entry moves it to front without growing.
        assert!(push_lru(&mut items, "192.168.1.8:5555", MAX_RECENT_WIFI));
        assert_eq!(items.len(), MAX_RECENT_WIFI);
        assert_eq!(items[0], "192.168.1.8:5555");
        assert_eq!(
            items.iter().filter(|x| x.as_str() == "192.168.1.8:5555").count(),
            1
        );

        // Blank entries are ignored.
        assert!(!push_lru(&mut items, "   ", MAX_RECENT_WIFI));
    }

    #[test]
    fn scoped_project_key_normalizes_separators_and_isolates_projects() {
        let k_unix = scoped_project_key(KEY_TARGET_OVERRIDE, Some("/Users/dev/AppA/"));
        let k_win = scoped_project_key(KEY_TARGET_OVERRIDE, Some("/Users\\dev\\AppA"));
        let k_other = scoped_project_key(KEY_TARGET_OVERRIDE, Some("/Users/dev/AppB"));
        assert_eq!(k_unix, k_win);
        assert_ne!(k_unix, k_other);
        assert_eq!(scoped_project_key(KEY_TARGET_OVERRIDE, None), KEY_TARGET_OVERRIDE);
    }

    #[test]
    fn storage_roundtrip_cold_start_and_corrupt_json_resilience() {
        let mock = MockHost::install().with_capabilities(&["storage"]);

        let mut state = PersistedState::default();
        save_active_device(Some("3A121FDH300012"));
        let override_cfg = AppTargetOverride {
            module_path: Some(":app".into()),
            variant_name: Some("freeDebug".into()),
            application_id: Some("com.example.free.debug".into()),
            launcher_activity: Some("com.example.MainActivity".into()),
            custom_apk_path: None,
        };
        save_target_override(Some("/proj/alpha"), Some(&override_cfg));

        for i in 1..=12 {
            record_recent_deep_link(&mut state, Some("/proj/alpha"), &format!("myapp://item/{i}"));
        }
        record_recent_wifi(&mut state, "192.168.1.23:5555");
        save_scrcpy_options(&ScrcpyOptions {
            max_size: 720,
            bit_rate: "4M".into(),
            turn_screen_off: true,
            always_on_top: true,
            stay_awake: false,
        });

        // Simulate WASM idle reclaim & cold start for /proj/alpha
        let restored = load_state(Some("/proj/alpha"));
        assert_eq!(restored.active_device_serial.as_deref(), Some("3A121FDH300012"));
        assert_eq!(restored.target_override, Some(override_cfg));
        assert_eq!(restored.recent_wifi_hosts, vec!["192.168.1.23:5555"]);
        assert_eq!(restored.recent_deep_links.len(), MAX_RECENT_DEEPLINKS);
        assert_eq!(restored.recent_deep_links[0], "myapp://item/12");
        assert_eq!(restored.scrcpy_options.max_size, 720);

        // Different project sees global device/wifi but isolated target_override & deep links.
        let other = load_state(Some("/proj/beta"));
        assert_eq!(other.active_device_serial.as_deref(), Some("3A121FDH300012"));
        assert_eq!(other.recent_wifi_hosts, vec!["192.168.1.23:5555"]);
        assert_eq!(other.target_override, None);
        assert!(other.recent_deep_links.is_empty());

        // Corrupt JSON does not panic and falls back cleanly.
        let _ = host::storage::set(KEY_RECENT_WIFI, "{not valid json");
        let recovered = load_state(Some("/proj/alpha"));
        assert!(recovered.recent_wifi_hosts.is_empty());
        drop(mock);
    }

    #[test]
    fn read_plugin_settings_overrides_defaults() {
        let mock = MockHost::install().with_capabilities(&["storage"]);
        mock.set_setting("android.defaultPackageName", r#""com.override.app""#);
        mock.set_setting("android.defaultLaunchActivity", r#"".MainActivity""#);
        mock.set_setting("android.gradleMode", r#""terminal""#);
        mock.set_setting("android.logcat.defaultLevel", r#""W""#);
        mock.set_setting("android.scrcpy.maxSize", "1440");
        mock.set_setting("android.scrcpy.bitRate", r#""12M""#);
        mock.set_setting("android.scrcpy.turnScreenOff", "true");
        mock.set_setting("android.scrcpy.alwaysOnTop", "true");
        mock.set_setting("android.scrcpy.stayAwake", "false");
        mock.set_setting("android.screenshotDir", r#"".android-shots""#);

        let settings = read_plugin_settings(&ScrcpyOptions::default());
        assert_eq!(settings.default_package_name.as_deref(), Some("com.override.app"));
        assert_eq!(settings.default_launch_activity.as_deref(), Some(".MainActivity"));
        assert_eq!(settings.gradle_mode, "terminal");
        assert_eq!(settings.logcat_default_level, "W");
        assert_eq!(settings.screenshot_dir, ".android-shots");
        assert_eq!(settings.scrcpy.max_size, 1440);
        assert_eq!(settings.scrcpy.bit_rate, "12M");
        assert!(settings.scrcpy.turn_screen_off);
        assert!(settings.scrcpy.always_on_top);
        assert!(!settings.scrcpy.stay_awake);
    }
}
