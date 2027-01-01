use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use crate::config::AppSettings;
use crate::diagnose::diagnose;
use crate::file_ops::{discard_file, is_partial_file};
use crate::media_preview::MediaPreview;
use crate::model::{
    archive_file, build_execution_spec, is_valid_url, is_youtube_url, normalize_directory,
    validate_playlist_items,
};
use crate::tools::{augmented_path, resolve_ytdlp};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

const MAX_LOGS: usize = 500;
const MAX_JOBS: usize = 500;
const MAX_BATCH_ITEMS: usize = 2000;
/// Part of the line yt-dlp prints when the download archive already lists an item.
const ALREADY_IN_ARCHIVE: &str = "has already been recorded in the archive";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PlaylistEntry {
    pub index: usize,
    pub id: String,
    pub title: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    pub duration_label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uploader: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
    /// Announced, but not online yet.
    #[serde(default)]
    pub upcoming: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PlaylistFetchResult {
    pub source_url: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uploader: Option<String>,
    pub is_playlist: bool,
    pub entries: Vec<PlaylistEntry>,
}

pub fn format_duration_label(seconds: Option<f64>) -> String {
    let Some(s) = seconds else {
        return "—".to_string();
    };
    if !s.is_finite() || s < 0.0 {
        return "—".to_string();
    }
    let total = s.round() as u64;
    let hours = total / 3600;
    let mins = (total % 3600) / 60;
    let secs = total % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins}:{secs:02}")
    }
}

fn resolve_entry_url(entry: &Map<String, Value>, source_url: &str) -> Option<String> {
    if let Some(wu) = entry.get("webpage_url").and_then(|v| v.as_str()) {
        let trimmed = wu.trim();
        if is_valid_url(trimmed) {
            return Some(trimmed.to_string());
        }
    }
    if let Some(u) = entry.get("url").and_then(|v| v.as_str()) {
        let trimmed = u.trim();
        if is_valid_url(trimmed) {
            return Some(trimmed.to_string());
        }
    }
    let id = entry
        .get("id")
        .and_then(|v| v.as_str())
        .or_else(|| entry.get("url").and_then(|v| v.as_str()))
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())?;

    let ie_key = entry
        .get("ie_key")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_yt = ie_key.contains("youtube") || is_youtube_url(source_url);
    if is_yt {
        let base = if source_url.to_ascii_lowercase().contains("music.youtube.com") {
            "https://music.youtube.com/watch?v="
        } else {
            "https://www.youtube.com/watch?v="
        };
        let candidate = format!("{base}{id}");
        if is_valid_url(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn collect_playlist_entries(
    node: &Map<String, Value>,
    source_url: &str,
    out: &mut Vec<PlaylistEntry>,
) {
    if let Some(Value::Array(entries)) = node.get("entries") {
        for item in entries {
            let Some(obj) = item.as_object() else {
                continue;
            };
            if obj.get("entries").and_then(|v| v.as_array()).is_some() {
                collect_playlist_entries(obj, source_url, out);
                continue;
            }
            if out.len() >= MAX_BATCH_ITEMS {
                break;
            }
            let title_raw = obj
                .get("title")
                .and_then(|v| v.as_str())
                .map(|s| s.trim())
                .unwrap_or("");
            let duration = obj
                .get("duration")
                .and_then(|v| v.as_f64())
                .filter(|d| d.is_finite() && *d >= 0.0);

            // Skip completely unavailable YouTube deleted/private placeholders
            let lower_title = title_raw.to_ascii_lowercase();
            if duration.is_none()
                && (lower_title == "[deleted video]"
                    || lower_title == "[private video]"
                    || lower_title == "[unavailable video]")
            {
                continue;
            }

            let Some(url) = resolve_entry_url(obj, source_url) else {
                continue;
            };
            let id = obj
                .get("id")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| url.clone());
            let title = if title_raw.is_empty() {
                id.clone()
            } else {
                title_raw.to_string()
            };
            let index = obj
                .get("playlist_index")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize)
                .filter(|&n| n > 0)
                .unwrap_or(out.len() + 1);
            let uploader = obj
                .get("uploader")
                .or_else(|| obj.get("channel"))
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let thumbnail = obj
                .get("thumbnail")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    obj.get("thumbnails")
                        .and_then(|v| v.as_array())
                        .and_then(|arr| arr.last())
                        .and_then(|t| t.get("url"))
                        .and_then(|u| u.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                });

            out.push(PlaylistEntry {
                index,
                id,
                title,
                url,
                duration,
                duration_label: format_duration_label(duration),
                uploader,
                thumbnail,
                upcoming: obj.get("live_status").and_then(|v| v.as_str()) == Some("is_upcoming"),
            });
        }
    }
}

pub fn parse_playlist_json(data: &Value, source_url: &str) -> PlaylistFetchResult {
    let Some(root) = data.as_object() else {
        return PlaylistFetchResult {
            source_url: source_url.to_string(),
            title: "Playlist".to_string(),
            uploader: None,
            is_playlist: false,
            entries: Vec::new(),
        };
    };

    let has_entries = root.get("entries").and_then(|v| v.as_array()).is_some();
    let title = root
        .get("title")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| if has_entries { "Playlist".to_string() } else { "Media".to_string() });
    let uploader = root
        .get("uploader")
        .or_else(|| root.get("channel"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut entries = Vec::new();
    if has_entries {
        collect_playlist_entries(root, source_url, &mut entries);
    } else if let Some(url) = resolve_entry_url(root, source_url).or_else(|| {
        if is_valid_url(source_url) {
            Some(source_url.to_string())
        } else {
            None
        }
    }) {
        let duration = root
            .get("duration")
            .and_then(|v| v.as_f64())
            .filter(|d| d.is_finite() && *d >= 0.0);
        let id = root
            .get("id")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| url.clone());
        let thumbnail = root
            .get("thumbnail")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        entries.push(PlaylistEntry {
            index: 1,
            id,
            title: title.clone(),
            url,
            duration,
            duration_label: format_duration_label(duration),
            uploader: uploader.clone(),
            thumbnail,
            upcoming: root.get("live_status").and_then(|v| v.as_str()) == Some("is_upcoming"),
        });
    }

    PlaylistFetchResult {
        source_url: source_url.to_string(),
        title,
        uploader,
        is_playlist: has_entries,
        entries,
    }
}

/// Core pipelining scheduler check:
/// Allows launching a new download whenever a download slot is free (`dl < max_dl`),
/// processing is not overloaded (`pp <= max_pp`), and total in-flight jobs stay within
/// the combined pipeline capacity (`dl + pp < max_dl + max_pp`).
/// Thus when `max_dl = 1, max_pp = 1` and file #1 finishes downloading and enters processing
/// (`dl = 0, pp = 1`), file #2 immediately starts downloading while file #1 is processing.
pub fn can_launch_slots(dl: usize, pp: usize, max_dl: usize, max_pp: usize) -> bool {
    dl < max_dl && pp <= max_pp && (dl + pp) < (max_dl + max_pp)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    Extracting,
    Downloading,
    Postprocessing,
    Cancelling,
    Finished,
    Error,
    Cancelled,
}

impl JobStatus {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Finished | Self::Error | Self::Cancelled)
    }

    pub fn is_downloading_phase(self) -> bool {
        matches!(self, Self::Extracting | Self::Downloading)
    }

    pub fn is_processing_phase(self) -> bool {
        matches!(self, Self::Postprocessing)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Extracting => "extracting",
            Self::Downloading => "downloading",
            Self::Postprocessing => "postprocessing",
            Self::Cancelling => "cancelling",
            Self::Finished => "finished",
            Self::Error => "error",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobSnapshot {
    pub job_id: String,
    pub title: String,
    pub urls: Vec<String>,
    pub format_summary: String,
    pub directory: String,
    pub output_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_total: Option<usize>,
    pub status: JobStatus,
    pub phase_label: String,
    pub percent: Option<f64>,
    pub progress_known: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress_kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip_elapsed: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip_duration: Option<String>,
    pub stream_number: usize,
    pub speed: String,
    pub size: String,
    pub eta: String,
    pub cursor: usize,
    pub logs: Vec<String>,
    /// What to do about a failure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_hint: Option<String>,
    /// Nothing was downloaded, because the download archive already lists it.
    #[serde(default)]
    pub skipped: bool,
}

impl JobSnapshot {
    /// Label for the button that runs this job again, or `None` if there is no reason to.
    pub fn retry_label(&self) -> Option<&'static str> {
        match self.status {
            JobStatus::Cancelled => Some("Resume"),
            JobStatus::Error => Some("Redownload"),
            JobStatus::Finished if self.skipped => Some("Download anyway"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueItemSummary {
    pub id: String,
    pub title: String,
    pub urls: Vec<String>,
    pub format_summary: String,
    pub directory: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_total: Option<usize>,
    /// Unix time at which this item starts by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_at: Option<u64>,
    /// Why the item is waiting, such as the error before a retry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub payload: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct QueueEntry {
    id: String,
    title: String,
    urls: Vec<String>,
    format_summary: String,
    directory: String,
    #[serde(default)]
    playlist_id: Option<String>,
    #[serde(default)]
    playlist_title: Option<String>,
    #[serde(default)]
    playlist_index: Option<usize>,
    #[serde(default)]
    playlist_total: Option<usize>,
    #[serde(default)]
    start_at: Option<u64>,
    #[serde(default)]
    note: Option<String>,
    /// How often this download was already retried automatically.
    #[serde(default)]
    attempt: usize,
    payload: Map<String, Value>,
}

impl QueueEntry {
    /// Builds an entry from a request. A `startAt` time moves out of the payload, so it applies once.
    fn from_payload(mut payload: Map<String, Value>) -> Self {
        let start_at = payload.remove("startAt").and_then(|v| v.as_u64());
        let (title, urls, format_summary, directory) = summarize_payload(&payload);
        let (playlist_id, playlist_title, playlist_index, playlist_total) =
            extract_playlist_meta(&payload);
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            title,
            urls,
            format_summary,
            directory,
            playlist_id,
            playlist_title,
            playlist_index,
            playlist_total,
            start_at,
            note: None,
            attempt: 0,
            payload,
        }
    }
}

/// The link in `url`, or the first one in `urls`.
fn requested_url(payload: &Map<String, Value>) -> Result<String, (u16, String)> {
    let first = payload.get("urls").and_then(|v| v.as_array()).and_then(|a| a.first());
    let url = [payload.get("url"), first]
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .map(str::trim)
        .find(|s| !s.is_empty())
        .ok_or_else(|| (400, "Enter a valid playlist URL.".to_string()))?;
    if !is_valid_url(url) {
        return Err((400, "Use a complete HTTP or HTTPS link.".to_string()));
    }
    Ok(url.to_string())
}

/// Seconds since 1970.
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Waits 15 seconds before the first automatic retry, then 1, 4 and 16 minutes.
fn retry_delay_seconds(attempt: usize) -> u64 {
    15 * 4u64.pow(attempt.min(4) as u32)
}

/// What finished since downloads last stopped, for one summary notification.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FinishedReport {
    pub finished: usize,
    pub failed: usize,
    pub last_title: String,
    pub last_error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedJob {
    job_id: String,
    title: String,
    urls: Vec<String>,
    format_summary: String,
    directory: String,
    output_path: Option<String>,
    #[serde(default)]
    output_paths: Vec<String>,
    #[serde(default)]
    playlist_id: Option<String>,
    #[serde(default)]
    playlist_title: Option<String>,
    #[serde(default)]
    playlist_index: Option<usize>,
    #[serde(default)]
    playlist_total: Option<usize>,
    payload: Map<String, Value>,
    status: JobStatus,
    phase_label: String,
    percent: Option<f64>,
    progress_known: bool,
    size: String,
    #[serde(default)]
    logs: Vec<String>,
    #[serde(default)]
    error_hint: Option<String>,
    #[serde(default)]
    skipped: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct PersistedSessionState {
    queue: Vec<QueueEntry>,
    jobs: Vec<PersistedJob>,
}

struct JobRecord {
    job_id: String,
    title: String,
    urls: Vec<String>,
    format_summary: String,
    directory: String,
    output_path: Option<String>,
    output_paths: Vec<String>,
    playlist_id: Option<String>,
    playlist_title: Option<String>,
    playlist_index: Option<usize>,
    playlist_total: Option<usize>,
    payload: Map<String, Value>,
    status: JobStatus,
    phase_label: String,
    percent: Option<f64>,
    progress_known: bool,
    progress_kind: Option<String>,
    clip_elapsed: Option<String>,
    clip_duration: Option<String>,
    stream_key: String,
    stream_number: usize,
    speed: String,
    size: String,
    eta: String,
    logs: VecDeque<String>,
    cursor: usize,
    clip_requested: bool,
    clip_duration_seconds: Option<f64>,
    ffmpeg_progress: HashMap<String, String>,
    cancel: Arc<AtomicBool>,
    requeued: bool,
    child_pid: Option<u32>,
    attempt: usize,
    error_hint: Option<String>,
    skipped: bool,
}

fn extract_playlist_meta(
    payload: &Map<String, Value>,
) -> (Option<String>, Option<String>, Option<usize>, Option<usize>) {
    let pid = payload
        .get("playlistId")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let ptitle = payload
        .get("playlistTitle")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let pidx = payload
        .get("playlistIndex")
        .and_then(|v| v.as_u64())
        .map(|n| n as usize)
        .filter(|&n| n > 0);
    let ptotal = payload
        .get("playlistTotal")
        .and_then(|v| v.as_u64())
        .map(|n| n as usize)
        .filter(|&n| n > 0);
    (pid, ptitle, pidx, ptotal)
}

impl JobRecord {
    fn new(
        job_id: String,
        title: String,
        urls: Vec<String>,
        format_summary: String,
        directory: String,
        payload: Map<String, Value>,
        clip_requested: bool,
        clip_duration_seconds: Option<f64>,
    ) -> Self {
        let (playlist_id, playlist_title, playlist_index, playlist_total) =
            extract_playlist_meta(&payload);
        Self {
            job_id,
            title,
            urls,
            format_summary,
            directory,
            output_path: None,
            output_paths: Vec::new(),
            playlist_id,
            playlist_title,
            playlist_index,
            playlist_total,
            payload,
            status: JobStatus::Extracting,
            phase_label: "Reading media information…".to_string(),
            percent: None,
            progress_known: false,
            progress_kind: None,
            clip_elapsed: None,
            clip_duration: None,
            stream_key: String::new(),
            stream_number: 0,
            speed: "—".to_string(),
            size: "—".to_string(),
            eta: "—".to_string(),
            logs: VecDeque::with_capacity(MAX_LOGS),
            cursor: 0,
            clip_requested,
            clip_duration_seconds,
            ffmpeg_progress: HashMap::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            requeued: false,
            child_pid: None,
            attempt: 0,
            error_hint: None,
            skipped: false,
        }
    }

    /// The request for running this job again. Repeating a skipped one means the user wants it.
    fn retry_payload(&self) -> Map<String, Value> {
        let mut payload = self.payload.clone();
        if self.skipped {
            payload.insert("forceDownload".to_string(), Value::Bool(true));
        }
        payload
    }

    fn push_log(&mut self, line: &str) {
        let truncated: String = line.chars().take(8192).collect();
        self.logs.push_back(truncated);
        self.cursor += 1;
        while self.logs.len() > MAX_LOGS {
            self.logs.pop_front();
        }
    }

    fn snapshot(&self, from_cursor: usize) -> JobSnapshot {
        let base = self.cursor.saturating_sub(self.logs.len());
        let skip = from_cursor.saturating_sub(base);
        let logs = self.logs.iter().skip(skip).cloned().collect();
        JobSnapshot {
            job_id: self.job_id.clone(),
            title: self.title.clone(),
            urls: self.urls.clone(),
            format_summary: self.format_summary.clone(),
            directory: self.directory.clone(),
            output_path: self.output_path.clone(),
            playlist_id: self.playlist_id.clone(),
            playlist_title: self.playlist_title.clone(),
            playlist_index: self.playlist_index,
            playlist_total: self.playlist_total,
            status: self.status,
            phase_label: self.phase_label.clone(),
            percent: self.percent,
            progress_known: self.progress_known,
            progress_kind: self.progress_kind.clone(),
            clip_elapsed: self.clip_elapsed.clone(),
            clip_duration: self.clip_duration.clone(),
            stream_number: self.stream_number,
            speed: self.speed.clone(),
            size: self.size.clone(),
            eta: self.eta.clone(),
            cursor: self.cursor,
            logs,
            error_hint: self.error_hint.clone(),
            skipped: self.skipped,
        }
    }
}

fn summarize_payload(payload: &Map<String, Value>) -> (String, Vec<String>, String, String) {
    let urls: Vec<String> = payload
        .get("urls")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    let explicit_title = payload
        .get("title")
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());

    let title = if let Some(t) = explicit_title {
        t
    } else if urls.is_empty() {
        "Download".to_string()
    } else if urls.len() == 1 {
        urls[0].clone()
    } else {
        format!("{} (+{} more)", urls[0], urls.len() - 1)
    };

    let mode = payload
        .get("downloadMode")
        .and_then(|v| v.as_str())
        .unwrap_or("video-audio");
    let format_summary = if mode == "audio-only" {
        let fmt = payload
            .get("audioFormat")
            .and_then(|v| v.as_str())
            .unwrap_or("mp3")
            .to_uppercase();
        let q = payload
            .get("audioQuality")
            .and_then(|v| v.as_str())
            .unwrap_or("default");
        if q == "default" {
            format!("Audio only · {fmt}")
        } else if q == "0" {
            format!("Audio only · {fmt} · Best VBR")
        } else {
            format!("Audio only · {fmt} · {q}")
        }
    } else {
        let mode_lbl = if mode == "video-only" {
            "Video only"
        } else {
            "Video + audio"
        };
        let res = payload
            .get("resolution")
            .and_then(|v| v.as_str())
            .unwrap_or("best");
        let res_lbl = if res == "best" {
            "Best".to_string()
        } else {
            format!("{res}p")
        };
        let cont = payload
            .get("videoContainer")
            .and_then(|v| v.as_str())
            .unwrap_or("default");
        let cont_lbl = if cont == "default" {
            "Auto".to_string()
        } else {
            cont.to_uppercase()
        };
        format!("{mode_lbl} · {res_lbl} · {cont_lbl}")
    };

    let raw_dir = payload
        .get("directory")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let directory = normalize_directory(raw_dir).unwrap_or_default();

    (title, urls, format_summary, directory)
}

pub fn format_unit_size(value: Option<f64>) -> String {
    let Some(mut v) = value else {
        return "—".to_string();
    };
    if !v.is_finite() || v < 0.0 {
        return "—".to_string();
    }
    let units = ["B", "KiB", "MiB", "GiB", "TiB"];
    for (i, unit) in units.iter().enumerate() {
        if v < 1024.0 || i == units.len() - 1 {
            return format!("{v:.1} {unit}");
        }
        v /= 1024.0;
    }
    "—".to_string()
}

fn parse_non_neg_float(raw: &str) -> f64 {
    match raw.trim().parse::<f64>() {
        Ok(v) if v.is_finite() && v >= 0.0 => v,
        _ => 0.0,
    }
}

fn format_mm_ss(seconds: f64, pad_min: bool) -> String {
    let total = seconds.max(0.0) as u64;
    let mins = total / 60;
    let secs = total % 60;
    if pad_min {
        format!("{mins:02}:{secs:02}")
    } else {
        format!("{mins}:{secs:02}")
    }
}

/// Returns true if the job transitioned into Postprocessing (which frees a download slot).
fn update_job_line(job: &mut JobRecord, line: &str) -> bool {
    let was_processing = job.status.is_processing_phase();

    static FFMPEG_FIELD_RE: OnceLock<Regex> = OnceLock::new();
    let ffmpeg_re = FFMPEG_FIELD_RE.get_or_init(|| {
        Regex::new(r"^(frame|fps|stream_\d+_\d+_q|bitrate|total_size|out_time_us|out_time_ms|out_time|dup_frames|drop_frames|speed|progress)=(.*)$").unwrap()
    });

    if job.clip_requested {
        if let Some(caps) = ffmpeg_re.captures(line) {
            if job.cancel.load(Ordering::SeqCst) {
                return false;
            }
            let name = caps.get(1).unwrap().as_str();
            let val = caps.get(2).unwrap().as_str().trim();
            job.ffmpeg_progress
                .insert(name.to_string(), val.to_string());
            if name == "progress" {
                let raw_time = job
                    .ffmpeg_progress
                    .get("out_time_us")
                    .or_else(|| job.ffmpeg_progress.get("out_time_ms"))
                    .map(|s| s.as_str())
                    .unwrap_or("0");
                let elapsed = (parse_non_neg_float(raw_time) / 1_000_000.0).max(0.0);
                let duration = job.clip_duration_seconds;
                let pct = duration.and_then(|d| {
                    if d > 0.0 {
                        Some((elapsed / d * 100.0).min(99.9))
                    } else {
                        None
                    }
                });
                let speed_str = job
                    .ffmpeg_progress
                    .get("speed")
                    .cloned()
                    .unwrap_or_else(|| "—".to_string());
                let rate = speed_str
                    .trim_end_matches('x')
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|r| r.is_finite() && *r > 0.0)
                    .unwrap_or(0.0);
                let eta = match (duration, rate > 0.0) {
                    (Some(d), true) => Some(((d - elapsed).max(0.0)) / rate),
                    _ => None,
                };
                let total_size = job
                    .ffmpeg_progress
                    .get("total_size")
                    .and_then(|s| s.parse::<f64>().ok());

                job.status = JobStatus::Downloading;
                job.phase_label = "Downloading clip with FFmpeg…".to_string();
                job.percent = pct;
                job.progress_known = duration.is_some();
                job.progress_kind = Some("clip".to_string());
                job.clip_elapsed = Some(format_mm_ss(elapsed, false));
                job.clip_duration = Some(
                    duration
                        .map(|d| format_mm_ss(d, false))
                        .unwrap_or_default(),
                );
                job.speed = speed_str;
                job.size = format_unit_size(total_size);
                job.eta = eta
                    .map(|e| format_mm_ss(e, true))
                    .unwrap_or_else(|| "—".to_string());
            }
            return false;
        }
    }

    if let Some(rest) = line.strip_prefix("__YTDLP_PROGRESS__") {
        let values: Vec<&str> = rest.split('|').collect();
        if values.len() < 5 || job.cancel.load(Ordering::SeqCst) {
            return false;
        }
        let downloaded = parse_non_neg_float(values[0]);
        let total_raw = parse_non_neg_float(values[1]);
        let estimate = parse_non_neg_float(values[2]);
        let speed = parse_non_neg_float(values[3]);
        let eta = parse_non_neg_float(values[4]);
        let total = if total_raw > 0.0 { total_raw } else { estimate };
        let pct = if total > 0.0 {
            Some((100.0 * downloaded / total).min(100.0))
        } else {
            None
        };
        let stream_key = if values.len() >= 8 {
            format!("{}|{}", values[6], values[7])
        } else {
            "default".to_string()
        };
        if stream_key != job.stream_key {
            job.stream_key = stream_key;
            job.stream_number += 1;
        }
        let finished_stream = values.get(5).copied() == Some("finished");
        job.status = JobStatus::Downloading;
        job.phase_label = if finished_stream {
            "Media stream downloaded · preparing next step…".to_string()
        } else {
            "Downloading media stream…".to_string()
        };
        job.percent = pct;
        job.progress_known = total > 0.0;
        job.speed = if speed > 0.0 {
            format!("{}/s", format_unit_size(Some(speed)))
        } else {
            "—".to_string()
        };
        job.size = if total > 0.0 {
            format!(
                "{} / {}",
                format_unit_size(Some(downloaded)),
                format_unit_size(Some(total))
            )
        } else {
            format_unit_size(Some(downloaded))
        };
        job.eta = if values[4] != "NA" && !values[4].trim().is_empty() {
            format_mm_ss(eta, true)
        } else {
            "—".to_string()
        };
        return false;
    }

    if line.starts_with("__YTDLP_POSTPROCESS__") {
        if !job.cancel.load(Ordering::SeqCst) {
            job.status = JobStatus::Postprocessing;
            job.phase_label = "Processing media with FFmpeg…".to_string();
            job.progress_known = false;
            job.speed = "—".to_string();
            job.eta = "—".to_string();
        }
        return !was_processing && job.status.is_processing_phase();
    }

    job.push_log(line);

    let mut record_path = |raw: &str, update_title: bool| {
        let trimmed = raw.trim().trim_matches('"');
        if trimmed.is_empty() {
            return;
        }
        if update_title {
            job.output_path = Some(trimmed.to_string());
            if let Some(fname) = Path::new(trimmed).file_name().and_then(|f| f.to_str()) {
                if !fname.is_empty() {
                    job.title = fname.to_string();
                }
            }
        }
        if !job.output_paths.iter().any(|p| p == trimmed) {
            job.output_paths.push(trimmed.to_string());
        }
    };

    if let Some(dest) = line.strip_prefix("[download] Destination:") {
        record_path(dest, true);
        if job.clip_requested && !job.cancel.load(Ordering::SeqCst) {
            job.status = JobStatus::Downloading;
            job.phase_label = "Connecting to clip source…".to_string();
            job.percent = None;
            job.progress_known = false;
            job.progress_kind = Some("clip".to_string());
        }
    } else if let Some(rest) = line.strip_prefix("[download] ") {
        if let Some(already) = rest.strip_suffix(" has already been downloaded") {
            record_path(already, true);
        }
    } else if let Some(merged) = line.strip_prefix("[Merger] Merging formats into \"") {
        record_path(merged.trim_end_matches('"'), true);
    } else if let Some(audio_dest) = line.strip_prefix("[ExtractAudio] Destination:") {
        record_path(audio_dest, true);
    } else if let Some(idx) = line.find(" to: ") {
        if line.starts_with("[info] Writing ") {
            record_path(&line[idx + 5..], false);
        }
    }

    static PP_RE: OnceLock<Regex> = OnceLock::new();
    let pp_re = PP_RE.get_or_init(|| {
        Regex::new(r"^\[(Merger|ExtractAudio|VideoRemuxer|VideoConvertor|EmbedSubtitle|EmbedThumbnail|Metadata|Fixup\w*|ModifyChapters|ThumbnailsConvertor|SubtitlesConvertor|SponsorBlock|SplitChapters|MoveFiles|FFmpeg\w*)\]").unwrap()
    });
    if pp_re.is_match(line) && !job.cancel.load(Ordering::SeqCst) {
        job.status = JobStatus::Postprocessing;
        job.phase_label = "Processing media with FFmpeg…".to_string();
        job.progress_known = false;
        job.speed = "—".to_string();
        job.eta = "—".to_string();
    }

    !was_processing && job.status.is_processing_phase()
}

pub fn kill_process_tree(pid: u32) {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("taskkill");
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.status();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("kill")
            .args(["-TERM", &format!("-{pid}")])
            .status();
    }
}

fn stop_child(child: &mut Child) {
    if let Ok(Some(_)) = child.try_wait() {
        return;
    }
    let pid = child.id();
    kill_process_tree(pid);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(2) {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
}

struct JobStore {
    jobs: HashMap<String, JobRecord>,
    order: VecDeque<String>,
    active_job_id: Option<String>,
    queue: VecDeque<QueueEntry>,
    queue_running: bool,
    auto_start_queue: bool,
    max_concurrent: usize,
    max_concurrent_processing: usize,
    speed_limit_mb: f32,
    auto_retries: usize,
    report: FinishedReport,
}

impl JobStore {
    /// Position of the next entry that may start: a scheduled one whose time has come, or an
    /// ordinary one while the queue is running.
    fn next_ready(&self, now: u64) -> Option<usize> {
        self.queue.iter().position(|q| match q.start_at {
            Some(at) => at <= now,
            None => self.queue_running,
        })
    }

    fn has_unscheduled(&self) -> bool {
        self.queue.iter().any(|q| q.start_at.is_none())
    }

    fn running_count(&self) -> usize {
        self.jobs.values().filter(|j| !j.status.is_terminal()).count()
    }

    fn downloading_count(&self) -> usize {
        self.jobs
            .values()
            .filter(|j| j.status.is_downloading_phase())
            .count()
    }

    fn processing_count(&self) -> usize {
        self.jobs
            .values()
            .filter(|j| j.status.is_processing_phase())
            .count()
    }

    fn can_launch_download(&self) -> bool {
        can_launch_slots(
            self.downloading_count(),
            self.processing_count(),
            self.max_concurrent,
            self.max_concurrent_processing,
        )
    }
}

#[derive(Clone)]
pub struct JobManager {
    root: PathBuf,
    data_dir: Option<PathBuf>,
    store: Arc<Mutex<JobStore>>,
    /// Held while saving, so an older snapshot never overwrites a newer one.
    save_lock: Arc<Mutex<()>>,
}

impl JobManager {
    pub fn new(root: PathBuf) -> Self {
        Self::new_with_data_dir(root, None)
    }

    pub fn new_with_data_dir(root: PathBuf, data_dir: Option<PathBuf>) -> Self {
        let mut store = JobStore {
            jobs: HashMap::new(),
            order: VecDeque::new(),
            active_job_id: None,
            queue: VecDeque::new(),
            queue_running: false,
            auto_start_queue: false,
            max_concurrent: 2,
            max_concurrent_processing: 2,
            speed_limit_mb: 0.0,
            auto_retries: 0,
            report: FinishedReport::default(),
        };

        if let Some(ref dd) = data_dir {
            let state_path = dd.join("session-state.json");
            if let Ok(text) = std::fs::read_to_string(&state_path) {
                if let Ok(saved) = serde_json::from_str::<PersistedSessionState>(&text) {
                    for q in saved.queue {
                        store.queue.push_back(q);
                    }
                    for pj in saved.jobs.into_iter().take(MAX_JOBS) {
                        let restored_status = if pj.status.is_terminal() {
                            pj.status
                        } else {
                            JobStatus::Cancelled
                        };
                        let restored_phase = if pj.status.is_terminal() {
                            pj.phase_label
                        } else {
                            "Download interrupted — click Resume to continue".to_string()
                        };
                        let mut logs = VecDeque::new();
                        for line in pj.logs.into_iter().take(MAX_LOGS) {
                            logs.push_back(line);
                        }
                        let cursor = logs.len();
                        let jid = pj.job_id.clone();
                        store.order.push_back(jid.clone());
                        store.jobs.insert(
                            jid,
                            JobRecord {
                                job_id: pj.job_id,
                                title: pj.title,
                                urls: pj.urls,
                                format_summary: pj.format_summary,
                                directory: pj.directory,
                                output_path: pj.output_path,
                                output_paths: pj.output_paths,
                                playlist_id: pj.playlist_id,
                                playlist_title: pj.playlist_title,
                                playlist_index: pj.playlist_index,
                                playlist_total: pj.playlist_total,
                                payload: pj.payload,
                                status: restored_status,
                                phase_label: restored_phase,
                                percent: pj.percent,
                                progress_known: pj.progress_known,
                                progress_kind: None,
                                clip_elapsed: None,
                                clip_duration: None,
                                stream_key: String::new(),
                                stream_number: 0,
                                speed: "—".to_string(),
                                size: pj.size,
                                eta: if restored_status == JobStatus::Finished {
                                    "00:00".to_string()
                                } else {
                                    "—".to_string()
                                },
                                logs,
                                cursor,
                                clip_requested: false,
                                clip_duration_seconds: None,
                                ffmpeg_progress: HashMap::new(),
                                cancel: Arc::new(AtomicBool::new(false)),
                                requeued: false,
                                child_pid: None,
                                attempt: 0,
                                error_hint: pj.error_hint,
                                skipped: pj.skipped,
                            },
                        );
                    }
                }
            }
        }

        Self {
            root,
            data_dir,
            store: Arc::new(Mutex::new(store)),
            save_lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn save_session_state(&self) {
        let Some(ref dd) = self.data_dir else {
            return;
        };
        let _saving = self.save_lock.lock().unwrap_or_else(|e| e.into_inner());
        let persisted = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let queue: Vec<QueueEntry> = store
                .queue
                .iter()
                .map(|q| {
                    let mut clean = q.clone();
                    clean.payload.remove("cookiesTxt");
                    clean
                })
                .collect();
            let jobs: Vec<PersistedJob> = store
                .order
                .iter()
                .filter_map(|id| store.jobs.get(id))
                .map(|j| {
                    let tail_len = j.logs.len().min(80);
                    let logs: Vec<String> = j
                        .logs
                        .iter()
                        .skip(j.logs.len().saturating_sub(tail_len))
                        .cloned()
                        .collect();
                    let mut clean_payload = j.payload.clone();
                    clean_payload.remove("cookiesTxt");
                    PersistedJob {
                        job_id: j.job_id.clone(),
                        title: j.title.clone(),
                        urls: j.urls.clone(),
                        format_summary: j.format_summary.clone(),
                        directory: j.directory.clone(),
                        output_path: j.output_path.clone(),
                        output_paths: j.output_paths.clone(),
                        playlist_id: j.playlist_id.clone(),
                        playlist_title: j.playlist_title.clone(),
                        playlist_index: j.playlist_index,
                        playlist_total: j.playlist_total,
                        payload: clean_payload,
                        status: j.status,
                        phase_label: j.phase_label.clone(),
                        percent: j.percent,
                        progress_known: j.progress_known,
                        size: j.size.clone(),
                        logs,
                        error_hint: j.error_hint.clone(),
                        skipped: j.skipped,
                    }
                })
                .collect();
            PersistedSessionState { queue, jobs }
        };

        let _ = std::fs::create_dir_all(dd);
        let target = dd.join("session-state.json");
        let tmp = dd.join("session-state.tmp");
        if let Ok(json) = serde_json::to_string_pretty(&persisted) {
            if std::fs::write(&tmp, json).is_ok() {
                if std::fs::rename(&tmp, &target).is_err() {
                    let _ = std::fs::remove_file(&target);
                    let _ = std::fs::rename(&tmp, &target);
                }
            }
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn set_max_concurrent(&self, max: usize) {
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.max_concurrent = max.clamp(1, 32);
        }
        self.process_queue();
    }

    pub fn max_concurrent(&self) -> usize {
        self.store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .max_concurrent
    }

    pub fn set_max_concurrent_processing(&self, max: usize) {
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.max_concurrent_processing = max.clamp(1, 16);
        }
        self.process_queue();
    }

    pub fn max_concurrent_processing(&self) -> usize {
        self.store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .max_concurrent_processing
    }

    pub fn set_auto_start_queue(&self, enabled: bool) {
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store.auto_start_queue = enabled;
    }

    /// Applies the limits and retry count from the app settings.
    pub fn apply_app_settings(&self, settings: &AppSettings) {
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.speed_limit_mb = settings.speed_limit_mb;
            store.auto_retries = settings.auto_retries;
        }
        self.set_max_concurrent(settings.max_concurrent);
        self.set_max_concurrent_processing(settings.max_concurrent_processing);
    }

    /// Whether any queued item is waiting for its start time.
    pub fn has_scheduled(&self) -> bool {
        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store.queue.iter().any(|q| q.start_at.is_some())
    }

    /// Sets or clears the time at which a queued item starts by itself.
    pub fn schedule_queue_item(&self, id: &str, start_at: Option<u64>) -> Result<(), String> {
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = store.queue.iter_mut().find(|q| q.id == id) else {
                return Err("Queued item no longer exists.".to_string());
            };
            entry.start_at = start_at;
            entry.note = None;
        }
        self.save_session_state();
        self.process_queue();
        Ok(())
    }

    /// Returns what finished once nothing is left to run, and starts counting again.
    pub fn take_finished_report(&self) -> Option<FinishedReport> {
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let busy = store.running_count() > 0 || (store.queue_running && store.has_unscheduled());
        if busy || store.report == FinishedReport::default() {
            return None;
        }
        Some(std::mem::take(&mut store.report))
    }

    pub fn start_queue(&self) {
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.queue_running = true;
        }
        self.process_queue();
    }

    pub fn pause_queue(&self) {
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store.queue_running = false;
    }

    pub fn is_queue_running(&self) -> bool {
        self.store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .queue_running
    }

    pub fn has_active_job(&self) -> bool {
        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store.running_count() > 0
    }

    pub fn active_count(&self) -> usize {
        self.store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .running_count()
    }

    pub fn finished_count(&self) -> usize {
        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store.jobs.values().filter(|j| j.status.is_terminal()).count()
    }

    pub fn downloading_count(&self) -> usize {
        self.store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .downloading_count()
    }

    pub fn processing_count(&self) -> usize {
        self.store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .processing_count()
    }

    pub fn queue_count(&self) -> usize {
        self.store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .queue
            .len()
    }

    pub fn has_job(&self, job_id: &str) -> bool {
        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store.jobs.contains_key(job_id)
    }

    pub fn active_job_id(&self) -> Option<String> {
        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store.active_job_id.clone()
    }

    pub fn get_snapshot(&self, job_id: &str, cursor: usize) -> Option<JobSnapshot> {
        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store.jobs.get(job_id).map(|j| j.snapshot(cursor))
    }

    pub fn list_jobs(&self) -> Vec<JobSnapshot> {
        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store
            .order
            .iter()
            .rev()
            .filter_map(|id| store.jobs.get(id).map(|j| j.snapshot(0)))
            .collect()
    }

    pub fn primary_process(&self) -> Option<JobSnapshot> {
        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        for id in store.order.iter().rev() {
            if let Some(j) = store.jobs.get(id) {
                if !j.status.is_terminal() {
                    return Some(j.snapshot(j.cursor));
                }
            }
        }
        None
    }

    pub fn list_queue(&self) -> Vec<QueueItemSummary> {
        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store
            .queue
            .iter()
            .map(|q| QueueItemSummary {
                id: q.id.clone(),
                title: q.title.clone(),
                urls: q.urls.clone(),
                format_summary: q.format_summary.clone(),
                directory: q.directory.clone(),
                playlist_id: q.playlist_id.clone(),
                playlist_title: q.playlist_title.clone(),
                playlist_index: q.playlist_index,
                playlist_total: q.playlist_total,
                start_at: q.start_at,
                note: q.note.clone(),
                payload: q.payload.clone(),
            })
            .collect()
    }

    /// Expands either `payload["items"]` (`[{ url, title?, index? }]`) or `payload["urls"]` (`[url]`)
    /// into validated per-item payloads. When expanding playlist items (`items` present or
    /// `expandedPlaylist == true`), forces `playlistMode = "no-playlist"` and clears `playlistItems`
    /// on every single-item payload, and assigns a shared `playlistId` + `playlistTitle` +
    /// `playlistTotal` so all items remain grouped together under one playlist across tabs.
    fn expand_batch_payloads(payload: &Map<String, Value>) -> Result<Vec<Map<String, Value>>, String> {
        let expanded_playlist = payload
            .get("expandedPlaylist")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
            || payload.get("items").and_then(|v| v.as_array()).is_some();

        let mut pairs: Vec<(String, Option<String>, Option<usize>)> = Vec::new();

        if let Some(Value::Array(items)) = payload.get("items") {
            for item in items {
                let Some(obj) = item.as_object() else {
                    return Err("Invalid playlist item entry.".to_string());
                };
                let url = obj
                    .get("url")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "Playlist item is missing a valid URL.".to_string())?;
                let title = obj
                    .get("title")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                let idx = obj
                    .get("index")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as usize)
                    .filter(|&n| n > 0);
                pairs.push((url.to_string(), title, idx));
            }
        } else {
            let urls: Vec<String> = payload
                .get("urls")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            for u in urls {
                pairs.push((u, None, None));
            }
        }

        if pairs.is_empty() {
            return Err("Enter at least one HTTP or HTTPS link.".to_string());
        }
        if pairs.len() > MAX_BATCH_ITEMS {
            return Err(format!(
                "Use at most {MAX_BATCH_ITEMS} items per batch."
            ));
        }

        let total_items = pairs.len();
        let mut base = payload.clone();
        base.remove("items");
        base.remove("expandedPlaylist");
        if expanded_playlist {
            base.insert(
                "playlistMode".to_string(),
                Value::String("no-playlist".to_string()),
            );
            base.insert("playlistItems".to_string(), Value::String(String::new()));
            let existing_pid = base
                .get("playlistId")
                .and_then(|v| v.as_str())
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string());
            let pid = existing_pid.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            base.insert("playlistId".to_string(), Value::String(pid));

            let existing_ptitle = base
                .get("playlistTitle")
                .and_then(|v| v.as_str())
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .unwrap_or_else(|| "Playlist".to_string());
            base.insert("playlistTitle".to_string(), Value::String(existing_ptitle));
            base.insert(
                "playlistTotal".to_string(),
                Value::Number(serde_json::Number::from(total_items as u64)),
            );
        }

        let mut singles = Vec::with_capacity(pairs.len());
        for (pos, (url, maybe_title, maybe_idx)) in pairs.into_iter().enumerate() {
            let mut single = base.clone();
            single.insert("urls".to_string(), Value::Array(vec![Value::String(url)]));
            if let Some(t) = maybe_title {
                single.insert("title".to_string(), Value::String(t));
            }
            if expanded_playlist {
                let item_idx = maybe_idx.unwrap_or(pos + 1);
                single.insert(
                    "playlistIndex".to_string(),
                    Value::Number(serde_json::Number::from(item_idx as u64)),
                );
            }
            let _ = build_execution_spec(&single)?;
            singles.push(single);
        }

        Ok(singles)
    }

    /// Enqueues each item/URL in `payload` as its own individual queue entry (one-by-one!).
    /// Always holds newly added items in the Queue until the user explicitly clicks Start Queue.
    pub fn enqueue_per_link(&self, payload: &Map<String, Value>) -> Result<Vec<String>, String> {
        let singles = Self::expand_batch_payloads(payload)?;
        let mut created_ids = Vec::with_capacity(singles.len());
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            for single_payload in singles {
                let entry = QueueEntry::from_payload(single_payload);
                created_ids.push(entry.id.clone());
                store.queue.push_back(entry);
            }
        }

        self.save_session_state();
        Ok(created_ids)
    }

    /// Starts as many items from `payload` as download/processing limits currently permit,
    /// queues all remaining items in exact order, and starts the queue scheduler so the
    /// next file starts downloading immediately when the previous file enters processing.
    pub fn start_batch(
        &self,
        payload: &Map<String, Value>,
    ) -> Result<(Vec<String>, usize), (u16, String)> {
        let singles = Self::expand_batch_payloads(payload).map_err(|e| (400, e))?;

        let mut started_ids = Vec::new();
        let mut remaining_to_queue = Vec::new();
        let mut first_err: Option<(u16, String)> = None;
        let mut hit_limit = false;

        for single in singles {
            if hit_limit {
                remaining_to_queue.push(single);
                continue;
            }
            match self.start_job_internal(&single, false, 0) {
                Ok(id) => started_ids.push(id),
                Err((409, _)) => {
                    hit_limit = true;
                    remaining_to_queue.push(single);
                }
                Err(err) => {
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            }
        }

        let queued = remaining_to_queue.len();
        if !remaining_to_queue.is_empty() {
            {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store
                    .queue
                    .extend(remaining_to_queue.into_iter().map(QueueEntry::from_payload));
                store.queue_running = true;
            }
            self.save_session_state();
            self.process_queue();
        }

        if started_ids.is_empty() && queued == 0 {
            Err(first_err.unwrap_or_else(|| (400, "Could not start download.".to_string())))
        } else {
            Ok((started_ids, queued))
        }
    }

    /// Lists every video or audio item of a playlist without downloading anything.
    pub fn fetch_playlist(
        &self,
        payload: &Map<String, Value>,
    ) -> Result<PlaylistFetchResult, (u16, String)> {
        let url = requested_url(payload)?;
        let raw_items = payload
            .get("playlistItems")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        let mut args: Vec<String> = vec!["--flat-playlist".into(), "--yes-playlist".into()];
        if !raw_items.is_empty() {
            let items = validate_playlist_items(raw_items).map_err(|e| (400, e))?;
            if !items.is_empty() {
                args.extend(["--playlist-items".into(), items]);
            }
        }

        let parsed = self.query_json(payload, &url, args)?;
        let result = parse_playlist_json(&parsed, &url);
        if result.entries.is_empty() {
            return Err((
                404,
                "No downloadable videos or audios were found in this playlist.".to_string(),
            ));
        }
        Ok(result)
    }

    /// Reads one video's title, thumbnail, qualities and sizes without downloading it.
    pub fn preview_media(
        &self,
        payload: &Map<String, Value>,
    ) -> Result<MediaPreview, (u16, String)> {
        let url = requested_url(payload)?;
        let stem = std::env::temp_dir().join(format!("ytdlp-studio-preview-{}", uuid::Uuid::new_v4()));
        let args = [
            "--no-playlist",
            "--playlist-items",
            "1",
            "--no-simulate",
            "--skip-download",
            "--write-thumbnail",
            "--convert-thumbnails",
            "jpg",
            "--ppa",
            "ThumbnailsConvertor+ffmpeg_o:-vf scale=480:-2",
            "-o",
        ];
        let mut args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        args.push(format!("{}.%(ext)s", stem.display()));
        // No picture for the playlist itself, only for the video.
        args.extend(["-o".to_string(), "pl_thumbnail:".to_string()]);

        let parsed = self.query_json(payload, &url, args);
        let thumbnail_path = stem.with_extension("jpg");
        let thumbnail = std::fs::read(&thumbnail_path).ok();
        for extension in ["jpg", "webp", "png", "image"] {
            let _ = std::fs::remove_file(stem.with_extension(extension));
        }
        MediaPreview::from_json(&parsed?, thumbnail.as_deref()).map_err(|e| (404, e))
    }

    /// Runs yt-dlp for information only and returns its JSON.
    fn query_json(
        &self,
        payload: &Map<String, Value>,
        url: &str,
        mode_args: Vec<String>,
    ) -> Result<Value, (u16, String)> {
        let text = |name: &str| payload.get(name).and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
        let exec_mode = if text("execMode") == "python" { "python" } else { "yt-dlp" };
        let ytdlp = resolve_ytdlp(&self.root, exec_mode).map_err(|e| (400, e))?;

        let mut args: Vec<String> = vec![
            "--ignore-config".into(),
            "--no-warnings".into(),
            "--dump-single-json".into(),
        ];
        args.extend(mode_args);

        const MAX_COOKIE_BYTES: usize = 393_216;
        let cookies = text("cookiesTxt");
        let cookie_file = (!cookies.is_empty() && cookies.len() <= MAX_COOKIE_BYTES)
            .then(|| {
                let name = format!("ytdlp-studio-pl-cookies-{}.txt", uuid::Uuid::new_v4());
                let path = std::env::temp_dir().join(name);
                std::fs::write(&path, cookies).ok().map(|()| path)
            })
            .flatten();
        let browser = text("cookiesBrowser");
        if let Some(ref file) = cookie_file {
            args.extend(["--cookies".into(), file.to_string_lossy().into_owned()]);
        } else if matches!(browser, "chrome" | "edge" | "firefox" | "brave") {
            args.extend(["--cookies-from-browser".into(), browser.to_string()]);
        }

        let youtube_support = payload
            .get("youtubeSupport")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        if youtube_support && is_youtube_url(url) {
            args.extend(["--remote-components".into(), "ejs:github".into()]);
        }
        args.extend(["--".into(), url.to_string()]);

        let mut cmd = Command::new(&ytdlp.program);
        cmd.args(&ytdlp.prefix_args)
            .args(&args)
            .env("PATH", augmented_path(&self.root))
            .env("PYTHONIOENCODING", "utf-8")
            .env("PYTHONUTF8", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let output = cmd.output();
        if let Some(ref file) = cookie_file {
            let _ = std::fs::remove_file(file);
        }
        let output = output.map_err(|e| (500, format!("Failed to run yt-dlp: {e}")))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let message = match diagnose(stderr.lines()) {
                Some(d) => format!("{}. {}", d.reason.trim_end_matches('.'), d.hint),
                None => "Could not read this link.".to_string(),
            };
            return Err((400, message));
        }
        serde_json::from_slice(&output.stdout)
            .map_err(|e| (500, format!("Could not read yt-dlp's answer: {e}")))
    }

    /// Backwards-compatible single-entry enqueue helper (splits per-link if multiple URLs).
    pub fn enqueue(&self, payload: &Map<String, Value>) -> Result<String, String> {
        let ids = self.enqueue_per_link(payload)?;
        Ok(ids.into_iter().next().unwrap_or_default())
    }

    /// Update the settings/URLs of an existing queued item.
    pub fn update_queue_item(
        &self,
        id: &str,
        new_payload: &Map<String, Value>,
    ) -> Result<(), String> {
        let _ = build_execution_spec(new_payload)?;
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = store.queue.iter_mut().find(|q| q.id == id) else {
            return Err("Queued item no longer exists.".to_string());
        };
        let mut merged = new_payload.clone();
        let (_, new_urls, _, _) = summarize_payload(&merged);
        if !merged.contains_key("title") && new_urls == entry.urls {
            if let Some(existing_title) = entry.payload.get("title").cloned() {
                merged.insert("title".to_string(), existing_title);
            }
        }
        for key in ["playlistId", "playlistTitle", "playlistIndex", "playlistTotal"] {
            if !merged.contains_key(key) {
                if let Some(existing) = entry.payload.get(key).cloned() {
                    merged.insert(key.to_string(), existing);
                }
            }
        }
        let (title, urls, format_summary, directory) = summarize_payload(&merged);
        let (playlist_id, playlist_title, playlist_index, playlist_total) =
            extract_playlist_meta(&merged);
        entry.title = title;
        entry.urls = urls;
        entry.format_summary = format_summary;
        entry.directory = directory;
        entry.playlist_id = playlist_id;
        entry.playlist_title = playlist_title;
        entry.playlist_index = playlist_index;
        entry.playlist_total = playlist_total;
        entry.payload = merged;
        drop(store);
        self.save_session_state();
        Ok(())
    }

    /// Apply a template of settings (preserving each queued item's own URLs, title & playlist group) to all queued items.
    pub fn apply_settings_to_all_queued(
        &self,
        settings_template: &Map<String, Value>,
    ) -> Result<usize, String> {
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let mut updated = 0usize;
        for entry in store.queue.iter_mut() {
            let mut merged = settings_template.clone();
            merged.insert(
                "urls".to_string(),
                Value::Array(entry.urls.iter().cloned().map(Value::String).collect()),
            );
            if !merged.contains_key("title") {
                if let Some(existing_title) = entry.payload.get("title").cloned() {
                    merged.insert("title".to_string(), existing_title);
                }
            }
            for key in ["playlistId", "playlistTitle", "playlistIndex", "playlistTotal"] {
                if !merged.contains_key(key) {
                    if let Some(existing) = entry.payload.get(key).cloned() {
                        merged.insert(key.to_string(), existing);
                    }
                }
            }
            if entry.playlist_id.is_some() {
                merged.insert(
                    "playlistMode".to_string(),
                    Value::String("no-playlist".to_string()),
                );
                merged.insert("playlistItems".to_string(), Value::String(String::new()));
            }
            // Validate before applying
            build_execution_spec(&merged)?;
            let (title, urls, format_summary, directory) = summarize_payload(&merged);
            let (playlist_id, playlist_title, playlist_index, playlist_total) =
                extract_playlist_meta(&merged);
            entry.title = title;
            entry.urls = urls;
            entry.format_summary = format_summary;
            entry.directory = directory;
            entry.playlist_id = playlist_id;
            entry.playlist_title = playlist_title;
            entry.playlist_index = playlist_index;
            entry.playlist_total = playlist_total;
            entry.payload = merged;
            updated += 1;
        }
        drop(store);
        self.save_session_state();
        Ok(updated)
    }

    pub fn remove_from_queue(&self, id: &str) {
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.queue.retain(|q| q.id != id);
            if store.queue.is_empty() {
                store.queue_running = false;
            }
        }
        self.save_session_state();
    }

    pub fn move_queue_item(&self, id: &str, delta: isize) {
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let Some(pos) = store.queue.iter().position(|q| q.id == id) else {
                return;
            };
            let target = pos as isize + delta;
            if target < 0 || target as usize >= store.queue.len() {
                return;
            }
            let item = store.queue.remove(pos).unwrap();
            store.queue.insert(target as usize, item);
        }
        self.save_session_state();
    }

    pub fn clear_queue(&self) {
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.queue.clear();
            store.queue_running = false;
        }
        self.save_session_state();
    }

    pub fn start_queued_now(&self, id: &str) -> Result<String, (u16, String)> {
        let entry = {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let Some(pos) = store.queue.iter().position(|q| q.id == id) else {
                return Err((404, "Queued item not found.".to_string()));
            };
            store.queue.remove(pos).unwrap()
        };
        match self.start_job_internal(&entry.payload, true, entry.attempt) {
            Ok(jid) => Ok(jid),
            Err(err) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.queue.push_front(entry);
                Err(err)
            }
        }
    }

    /// Starts queued items until the limits are reached. Scheduled items start once they are due,
    /// even while the queue is paused.
    pub fn process_queue(&self) {
        loop {
            let (position, mut entry) = {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                if !store.has_unscheduled() {
                    store.queue_running = false;
                }
                if !store.can_launch_download() {
                    return;
                }
                let Some(position) = store.next_ready(unix_now()) else {
                    return;
                };
                let Some(entry) = store.queue.remove(position) else {
                    return;
                };
                (position, entry)
            };
            let Err((code, message)) = self.start_job_internal(&entry.payload, false, entry.attempt)
            else {
                continue;
            };
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            const LIMIT_REACHED: u16 = 409;
            if code != LIMIT_REACHED {
                // Starting it again would fail the same way, so wait for the user.
                entry.start_at = None;
                entry.note = Some(message);
                store.queue_running = false;
            }
            let position = position.min(store.queue.len());
            store.queue.insert(position, entry);
            return;
        }
    }

    pub fn start_job(&self, payload: &Map<String, Value>) -> Result<String, (u16, String)> {
        self.start_job_internal(payload, false, 0)
    }

    fn start_job_internal(
        &self,
        payload: &Map<String, Value>,
        force_bypass_limit: bool,
        attempt: usize,
    ) -> Result<String, (u16, String)> {
        let spec = build_execution_spec(payload).map_err(|e| (400, e))?;
        let ytdlp = resolve_ytdlp(&self.root, &spec.exec_mode).map_err(|e| (400, e))?;
        let (title, urls, format_summary, directory) = summarize_payload(payload);

        let (job_id, cancel_flag) = {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            if !force_bypass_limit && !store.can_launch_download() {
                return Err((
                    409,
                    format!(
                        "Concurrency limit reached ({} downloading / {} max, {} processing / {} max).",
                        store.downloading_count(),
                        store.max_concurrent,
                        store.processing_count(),
                        store.max_concurrent_processing
                    ),
                ));
            }
            while store.jobs.len() >= MAX_JOBS {
                if let Some(pos) = store
                    .order
                    .iter()
                    .position(|id| store.jobs.get(id).is_some_and(|j| j.status.is_terminal()))
                {
                    if let Some(oldest) = store.order.remove(pos) {
                        store.jobs.remove(&oldest);
                    }
                } else {
                    break;
                }
            }
            let id = uuid::Uuid::new_v4().to_string();
            let mut record = JobRecord::new(
                id.clone(),
                title,
                urls,
                format_summary,
                directory,
                payload.clone(),
                spec.clip_requested,
                spec.clip_duration_seconds,
            );
            record.attempt = attempt;
            record.push_log("Starting yt-dlp. Progress is for the current media stream.");
            let cancel = record.cancel.clone();
            store.jobs.insert(id.clone(), record);
            store.order.push_back(id.clone());
            store.active_job_id = Some(id.clone());
            (id, cancel)
        };
        // Save now, so a crash or power cut leaves an entry that can be resumed.
        self.save_session_state();

        let archive = match &self.data_dir {
            Some(dir) if spec.skip_downloaded => Some(archive_file(dir, spec.audio_only)),
            _ => None,
        };
        let speed_limit_mb = self.store.lock().unwrap_or_else(|e| e.into_inner()).speed_limit_mb;

        let mgr = self.clone();
        let store_ref = self.store.clone();
        let root_clone = self.root.clone();
        let jid = job_id.clone();
        let job_dir_clone = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store
                .jobs
                .get(&job_id)
                .map(|j| j.directory.clone())
                .unwrap_or_default()
        };

        thread::spawn(move || {
            let effective_dir = if !job_dir_clone.is_empty() && Path::new(&job_dir_clone).is_dir() {
                PathBuf::from(&job_dir_clone)
            } else {
                std::env::current_dir().unwrap_or_else(|_| root_clone.clone())
            };

            // Use yt-dlp --print-to-file (always UTF-8!) to capture exact lossless Unicode filenames
            let track_file = std::env::temp_dir().join(format!("ytdlp-studio-files-{jid}.txt"));
            let _ = std::fs::remove_file(&track_file);

            // If the browser extension supplied Netscape cookies.txt, write to a temporary file
            // and clean it up immediately after yt-dlp exits (works even while Chrome is open!).
            let cookie_file: Option<PathBuf> = spec.cookies_txt.as_ref().and_then(|txt| {
                let p = std::env::temp_dir().join(format!("ytdlp-studio-cookies-{jid}.txt"));
                std::fs::write(&p, txt).ok().map(|()| p)
            });

            let mut run_args = spec.args.clone();
            let insert_pos = run_args
                .iter()
                .position(|a| a == "--")
                .unwrap_or(run_args.len());
            let track_str = track_file.to_string_lossy().into_owned();
            let mut extra = vec![
                "--print-to-file".to_string(),
                // Earlier stages run before the download archive is checked and do not know the extension.
                "video:%(filename)s".to_string(),
                track_str.clone(),
                "--print-to-file".to_string(),
                "after_move:%(filepath)s".to_string(),
                track_str,
            ];
            if let Some(ref cf) = cookie_file {
                extra.push("--cookies".to_string());
                extra.push(cf.to_string_lossy().into_owned());
            }
            if let Some(ref file) = archive {
                extra.push("--download-archive".to_string());
                extra.push(file.to_string_lossy().into_owned());
            }
            run_args.splice(insert_pos..insert_pos, extra);
            if speed_limit_mb > 0.0 {
                // First, so that a limit in the user's extra options wins.
                let bytes_per_second = (f64::from(speed_limit_mb) * 1_048_576.0) as u64;
                run_args.splice(0..0, ["--limit-rate".to_string(), bytes_per_second.max(1).to_string()]);
            }

            let mut cmd = Command::new(&ytdlp.program);
            cmd.args(&ytdlp.prefix_args)
                .args(&run_args)
                .current_dir(&effective_dir)
                .env("PATH", augmented_path(&root_clone))
                .env("PYTHONIOENCODING", "utf-8")
                .env("PYTHONUTF8", "1")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());

            #[cfg(windows)]
            {
                cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
            }

            if cancel_flag.load(Ordering::SeqCst) {
                let _ = std::fs::remove_file(&track_file);
                if let Some(ref cf) = cookie_file {
                    let _ = std::fs::remove_file(cf);
                }
                let mut store = store_ref.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(j) = store.jobs.get_mut(&jid) {
                    j.status = JobStatus::Cancelled;
                    j.phase_label = "Download stopped".to_string();
                }
                drop(store);
                mgr.process_queue();
                return;
            }

            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(err) => {
                    let _ = std::fs::remove_file(&track_file);
                    if let Some(ref cf) = cookie_file {
                        let _ = std::fs::remove_file(cf);
                    }
                    let msg = format!("Failed to start yt-dlp: {err}");
                    let mut store = store_ref.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(j) = store.jobs.get_mut(&jid) {
                        j.push_log(&msg);
                        j.status = JobStatus::Error;
                        j.phase_label = msg;
                    }
                    drop(store);
                    mgr.process_queue();
                    return;
                }
            };

            let pid = child.id();
            {
                let mut store = store_ref.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(j) = store.jobs.get_mut(&jid) {
                    j.child_pid = Some(pid);
                }
            }

            let stdout = child.stdout.take();
            let stderr = child.stderr.take();

            let err_store = store_ref.clone();
            let err_jid = jid.clone();
            let err_cancel = cancel_flag.clone();
            let err_mgr = mgr.clone();
            let stderr_thread = thread::spawn(move || {
                if let Some(err_stream) = stderr {
                    let mut reader = BufReader::new(err_stream);
                    let mut buf = Vec::new();
                    loop {
                        buf.clear();
                        match reader.read_until(b'\n', &mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(_) => {}
                        }
                        if err_cancel.load(Ordering::SeqCst) {
                            break;
                        }
                        let line = String::from_utf8_lossy(&buf);
                        let trimmed = line.trim();
                        if !trimmed.is_empty() {
                            let entered_pp = {
                                let mut store =
                                    err_store.lock().unwrap_or_else(|e| e.into_inner());
                                store
                                    .jobs
                                    .get_mut(&err_jid)
                                    .map(|j| update_job_line(j, trimmed))
                                    .unwrap_or(false)
                            };
                            if entered_pp {
                                err_mgr.process_queue();
                            }
                        }
                    }
                }
            });

            if let Some(out_stream) = stdout {
                let mut reader = BufReader::new(out_stream);
                let mut buf = Vec::new();
                loop {
                    buf.clear();
                    match reader.read_until(b'\n', &mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    if cancel_flag.load(Ordering::SeqCst) {
                        stop_child(&mut child);
                        break;
                    }
                    let line = String::from_utf8_lossy(&buf);
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        let entered_pp = {
                            let mut store = store_ref.lock().unwrap_or_else(|e| e.into_inner());
                            store
                                .jobs
                                .get_mut(&jid)
                                .map(|j| update_job_line(j, trimmed))
                                .unwrap_or(false)
                        };
                        if entered_pp {
                            mgr.process_queue();
                        }
                    }
                }
            }

            let exit_code = match child.wait() {
                Ok(status) => status.code().unwrap_or(-1),
                Err(_) => -1,
            };
            let _ = stderr_thread.join();

            // Collect lossless UTF-8 filenames written by yt-dlp --print-to-file
            let mut discovered_paths: Vec<String> = Vec::new();
            if let Ok(content) = std::fs::read_to_string(&track_file) {
                for line in content.lines() {
                    let t = line.trim().trim_matches('"');
                    if !t.is_empty() && t != "NA" {
                        discovered_paths.push(t.to_string());
                    }
                }
            }
            let _ = std::fs::remove_file(&track_file);
            if let Some(ref cf) = cookie_file {
                let _ = std::fs::remove_file(cf);
            }

            {
                let mut store = store_ref.lock().unwrap_or_else(|e| e.into_inner());
                let auto_retries = store.auto_retries;
                let remove_requeued = store
                    .jobs
                    .get(&jid)
                    .is_some_and(|j| j.requeued);
                if remove_requeued {
                    store.jobs.remove(&jid);
                    store.order.retain(|x| x != &jid);
                } else if let Some(j) = store.jobs.get_mut(&jid) {
                    j.child_pid = None;
                    for dp in discovered_paths {
                        if !j.output_paths.iter().any(|existing| existing == &dp) {
                            j.output_paths.push(dp.clone());
                        }
                        if j.output_path.is_none() || dp.ends_with(".mp4") || dp.ends_with(".mkv") || dp.ends_with(".webm") || dp.ends_with(".mp3") || dp.ends_with(".m4a") {
                            if let Some(fname) = Path::new(&dp).file_name().and_then(|f| f.to_str()) {
                                if !fname.is_empty() && !fname.ends_with(".webp") && !fname.ends_with(".jpg") {
                                    j.title = fname.to_string();
                                    j.output_path = Some(dp);
                                }
                            }
                        }
                    }
                    let mut retry: Option<QueueEntry> = None;
                    let mut finished_title = None;
                    let mut failure = None;
                    if j.cancel.load(Ordering::SeqCst) {
                        j.status = JobStatus::Cancelled;
                        j.phase_label = "Download stopped".to_string();
                        j.speed = "—".to_string();
                        j.eta = "—".to_string();
                        j.push_log("Download stopped");
                    } else if exit_code == 0 {
                        j.status = JobStatus::Finished;
                        j.skipped = j.output_paths.is_empty()
                            && j.logs.iter().any(|l| l.contains(ALREADY_IN_ARCHIVE));
                        j.phase_label = if j.skipped {
                            "Already downloaded before, so it was skipped".to_string()
                        } else {
                            finished_title = Some(j.title.clone());
                            "Download complete".to_string()
                        };
                        j.percent = Some(100.0);
                        j.progress_known = true;
                        j.speed = "—".to_string();
                        j.eta = "00:00".to_string();
                        j.push_log("Download complete.");
                    } else {
                        j.status = JobStatus::Error;
                        let diagnosis = diagnose(j.logs.iter().map(String::as_str));
                        j.push_log(&format!("yt-dlp exited with code {exit_code}"));
                        j.speed = "—".to_string();
                        j.eta = "—".to_string();
                        match diagnosis {
                            Some(d) => {
                                j.phase_label = d.reason;
                                j.error_hint = Some(d.hint);
                                if d.transient && j.attempt < auto_retries {
                                    let mut entry = QueueEntry::from_payload(j.payload.clone());
                                    entry.title = j.title.clone();
                                    entry.attempt = j.attempt + 1;
                                    entry.start_at = Some(unix_now() + retry_delay_seconds(j.attempt));
                                    entry.note = Some(format!(
                                        "{}. Automatic retry {} of {auto_retries}.",
                                        j.phase_label, entry.attempt
                                    ));
                                    retry = Some(entry);
                                }
                            }
                            None => {
                                j.phase_label = format!("yt-dlp stopped unexpectedly (code {exit_code})");
                                j.error_hint = Some("Open the activity log for details.".to_string());
                            }
                        }
                        failure = Some((j.title.clone(), j.phase_label.clone()));
                    }
                    if let Some(entry) = retry {
                        store.jobs.remove(&jid);
                        store.order.retain(|x| x != &jid);
                        store.queue.push_front(entry);
                    } else if let Some(title) = finished_title {
                        store.report.finished += 1;
                        store.report.last_title = title;
                    } else if let Some((title, reason)) = failure {
                        store.report.failed += 1;
                        store.report.last_title = title;
                        store.report.last_error = reason;
                    }
                }
            }

            mgr.save_session_state();
            mgr.process_queue();
        });

        Ok(job_id)
    }

    pub fn retry_job(&self, job_id: &str) -> Result<String, (u16, String)> {
        let payload = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let Some(job) = store.jobs.get(job_id) else {
                return Err((404, "Job not found.".to_string()));
            };
            job.retry_payload()
        };
        let new_id = self.start_job(&payload)?;
        self.dismiss_job(job_id);
        Ok(new_id)
    }

    /// Move a finished/stopped/failed job into the Queue and remove its old entry.
    pub fn move_job_to_queue(&self, job_id: &str) -> Result<(), String> {
        let payload = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let Some(job) = store.jobs.get(job_id) else {
                return Err("Job not found.".to_string());
            };
            job.payload.clone()
        };
        self.enqueue_per_link(&payload)?;
        self.dismiss_job(job_id);
        Ok(())
    }

    /// Pause/stop an active download, move it to the front of the Queue, and start `job_id` immediately.
    pub fn swap_active_to_queue_and_start(&self, job_id: &str) -> Result<String, (u16, String)> {
        let (target_payload, pid_to_kill) = {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let Some(target) = store.jobs.get(job_id) else {
                return Err((404, "Job not found.".to_string()));
            };
            let target_payload = target.retry_payload();

            // Find an actively running job to move to the front of the Queue
            let active_id = store
                .order
                .iter()
                .rev()
                .find(|id| store.jobs.get(*id).is_some_and(|j| !j.status.is_terminal()))
                .cloned();

            let mut pid = None;
            if let Some(aid) = active_id {
                if let Some(active_job) = store.jobs.get_mut(&aid) {
                    active_job.cancel.store(true, Ordering::SeqCst);
                    active_job.requeued = true;
                    active_job.status = JobStatus::Cancelling;
                    active_job.phase_label = "Moving to queue…".to_string();
                    pid = active_job.child_pid;

                    let mut entry = QueueEntry::from_payload(active_job.payload.clone());
                    entry.title = active_job.title.clone();
                    store.queue.push_front(entry);
                    store.queue_running = true;
                }
            }
            (target_payload, pid)
        };

        if let Some(pid) = pid_to_kill {
            thread::spawn(move || kill_process_tree(pid));
        }

        let new_id = self.start_job_internal(&target_payload, true, 0)?;
        self.dismiss_job(job_id);
        Ok(new_id)
    }

    pub fn dismiss_job(&self, job_id: &str) {
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            if store
                .jobs
                .get(job_id)
                .is_some_and(|j| j.status.is_terminal())
            {
                store.jobs.remove(job_id);
                store.order.retain(|id| id != job_id);
            }
        }
        self.save_session_state();
    }

    pub fn clear_completed_jobs(&self) {
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let to_remove: Vec<String> = store
                .jobs
                .iter()
                .filter(|(_, j)| j.status.is_terminal())
                .map(|(id, _)| id.clone())
                .collect();
            for id in to_remove {
                store.jobs.remove(&id);
                store.order.retain(|x| x != &id);
            }
        }
        self.save_session_state();
    }

    /// Strips `.ext` and optional yt-dlp format suffix `.f123` / `.f401` to get the common base stem.
    fn base_media_stem(file_name: &str) -> String {
        let mut s = file_name;
        for suffix in [".part", ".ytdl"] {
            if let Some(stripped) = s.strip_suffix(suffix) {
                s = stripped;
            }
        }
        if let Some(dot) = s.rfind('.') {
            s = &s[..dot];
        }
        static FMT_SUFFIX_RE: OnceLock<Regex> = OnceLock::new();
        let fmt_re = FMT_SUFFIX_RE.get_or_init(|| Regex::new(r"\.f[0-9A-Za-z-]+$").unwrap());
        let stripped = fmt_re.replace(s, "");
        stripped.into_owned()
    }

    pub fn remove_disk_files_for_paths(paths: &[String], directory: &str, root: &Path) -> usize {
        let mut deleted = 0usize;
        let mut seen = std::collections::HashSet::new();

        let fallback_dir = if !directory.is_empty() && Path::new(directory).is_dir() {
            PathBuf::from(directory)
        } else {
            std::env::current_dir().unwrap_or_else(|_| root.to_path_buf())
        };

        for raw in paths {
            let base = PathBuf::from(raw);
            let resolved = if base.is_absolute() {
                base
            } else {
                fallback_dir.join(base)
            };

            // 1. Direct exact & standard partial candidates
            let raw_str = resolved.to_string_lossy().into_owned();
            for c in [
                raw_str.clone(),
                format!("{raw_str}.part"),
                format!("{raw_str}.ytdl"),
            ] {
                if seen.insert(c.clone()) && discard_file(Path::new(&c)) {
                    deleted += 1;
                }
            }

            // 2. Scan parent folder for yt-dlp fragment/stream/thumbnail temp siblings
            if let (Some(parent), Some(fname)) = (
                resolved.parent(),
                resolved.file_name().and_then(|f| f.to_str()),
            ) {
                let stem = Self::base_media_stem(fname);
                let part_prefix = format!("{fname}.part");
                let stem_dot = format!("{stem}.");

                if let Ok(entries) = std::fs::read_dir(parent) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if !p.is_file() {
                            continue;
                        }
                        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                            continue;
                        };
                        let is_frag_or_part = name.starts_with(&part_prefix)
                            || (name.starts_with(&stem_dot)
                                && (is_partial_file(name)
                                    || name.ends_with(".webp")
                                    || name.ends_with(".jpg")
                                    || name.ends_with(".vtt")
                                    || name.ends_with(".srt")));
                        if is_frag_or_part {
                            let full = p.to_string_lossy().into_owned();
                            if seen.insert(full) && discard_file(&p) {
                                deleted += 1;
                            }
                        }
                    }
                }
            }
        }
        deleted
    }

    /// Delete downloaded, partial (.part/.ytdl/.part-Frag*), or failed files on disk for a terminal job and remove it.
    pub fn delete_job_files(&self, job_id: &str) -> Result<usize, String> {
        let (paths, dir) = {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let Some(job) = store.jobs.get(job_id) else {
                return Err("Job not found.".to_string());
            };
            if !job.status.is_terminal() {
                return Err("Stop the download before deleting its files.".to_string());
            }
            let paths = job.output_paths.clone();
            let dir = job.directory.clone();
            store.jobs.remove(job_id);
            store.order.retain(|x| x != job_id);
            (paths, dir)
        };
        let deleted = Self::remove_disk_files_for_paths(&paths, &dir, &self.root);
        self.save_session_state();
        Ok(deleted)
    }

    /// Delete disk files for all terminal jobs matching `status_filter` (or all terminal jobs if None).
    pub fn delete_files_by_status(&self, status_filter: Option<JobStatus>) -> (usize, usize) {
        let targets: Vec<(String, Vec<String>, String)> = {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let ids: Vec<String> = store
                .jobs
                .iter()
                .filter(|(_, j)| {
                    j.status.is_terminal()
                        && status_filter.map(|s| j.status == s).unwrap_or(true)
                })
                .map(|(id, _)| id.clone())
                .collect();
            let mut out = Vec::new();
            for id in ids {
                if let Some(j) = store.jobs.remove(&id) {
                    store.order.retain(|x| x != &id);
                    out.push((id, j.output_paths, j.directory));
                }
            }
            out
        };
        let removed_jobs = targets.len();
        let mut deleted_files = 0usize;
        for (_, paths, dir) in targets {
            deleted_files += Self::remove_disk_files_for_paths(&paths, &dir, &self.root);
        }
        self.save_session_state();
        (removed_jobs, deleted_files)
    }

    /// Re-run all stopped (`Cancelled`) or all failed (`Error`) jobs cleanly via the queue & scheduler.
    pub fn rerun_by_status(&self, target_status: JobStatus) -> Result<usize, String> {
        let payloads: Vec<Map<String, Value>> = {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let matching_ids: Vec<String> = store
                .order
                .iter()
                .filter(|id| {
                    store
                        .jobs
                        .get(*id)
                        .is_some_and(|j| j.status == target_status)
                })
                .cloned()
                .collect();
            let mut list = Vec::new();
            for id in matching_ids {
                if let Some(j) = store.jobs.remove(&id) {
                    store.order.retain(|x| x != &id);
                    list.push(j.payload);
                }
            }
            list
        };

        if payloads.is_empty() {
            return Ok(0);
        }

        let count = payloads.len();
        for payload in payloads {
            let _ = self.enqueue_per_link(&payload);
        }
        self.start_queue();
        Ok(count)
    }

    pub fn clear_job_logs(&self, job_id: &str) {
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = store.jobs.get_mut(job_id) {
            job.logs.clear();
        }
    }

    pub fn cancel_job(&self, job_id: &str) -> Result<(), (u16, String)> {
        let pid_to_kill = {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let Some(job) = store.jobs.get_mut(job_id) else {
                return Err((404, "Job not found.".to_string()));
            };
            if !job.status.is_terminal() {
                job.cancel.store(true, Ordering::SeqCst);
                job.status = JobStatus::Cancelling;
                job.phase_label = "Stopping yt-dlp…".to_string();
            }
            job.child_pid
        };
        if let Some(pid) = pid_to_kill {
            thread::spawn(move || kill_process_tree(pid));
        }
        Ok(())
    }

    pub fn cancel_all(&self) {
        let pids: Vec<u32> = {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.queue_running = false;
            let mut list = Vec::new();
            for job in store.jobs.values_mut() {
                if !job.status.is_terminal() {
                    job.cancel.store(true, Ordering::SeqCst);
                    job.status = JobStatus::Cancelling;
                    if let Some(pid) = job.child_pid {
                        list.push(pid);
                    }
                }
            }
            list
        };
        for pid in pids {
            kill_process_tree(pid);
        }
    }

    /// Cancels all active jobs and removes all queued entries belonging to `playlist_id`.
    pub fn cancel_playlist(&self, playlist_id: &str) -> (usize, usize) {
        let (pids, cancelled_active, removed_queued) = {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let before_q = store.queue.len();
            store
                .queue
                .retain(|q| q.playlist_id.as_deref() != Some(playlist_id));
            let removed_queued = before_q.saturating_sub(store.queue.len());
            if store.queue.is_empty() {
                store.queue_running = false;
            }

            let mut pids = Vec::new();
            let mut cancelled = 0usize;
            for job in store.jobs.values_mut() {
                if job.playlist_id.as_deref() == Some(playlist_id) && !job.status.is_terminal() {
                    job.cancel.store(true, Ordering::SeqCst);
                    job.status = JobStatus::Cancelling;
                    job.phase_label = "Stopping playlist…".to_string();
                    cancelled += 1;
                    if let Some(pid) = job.child_pid {
                        pids.push(pid);
                    }
                }
            }
            (pids, cancelled, removed_queued)
        };
        for pid in pids {
            thread::spawn(move || kill_process_tree(pid));
        }
        self.save_session_state();
        (cancelled_active, removed_queued)
    }

    /// Removes all queued entries belonging to `playlist_id`.
    pub fn remove_playlist_from_queue(&self, playlist_id: &str) -> usize {
        let removed = {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let before = store.queue.len();
            store
                .queue
                .retain(|q| q.playlist_id.as_deref() != Some(playlist_id));
            if store.queue.is_empty() {
                store.queue_running = false;
            }
            before.saturating_sub(store.queue.len())
        };
        self.save_session_state();
        removed
    }

    /// Moves all queued entries for `playlist_id` to the front of the queue (preserving their order)
    /// and starts the queue scheduler.
    pub fn start_playlist_queue(&self, playlist_id: &str) {
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let mut matching = VecDeque::new();
            let mut others = VecDeque::new();
            while let Some(entry) = store.queue.pop_front() {
                if entry.playlist_id.as_deref() == Some(playlist_id) {
                    matching.push_back(entry);
                } else {
                    others.push_back(entry);
                }
            }
            matching.append(&mut others);
            store.queue = matching;
            if !store.queue.is_empty() {
                store.queue_running = true;
            }
        }
        self.save_session_state();
        self.process_queue();
    }

    /// Dismisses all terminal jobs belonging to `playlist_id`.
    pub fn dismiss_playlist_jobs(&self, playlist_id: &str) -> usize {
        let removed = {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let ids: Vec<String> = store
                .jobs
                .iter()
                .filter(|(_, j)| {
                    j.playlist_id.as_deref() == Some(playlist_id) && j.status.is_terminal()
                })
                .map(|(id, _)| id.clone())
                .collect();
            let count = ids.len();
            for id in ids {
                store.jobs.remove(&id);
                store.order.retain(|x| x != &id);
            }
            count
        };
        self.save_session_state();
        removed
    }

    /// Deletes disk files and removes all terminal jobs belonging to `playlist_id`.
    pub fn delete_playlist_files(&self, playlist_id: &str) -> (usize, usize) {
        let targets: Vec<(String, Vec<String>, String)> = {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let ids: Vec<String> = store
                .jobs
                .iter()
                .filter(|(_, j)| {
                    j.playlist_id.as_deref() == Some(playlist_id) && j.status.is_terminal()
                })
                .map(|(id, _)| id.clone())
                .collect();
            let mut out = Vec::new();
            for id in ids {
                if let Some(j) = store.jobs.remove(&id) {
                    store.order.retain(|x| x != &id);
                    out.push((id, j.output_paths, j.directory));
                }
            }
            out
        };
        let removed_jobs = targets.len();
        let mut deleted_files = 0usize;
        for (_, paths, dir) in targets {
            deleted_files += Self::remove_disk_files_for_paths(&paths, &dir, &self.root);
        }
        self.save_session_state();
        (removed_jobs, deleted_files)
    }

    /// Re-runs stopped or failed jobs belonging to `playlist_id`, preserving playlist grouping.
    pub fn rerun_playlist(
        &self,
        playlist_id: &str,
        target_status: Option<JobStatus>,
    ) -> Result<usize, String> {
        let payloads: Vec<Map<String, Value>> = {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let matching_ids: Vec<String> = store
                .order
                .iter()
                .filter(|id| {
                    store.jobs.get(*id).is_some_and(|j| {
                        j.playlist_id.as_deref() == Some(playlist_id)
                            && match target_status {
                                Some(st) => j.status == st,
                                None => matches!(j.status, JobStatus::Cancelled | JobStatus::Error),
                            }
                    })
                })
                .cloned()
                .collect();
            let mut list = Vec::new();
            for id in matching_ids {
                if let Some(j) = store.jobs.remove(&id) {
                    store.order.retain(|x| x != &id);
                    list.push(j.payload);
                }
            }
            list
        };
        if payloads.is_empty() {
            return Ok(0);
        }
        let count = payloads.len();
        for payload in payloads {
            let _ = self.enqueue_per_link(&payload);
        }
        self.start_queue();
        Ok(count)
    }
}
