//! Channels and playlists that are checked regularly for new videos.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use crate::config::write_json_atomic;
use crate::model::{is_valid_url, DownloadSettings};
use crate::runner::{unix_now, JobManager, PlaylistEntry, PlaylistFetchResult};

const MAX_SUBSCRIPTIONS: usize = 100;
/// Only the newest videos of a channel are read, which keeps checks fast.
const NEWEST_ITEMS: &str = "1-50";
const RETRY_AFTER_SECONDS: u64 = 15 * 60;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    #[serde(flatten)]
    info: Subscription,
    settings: Map<String, Value>,
    /// Videos that were already there or already queued.
    seen: HashSet<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Subscription {
    pub id: String,
    pub url: String,
    pub title: String,
    pub interval_hours: u64,
    pub enabled: bool,
    pub next_check: u64,
    pub last_checked: Option<u64>,
    /// Result of the last check, for the user.
    pub status: String,
    /// The first check only remembers what is already there.
    pub ready: bool,
}

/// Changes to a subscription. Fields that are `None` stay as they are.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SubscriptionChange {
    pub enabled: Option<bool>,
    #[serde(rename = "intervalHours")]
    pub interval_hours: Option<u64>,
}

#[derive(Clone)]
pub struct SubscriptionManager {
    file: PathBuf,
    jobs: JobManager,
    records: Arc<Mutex<Vec<Record>>>,
    checking: Arc<AtomicBool>,
}

fn clamp_interval(hours: u64) -> u64 {
    hours.clamp(1, 24 * 30)
}

/// Identifies a video even if its link is written differently next time.
fn key_of(entry: &PlaylistEntry) -> String {
    if entry.id.is_empty() {
        entry.url.clone()
    } else {
        entry.id.clone()
    }
}

/// A channel lists its newest videos first. A playlist can grow anywhere, so all of it is read.
fn items_to_read(url: &str) -> &'static str {
    if url.contains("list=") || url.contains("/playlist") {
        ""
    } else {
        NEWEST_ITEMS
    }
}

impl SubscriptionManager {
    pub fn new(data_dir: PathBuf, jobs: JobManager) -> Self {
        let file = data_dir.join("subscriptions.json");
        let records = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            file,
            jobs,
            records: Arc::new(Mutex::new(records)),
            checking: Arc::default(),
        }
    }

    pub fn list(&self) -> Vec<Subscription> {
        let records = self.records.lock().unwrap_or_else(|e| e.into_inner());
        records.iter().map(|r| r.info.clone()).collect()
    }

    pub fn any_enabled(&self) -> bool {
        let records = self.records.lock().unwrap_or_else(|e| e.into_inner());
        records.iter().any(|r| r.info.enabled)
    }

    pub fn is_checking(&self) -> bool {
        self.checking.load(Ordering::SeqCst)
    }

    pub fn add(&self, url: &str, settings: &Map<String, Value>, interval_hours: u64) -> Result<Subscription, String> {
        let url = url.trim();
        if !is_valid_url(url) {
            return Err("Use a complete HTTP or HTTPS channel or playlist link.".to_string());
        }
        let mut settings = DownloadSettings::from_json_map(settings);
        settings.clip_start.clear();
        settings.clip_end.clear();
        let info = Subscription {
            id: uuid::Uuid::new_v4().to_string(),
            url: url.to_string(),
            title: url.to_string(),
            interval_hours: clamp_interval(interval_hours),
            enabled: true,
            next_check: unix_now(),
            last_checked: None,
            status: "Waiting for the first check".to_string(),
            ready: false,
        };
        let mut records = self.records.lock().unwrap_or_else(|e| e.into_inner());
        if records.iter().any(|r| r.info.url == url) {
            return Err("You are already subscribed to this link.".to_string());
        }
        if records.len() >= MAX_SUBSCRIPTIONS {
            return Err(format!("You can have up to {MAX_SUBSCRIPTIONS} subscriptions."));
        }
        records.push(Record {
            info: info.clone(),
            settings: settings.to_json_map(),
            seen: HashSet::new(),
        });
        write_json_atomic(&self.file, &*records)?;
        Ok(info)
    }

    pub fn update(&self, id: &str, change: &SubscriptionChange) -> Result<(), String> {
        self.edit(id, |record| {
            if let Some(enabled) = change.enabled {
                record.info.enabled = enabled;
            }
            if let Some(hours) = change.interval_hours {
                record.info.interval_hours = clamp_interval(hours);
                let base = record.info.last_checked.unwrap_or_else(unix_now);
                record.info.next_check = base + record.info.interval_hours * 3600;
            }
        })
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        let mut records = self.records.lock().unwrap_or_else(|e| e.into_inner());
        records.retain(|r| r.info.id != id);
        write_json_atomic(&self.file, &*records)
    }

    /// Makes one subscription, or all enabled ones, due right away.
    pub fn request_check(&self, id: Option<&str>) -> Result<(), String> {
        {
            let mut records = self.records.lock().unwrap_or_else(|e| e.into_inner());
            for record in records.iter_mut() {
                if id.map_or(record.info.enabled, |id| record.info.id == id) {
                    record.info.next_check = 0;
                }
            }
            write_json_atomic(&self.file, &*records)?;
        }
        self.check_due();
        Ok(())
    }

    /// Checks everything that is due, one after the other, in the background.
    pub fn check_due(&self) {
        let now = unix_now();
        let due: Vec<Record> = {
            let records = self.records.lock().unwrap_or_else(|e| e.into_inner());
            records
                .iter()
                // Zero means "check now", which also works for a paused subscription.
                .filter(|r| r.info.next_check == 0 || (r.info.enabled && r.info.next_check <= now))
                .cloned()
                .collect()
        };
        if due.is_empty() || self.checking.swap(true, Ordering::SeqCst) {
            return;
        }
        let manager = self.clone();
        thread::spawn(move || {
            for record in due {
                let mut request = record.settings.clone();
                request.insert("url".to_string(), json!(record.info.url));
                request.insert("playlistItems".to_string(), json!(items_to_read(&record.info.url)));
                let result = manager.jobs.fetch_playlist(&request).map_err(|(_, message)| message);
                manager.finish_check(&record.info.id, result);
            }
            manager.checking.store(false, Ordering::SeqCst);
        });
    }

    /// Queues the videos that were not there before. Returns how many.
    pub fn finish_check(&self, id: &str, result: Result<PlaylistFetchResult, String>) -> usize {
        let now = unix_now();
        let mut queued = 0;
        // Ignored: the subscription may have been removed while it was being checked.
        let _ = self.edit(id, |record| {
            record.info.last_checked = Some(now);
            record.info.next_check = now + record.info.interval_hours * 3600;
            let found = match result {
                Ok(found) => found,
                Err(message) => {
                    record.info.next_check = now + RETRY_AFTER_SECONDS;
                    record.info.status = message;
                    return;
                }
            };
            if !found.title.trim().is_empty() {
                record.info.title = found.title.trim().to_string();
            }
            // Videos that are only announced are left for the check after they go online.
            let available: Vec<&PlaylistEntry> = found.entries.iter().filter(|e| !e.upcoming).collect();
            let fresh: Vec<&PlaylistEntry> = available
                .iter()
                .copied()
                .filter(|e| !record.seen.contains(&key_of(e)))
                .collect();
            if !record.info.ready {
                record.info.ready = true;
                record.info.status = format!("Watching. {} videos were already there.", available.len());
            } else if fresh.is_empty() {
                record.info.status = "No new videos".to_string();
            } else {
                match self.queue_new(record, &fresh) {
                    Ok(count) => {
                        queued = count;
                        record.info.status = format!("Found {count} new");
                    }
                    Err(message) => {
                        // Not marked as seen, so the next check tries again.
                        record.info.status = message;
                        return;
                    }
                }
            }
            record.seen.extend(available.into_iter().map(key_of));
        });
        if queued > 0 {
            self.jobs.process_queue();
        }
        queued
    }

    fn queue_new(&self, record: &Record, fresh: &[&PlaylistEntry]) -> Result<usize, String> {
        let items: Vec<Value> = fresh
            .iter()
            .map(|e| json!({"url": e.url, "title": e.title, "index": e.index}))
            .collect();
        let mut payload = record.settings.clone();
        payload.insert("items".to_string(), Value::Array(items));
        payload.insert("playlistTitle".to_string(), json!(record.info.title));
        // A start time makes them start even while the queue is paused.
        payload.insert("startAt".to_string(), json!(unix_now()));
        self.jobs.enqueue_per_link(&payload).map(|ids| ids.len())
    }

    fn edit(&self, id: &str, change: impl FnOnce(&mut Record)) -> Result<(), String> {
        let mut records = self.records.lock().unwrap_or_else(|e| e.into_inner());
        let record = records
            .iter_mut()
            .find(|r| r.info.id == id)
            .ok_or("This subscription no longer exists.")?;
        change(record);
        write_json_atomic(&self.file, &*records)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlists_are_read_completely() {
        assert_eq!(items_to_read("https://www.youtube.com/@someone"), NEWEST_ITEMS);
        assert_eq!(items_to_read("https://www.youtube.com/playlist?list=PL1"), "");
    }
}
