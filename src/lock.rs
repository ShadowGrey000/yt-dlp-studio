use fs2::FileExt;
use std::fs::{File, OpenOptions};
use std::path::Path;
use std::thread;
use std::time::Duration;

use crate::config;

pub struct SingleInstanceLock {
    _file: File,
}

impl SingleInstanceLock {
    pub fn try_acquire(data_dir: &Path) -> Result<Option<Self>, String> {
        Self::try_acquire_named(data_dir, "app.lock")
    }

    pub fn try_acquire_named(data_dir: &Path, lock_name: &str) -> Result<Option<Self>, String> {
        std::fs::create_dir_all(data_dir)
            .map_err(|e| format!("Could not create data directory: {e}"))?;
        let lock_path = data_dir.join(lock_name);
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(&lock_path)
            .map_err(|e| format!("Could not open app lock file: {e}"))?;

        match file.try_lock_exclusive() {
            Ok(()) => Ok(Some(Self { _file: file })),
            Err(_) => Ok(None),
        }
    }
}

#[cfg(windows)]
fn find_gui_window() -> windows_sys::Win32::Foundation::HWND {
    let title: Vec<u16> = "yt-dlp Studio".encode_utf16().chain([0]).collect();
    // SAFETY: `title` is terminated and outlives the call.
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW(std::ptr::null(), title.as_ptr())
    }
}

/// Asks the desktop window to close, as if the user had closed it.
pub fn close_gui_window() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        let window = find_gui_window();
        if !window.is_null() {
            // SAFETY: posting a message is safe even if the window closes in the meantime.
            unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
        }
    }
}

/// Bring an already-open `yt-dlp Studio` desktop window to the foreground.
#[cfg(windows)]
pub fn focus_existing_gui_window() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
    };

    unsafe {
        let hwnd = find_gui_window();
        if !hwnd.is_null() {
            ShowWindow(hwnd, SW_SHOW);
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
            return true;
        }
    }
    false
}

#[cfg(not(windows))]
pub fn focus_existing_gui_window() -> bool {
    false
}

/// Ask an already-running yt-dlp Studio host on `127.0.0.1:<port>` to open/focus its GUI window.
pub fn notify_existing_instance(data_dir: &Path, port: u16) -> bool {
    let url = format!("http://127.0.0.1:{port}/open");
    for _ in 0..25 {
        if let Some(token) = config::read_token(data_dir) {
            let resp = ureq::post(&url)
                .timeout(Duration::from_secs(2))
                .set("X-YTDLP-Token", &token)
                .set("Content-Type", "application/json")
                .send_string("{}");
            if let Ok(r) = resp {
                if r.status() == 200 {
                    return true;
                }
            }
        }
        thread::sleep(Duration::from_millis(150));
    }
    false
}
