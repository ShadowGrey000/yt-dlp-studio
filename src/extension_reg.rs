use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};

use crate::config::{NATIVE_HOST_NAME, read_extension_id};

#[derive(Debug, Clone)]
pub struct ExtensionRegistrationStatus {
    pub chrome_registered: bool,
    pub edge_registered: bool,
    pub manifest_path: PathBuf,
    pub host_exe_path: PathBuf,
    pub host_exe_exists: bool,
    pub extension_id: String,
}

pub fn manifest_file_path(data_dir: &Path) -> PathBuf {
    data_dir.join("extension-host").join("native-host.json")
}

pub fn preferred_manifest_path(root: &Path, data_dir: &Path) -> PathBuf {
    if root.is_dir() {
        root.join("native-host.json")
    } else {
        manifest_file_path(data_dir)
    }
}

pub fn native_host_exe_path(root: &Path) -> PathBuf {
    let exe_name = if cfg!(windows) {
        "yt-dlp-studio-native-host.exe"
    } else {
        "yt-dlp-studio-native-host"
    };
    let direct = root.join(exe_name);
    if direct.is_file() {
        return direct;
    }
    if let Ok(cur_exe) = std::env::current_exe() {
        if let Some(dir) = cur_exe.parent() {
            let sibling = dir.join(exe_name);
            if sibling.is_file() {
                return sibling;
            }
        }
    }
    direct
}

#[cfg(windows)]
pub fn check_status(root: &Path, data_dir: &Path) -> ExtensionRegistrationStatus {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let manifest_path = preferred_manifest_path(root, data_dir);
    let host_exe_path = native_host_exe_path(root);
    let extension_id = read_extension_id(root);
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);

    let check_browser = |subkey: &str| -> bool {
        let Ok(key) = hkcu.open_subkey(subkey) else {
            return false;
        };
        let Ok(val): Result<String, _> = key.get_value("") else {
            return false;
        };
        Path::new(&val).is_file()
    };

    let chrome_key = format!(r"Software\Google\Chrome\NativeMessagingHosts\{NATIVE_HOST_NAME}");
    let edge_key = format!(r"Software\Microsoft\Edge\NativeMessagingHosts\{NATIVE_HOST_NAME}");

    ExtensionRegistrationStatus {
        chrome_registered: check_browser(&chrome_key),
        edge_registered: check_browser(&edge_key),
        manifest_path,
        host_exe_exists: host_exe_path.is_file(),
        host_exe_path,
        extension_id,
    }
}

#[cfg(not(windows))]
pub fn check_status(root: &Path, data_dir: &Path) -> ExtensionRegistrationStatus {
    let manifest_path = manifest_file_path(data_dir);
    let host_exe_path = native_host_exe_path(root);
    ExtensionRegistrationStatus {
        chrome_registered: manifest_path.is_file(),
        edge_registered: false,
        manifest_path,
        host_exe_exists: host_exe_path.is_file(),
        host_exe_path,
        extension_id: read_extension_id(root),
    }
}

#[cfg(windows)]
pub fn connect_extension(root: &Path, data_dir: &Path) -> Result<String, String> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let host_exe = native_host_exe_path(root);
    if !host_exe.is_file() {
        return Err(format!(
            "Native host executable not found at {}. Build or keep yt-dlp-studio-native-host.exe next to yt-dlp-studio.exe.",
            host_exe.display()
        ));
    }

    let extension_id = read_extension_id(root);
    let manifest_path = preferred_manifest_path(root, data_dir);
    if let Some(parent) = manifest_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Could not create extension-host directory: {e}"))?;
    }

    let manifest = json!({
        "name": NATIVE_HOST_NAME,
        "description": "yt-dlp Studio background download connection",
        "path": host_exe.to_string_lossy(),
        "type": "stdio",
        "allowed_origins": [
            format!("chrome-extension://{extension_id}/")
        ]
    });

    let serialized = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("Could not serialize native manifest: {e}"))?;
    fs::write(&manifest_path, serialized)
        .map_err(|e| format!("Could not write native-host.json: {e}"))?;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let manifest_str = manifest_path.to_string_lossy().into_owned();
    for browser_root in [
        r"Software\Google\Chrome\NativeMessagingHosts",
        r"Software\Microsoft\Edge\NativeMessagingHosts",
    ] {
        let subkey = format!(r"{browser_root}\{NATIVE_HOST_NAME}");
        let (key, _) = hkcu
            .create_subkey(&subkey)
            .map_err(|e| format!("Could not register {subkey}: {e}"))?;
        key.set_value("", &manifest_str)
            .map_err(|e| format!("Could not write registry value for {subkey}: {e}"))?;
    }
    // Also register for other installed Chromium browsers if present on this PC
    for (parent_root, browser_root) in [
        (r"Software\BraveSoftware\Brave-Browser", r"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts"),
        (r"Software\Chromium", r"Software\Chromium\NativeMessagingHosts"),
        (r"Software\Vivaldi", r"Software\Vivaldi\NativeMessagingHosts"),
        (r"Software\Opera Software\Opera Stable", r"Software\Opera Software\Opera Stable\NativeMessagingHosts"),
    ] {
        if hkcu.open_subkey(parent_root).is_ok() {
            let subkey = format!(r"{browser_root}\{NATIVE_HOST_NAME}");
            if let Ok((key, _)) = hkcu.create_subkey(&subkey) {
                let _ = key.set_value("", &manifest_str);
            }
        }
    }

    Ok(format!(
        "Extension connected for Chrome and Edge (ID: {extension_id}). Reload the extension to activate automatic background downloads."
    ))
}

#[cfg(not(windows))]
pub fn connect_extension(_root: &Path, _data_dir: &Path) -> Result<String, String> {
    Err("Windows registry registration is only supported on Windows.".to_string())
}

#[cfg(windows)]
pub fn disconnect_extension(data_dir: &Path) -> Result<String, String> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    for browser_root in [
        r"Software\Google\Chrome\NativeMessagingHosts",
        r"Software\Microsoft\Edge\NativeMessagingHosts",
        r"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts",
        r"Software\Chromium\NativeMessagingHosts",
        r"Software\Vivaldi\NativeMessagingHosts",
        r"Software\Opera Software\Opera Stable\NativeMessagingHosts",
    ] {
        let subkey = format!(r"{browser_root}\{NATIVE_HOST_NAME}");
        let _ = hkcu.delete_subkey_all(&subkey);
    }

    let manifest_path = manifest_file_path(data_dir);
    if manifest_path.is_file() {
        let _ = fs::remove_file(&manifest_path);
    }

    Ok("Extension disconnected from Chrome and Edge. Your saved settings were preserved.".to_string())
}

#[cfg(not(windows))]
pub fn disconnect_extension(_data_dir: &Path) -> Result<String, String> {
    Ok("Extension disconnected.".to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserKind {
    Chrome,
    Edge,
}

pub fn extracted_extension_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("chrome-extension")
}

/// Extracts `yt-dlp-chrome-extension.zip` into `%LOCALAPPDATA%\yt-dlp-studio\chrome-extension\`.
pub fn extract_extension_bundle(root: &Path, data_dir: &Path) -> Result<PathBuf, String> {
    let zip_src = root.join("yt-dlp-chrome-extension.zip");
    if !zip_src.is_file() {
        return Err(format!(
            "yt-dlp-chrome-extension.zip was not found in {}.",
            root.display()
        ));
    }
    let dest = extracted_extension_dir(data_dir);
    fs::create_dir_all(&dest)
        .map_err(|e| format!("Could not create extension folder: {e}"))?;

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let tar_status = Command::new("tar")
            .args([
                "-xf",
                &zip_src.to_string_lossy(),
                "-C",
                &dest.to_string_lossy(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();

        let extracted_ok = tar_status.map(|s| s.success()).unwrap_or(false)
            && dest.join("manifest.json").is_file();

        if !extracted_ok {
            let ps_cmd = format!(
                "Expand-Archive -Path '{}' -DestinationPath '{}' -Force",
                zip_src.to_string_lossy().replace('\'', "''"),
                dest.to_string_lossy().replace('\'', "''")
            );
            let ps_status = Command::new("powershell")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps_cmd])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .map_err(|e| format!("Could not extract extension zip: {e}"))?;
            if !ps_status.success() || !dest.join("manifest.json").is_file() {
                return Err("Failed to extract yt-dlp-chrome-extension.zip.".to_string());
            }
        }
    }

    Ok(dest)
}

#[cfg(windows)]
pub fn find_browser_exe(browser: BrowserKind) -> Option<PathBuf> {
    let rels: &[&str] = match browser {
        BrowserKind::Chrome => &[r"Google\Chrome\Application\chrome.exe"],
        BrowserKind::Edge => &[r"Microsoft\Edge\Application\msedge.exe"],
    };
    for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Ok(base) = std::env::var(var) {
            for rel in rels {
                let candidate = PathBuf::from(&base).join(rel);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    let bin = match browser {
        BrowserKind::Chrome => "chrome",
        BrowserKind::Edge => "msedge",
    };
    which::which(bin).ok()
}

/// One-click guided install:
/// 1. Extracts the extension into `%LOCALAPPDATA%\yt-dlp-studio\chrome-extension\`
/// 2. Connects Native Messaging registry entries
/// 3. Launches Chrome or Edge directly to `chrome://extensions` / `edge://extensions`
pub fn add_extension_to_browser(
    root: &Path,
    data_dir: &Path,
    browser: BrowserKind,
) -> Result<(PathBuf, String), String> {
    let ext_dir = extract_extension_bundle(root, data_dir)?;
    let _ = connect_extension(root, data_dir);

    let (name, ext_url) = match browser {
        BrowserKind::Chrome => ("Chrome", "chrome://extensions"),
        BrowserKind::Edge => ("Edge", "edge://extensions"),
    };

    #[cfg(windows)]
    {
        if let Some(exe) = find_browser_exe(browser) {
            std::process::Command::new(exe)
                .arg(ext_url)
                .spawn()
                .map_err(|e| format!("Could not open {name}: {e}"))?;
        } else {
            return Err(format!(
                "{name} was not found on this PC. Extension extracted to {}.",
                ext_dir.display()
            ));
        }
    }

    Ok((
        ext_dir.clone(),
        format!(
            "Opened {name} Extensions & connected native host. Enable Developer mode, click Load unpacked, and paste the copied folder path."
        ),
    ))
}
