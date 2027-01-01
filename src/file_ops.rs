//! Removing downloaded files.

use std::path::Path;
use std::thread;
use std::time::Duration;

/// Set to delete permanently instead of using the Recycle Bin. Used by the tests.
pub const PERMANENT_DELETE_ENV: &str = "YTDLP_STUDIO_PERMANENT_DELETE";

/// Leftovers of an unfinished download, which are useless to anyone who restores them.
pub fn is_partial_file(name: &str) -> bool {
    name.ends_with(".part")
        || name.ends_with(".ytdl")
        || name.contains(".part-Frag")
        || name.contains(".temp.")
}

/// Moves a finished file to the Recycle Bin, or deletes an unfinished one.
///
/// Retries briefly, because yt-dlp and FFmpeg can hold a file open just after they are stopped.
pub fn discard_file(path: &Path) -> bool {
    const ATTEMPTS: u32 = 6;
    if !path.is_file() {
        return false;
    }
    let permanent = std::env::var_os(PERMANENT_DELETE_ENV).is_some()
        || path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(is_partial_file);
    for attempt in 1..=ATTEMPTS {
        let removed = if permanent {
            std::fs::remove_file(path).is_ok()
        } else {
            recycle(path)
        };
        if removed {
            return true;
        }
        if attempt < ATTEMPTS {
            thread::sleep(Duration::from_millis(80));
        }
    }
    false
}

#[cfg(windows)]
fn recycle(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE,
        SHFILEOPSTRUCTW,
    };

    // The shell needs a full path with backslashes. A relative one would be deleted for good.
    let Ok(full) = std::path::absolute(path) else {
        return false;
    };
    // The Recycle Bin cannot hold paths this long, so these can only be deleted.
    const SHELL_PATH_LIMIT: usize = 260;
    if full.as_os_str().encode_wide().count() >= SHELL_PATH_LIMIT {
        return std::fs::remove_file(&full).is_ok();
    }
    // The list of files ends with an empty entry, hence two terminators.
    let from: Vec<u16> = full.as_os_str().encode_wide().chain([0, 0]).collect();
    // SAFETY: an all-zero SHFILEOPSTRUCTW is valid: every pointer in it may be null.
    let mut operation: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    operation.wFunc = FO_DELETE;
    operation.pFrom = from.as_ptr();
    operation.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT) as u16;
    // SAFETY: `operation` is initialised and `from` outlives the call.
    let code = unsafe { SHFileOperationW(&mut operation) };
    code == 0 && !path.exists()
}

#[cfg(not(windows))]
fn recycle(path: &Path) -> bool {
    std::fs::remove_file(path).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_partial_files() {
        for name in ["a.mp4.part", "a.f137.mp4.part-Frag12", "a.mp4.ytdl", "a.temp.mp4"] {
            assert!(is_partial_file(name), "{name}");
        }
        for name in ["a.mp4", "party.jpg", "a.en.vtt"] {
            assert!(!is_partial_file(name), "{name}");
        }
    }
}
