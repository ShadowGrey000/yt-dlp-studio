//! The user's own named download presets, kept in `presets.json`.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::config::write_json_atomic;
use crate::model::DownloadSettings;

const MAX_PRESETS: usize = 50;
const MAX_NAME_CHARS: usize = 40;

static FILE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UserPreset {
    pub name: String,
    pub settings: Map<String, Value>,
}

fn file_path(data_dir: &Path) -> PathBuf {
    data_dir.join("presets.json")
}

pub fn load(data_dir: &Path) -> Vec<UserPreset> {
    std::fs::read_to_string(file_path(data_dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Saves a preset, replacing one with the same name. Settings that belong to one particular
/// video, such as its clip range, are left out.
pub fn save(data_dir: &Path, name: &str, settings: &Map<String, Value>) -> Result<Vec<UserPreset>, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS || name.chars().any(char::is_control) {
        return Err(format!("Give the preset a name of 1 to {MAX_NAME_CHARS} characters."));
    }
    let mut settings = DownloadSettings::from_json_map(settings);
    settings.clip_start.clear();
    settings.clip_end.clear();
    settings.playlist_items.clear();

    let _guard = FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut presets = load(data_dir);
    let preset = UserPreset { name: name.to_string(), settings: settings.to_json_map() };
    let same_name = |p: &UserPreset| p.name.to_lowercase() == name.to_lowercase();
    match presets.iter().position(same_name) {
        Some(i) => presets[i] = preset,
        None if presets.len() >= MAX_PRESETS => {
            return Err(format!("You can keep up to {MAX_PRESETS} presets. Delete one first."));
        }
        None => presets.push(preset),
    }
    write_json_atomic(&file_path(data_dir), &presets)?;
    Ok(presets)
}

pub fn delete(data_dir: &Path, name: &str) -> Result<Vec<UserPreset>, String> {
    let _guard = FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut presets = load(data_dir);
    presets.retain(|p| p.name != name);
    write_json_atomic(&file_path(data_dir), &presets)?;
    Ok(presets)
}
