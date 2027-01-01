use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::config::{AppSettings, SavedPreferences};
use crate::media_preview::MediaPreview;
use crate::runner::{JobSnapshot, JobStatus, PlaylistFetchResult, QueueItemSummary};
use crate::subscriptions::Subscription;
use crate::updater::YtDlpStatus;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ServiceStateSnapshot {
    pub jobs: Vec<JobSnapshot>,
    pub queue: Vec<QueueItemSummary>,
    pub primary: Option<JobSnapshot>,
    pub active_count: usize,
    pub downloading_count: usize,
    pub processing_count: usize,
    pub finished_count: usize,
    pub queue_count: usize,
    pub queue_running: bool,
    pub max_concurrent: usize,
    pub max_concurrent_processing: usize,
    pub sync_settings: bool,
    pub extension_clients: usize,
    pub app_settings_rev: u64,
    pub prefs_rev: u64,
    pub sync_mode_rev: u64,
    pub ytdlp: YtDlpStatus,
    pub subscriptions: Vec<Subscription>,
    pub subscriptions_checking: bool,
}

impl Default for ServiceStateSnapshot {
    fn default() -> Self {
        Self {
            jobs: Vec::new(),
            queue: Vec::new(),
            primary: None,
            active_count: 0,
            downloading_count: 0,
            processing_count: 0,
            finished_count: 0,
            queue_count: 0,
            queue_running: false,
            max_concurrent: 2,
            max_concurrent_processing: 2,
            sync_settings: true,
            extension_clients: 0,
            app_settings_rev: 0,
            prefs_rev: 0,
            sync_mode_rev: 0,
            ytdlp: YtDlpStatus::default(),
            subscriptions: Vec::new(),
            subscriptions_checking: false,
        }
    }
}

pub struct ServiceClient {
    pub root: PathBuf,
    pub data_dir: PathBuf,
    pub port: u16,
    pub token: String,
    client_id: String,
    cache: Arc<Mutex<ServiceStateSnapshot>>,
    connected: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    wake: Arc<(Mutex<bool>, Condvar)>,
}

impl ServiceClient {
    pub fn connect(root: PathBuf, data_dir: PathBuf, port: u16, token: String) -> Arc<Self> {
        let client_id = format!("gui-{}", uuid::Uuid::new_v4());
        let client = Arc::new(Self {
            root,
            data_dir,
            port,
            token,
            client_id,
            cache: Arc::new(Mutex::new(ServiceStateSnapshot::default())),
            connected: Arc::new(AtomicBool::new(false)),
            stop: Arc::new(AtomicBool::new(false)),
            wake: Arc::new((Mutex::new(false), Condvar::new())),
        });

        // Initial pulse + state fetch
        let _ = client.pulse();
        client.fetch_state_sync();

        // Spawn background poller + keepalive thread so egui never stalls on HTTP I/O
        let bg = client.clone();
        thread::spawn(move || {
            let mut last_pulse = Instant::now();
            while !bg.stop.load(Ordering::SeqCst) {
                if last_pulse.elapsed() >= Duration::from_secs(5) {
                    let _ = bg.pulse();
                    last_pulse = Instant::now();
                }
                bg.fetch_state_sync();

                let fast = {
                    let c = bg.cache.lock().unwrap_or_else(|e| e.into_inner());
                    c.active_count > 0 || c.queue_running
                };
                let wait = if fast {
                    Duration::from_millis(140)
                } else {
                    Duration::from_millis(450)
                };

                let (lock, cvar) = &*bg.wake;
                let mut woken = lock.lock().unwrap_or_else(|e| e.into_inner());
                if !*woken && !bg.stop.load(Ordering::SeqCst) {
                    let (guard, _) = cvar
                        .wait_timeout(woken, wait)
                        .unwrap_or_else(|e| e.into_inner());
                    woken = guard;
                }
                *woken = false;
            }
        });

        client
    }

    fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    fn wake_poller(&self) {
        let (lock, cvar) = &*self.wake;
        let mut woken = lock.lock().unwrap_or_else(|e| e.into_inner());
        *woken = true;
        cvar.notify_all();
    }

    pub fn get_json(&self, path: &str) -> Result<Value, (u16, String)> {
        let url = format!("{}{}", self.base_url(), path);
        match ureq::get(&url)
            .timeout(Duration::from_secs(3))
            .set("X-YTDLP-Token", &self.token)
            .call()
        {
            Ok(resp) => resp
                .into_json::<Value>()
                .map_err(|e| (500, format!("Invalid response: {e}"))),
            Err(ureq::Error::Status(code, resp)) => {
                let msg = resp
                    .into_json::<Value>()
                    .ok()
                    .and_then(|v| v.get("error").and_then(|s| s.as_str()).map(|s| s.to_string()))
                    .unwrap_or_else(|| format!("Request failed ({code})"));
                Err((code, msg))
            }
            Err(e) => Err((503, format!("Service unreachable: {e}"))),
        }
    }

    pub fn post_json(&self, path: &str, body: Value) -> Result<Value, (u16, String)> {
        self.post_json_with_timeout(path, body, Duration::from_secs(5))
    }

    pub fn post_json_with_timeout(
        &self,
        path: &str,
        body: Value,
        timeout: Duration,
    ) -> Result<Value, (u16, String)> {
        let url = format!("{}{}", self.base_url(), path);
        match ureq::post(&url)
            .timeout(timeout)
            .set("X-YTDLP-Token", &self.token)
            .set("Content-Type", "application/json")
            .send_json(body)
        {
            Ok(resp) => resp
                .into_json::<Value>()
                .map_err(|e| (500, format!("Invalid response: {e}"))),
            Err(ureq::Error::Status(code, resp)) => {
                let msg = resp
                    .into_json::<Value>()
                    .ok()
                    .and_then(|v| v.get("error").and_then(|s| s.as_str()).map(|s| s.to_string()))
                    .unwrap_or_else(|| format!("Request failed ({code})"));
                Err((code, msg))
            }
            Err(e) => Err((503, format!("Service unreachable: {e}"))),
        }
    }

    fn pulse(&self) -> Result<(), (u16, String)> {
        self.post_json("/native/pulse", json!({"client": self.client_id}))
            .map(|_| ())
    }

    pub fn release_and_stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.wake_poller();
        let _ = self.post_json("/native/release", json!({"client": self.client_id}));
    }

    fn fetch_state_sync(&self) {
        match self.get_json("/state") {
            Ok(val) => {
                if let Ok(snap) = serde_json::from_value::<ServiceStateSnapshot>(val) {
                    *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = snap;
                    self.connected.store(true, Ordering::SeqCst);
                }
            }
            Err(_) => {
                self.connected.store(false, Ordering::SeqCst);
            }
        }
    }

    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }

    pub fn snapshot(&self) -> ServiceStateSnapshot {
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn list_jobs(&self) -> Vec<JobSnapshot> {
        self.snapshot().jobs
    }

    pub fn list_queue(&self) -> Vec<QueueItemSummary> {
        self.snapshot().queue
    }

    pub fn primary_process(&self) -> Option<JobSnapshot> {
        self.snapshot().primary
    }

    pub fn active_count(&self) -> usize {
        self.snapshot().active_count
    }

    pub fn downloading_count(&self) -> usize {
        self.snapshot().downloading_count
    }

    pub fn processing_count(&self) -> usize {
        self.snapshot().processing_count
    }

    pub fn finished_count(&self) -> usize {
        self.snapshot().finished_count
    }

    pub fn queue_count(&self) -> usize {
        self.snapshot().queue_count
    }

    pub fn is_queue_running(&self) -> bool {
        self.snapshot().queue_running
    }

    pub fn has_active_job(&self) -> bool {
        self.snapshot().active_count > 0
    }

    pub fn active_extension_clients(&self) -> usize {
        self.snapshot().extension_clients
    }

    pub fn active_job_id(&self) -> Option<String> {
        self.snapshot().primary.map(|j| j.job_id)
    }

    // ---- Mutating actions (immediately wake poller for crisp UI response) ----

    pub fn start_job(&self, payload: &Map<String, Value>) -> Result<String, (u16, String)> {
        let res = self.post_json("/start", Value::Object(payload.clone()))?;
        self.fetch_state_sync();
        self.wake_poller();
        Ok(res
            .get("job_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string())
    }

    pub fn start_batch(
        &self,
        payload: &Map<String, Value>,
    ) -> Result<(Vec<String>, usize), (u16, String)> {
        let res = self.post_json_with_timeout(
            "/start-batch",
            Value::Object(payload.clone()),
            Duration::from_secs(20),
        )?;
        self.fetch_state_sync();
        self.wake_poller();
        let job_ids = res
            .get("job_ids")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let queued = res.get("queued").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        Ok((job_ids, queued))
    }

    pub fn fetch_playlist(
        &self,
        payload: &Map<String, Value>,
    ) -> Result<PlaylistFetchResult, String> {
        let res = self
            .post_json_with_timeout(
                "/playlist/fetch",
                Value::Object(payload.clone()),
                Duration::from_secs(90),
            )
            .map_err(|(_, m)| m)?;
        serde_json::from_value::<PlaylistFetchResult>(res)
            .map_err(|e| format!("Invalid playlist response: {e}"))
    }

    /// Posts a command whose only useful answer is whether it worked.
    pub fn command(&self, path: &str, body: Value) -> Result<(), String> {
        let result = self.post_json(path, body).map(|_| ()).map_err(|(_, e)| e);
        self.wake_poller();
        result
    }

    pub fn preview_media(&self, payload: &Map<String, Value>) -> Result<MediaPreview, String> {
        let answer = self
            .post_json_with_timeout("/preview", Value::Object(payload.clone()), Duration::from_secs(90))
            .map_err(|(_, e)| e)?;
        serde_json::from_value(answer).map_err(|e| format!("Invalid response: {e}"))
    }

    pub fn cancel_playlist(&self, playlist_id: &str) -> (usize, usize) {
        let Ok(res) = self.post_json("/playlist/cancel", json!({"playlist_id": playlist_id})) else {
            return (0, 0);
        };
        self.fetch_state_sync();
        self.wake_poller();
        let c = res.get("cancelled").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let q = res
            .get("removed_queued")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        (c, q)
    }

    pub fn remove_playlist_from_queue(&self, playlist_id: &str) -> usize {
        let Ok(res) = self.post_json(
            "/playlist/remove-queue",
            json!({"playlist_id": playlist_id}),
        ) else {
            return 0;
        };
        self.fetch_state_sync();
        self.wake_poller();
        res.get("removed").and_then(|v| v.as_u64()).unwrap_or(0) as usize
    }

    pub fn start_playlist_queue(&self, playlist_id: &str) {
        let _ = self.post_json("/playlist/start-queue", json!({"playlist_id": playlist_id}));
        self.fetch_state_sync();
        self.wake_poller();
    }

    pub fn dismiss_playlist_jobs(&self, playlist_id: &str) -> usize {
        let Ok(res) = self.post_json("/playlist/dismiss", json!({"playlist_id": playlist_id}))
        else {
            return 0;
        };
        self.fetch_state_sync();
        self.wake_poller();
        res.get("removed").and_then(|v| v.as_u64()).unwrap_or(0) as usize
    }

    pub fn delete_playlist_files(&self, playlist_id: &str) -> (usize, usize) {
        let Ok(res) = self.post_json(
            "/playlist/delete-files",
            json!({"playlist_id": playlist_id}),
        ) else {
            return (0, 0);
        };
        self.fetch_state_sync();
        self.wake_poller();
        let j = res
            .get("jobs_removed")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        let f = res
            .get("files_deleted")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        (j, f)
    }

    pub fn rerun_playlist(
        &self,
        playlist_id: &str,
        status: Option<JobStatus>,
    ) -> Result<usize, String> {
        let status_str = match status {
            Some(JobStatus::Cancelled) => "stopped",
            Some(JobStatus::Error) => "failed",
            _ => "",
        };
        let res = self
            .post_json(
                "/playlist/rerun",
                json!({"playlist_id": playlist_id, "status": status_str}),
            )
            .map_err(|(_, m)| m)?;
        self.fetch_state_sync();
        self.wake_poller();
        Ok(res.get("count").and_then(|v| v.as_u64()).unwrap_or(0) as usize)
    }

    pub fn enqueue_per_link(&self, payload: &Map<String, Value>) -> Result<Vec<String>, String> {
        let res = self
            .post_json_with_timeout(
                "/queue/add",
                Value::Object(payload.clone()),
                Duration::from_secs(20),
            )
            .map_err(|(_, m)| m)?;
        self.fetch_state_sync();
        self.wake_poller();
        let ids = res
            .get("ids")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        Ok(ids)
    }

    pub fn start_queue(&self) {
        let _ = self.post_json("/queue/start", json!({}));
        self.fetch_state_sync();
        self.wake_poller();
    }

    pub fn pause_queue(&self) {
        let _ = self.post_json("/queue/pause", json!({}));
        self.fetch_state_sync();
        self.wake_poller();
    }

    pub fn clear_queue(&self) {
        let _ = self.post_json("/queue/clear", json!({}));
        self.fetch_state_sync();
        self.wake_poller();
    }

    pub fn remove_from_queue(&self, id: &str) {
        let _ = self.post_json("/queue/remove", json!({"id": id}));
        self.fetch_state_sync();
        self.wake_poller();
    }

    pub fn move_queue_item(&self, id: &str, delta: isize) {
        let _ = self.post_json("/queue/move", json!({"id": id, "delta": delta}));
        self.fetch_state_sync();
        self.wake_poller();
    }

    pub fn start_queued_now(&self, id: &str) -> Result<String, (u16, String)> {
        let res = self.post_json("/queue/start-now", json!({"id": id}))?;
        self.fetch_state_sync();
        self.wake_poller();
        Ok(res
            .get("job_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string())
    }

    pub fn update_queue_item(
        &self,
        id: &str,
        payload: &Map<String, Value>,
    ) -> Result<(), String> {
        self.post_json(
            "/queue/update",
            json!({"id": id, "payload": Value::Object(payload.clone())}),
        )
        .map_err(|(_, m)| m)?;
        self.fetch_state_sync();
        self.wake_poller();
        Ok(())
    }

    pub fn apply_settings_to_all_queued(
        &self,
        settings: &Map<String, Value>,
    ) -> Result<usize, String> {
        let res = self
            .post_json(
                "/queue/apply-all",
                json!({"settings": Value::Object(settings.clone())}),
            )
            .map_err(|(_, m)| m)?;
        self.fetch_state_sync();
        self.wake_poller();
        Ok(res.get("updated").and_then(|v| v.as_u64()).unwrap_or(0) as usize)
    }

    pub fn cancel_job(&self, job_id: &str) -> Result<(), (u16, String)> {
        self.post_json("/cancel", json!({"job_id": job_id}))?;
        self.fetch_state_sync();
        self.wake_poller();
        Ok(())
    }

    pub fn cancel_all(&self) {
        let _ = self.post_json("/jobs/cancel-all", json!({}));
        self.fetch_state_sync();
        self.wake_poller();
    }

    pub fn retry_job(&self, job_id: &str) -> Result<String, (u16, String)> {
        let res = self.post_json("/jobs/retry", json!({"job_id": job_id}))?;
        self.fetch_state_sync();
        self.wake_poller();
        Ok(res
            .get("job_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string())
    }

    pub fn move_job_to_queue(&self, job_id: &str) -> Result<(), String> {
        self.post_json("/jobs/move-to-queue", json!({"job_id": job_id}))
            .map_err(|(_, m)| m)?;
        self.fetch_state_sync();
        self.wake_poller();
        Ok(())
    }

    pub fn swap_active_to_queue_and_start(&self, job_id: &str) -> Result<String, (u16, String)> {
        let res = self.post_json("/jobs/swap-and-start", json!({"job_id": job_id}))?;
        self.fetch_state_sync();
        self.wake_poller();
        Ok(res
            .get("job_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string())
    }

    pub fn dismiss_job(&self, job_id: &str) {
        let _ = self.post_json("/jobs/dismiss", json!({"job_id": job_id}));
        self.fetch_state_sync();
        self.wake_poller();
    }

    pub fn clear_completed_jobs(&self) {
        let _ = self.post_json("/jobs/clear-completed", json!({}));
        self.fetch_state_sync();
        self.wake_poller();
    }

    pub fn clear_job_logs(&self, job_id: &str) {
        let _ = self.post_json("/jobs/clear-logs", json!({"job_id": job_id}));
        self.fetch_state_sync();
        self.wake_poller();
    }

    pub fn delete_job_files(&self, job_id: &str) -> Result<usize, String> {
        let res = self
            .post_json("/jobs/delete-file", json!({"job_id": job_id}))
            .map_err(|(_, m)| m)?;
        self.fetch_state_sync();
        self.wake_poller();
        Ok(res.get("deleted").and_then(|v| v.as_u64()).unwrap_or(0) as usize)
    }

    pub fn delete_files_by_status(&self, status_filter: Option<JobStatus>) -> (usize, usize) {
        let status_str = match status_filter {
            Some(JobStatus::Finished) => "completed",
            Some(JobStatus::Error) => "failed",
            Some(JobStatus::Cancelled) => "stopped",
            _ => "all",
        };
        let Ok(res) = self.post_json("/jobs/delete-files", json!({"status": status_str})) else {
            return (0, 0);
        };
        self.fetch_state_sync();
        self.wake_poller();
        let jobs_rm = res
            .get("jobs_removed")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        let files_rm = res
            .get("files_deleted")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        (jobs_rm, files_rm)
    }

    pub fn rerun_by_status(&self, target_status: JobStatus) -> Result<usize, String> {
        let status_str = match target_status {
            JobStatus::Cancelled => "stopped",
            JobStatus::Error => "failed",
            _ => return Err("Unsupported status.".to_string()),
        };
        let res = self
            .post_json("/jobs/rerun", json!({"status": status_str}))
            .map_err(|(_, m)| m)?;
        self.fetch_state_sync();
        self.wake_poller();
        Ok(res.get("count").and_then(|v| v.as_u64()).unwrap_or(0) as usize)
    }

    pub fn save_app_settings(&self, settings: &AppSettings) -> Result<(), String> {
        let val = serde_json::to_value(settings).map_err(|e| e.to_string())?;
        self.post_json("/app-settings?scope=desktop", val)
            .map_err(|(_, m)| m)?;
        self.fetch_state_sync();
        self.wake_poller();
        Ok(())
    }

    pub fn save_preferences(&self, prefs: &SavedPreferences, seq: i64) -> Result<(), String> {
        let body = json!({
            "settings": prefs.settings,
            "urls": prefs.urls,
            "recent": prefs.recent,
            "ui": { "advancedOpen": prefs.ui.advanced_open },
            "job": prefs.job,
            "client": self.client_id,
            "sequence": seq,
        });
        self.post_json("/preferences?scope=desktop", body)
            .map_err(|(_, m)| m)?;
        self.fetch_state_sync();
        self.wake_poller();
        Ok(())
    }

    pub fn set_sync_mode(&self, synced: bool) -> Result<(), String> {
        self.post_json(
            "/sync-mode",
            json!({"syncSettings": synced, "source": "desktop"}),
        )
        .map_err(|(_, m)| m)?;
        self.fetch_state_sync();
        self.wake_poller();
        Ok(())
    }
}
