use regex::Regex;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use crate::model::{build_execution_spec, normalize_directory};
use crate::tools::{augmented_path, resolve_ytdlp};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

const MAX_LOGS: usize = 500;
const MAX_JOBS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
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

#[derive(Debug, Clone, Serialize)]
pub struct JobSnapshot {
    pub job_id: String,
    pub title: String,
    pub urls: Vec<String>,
    pub format_summary: String,
    pub directory: String,
    pub output_path: Option<String>,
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
}

#[derive(Debug, Clone)]
pub struct QueueItemSummary {
    pub id: String,
    pub title: String,
    pub urls: Vec<String>,
    pub format_summary: String,
    pub directory: String,
    pub payload: Map<String, Value>,
}

#[derive(Debug, Clone)]
struct QueueEntry {
    id: String,
    title: String,
    urls: Vec<String>,
    format_summary: String,
    directory: String,
    payload: Map<String, Value>,
}

struct JobRecord {
    job_id: String,
    title: String,
    urls: Vec<String>,
    format_summary: String,
    directory: String,
    output_path: Option<String>,
    output_paths: Vec<String>,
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
        Self {
            job_id,
            title,
            urls,
            format_summary,
            directory,
            output_path: None,
            output_paths: Vec::new(),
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
        }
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

    let title = if urls.is_empty() {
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
        Regex::new(r"^\[(Merger|ExtractAudio|VideoRemuxer|VideoConvertor|EmbedSubtitle|EmbedThumbnail|Metadata|Fixup\w*|ModifyChapters)\]").unwrap()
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
}

impl JobStore {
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
        let dl = self.downloading_count();
        let pp = self.processing_count();
        dl < self.max_concurrent
            && pp < self.max_concurrent_processing
            && (dl + pp) < (self.max_concurrent + self.max_concurrent_processing)
    }
}

#[derive(Clone)]
pub struct JobManager {
    root: PathBuf,
    store: Arc<Mutex<JobStore>>,
}

impl JobManager {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            store: Arc::new(Mutex::new(JobStore {
                jobs: HashMap::new(),
                order: VecDeque::new(),
                active_job_id: None,
                queue: VecDeque::new(),
                queue_running: false,
                auto_start_queue: false,
                max_concurrent: 2,
                max_concurrent_processing: 2,
            })),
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
                payload: q.payload.clone(),
            })
            .collect()
    }

    /// Enqueues each URL in `payload["urls"]` as its own individual queue entry (one-by-one!).
    /// Always holds newly added items in the Queue until the user explicitly clicks Start Queue.
    pub fn enqueue_per_link(&self, payload: &Map<String, Value>) -> Result<Vec<String>, String> {
        let _ = build_execution_spec(payload)?;
        let urls: Vec<String> = payload
            .get("urls")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();

        if urls.is_empty() {
            return Err("Enter at least one HTTP or HTTPS link.".to_string());
        }

        let mut created_ids = Vec::with_capacity(urls.len());
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            for single_url in urls {
                let mut single_payload = payload.clone();
                single_payload.insert(
                    "urls".to_string(),
                    Value::Array(vec![Value::String(single_url)]),
                );
                let (title, u_vec, format_summary, directory) = summarize_payload(&single_payload);
                let id = uuid::Uuid::new_v4().to_string();
                store.queue.push_back(QueueEntry {
                    id: id.clone(),
                    title,
                    urls: u_vec,
                    format_summary,
                    directory,
                    payload: single_payload,
                });
                created_ids.push(id);
            }
        }

        Ok(created_ids)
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
        let (title, urls, format_summary, directory) = summarize_payload(new_payload);
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = store.queue.iter_mut().find(|q| q.id == id) else {
            return Err("Queued item no longer exists.".to_string());
        };
        entry.title = title;
        entry.urls = urls;
        entry.format_summary = format_summary;
        entry.directory = directory;
        entry.payload = new_payload.clone();
        Ok(())
    }

    /// Apply a template of settings (preserving each queued item's own URLs) to all queued items.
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
            // Validate before applying
            build_execution_spec(&merged)?;
            let (title, urls, format_summary, directory) = summarize_payload(&merged);
            entry.title = title;
            entry.urls = urls;
            entry.format_summary = format_summary;
            entry.directory = directory;
            entry.payload = merged;
            updated += 1;
        }
        Ok(updated)
    }

    pub fn remove_from_queue(&self, id: &str) {
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store.queue.retain(|q| q.id != id);
        if store.queue.is_empty() {
            store.queue_running = false;
        }
    }

    pub fn move_queue_item(&self, id: &str, delta: isize) {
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

    pub fn clear_queue(&self) {
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store.queue.clear();
        store.queue_running = false;
    }

    pub fn start_queued_now(&self, id: &str) -> Result<String, (u16, String)> {
        let entry = {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let Some(pos) = store.queue.iter().position(|q| q.id == id) else {
                return Err((404, "Queued item not found.".to_string()));
            };
            store.queue.remove(pos).unwrap()
        };
        match self.start_job_internal(&entry.payload, true) {
            Ok(jid) => Ok(jid),
            Err(err) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.queue.push_front(entry);
                Err(err)
            }
        }
    }

    pub fn process_queue(&self) {
        loop {
            let next_entry = {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                if !store.queue_running {
                    None
                } else if store.queue.is_empty() {
                    store.queue_running = false;
                    None
                } else if !store.can_launch_download() {
                    None
                } else {
                    store.queue.pop_front()
                }
            };
            let Some(entry) = next_entry else {
                break;
            };
            if self.start_job_internal(&entry.payload, false).is_err() {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.queue.push_front(entry);
                store.queue_running = false;
                break;
            }
        }
    }

    pub fn start_job(&self, payload: &Map<String, Value>) -> Result<String, (u16, String)> {
        self.start_job_internal(payload, false)
    }

    fn start_job_internal(
        &self,
        payload: &Map<String, Value>,
        force_bypass_limit: bool,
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
            record.push_log("Starting yt-dlp. Progress is for the current media stream.");
            let cancel = record.cancel.clone();
            store.jobs.insert(id.clone(), record);
            store.order.push_back(id.clone());
            store.active_job_id = Some(id.clone());
            (id, cancel)
        };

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

            // Snapshot directory before yt-dlp runs so any newly created temp files (.part/.webp/.ytdl) are always tracked
            let mut before_snapshot: HashMap<PathBuf, Option<std::time::SystemTime>> =
                HashMap::new();
            if let Ok(entries) = std::fs::read_dir(&effective_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_file() {
                        let mtime = entry.metadata().ok().and_then(|m| m.modified().ok());
                        before_snapshot.insert(p, mtime);
                    }
                }
            }

            // Use yt-dlp --print-to-file (always UTF-8!) to capture exact lossless Unicode filenames
            let track_file = std::env::temp_dir().join(format!("ytdlp-studio-files-{jid}.txt"));
            let _ = std::fs::remove_file(&track_file);
            let mut run_args = spec.args.clone();
            let insert_pos = run_args
                .iter()
                .position(|a| a == "--")
                .unwrap_or(run_args.len());
            let track_str = track_file.to_string_lossy().into_owned();
            let extra = [
                "--print-to-file".to_string(),
                "pre_process:%(filename)s".to_string(),
                track_str.clone(),
                "--print-to-file".to_string(),
                "after_move:%(filepath)s".to_string(),
                track_str,
            ];
            run_args.splice(insert_pos..insert_pos, extra);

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

            // Also capture any newly created/modified temp files in effective_dir during this job
            if let Ok(entries) = std::fs::read_dir(&effective_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if !p.is_file() {
                        continue;
                    }
                    let mtime = entry.metadata().ok().and_then(|m| m.modified().ok());
                    let is_new_or_updated = match before_snapshot.get(&p) {
                        None => true,
                        Some(old_mtime) => old_mtime != &mtime,
                    };
                    if !is_new_or_updated {
                        continue;
                    }
                    let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                        continue;
                    };
                    let is_media_temp = name.ends_with(".part")
                        || name.ends_with(".ytdl")
                        || name.contains(".part-Frag")
                        || name.contains(".temp.")
                        || name.ends_with(".webp")
                        || name.ends_with(".jpg")
                        || name.ends_with(".vtt")
                        || name.ends_with(".srt");
                    if is_media_temp {
                        discovered_paths.push(p.to_string_lossy().into_owned());
                    }
                }
            }

            {
                let mut store = store_ref.lock().unwrap_or_else(|e| e.into_inner());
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
                    if j.cancel.load(Ordering::SeqCst) {
                        j.status = JobStatus::Cancelled;
                        j.phase_label = "Download stopped".to_string();
                        j.speed = "—".to_string();
                        j.eta = "—".to_string();
                        j.push_log("Download stopped");
                    } else if exit_code == 0 {
                        j.status = JobStatus::Finished;
                        j.phase_label = "Download complete".to_string();
                        j.percent = Some(100.0);
                        j.progress_known = true;
                        j.speed = "—".to_string();
                        j.eta = "00:00".to_string();
                        j.push_log("Download complete.");
                    } else {
                        j.status = JobStatus::Error;
                        let msg = format!("yt-dlp exited with code {exit_code}");
                        j.phase_label = msg.clone();
                        j.speed = "—".to_string();
                        j.eta = "—".to_string();
                        j.push_log(&msg);
                    }
                }
            }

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
            job.payload.clone()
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
            let target_payload = target.payload.clone();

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

                    let entry = QueueEntry {
                        id: uuid::Uuid::new_v4().to_string(),
                        title: active_job.title.clone(),
                        urls: active_job.urls.clone(),
                        format_summary: active_job.format_summary.clone(),
                        directory: active_job.directory.clone(),
                        payload: active_job.payload.clone(),
                    };
                    store.queue.push_front(entry);
                    store.queue_running = true;
                }
            }
            (target_payload, pid)
        };

        if let Some(pid) = pid_to_kill {
            thread::spawn(move || kill_process_tree(pid));
        }

        let new_id = self.start_job_internal(&target_payload, true)?;
        self.dismiss_job(job_id);
        Ok(new_id)
    }

    pub fn dismiss_job(&self, job_id: &str) {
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

    pub fn clear_completed_jobs(&self) {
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

    fn remove_file_with_retry(path: &Path) -> bool {
        if !path.is_file() {
            return false;
        }
        for attempt in 0..6 {
            match std::fs::remove_file(path) {
                Ok(()) => return true,
                Err(_) if attempt < 5 => thread::sleep(Duration::from_millis(80)),
                Err(_) => return false,
            }
        }
        false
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
                if seen.insert(c.clone()) && Self::remove_file_with_retry(Path::new(&c)) {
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
                                && (name.ends_with(".part")
                                    || name.ends_with(".ytdl")
                                    || name.contains(".part-Frag")
                                    || name.contains(".temp.")
                                    || name.ends_with(".webp")
                                    || name.ends_with(".jpg")
                                    || name.ends_with(".vtt")
                                    || name.ends_with(".srt")));
                        if is_frag_or_part {
                            let full = p.to_string_lossy().into_owned();
                            if seen.insert(full) && Self::remove_file_with_retry(&p) {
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
        Ok(Self::remove_disk_files_for_paths(&paths, &dir, &self.root))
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
}
