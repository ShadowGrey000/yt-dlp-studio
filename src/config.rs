use base64::Engine;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const DEFAULT_PORT: u16 = 9876;
pub const APP_ID: &str = "ytdlp-studio";
pub const NATIVE_HOST_NAME: &str = "com.ytdlp.studio";
pub const DEFAULT_EXTENSION_ID: &str = "ehejlkeihjfjpnpenlempmcnapoojggm";

static CONFIG_IO_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AppSettings {
    pub theme: String,
    #[serde(rename = "fontSize")]
    pub font_size: f32,
    #[serde(rename = "uiScale")]
    pub ui_scale: f32,
    pub density: String,
    #[serde(rename = "viewMode")]
    pub view_mode: String,
    #[serde(rename = "maxConcurrent")]
    pub max_concurrent: usize,
    #[serde(rename = "maxConcurrentProcessing")]
    pub max_concurrent_processing: usize,
    #[serde(rename = "autoStartQueue")]
    pub auto_start_queue: bool,
    #[serde(rename = "autoSwitchToActive")]
    pub auto_switch_to_active: bool,
    #[serde(rename = "keepRunningInBackground")]
    pub keep_running_in_background: bool,
    /// Show a Windows notification when downloads finish.
    pub notifications: bool,
    /// Limit for each download in MB/s. Zero means no limit.
    #[serde(rename = "speedLimitMb")]
    pub speed_limit_mb: f32,
    /// How often a download is tried again after a temporary problem.
    #[serde(rename = "autoRetries")]
    pub auto_retries: usize,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "emerald".to_string(),
            font_size: 13.0,
            ui_scale: 1.0,
            density: "comfortable".to_string(),
            view_mode: "cards".to_string(),
            max_concurrent: 2,
            max_concurrent_processing: 2,
            auto_start_queue: false,
            auto_switch_to_active: false,
            keep_running_in_background: true,
            notifications: true,
            speed_limit_mb: 0.0,
            auto_retries: 2,
        }
    }
}

impl AppSettings {
    pub fn sanitize(&mut self) {
        if !matches!(
            self.theme.as_str(),
            "emerald" | "midnight" | "obsidian" | "amber" | "light"
        ) {
            self.theme = "emerald".to_string();
        }
        self.font_size = self.font_size.clamp(10.5, 18.0);
        self.ui_scale = self.ui_scale.clamp(0.85, 1.5);
        if !matches!(self.density.as_str(), "compact" | "comfortable" | "spacious") {
            self.density = "comfortable".to_string();
        }
        if !matches!(self.view_mode.as_str(), "cards" | "grid" | "list" | "compact") {
            self.view_mode = "cards".to_string();
        }
        self.max_concurrent = self.max_concurrent.clamp(1, 32);
        self.max_concurrent_processing = self.max_concurrent_processing.clamp(1, 16);
        if !self.speed_limit_mb.is_finite() {
            self.speed_limit_mb = 0.0;
        }
        self.speed_limit_mb = self.speed_limit_mb.clamp(0.0, 1000.0);
        self.auto_retries = self.auto_retries.min(5);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct UiPreferences {
    #[serde(rename = "advancedOpen")]
    pub advanced_open: bool,
}

impl Default for UiPreferences {
    fn default() -> Self {
        Self {
            advanced_open: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SavedPreferences {
    pub settings: Map<String, Value>,
    pub urls: String,
    pub recent: Vec<String>,
    pub ui: UiPreferences,
    pub job: Option<String>,
}

pub fn app_root_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            // When running via `cargo run` from target/debug or target/release,
            // prefer the current working directory if it contains native-settings.json or tools/.
            let is_cargo_target = dir
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| n == "debug" || n == "release")
                .unwrap_or(false)
                && dir
                    .parent()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .map(|n| n == "target")
                    .unwrap_or(false);

            if is_cargo_target {
                if let Ok(cwd) = std::env::current_dir() {
                    return cwd;
                }
            }
            return dir.to_path_buf();
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

pub fn data_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("YTDLP_STUDIO_DATA") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let trimmed = local_app_data.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("yt-dlp-studio");
        }
    }
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        return PathBuf::from(home).join("yt-dlp-studio");
    }
    app_root_dir().join("data")
}

pub fn configured_port() -> u16 {
    std::env::var("YTDLP_STUDIO_PORT")
        .ok()
        .and_then(|v| v.trim().parse::<u16>().ok())
        .filter(|&p| p > 0)
        .unwrap_or(DEFAULT_PORT)
}

pub fn connection_file(data_dir: &Path) -> PathBuf {
    data_dir.join("connection.json")
}

pub fn load_raw_config(path: &Path) -> Map<String, Value> {
    let Ok(text) = fs::read_to_string(path) else {
        return Map::new();
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

pub fn save_raw_config_merge(path: &Path, updates: Map<String, Value>) -> Result<(), String> {
    let _guard = CONFIG_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Could not create data folder: {e}"))?;
    }
    let mut merged = load_raw_config(path);
    for (k, v) in updates {
        merged.insert(k, v);
    }
    let tmp = path.with_extension("tmp");
    let serialized = serde_json::to_string_pretty(&Value::Object(merged))
        .map_err(|e| format!("Could not serialize config: {e}"))?;
    fs::write(&tmp, serialized).map_err(|e| format!("Could not write temp config: {e}"))?;
    if fs::rename(&tmp, path).is_err() {
        // Fallback on Windows if destination is temporarily locked
        let _ = fs::remove_file(path);
        fs::rename(&tmp, path).map_err(|e| format!("Could not replace config file: {e}"))?;
    }
    Ok(())
}

/// Writes `value` next to `path` first, so a crash never leaves a half-written file behind.
pub fn write_json_atomic<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<(), String> {
    let describe = |e: std::io::Error| format!("Could not save {}: {e}", path.display());
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(describe)?;
    }
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, text).map_err(describe)?;
    std::fs::rename(&temp, path).map_err(describe)
}

pub fn generate_token() -> String {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub fn load_or_create_token(data_dir: &Path) -> Result<String, String> {
    let path = connection_file(data_dir);
    let raw = load_raw_config(&path);
    if let Some(tok) = raw.get("token").and_then(|v| v.as_str()) {
        if tok.len() >= 32
            && tok.len() <= 128
            && tok
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Ok(tok.to_string());
        }
    }
    let token = generate_token();
    let mut updates = Map::new();
    updates.insert("token".to_string(), Value::String(token.clone()));
    save_raw_config_merge(&path, updates)?;
    Ok(token)
}

pub fn read_token(data_dir: &Path) -> Option<String> {
    let path = connection_file(data_dir);
    let raw = load_raw_config(&path);
    raw.get("token")
        .and_then(|v| v.as_str())
        .filter(|t| t.len() >= 32)
        .map(|s| s.to_string())
}

pub fn load_sync_settings(data_dir: &Path) -> bool {
    let path = connection_file(data_dir);
    let raw = load_raw_config(&path);
    raw.get("syncSettings")
        .and_then(|v| v.as_bool())
        .unwrap_or(true)
}

pub fn save_sync_settings(data_dir: &Path, synced: bool) -> Result<(), String> {
    let path = connection_file(data_dir);
    let mut updates = Map::new();
    updates.insert("syncSettings".to_string(), Value::Bool(synced));
    save_raw_config_merge(&path, updates)
}

fn use_extension_slot(data_dir: &Path, scope: &str) -> bool {
    scope.eq_ignore_ascii_case("extension") && !load_sync_settings(data_dir)
}

pub fn load_preferences(data_dir: &Path) -> SavedPreferences {
    let path = connection_file(data_dir);
    let raw = load_raw_config(&path);
    raw.get("preferences")
        .cloned()
        .and_then(|v| serde_json::from_value::<SavedPreferences>(v).ok())
        .unwrap_or_default()
}

pub fn load_preferences_for_scope(data_dir: &Path, scope: &str) -> SavedPreferences {
    let path = connection_file(data_dir);
    let raw = load_raw_config(&path);
    if use_extension_slot(data_dir, scope) {
        if let Some(ext_val) = raw.get("extensionPreferences") {
            if let Ok(parsed) = serde_json::from_value::<SavedPreferences>(ext_val.clone()) {
                return parsed;
            }
        }
    }
    raw.get("preferences")
        .cloned()
        .and_then(|v| serde_json::from_value::<SavedPreferences>(v).ok())
        .unwrap_or_default()
}

pub fn save_preferences(data_dir: &Path, prefs: &SavedPreferences) -> Result<(), String> {
    let path = connection_file(data_dir);
    let value =
        serde_json::to_value(prefs).map_err(|e| format!("Invalid preferences payload: {e}"))?;
    let mut updates = Map::new();
    updates.insert("preferences".to_string(), value);
    save_raw_config_merge(&path, updates)
}

pub fn save_preferences_for_scope(
    data_dir: &Path,
    scope: &str,
    prefs: &SavedPreferences,
) -> Result<(), String> {
    let path = connection_file(data_dir);
    let value =
        serde_json::to_value(prefs).map_err(|e| format!("Invalid preferences payload: {e}"))?;
    let key = if use_extension_slot(data_dir, scope) {
        "extensionPreferences"
    } else {
        "preferences"
    };
    let mut updates = Map::new();
    updates.insert(key.to_string(), value);
    save_raw_config_merge(&path, updates)
}

pub fn load_app_settings(data_dir: &Path) -> AppSettings {
    let path = connection_file(data_dir);
    let raw = load_raw_config(&path);
    let mut settings = raw
        .get("appSettings")
        .cloned()
        .and_then(|v| serde_json::from_value::<AppSettings>(v).ok())
        .unwrap_or_default();
    settings.sanitize();
    settings
}

pub fn load_app_settings_for_scope(data_dir: &Path, scope: &str) -> AppSettings {
    let path = connection_file(data_dir);
    let raw = load_raw_config(&path);
    if use_extension_slot(data_dir, scope) {
        if let Some(ext_val) = raw.get("extensionAppSettings") {
            if let Ok(mut parsed) = serde_json::from_value::<AppSettings>(ext_val.clone()) {
                parsed.sanitize();
                return parsed;
            }
        }
    }
    let mut settings = raw
        .get("appSettings")
        .cloned()
        .and_then(|v| serde_json::from_value::<AppSettings>(v).ok())
        .unwrap_or_default();
    settings.sanitize();
    settings
}

pub fn save_app_settings(data_dir: &Path, settings: &AppSettings) -> Result<(), String> {
    let path = connection_file(data_dir);
    let value = serde_json::to_value(settings)
        .map_err(|e| format!("Invalid app settings payload: {e}"))?;
    let mut updates = Map::new();
    updates.insert("appSettings".to_string(), value);
    save_raw_config_merge(&path, updates)
}

pub fn save_app_settings_for_scope(
    data_dir: &Path,
    scope: &str,
    settings: &AppSettings,
) -> Result<(), String> {
    let path = connection_file(data_dir);
    let value = serde_json::to_value(settings)
        .map_err(|e| format!("Invalid app settings payload: {e}"))?;
    let key = if use_extension_slot(data_dir, scope) {
        "extensionAppSettings"
    } else {
        "appSettings"
    };
    let mut updates = Map::new();
    updates.insert(key.to_string(), value);
    save_raw_config_merge(&path, updates)
}

/// Switches between synced settings and separate desktop/extension settings cleanly without losing data.
pub fn set_sync_settings_mode(
    data_dir: &Path,
    synced: bool,
    source_scope: &str,
) -> Result<(), String> {
    let path = connection_file(data_dir);
    let raw = load_raw_config(&path);
    let mut updates = Map::new();
    updates.insert("syncSettings".to_string(), Value::Bool(synced));

    if synced {
        // When merging back to synced, let the caller's side become the shared canonical settings.
        if source_scope.eq_ignore_ascii_case("extension") {
            if let Some(v) = raw.get("extensionAppSettings").cloned() {
                updates.insert("appSettings".to_string(), v);
            }
            if let Some(v) = raw.get("extensionPreferences").cloned() {
                updates.insert("preferences".to_string(), v);
            }
        }
    } else {
        // When splitting into separate settings, seed extension slots from current shared settings if absent.
        if !raw.contains_key("extensionAppSettings") {
            let shared_app = raw
                .get("appSettings")
                .cloned()
                .unwrap_or_else(|| serde_json::to_value(AppSettings::default()).unwrap_or(Value::Null));
            updates.insert("extensionAppSettings".to_string(), shared_app);
        }
        if !raw.contains_key("extensionPreferences") {
            let shared_prefs = raw
                .get("preferences")
                .cloned()
                .unwrap_or_else(|| serde_json::to_value(SavedPreferences::default()).unwrap_or(Value::Null));
            updates.insert("extensionPreferences".to_string(), shared_prefs);
        }
    }

    save_raw_config_merge(&path, updates)
}

pub fn read_extension_id(root: &Path) -> String {
    let path = root.join("native-settings.json");
    if let Ok(text) = fs::read_to_string(path) {
        if let Ok(val) = serde_json::from_str::<Value>(&text) {
            if let Some(id) = val.get("extension_id").and_then(|v| v.as_str()) {
                let id = id.trim();
                if id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b)) {
                    return id.to_string();
                }
            }
        }
    }
    DEFAULT_EXTENSION_ID.to_string()
}

/// Constant-time comparison of two byte slices.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}
