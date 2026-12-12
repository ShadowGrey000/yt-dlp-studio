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
        std::fs::create_dir_all(data_dir)
            .map_err(|e| format!("Could not create data directory: {e}"))?;
        let lock_path = data_dir.join("app.lock");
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
