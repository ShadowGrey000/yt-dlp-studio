//! Starts the background service when the user signs in to Windows.

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "yt-dlp Studio";

#[cfg(windows)]
pub fn is_enabled() -> bool {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|key| key.get_value::<String, _>(VALUE_NAME))
        .is_ok()
}

#[cfg(windows)]
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let describe = |e: std::io::Error| format!("Could not change the Windows startup setting: {e}");
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(RUN_KEY)
        .map_err(describe)?;
    if enabled {
        let exe = std::env::current_exe().map_err(describe)?;
        let command = format!("\"{}\" --background", exe.display());
        return key.set_value(VALUE_NAME, &command).map_err(describe);
    }
    match key.delete_value(VALUE_NAME) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(describe(e)),
        _ => Ok(()),
    }
}

#[cfg(not(windows))]
pub fn is_enabled() -> bool {
    false
}

#[cfg(not(windows))]
pub fn set_enabled(_enabled: bool) -> Result<(), String> {
    Err("Starting with the system is only supported on Windows.".to_string())
}
