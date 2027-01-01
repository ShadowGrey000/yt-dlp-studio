//! Shows the installed yt-dlp version and updates it.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use crate::runner::unix_now;
use crate::tools::resolve_ytdlp;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Sites change often, so an older yt-dlp than this is likely to fail somewhere.
const OUTDATED_AFTER_DAYS: i64 = 45;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct YtDlpStatus {
    pub version: Option<String>,
    pub outdated: bool,
    pub updating: bool,
    /// Result of the last update, for the user.
    pub message: String,
}

#[derive(Clone)]
pub struct YtDlpUpdater {
    root: PathBuf,
    status: Arc<Mutex<YtDlpStatus>>,
}

impl YtDlpUpdater {
    pub fn new(root: PathBuf) -> Self {
        Self { root, status: Arc::default() }
    }

    pub fn status(&self) -> YtDlpStatus {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Reads the version in the background. Starting yt-dlp takes a second or two.
    pub fn refresh_version(&self) {
        let updater = self.clone();
        thread::spawn(move || {
            let version = read_version(&updater.root);
            updater.set_version(version);
        });
    }

    /// Updates in the background. Progress is reported through [`Self::status`].
    pub fn start_update(&self) -> Result<(), String> {
        {
            let mut status = self.status.lock().unwrap_or_else(|e| e.into_inner());
            if status.updating {
                return Err("yt-dlp is already being updated.".to_string());
            }
            status.updating = true;
            status.message = "Updating yt-dlp…".to_string();
        }
        let updater = self.clone();
        thread::spawn(move || {
            let message = match run_ytdlp(&updater.root, "--update") {
                Ok(output) => describe_update(&output),
                Err(e) => e,
            };
            updater.set_version(read_version(&updater.root));
            let mut status = updater.status.lock().unwrap_or_else(|e| e.into_inner());
            status.updating = false;
            status.message = message;
        });
        Ok(())
    }

    fn set_version(&self, version: Option<String>) {
        let today = (unix_now() / 86_400) as i64;
        let mut status = self.status.lock().unwrap_or_else(|e| e.into_inner());
        status.outdated = version
            .as_deref()
            .and_then(release_day)
            .is_some_and(|day| today - day > OUTDATED_AFTER_DAYS);
        status.version = version;
    }
}

/// Runs yt-dlp with one option and returns everything it printed.
fn run_ytdlp(root: &Path, option: &str) -> Result<String, String> {
    let tool = resolve_ytdlp(root, "yt-dlp")?;
    let mut cmd = Command::new(&tool.program);
    cmd.args(&tool.prefix_args)
        .args(["--ignore-config", "--no-colors", option])
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let output = cmd.output().map_err(|e| format!("Could not run yt-dlp: {e}"))?;
    Ok(format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    ))
}

fn read_version(root: &Path) -> Option<String> {
    let output = run_ytdlp(root, "--version").ok()?;
    let version = output.lines().next()?.trim();
    release_day(version).map(|_| version.to_string())
}

/// Picks the line of `yt-dlp --update` output that tells the user what happened.
fn describe_update(output: &str) -> String {
    let lines: Vec<&str> = output.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let find = |needle: &str| lines.iter().rev().find(|l| l.contains(needle)).copied();
    if let Some(line) = find("ERROR:") {
        return format!("Update failed: {}", line.trim_start_matches("ERROR:").trim());
    }
    find("Updated yt-dlp to")
        .or_else(|| find("is up to date"))
        .or(lines.last().copied())
        .unwrap_or("yt-dlp did not report a result.")
        .to_string()
}

/// Turns a version such as `2026.12.06` into days since 1970.
fn release_day(version: &str) -> Option<i64> {
    let mut parts = version.split('.').map(|p| p.parse::<i64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    if !(2020..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Counts years from March, so that leap days come last.
    let y = if month <= 2 { year - 1 } else { year };
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    Some(365 * y + y / 4 - y / 100 + y / 400 + day_of_year - 719_468)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_release_dates() {
        assert_eq!(release_day("2024.01.01"), Some(19_723));
        assert_eq!(release_day("2024.03.01"), Some(19_783));
        assert_eq!(release_day("2026.12.06.232841"), Some(20_793));
        assert_eq!(release_day("unknown"), None);
        assert_eq!(release_day("2026.13.01"), None);
    }

    #[test]
    fn reports_the_useful_line() {
        let updated = "Current version: stable@2026.11.01\nUpdating to stable@2026.12.06 ...\nUpdated yt-dlp to stable@2026.12.06 from yt-dlp/yt-dlp\n";
        assert_eq!(describe_update(updated), "Updated yt-dlp to stable@2026.12.06 from yt-dlp/yt-dlp");
        assert!(describe_update("x\nERROR: Unable to write to C:\\tools").starts_with("Update failed: Unable"));
    }
}
