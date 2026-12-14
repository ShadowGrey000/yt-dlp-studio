use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, TextureHandle, Vec2,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use crate::config::{self, AppSettings, SavedPreferences, UiPreferences};
use crate::extension_reg::{self, BrowserKind, ExtensionRegistrationStatus};
use crate::icons::{self, TabIcon};
use crate::model::{
    build_payload_from_gui, build_preview, extract_recognized_links, generate_bat_script,
    is_likely_playlist_url, normalize_directory, recognize_source_label, CommandPreview,
    DownloadSettings, Preset,
};
use crate::runner::{JobSnapshot, JobStatus, PlaylistEntry, PlaylistFetchResult, QueueItemSummary};
use crate::service_client::ServiceClient;
use crate::theme::{self, ThemePalette, ALL_THEMES};
use crate::tools::{detect_tools, ToolStatus};

const ICON_BYTES: &[u8] = include_bytes!("../studio.ico");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Downloader,
    Active,
    Finished,
    Queue,
    Settings,
    Setup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FinishedFilter {
    All,
    Completed,
    Failed,
    Stopped,
}

enum BgEvent {
    FolderPicked(Option<PathBuf>),
    QueueFolderPicked(String, Option<PathBuf>),
    BatSaved(Result<PathBuf, String>),
    ExtensionExported(Result<PathBuf, String>),
    PlaylistFetched(String, Result<PlaylistFetchResult, String>),
}

pub fn load_window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(ICON_BYTES).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

pub fn run_gui_client(client: Arc<ServiceClient>) -> Result<(), String> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("yt-dlp Studio")
        .with_inner_size([1280.0, 860.0])
        .with_min_inner_size([880.0, 620.0]);
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let app_client = client.clone();
    let res = eframe::run_native(
        "yt-dlp Studio",
        options,
        Box::new(move |cc| Ok(Box::new(StudioApp::new(cc, app_client)))),
    );

    res.map_err(|e| format!("GUI error: {e}"))
}

struct StudioApp {
    state: Arc<ServiceClient>,
    tab: ActiveTab,
    settings: DownloadSettings,
    app_settings: AppSettings,
    sync_settings: bool,
    palette: ThemePalette,
    urls_text: String,
    queue_quick_url: String,
    recent_folders: Vec<String>,
    advanced_open: bool,
    flags_open: bool,
    expanded_logs: HashSet<String>,
    active_preset: Option<Preset>,
    tools: ToolStatus,
    ext_status: ExtensionRegistrationStatus,
    show_token: bool,
    save_state_label: String,
    dirty_since: Option<Instant>,
    app_settings_dirty_since: Option<Instant>,
    toast: Option<(String, Instant)>,
    logo_texture: Option<TextureHandle>,
    bg_tx: mpsc::Sender<BgEvent>,
    bg_rx: mpsc::Receiver<BgEvent>,
    last_tool_check: Instant,
    prev_running_ids: HashSet<String>,
    // Smooth interpolated progress values per job ID (0.0..=1.0)
    animated_progress: HashMap<String, f32>,
    // Inline editor state for a queued download item
    editing_queue_id: Option<String>,
    queue_edit_urls: String,
    queue_edit_settings: DownloadSettings,
    finished_filter: FinishedFilter,
    pending_resume_conflict: Option<(String, String, bool)>,
    seen_app_settings_rev: u64,
    seen_prefs_rev: u64,
    seen_sync_mode_rev: u64,
    pref_seq: i64,
    // Playlist fetch & selection list state
    playlist_fetching: bool,
    playlist_fetched_url: Option<String>,
    playlist_title: String,
    playlist_uploader: Option<String>,
    playlist_is_playlist: bool,
    playlist_entries: Vec<PlaylistEntry>,
    playlist_selected: HashSet<usize>,
    playlist_filter: String,
    playlist_error: Option<String>,
    playlist_modal_open: bool,
    playlist_open_modal_on_fetch: bool,
    collapsed_playlists: HashSet<String>,
}

impl StudioApp {
    fn new(cc: &eframe::CreationContext<'_>, state: Arc<ServiceClient>) -> Self {
        let sync_settings = config::load_sync_settings(&state.data_dir);
        let prefs = config::load_preferences_for_scope(&state.data_dir, "desktop");
        let settings = DownloadSettings::from_json_map(&prefs.settings);
        let app_settings = config::load_app_settings_for_scope(&state.data_dir, "desktop");
        let snap = state.snapshot();

        let palette = theme::apply_app_settings(&cc.egui_ctx, &app_settings);
        let tools = detect_tools(&state.root);
        let ext_status = extension_reg::check_status(&state.root, &state.data_dir);

        let logo_texture = image::load_from_memory(ICON_BYTES).ok().map(|img| {
            let rgba = img.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let color_image = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            cc.egui_ctx
                .load_texture("studio_logo", color_image, egui::TextureOptions::LINEAR)
        });

        let (bg_tx, bg_rx) = mpsc::channel();

        Self {
            state,
            tab: ActiveTab::Downloader,
            settings,
            app_settings,
            sync_settings,
            palette,
            urls_text: prefs.urls,
            queue_quick_url: String::new(),
            recent_folders: prefs.recent.into_iter().take(5).collect(),
            advanced_open: prefs.ui.advanced_open,
            flags_open: false,
            expanded_logs: HashSet::new(),
            active_preset: None,
            tools,
            ext_status,
            show_token: false,
            save_state_label: "Settings saved locally".to_string(),
            dirty_since: None,
            app_settings_dirty_since: None,
            toast: None,
            logo_texture,
            bg_tx,
            bg_rx,
            last_tool_check: Instant::now(),
            prev_running_ids: HashSet::new(),
            animated_progress: HashMap::new(),
            editing_queue_id: None,
            queue_edit_urls: String::new(),
            queue_edit_settings: DownloadSettings::default(),
            finished_filter: FinishedFilter::All,
            pending_resume_conflict: None,
            seen_app_settings_rev: snap.app_settings_rev,
            seen_prefs_rev: snap.prefs_rev,
            seen_sync_mode_rev: snap.sync_mode_rev,
            pref_seq: 0,
            playlist_fetching: false,
            playlist_fetched_url: None,
            playlist_title: String::new(),
            playlist_uploader: None,
            playlist_is_playlist: false,
            playlist_entries: Vec::new(),
            playlist_selected: HashSet::new(),
            playlist_filter: String::new(),
            playlist_error: None,
            playlist_modal_open: false,
            playlist_open_modal_on_fetch: false,
            collapsed_playlists: HashSet::new(),
        }
    }

    fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    fn mark_dirty(&mut self) {
        self.dirty_since = Some(Instant::now());
        self.save_state_label = "Saving…".to_string();
    }

    fn mark_app_settings_dirty(&mut self, ctx: &egui::Context) {
        self.app_settings.sanitize();
        self.palette = theme::apply_app_settings(ctx, &self.app_settings);
        self.app_settings_dirty_since = Some(Instant::now());
    }

    fn persist_now(&mut self) {
        self.pref_seq += 1;
        let prefs = SavedPreferences {
            settings: self.settings.to_json_map(),
            urls: self.urls_text.clone(),
            recent: self.recent_folders.iter().take(5).cloned().collect(),
            ui: UiPreferences {
                advanced_open: self.advanced_open,
            },
            job: self.state.active_job_id(),
        };
        let res = self
            .state
            .save_preferences(&prefs, self.pref_seq)
            .or_else(|_| config::save_preferences_for_scope(&self.state.data_dir, "desktop", &prefs));
        match res {
            Ok(()) => {
                self.seen_prefs_rev = self.state.snapshot().prefs_rev;
                self.save_state_label = "All settings saved".to_string();
            }
            Err(_) => self.save_state_label = "Could not save settings".to_string(),
        }
        self.dirty_since = None;
    }

    fn persist_app_settings_now(&mut self) {
        let _ = self
            .state
            .save_app_settings(&self.app_settings)
            .or_else(|_| {
                config::save_app_settings_for_scope(
                    &self.state.data_dir,
                    "desktop",
                    &self.app_settings,
                )
            });
        self.seen_app_settings_rev = self.state.snapshot().app_settings_rev;
        self.app_settings_dirty_since = None;
    }

    fn add_recent_folder(&mut self, dir: &str) {
        let trimmed = dir.trim();
        if trimmed.is_empty() {
            return;
        }
        let lower = trimmed.to_ascii_lowercase();
        self.recent_folders
            .retain(|existing| existing.to_ascii_lowercase() != lower);
        self.recent_folders.insert(0, trimmed.to_string());
        self.recent_folders.truncate(5);
        self.mark_dirty();
    }

    fn copy_to_clipboard(&mut self, text: &str, success_msg: &str) {
        match arboard::Clipboard::new().and_then(|mut cb| cb.set_text(text.to_string())) {
            Ok(()) => self.toast(success_msg),
            Err(err) => self.toast(format!("Clipboard unavailable: {err}")),
        }
    }

    fn paste_links_from_clipboard(&mut self) {
        match arboard::Clipboard::new().and_then(|mut cb| cb.get_text()) {
            Ok(text) => {
                let links = extract_recognized_links(&text);
                if links.is_empty() {
                    self.toast("No HTTP or HTTPS link was found in the clipboard.");
                } else {
                    self.urls_text = links.join("\n");
                    self.mark_dirty();
                    self.toast("Link recognized and pasted.");
                }
            }
            Err(_) => self.toast("Press Ctrl+V in the link box to paste your copied URL."),
        }
    }

    fn pick_folder_async(&self) {
        let tx = self.bg_tx.clone();
        let initial = normalize_directory(&self.settings.directory).unwrap_or_default();
        thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new().set_title("Choose download folder");
            if !initial.is_empty() && std::path::Path::new(&initial).is_dir() {
                dialog = dialog.set_directory(&initial);
            }
            let _ = tx.send(BgEvent::FolderPicked(dialog.pick_folder()));
        });
    }

    fn pick_queue_folder_async(&self, queue_id: String, current_dir: &str) {
        let tx = self.bg_tx.clone();
        let initial = normalize_directory(current_dir).unwrap_or_default();
        thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new().set_title("Choose download folder for queued item");
            if !initial.is_empty() && std::path::Path::new(&initial).is_dir() {
                dialog = dialog.set_directory(&initial);
            }
            let _ = tx.send(BgEvent::QueueFolderPicked(queue_id, dialog.pick_folder()));
        });
    }

    fn save_bat_async(&self, preview: &CommandPreview) {
        match generate_bat_script(preview, &self.settings.exec_mode) {
            Ok(script) => {
                let tx = self.bg_tx.clone();
                thread::spawn(move || {
                    let dialog = rfd::FileDialog::new()
                        .set_title("Save download batch launcher")
                        .set_file_name("yt-dlp-download.bat")
                        .add_filter("Windows Batch Script", &["bat"]);
                    if let Some(path) = dialog.save_file() {
                        let res = std::fs::write(&path, script)
                            .map(|()| path)
                            .map_err(|e| format!("Could not save .bat file: {e}"));
                        let _ = tx.send(BgEvent::BatSaved(res));
                    }
                });
            }
            Err(err) => {
                let _ = self.bg_tx.send(BgEvent::BatSaved(Err(err)));
            }
        }
    }

    fn export_extension_async(&self) {
        let src = self.state.root.join("yt-dlp-chrome-extension.zip");
        if !src.is_file() {
            let _ = self.bg_tx.send(BgEvent::ExtensionExported(Err(
                "yt-dlp-chrome-extension.zip was not found in the app folder.".to_string(),
            )));
            return;
        }
        let tx = self.bg_tx.clone();
        thread::spawn(move || {
            let dialog = rfd::FileDialog::new()
                .set_title("Save Chrome / Edge extension package")
                .set_file_name("yt-dlp-chrome-extension.zip")
                .add_filter("ZIP Archive", &["zip"]);
            if let Some(dest) = dialog.save_file() {
                let res = std::fs::copy(&src, &dest)
                    .map(|_| dest)
                    .map_err(|e| format!("Could not save extension zip: {e}"));
                let _ = tx.send(BgEvent::ExtensionExported(res));
            }
        });
    }

    fn build_current_payload(
        &self,
        preview: &CommandPreview,
    ) -> serde_json::Map<String, serde_json::Value> {
        let mut settings_copy = self.settings.clone();
        settings_copy.directory = preview.normalized_directory.clone();
        settings_copy.output_template = preview.normalized_template.clone();
        build_payload_from_gui(&settings_copy, &preview.urls)
    }

    fn clear_playlist_state(&mut self) {
        self.playlist_fetching = false;
        self.playlist_fetched_url = None;
        self.playlist_title.clear();
        self.playlist_uploader = None;
        self.playlist_is_playlist = false;
        self.playlist_entries.clear();
        self.playlist_selected.clear();
        self.playlist_filter.clear();
        self.playlist_error = None;
        self.playlist_modal_open = false;
        self.playlist_open_modal_on_fetch = false;
    }

    fn has_active_playlist_for_preview(&self, preview: &CommandPreview) -> bool {
        if self.playlist_entries.is_empty() {
            return false;
        }
        let Some(ref fetched) = self.playlist_fetched_url else {
            return false;
        };
        preview.urls.len() == 1 && preview.urls[0] == *fetched
    }

    fn selected_playlist_entries(&self) -> Vec<PlaylistEntry> {
        self.playlist_entries
            .iter()
            .enumerate()
            .filter(|(idx, _)| self.playlist_selected.contains(idx))
            .map(|(_, e)| e.clone())
            .collect()
    }

    fn should_auto_expand_playlist(&self, preview: &CommandPreview) -> bool {
        if preview.urls.len() != 1 {
            return false;
        }
        self.settings.playlist_mode == "yes-playlist"
            || (self.settings.playlist_mode == "default"
                && is_likely_playlist_url(&preview.urls[0]))
    }

    fn fetch_playlist_async(&mut self, url: String, open_modal_when_ready: bool) {
        if self.settings.playlist_mode == "no-playlist" {
            self.settings.playlist_mode = "yes-playlist".to_string();
            self.mark_dirty();
        }
        self.playlist_fetching = true;
        self.playlist_fetched_url = Some(url.clone());
        self.playlist_error = None;
        self.playlist_open_modal_on_fetch = open_modal_when_ready;

        let mut payload = serde_json::Map::new();
        payload.insert("url".to_string(), serde_json::Value::String(url.clone()));
        if !self.settings.playlist_items.trim().is_empty() {
            payload.insert(
                "playlistItems".to_string(),
                serde_json::Value::String(self.settings.playlist_items.trim().to_string()),
            );
        }
        payload.insert(
            "execMode".to_string(),
            serde_json::Value::String(self.settings.exec_mode.clone()),
        );
        payload.insert(
            "cookiesBrowser".to_string(),
            serde_json::Value::String(self.settings.cookies_browser.clone()),
        );
        payload.insert(
            "youtubeSupport".to_string(),
            serde_json::Value::Bool(self.settings.youtube_support),
        );

        let client = self.state.clone();
        let tx = self.bg_tx.clone();
        thread::spawn(move || {
            let res = client.fetch_playlist(&payload);
            let _ = tx.send(BgEvent::PlaylistFetched(url, res));
        });
    }

    fn build_playlist_batch_payload(
        &self,
        preview: &CommandPreview,
        entries: &[PlaylistEntry],
    ) -> serde_json::Map<String, serde_json::Value> {
        let mut settings_copy = self.settings.clone();
        settings_copy.directory = preview.normalized_directory.clone();
        settings_copy.output_template = preview.normalized_template.clone();
        settings_copy.playlist_mode = "no-playlist".to_string();
        settings_copy.playlist_items.clear();

        let mut map = settings_copy.to_json_map();
        let items: Vec<serde_json::Value> = entries
            .iter()
            .map(|e| {
                serde_json::json!({
                    "url": e.url,
                    "title": e.title,
                    "index": e.index,
                })
            })
            .collect();
        let pl_title = if self.playlist_title.trim().is_empty() {
            "Playlist".to_string()
        } else {
            self.playlist_title.trim().to_string()
        };
        map.insert(
            "playlistId".to_string(),
            serde_json::Value::String(uuid::Uuid::new_v4().to_string()),
        );
        map.insert(
            "playlistTitle".to_string(),
            serde_json::Value::String(pl_title),
        );
        map.insert(
            "playlistTotal".to_string(),
            serde_json::Value::Number(serde_json::Number::from(entries.len() as u64)),
        );
        map.insert("items".to_string(), serde_json::Value::Array(items));
        map.insert("expandedPlaylist".to_string(), serde_json::Value::Bool(true));
        map
    }

    fn start_playlist_entries(&mut self, preview: &CommandPreview, entries: &[PlaylistEntry]) {
        if entries.is_empty() {
            self.toast("Select at least one playlist item.");
            return;
        }
        if !preview.normalized_directory.is_empty() {
            self.add_recent_folder(&preview.normalized_directory);
        }
        let payload = self.build_playlist_batch_payload(preview, entries);
        match self.state.start_batch(&payload) {
            Ok((job_ids, queued)) => {
                let started = job_ids.len();
                for jid in job_ids {
                    self.expanded_logs.insert(jid);
                }
                self.persist_now();
                if self.app_settings.auto_switch_to_active && started > 0 {
                    self.tab = ActiveTab::Active;
                }
                if started > 0 && queued > 0 {
                    self.toast(format!(
                        "Started {started} download(s) and queued {queued} remaining (DL max {} · Processing max {}).",
                        self.app_settings.max_concurrent,
                        self.app_settings.max_concurrent_processing
                    ));
                } else if started > 0 {
                    self.toast(format!(
                        "Started {started} playlist download{}.",
                        if started == 1 { "" } else { "s" }
                    ));
                } else if queued > 0 {
                    self.toast(format!(
                        "Limits busy — queued {queued} playlist item(s) and started the queue."
                    ));
                }
            }
            Err((_, err)) => self.toast(err),
        }
    }

    fn queue_playlist_entries(&mut self, preview: &CommandPreview, entries: &[PlaylistEntry]) {
        if entries.is_empty() {
            self.toast("Select at least one playlist item.");
            return;
        }
        let payload = self.build_playlist_batch_payload(preview, entries);
        match self.state.enqueue_per_link(&payload) {
            Ok(ids) => {
                if !preview.normalized_directory.is_empty() {
                    self.add_recent_folder(&preview.normalized_directory);
                }
                let n = ids.len();
                if self.state.is_queue_running() {
                    self.toast(format!(
                        "Added {n} playlist item{} to the active queue.",
                        if n == 1 { "" } else { "s" }
                    ));
                } else {
                    self.toast(format!(
                        "Added {n} playlist item{} to Queue. Open Queue and click Start Queue.",
                        if n == 1 { "" } else { "s" }
                    ));
                }
            }
            Err(err) => self.toast(err),
        }
    }

    fn start_download(&mut self, preview: &CommandPreview) {
        if !preview.errors.is_empty() || preview.urls.is_empty() {
            return;
        }
        if self.playlist_fetching {
            self.toast("Still fetching playlist items…");
            return;
        }
        if self.has_active_playlist_for_preview(preview) {
            let selected = self.selected_playlist_entries();
            self.start_playlist_entries(preview, &selected);
            return;
        }
        if self.should_auto_expand_playlist(preview) {
            let url = preview.urls[0].clone();
            self.fetch_playlist_async(url, true);
            self.toast("Fetching playlist items so you can choose or exclude files first…");
            return;
        }

        if !preview.normalized_directory.is_empty() {
            self.add_recent_folder(&preview.normalized_directory);
        }

        let payload = self.build_current_payload(preview);
        match self.state.start_batch(&payload) {
            Ok((job_ids, queued)) => {
                let started = job_ids.len();
                for jid in job_ids {
                    self.expanded_logs.insert(jid);
                }
                self.persist_now();

                if started > 0 && queued > 0 {
                    if self.app_settings.auto_switch_to_active {
                        self.tab = ActiveTab::Active;
                    }
                    self.toast(format!(
                        "Started {started} download(s) and queued {queued} remaining."
                    ));
                } else if started > 0 {
                    if self.app_settings.auto_switch_to_active {
                        self.tab = ActiveTab::Active;
                    } else {
                        self.toast(format!(
                            "Started {started} download{}. Track progress below or in Active Downloads.",
                            if started == 1 { "" } else { "s" }
                        ));
                    }
                } else if queued > 0 {
                    self.toast(format!("Concurrency limit reached — queued {queued} item(s)."));
                }
            }
            Err((_, err)) => self.toast(err),
        }
    }

    fn add_to_queue(&mut self, preview: &CommandPreview) {
        if !preview.errors.is_empty() || preview.urls.is_empty() {
            return;
        }
        if self.playlist_fetching {
            self.toast("Still fetching playlist items…");
            return;
        }
        if self.has_active_playlist_for_preview(preview) {
            let selected = self.selected_playlist_entries();
            self.queue_playlist_entries(preview, &selected);
            return;
        }
        if self.should_auto_expand_playlist(preview) {
            let url = preview.urls[0].clone();
            self.fetch_playlist_async(url, true);
            self.toast("Fetching playlist items so you can choose or exclude files first…");
            return;
        }

        let payload = self.build_current_payload(preview);
        match self.state.enqueue_per_link(&payload) {
            Ok(ids) => {
                if !preview.normalized_directory.is_empty() {
                    self.add_recent_folder(&preview.normalized_directory);
                }
                let n = ids.len();
                if self.state.is_queue_running() {
                    self.toast(format!(
                        "Added {n} item{} to the active queue.",
                        if n == 1 { "" } else { "s" }
                    ));
                } else {
                    self.toast(format!(
                        "Added {n} item{} to Queue. Open the Queue tab to edit settings or click Start Queue.",
                        if n == 1 { "" } else { "s" }
                    ));
                }
            }
            Err(err) => self.toast(err),
        }
    }

    fn begin_edit_queue_item(&mut self, item: &QueueItemSummary) {
        if self.editing_queue_id.as_deref() == Some(item.id.as_str()) {
            self.editing_queue_id = None;
            return;
        }
        self.editing_queue_id = Some(item.id.clone());
        self.queue_edit_urls = item.urls.join("\n");
        self.queue_edit_settings = DownloadSettings::from_json_map(&item.payload);
    }

    fn save_edit_queue_item(&mut self, id: &str) {
        let preview = build_preview(&self.queue_edit_settings, &self.queue_edit_urls);
        if !preview.errors.is_empty() {
            self.toast(preview.errors.join(" "));
            return;
        }
        if preview.urls.is_empty() {
            self.toast("Enter at least one valid URL.");
            return;
        }
        let mut clean = self.queue_edit_settings.clone();
        clean.directory = preview.normalized_directory.clone();
        clean.output_template = preview.normalized_template.clone();
        let payload = build_payload_from_gui(&clean, &preview.urls);

        match self.state.update_queue_item(id, &payload) {
            Ok(()) => {
                if !clean.directory.is_empty() {
                    self.add_recent_folder(&clean.directory);
                }
                self.editing_queue_id = None;
                self.toast("Queued download settings updated.");
            }
            Err(e) => self.toast(e),
        }
    }

    /// Smooth exponential interpolation for progress bars so they glide fluidly at 60 FPS.
    fn smooth_progress(&mut self, job: &JobSnapshot, dt: f32) -> (f32, bool) {
        let target = if job.status == JobStatus::Finished {
            1.0_f32
        } else if job.progress_known {
            (job.percent.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0) as f32
        } else {
            0.0_f32
        };

        let entry = self
            .animated_progress
            .entry(job.job_id.clone())
            .or_insert(target);

        // If a new stream starts (target dropped sharply while downloading), snap down cleanly.
        if target + 0.05 < *entry && job.status == JobStatus::Downloading {
            *entry = target;
        } else {
            let speed = if job.status == JobStatus::Finished {
                14.0_f32
            } else {
                8.5_f32
            };
            let alpha = 1.0 - (-speed * dt.clamp(0.001, 0.1)).exp();
            *entry += (target - *entry) * alpha;
            if (target - *entry).abs() < 0.001 {
                *entry = target;
            }
        }
        let still_moving = (target - *entry).abs() >= 0.001;
        (*entry, still_moving)
    }

    fn poll_events_and_notifications(&mut self) {
        while let Ok(ev) = self.bg_rx.try_recv() {
            match ev {
                BgEvent::FolderPicked(Some(path)) => {
                    let s = path.to_string_lossy().into_owned();
                    self.settings.directory = s.clone();
                    self.add_recent_folder(&s);
                    self.toast("Download folder saved.");
                }
                BgEvent::FolderPicked(None) => {}
                BgEvent::QueueFolderPicked(qid, Some(path)) => {
                    if self.editing_queue_id.as_deref() == Some(qid.as_str()) {
                        let s = path.to_string_lossy().into_owned();
                        self.queue_edit_settings.directory = s;
                    }
                }
                BgEvent::QueueFolderPicked(_, None) => {}
                BgEvent::BatSaved(Ok(_)) => self.toast("Saved yt-dlp-download.bat launcher."),
                BgEvent::BatSaved(Err(e)) => self.toast(e),
                BgEvent::ExtensionExported(Ok(_)) => {
                    self.toast("Extension saved. Unzip it, then click Load unpacked in Chrome/Edge.")
                }
                BgEvent::ExtensionExported(Err(e)) => self.toast(e),
                BgEvent::PlaylistFetched(req_url, result) => {
                    if self.playlist_fetched_url.as_deref() != Some(req_url.as_str()) {
                        continue;
                    }
                    self.playlist_fetching = false;
                    let open_modal = self.playlist_open_modal_on_fetch;
                    self.playlist_open_modal_on_fetch = false;
                    match result {
                        Ok(res) => {
                            let count = res.entries.len();
                            self.playlist_title = res.title;
                            self.playlist_uploader = res.uploader;
                            self.playlist_is_playlist = res.is_playlist;
                            self.playlist_entries = res.entries;
                            self.playlist_selected = (0..count).collect();
                            self.playlist_filter.clear();
                            self.playlist_error = None;
                            if open_modal && count > 0 {
                                self.playlist_modal_open = true;
                            }

                            let media_word = if self.settings.download_mode == "audio-only" {
                                if count == 1 { "audio" } else { "audios" }
                            } else if count == 1 {
                                "video"
                            } else {
                                "videos"
                            };
                            self.toast(format!(
                                "Fetched {count} playlist {media_word} — choose or exclude items, then start or queue."
                            ));
                        }
                        Err(err) => {
                            self.playlist_error = Some(err.clone());
                            self.toast(err);
                        }
                    }
                }
            }
        }

        let jobs = self.state.list_jobs();
        let mut current_running = HashSet::new();
        for job in &jobs {
            if !job.status.is_terminal() {
                current_running.insert(job.job_id.clone());
            } else if self.prev_running_ids.contains(&job.job_id) {
                match job.status {
                    JobStatus::Finished => {
                        self.toast(format!("Finished: {}", truncate_middle(&job.title, 48)))
                    }
                    JobStatus::Error => self.toast(format!(
                        "Failed: {} — check Active Downloads",
                        truncate_middle(&job.title, 40)
                    )),
                    JobStatus::Cancelled => self.toast("Download stopped."),
                    _ => {}
                }
            }
        }
        self.prev_running_ids = current_running;

        // Prune animation cache for dismissed jobs
        let live_ids: HashSet<&str> = jobs.iter().map(|j| j.job_id.as_str()).collect();
        self.animated_progress
            .retain(|k, _| live_ids.contains(k.as_str()));

        if let Some(since) = self.dirty_since {
            if since.elapsed() >= Duration::from_millis(350) {
                self.persist_now();
            }
        }
        if let Some(since) = self.app_settings_dirty_since {
            if since.elapsed() >= Duration::from_millis(250) {
                self.persist_app_settings_now();
            }
        }
        if let Some((_, shown_at)) = &self.toast {
            if shown_at.elapsed() >= Duration::from_secs(4) {
                self.toast = None;
            }
        }
        if self.last_tool_check.elapsed() >= Duration::from_secs(15) {
            self.tools = detect_tools(&self.state.root);
            self.ext_status = extension_reg::check_status(&self.state.root, &self.state.data_dir);
            self.last_tool_check = Instant::now();
        }
    }

    fn handle_window_lifecycle(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) {
            // Always flush all settings before closing; background service keeps downloads & extension alive!
            self.persist_now();
            self.persist_app_settings_now();
        }
    }
}

impl eframe::App for StudioApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.persist_now();
        self.persist_app_settings_now();
        self.state.release_and_stop();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_window_lifecycle(ctx);
        self.poll_events_and_notifications();

        let snap = self.state.snapshot();
        if snap.sync_mode_rev != self.seen_sync_mode_rev {
            self.seen_sync_mode_rev = snap.sync_mode_rev;
            self.sync_settings = snap.sync_settings;
            self.app_settings = config::load_app_settings_for_scope(&self.state.data_dir, "desktop");
            self.palette = theme::apply_app_settings(ctx, &self.app_settings);
            let prefs = config::load_preferences_for_scope(&self.state.data_dir, "desktop");
            self.settings = DownloadSettings::from_json_map(&prefs.settings);
            self.recent_folders = prefs.recent.into_iter().take(5).collect();
            self.advanced_open = prefs.ui.advanced_open;
            self.seen_app_settings_rev = snap.app_settings_rev;
            self.seen_prefs_rev = snap.prefs_rev;
        } else if self.sync_settings {
            if snap.app_settings_rev != self.seen_app_settings_rev && self.app_settings_dirty_since.is_none() {
                self.seen_app_settings_rev = snap.app_settings_rev;
                self.app_settings = config::load_app_settings_for_scope(&self.state.data_dir, "desktop");
                self.palette = theme::apply_app_settings(ctx, &self.app_settings);
            }
            if snap.prefs_rev != self.seen_prefs_rev && self.dirty_since.is_none() {
                self.seen_prefs_rev = snap.prefs_rev;
                let prefs = config::load_preferences_for_scope(&self.state.data_dir, "desktop");
                self.settings = DownloadSettings::from_json_map(&prefs.settings);
                self.recent_folders = prefs.recent.into_iter().take(5).collect();
                self.advanced_open = prefs.ui.advanced_open;
            }
        }

        let active_count = snap.active_count;
        let finished_count = snap.finished_count;
        let queue_count = snap.queue_count;
        let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.1);

        // Smooth 60 FPS animation whenever any download is running or animating
        let mut any_animating = active_count > 0 || self.playlist_fetching;
        if let Some(primary) = snap.primary {
            let (_, moving) = self.smooth_progress(&primary, dt);
            any_animating |= moving;
        }
        if any_animating {
            ctx.request_repaint();
        } else if self.toast.is_some() || self.dirty_since.is_some() {
            ctx.request_repaint_after(Duration::from_millis(120));
        } else {
            ctx.request_repaint_after(Duration::from_millis(450));
        }

        let p = self.palette;
        let preview = build_preview(&self.settings, &self.urls_text);
        if !self.playlist_fetching {
            if let Some(ref fetched_url) = self.playlist_fetched_url {
                if preview.urls.len() != 1 || preview.urls[0] != *fetched_url {
                    self.clear_playlist_state();
                }
            }
        }

        // TOP HEADER + CLICKABLE NAVIGATION TABS
        egui::TopBottomPanel::top("topbar")
            .frame(Frame::new().fill(p.bg).inner_margin(Margin::symmetric(24, 12)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(ref tex) = self.logo_texture {
                        ui.add(
                            egui::Image::new(tex)
                                .fit_to_exact_size(Vec2::splat(36.0))
                                .corner_radius(CornerRadius::same(9)),
                        );
                    }
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.label(RichText::new("yt-dlp").size(18.0).strong().color(p.text));
                            ui.label(RichText::new("Studio").size(18.0).color(p.muted));
                        });
                        ui.label(
                            RichText::new("LOCAL DOWNLOAD WORKSPACE · NATIVE RUST")
                                .size(9.0)
                                .strong()
                                .color(p.muted),
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if secondary_button_with_arrow(
                            ui,
                            &p,
                            if self.tab == ActiveTab::Setup {
                                "Downloader"
                            } else {
                                "Extension"
                            },
                            self.tab != ActiveTab::Setup,
                        )
                        .clicked()
                        {
                            self.tab = if self.tab == ActiveTab::Setup {
                                ActiveTab::Downloader
                            } else {
                                ActiveTab::Setup
                            };
                        }
                        ui.add_space(10.0);

                        let ready = self.tools.has_ytdlp();
                        let dot_color = if ready { p.success } else { p.amber };
                        let status_text = if ready && self.tools.has_ffmpeg() {
                            "Ready to download"
                        } else if ready {
                            "yt-dlp ready · FFmpeg missing"
                        } else {
                            "yt-dlp missing · open Setup"
                        };
                        ui.label(RichText::new(status_text).size(12.0).color(dot_color));
                        icons::status_dot(ui, 4.0, dot_color, true);
                    });
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);

                // 6-Tab Navigation Bar — fully clickable painted buttons (never selects text!)
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if nav_tab(
                        ui,
                        &p,
                        TabIcon::Downloader,
                        "Downloader",
                        None,
                        self.tab == ActiveTab::Downloader,
                    )
                    .clicked()
                    {
                        self.tab = ActiveTab::Downloader;
                    }
                    if nav_tab(
                        ui,
                        &p,
                        TabIcon::Queue,
                        "Queue",
                        if queue_count > 0 {
                            Some(queue_count)
                        } else {
                            None
                        },
                        self.tab == ActiveTab::Queue,
                    )
                    .clicked()
                    {
                        self.tab = ActiveTab::Queue;
                    }
                    if nav_tab(
                        ui,
                        &p,
                        TabIcon::Active,
                        "Active Downloads",
                        if active_count > 0 {
                            Some(active_count)
                        } else {
                            None
                        },
                        self.tab == ActiveTab::Active,
                    )
                    .clicked()
                    {
                        self.tab = ActiveTab::Active;
                    }
                    if nav_tab(
                        ui,
                        &p,
                        TabIcon::Finished,
                        "Finished",
                        if finished_count > 0 {
                            Some(finished_count)
                        } else {
                            None
                        },
                        self.tab == ActiveTab::Finished,
                    )
                    .clicked()
                    {
                        self.tab = ActiveTab::Finished;
                    }
                    if nav_tab(
                        ui,
                        &p,
                        TabIcon::Settings,
                        "App Settings",
                        None,
                        self.tab == ActiveTab::Settings,
                    )
                    .clicked()
                    {
                        self.tab = ActiveTab::Settings;
                    }
                    if nav_tab(
                        ui,
                        &p,
                        TabIcon::Extension,
                        "Setup & Extension",
                        None,
                        self.tab == ActiveTab::Setup,
                    )
                    .clicked()
                    {
                        self.tools = detect_tools(&self.state.root);
                        self.ext_status =
                            extension_reg::check_status(&self.state.root, &self.state.data_dir);
                        self.tab = ActiveTab::Setup;
                    }
                });
            });

        // PERSISTENT BOTTOM CURRENT PROCESS & STATUS BAR
        self.render_bottom_process_bar(ctx, active_count, finished_count, queue_count, dt);

        // MAIN WORKSPACE
        egui::CentralPanel::default()
            .frame(Frame::new().fill(p.bg).inner_margin(Margin::symmetric(24, 16)))
            .show(ctx, |ui| {
                ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .show(ui, |ui| match self.tab {
                        ActiveTab::Downloader => self.render_downloader_tab(ui, &preview),
                        ActiveTab::Active => self.render_active_tab(ui, ctx, dt),
                        ActiveTab::Finished => self.render_finished_tab(ui, ctx),
                        ActiveTab::Queue => self.render_queue_tab(ui, ctx),
                        ActiveTab::Settings => self.render_settings_tab(ui, ctx),
                        ActiveTab::Setup => self.render_setup_tab(ui),
                    });
            });

        // HORIZONTAL TOAST OVERLAY (fixed width/wrap so it never collapses vertically)
        let mut dismiss_toast = false;
        if let Some((ref msg, _)) = self.toast {
            let max_w = (ctx.screen_rect().width() - 64.0).clamp(260.0, 620.0);
            egui::Area::new(egui::Id::new("toast_overlay"))
                .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -64.0))
                .constrain(true)
                .show(ctx, |ui| {
                    ui.set_max_width(max_w);
                    Frame::new()
                        .fill(p.toast_bg)
                        .stroke(Stroke::new(1.0_f32, p.toast_border))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(16, 10))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 12.0;
                                icons::status_dot(ui, 4.0, p.accent, true);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(msg).size(12.5).color(p.toast_text),
                                    )
                                    .wrap(),
                                );
                                let close_btn = egui::Button::new(
                                    RichText::new("x").size(12.0).strong().color(p.toast_text),
                                )
                                .frame(false);
                                if ui.add(close_btn).clicked() {
                                    dismiss_toast = true;
                                }
                            });
                        });
                });
        }
        if dismiss_toast {
            self.toast = None;
        }

        // RESUME / REDOWNLOAD CONFLICT MODAL
        self.render_resume_conflict_modal(ctx);

        // PLAYLIST ITEM PICKER MODAL (choose / exclude files before downloading)
        self.render_playlist_picker_modal(ctx);
    }
}

// =========================================================================
// BOTTOM CURRENT PROCESS BAR
// =========================================================================

impl StudioApp {
    fn render_bottom_process_bar(
        &mut self,
        ctx: &egui::Context,
        active_count: usize,
        finished_count: usize,
        queue_count: usize,
        dt: f32,
    ) {
        let p = self.palette;
        let primary = self.state.primary_process();
        let dl_cnt = self.state.downloading_count();
        let pp_cnt = self.state.processing_count();

        egui::TopBottomPanel::bottom("process_bar")
            .frame(
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .inner_margin(Margin::symmetric(20, 10)),
            )
            .show(ctx, |ui| {
                if let Some(job) = primary {
                    let running = !job.status.is_terminal();
                    let bar_color = status_color(&p, job.status);
                    let known = job.percent.is_some() && job.progress_known;
                    let (smooth_frac, _) = self.smooth_progress(&job, dt);
                    let indeterminate = matches!(
                        job.status,
                        JobStatus::Extracting | JobStatus::Postprocessing | JobStatus::Cancelling
                    ) || (job.status == JobStatus::Downloading && !known);

                    let pct_label = match job.status {
                        JobStatus::Finished => "100%".to_string(),
                        JobStatus::Error => "Failed".to_string(),
                        JobStatus::Cancelled => "Stopped".to_string(),
                        JobStatus::Downloading if known => {
                            format!("{:.1}%", (smooth_frac * 100.0).clamp(0.0, 100.0))
                        }
                        JobStatus::Postprocessing => "Processing…".to_string(),
                        JobStatus::Cancelling => "Stopping…".to_string(),
                        _ => "Working…".to_string(),
                    };

                    ui.horizontal(|ui| {
                        icons::status_dot(ui, 4.5, bar_color, true);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.horizontal(|ui| {
                                let title_str = truncate_middle(&job.title, 42);
                                ui.label(RichText::new(title_str).size(12.0).strong().color(p.text));
                                if active_count > 1 {
                                    pill_badge(
                                        ui,
                                        &p,
                                        &format!("DL {dl_cnt} · FFmpeg {pp_cnt}"),
                                        true,
                                    );
                                }
                            });
                            ui.label(
                                RichText::new(format!(
                                    "{} · {} · {} · ETA {}",
                                    job.phase_label, job.speed, job.size, job.eta
                                ))
                                .size(10.5)
                                .color(if job.status == JobStatus::Finished {
                                    p.success
                                } else {
                                    p.muted
                                }),
                            );
                        });

                        ui.add_space(12.0);

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if running {
                                if compact_danger_button(ui, &p, "Stop").clicked() {
                                    let _ = self.state.cancel_job(&job.job_id);
                                    self.toast("Stopping download…");
                                }
                            }
                            if compact_secondary_button(ui, &p, "Active").clicked() {
                                self.tab = ActiveTab::Active;
                            }
                            if queue_count > 0 {
                                if compact_accent_outline_button(
                                    ui,
                                    &p,
                                    &format!("Queue: {queue_count}"),
                                )
                                .clicked()
                                {
                                    self.tab = ActiveTab::Queue;
                                }
                            }
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(&pct_label)
                                    .font(FontId::monospace(12.5))
                                    .strong()
                                    .color(bar_color),
                            );
                            ui.add_space(8.0);
                            let bar_w = ui.available_width().clamp(90.0, 260.0);
                            draw_progress_bar(
                                ui,
                                &p,
                                bar_w,
                                8.0,
                                smooth_frac,
                                indeterminate,
                                running,
                                job.status == JobStatus::Finished,
                                bar_color,
                            );
                        });
                    });
                } else {
                    ui.horizontal(|ui| {
                        icons::status_dot(ui, 4.0, p.success, true);
                        ui.label(
                            RichText::new("No active downloads")
                                .size(11.5)
                                .strong()
                                .color(p.text),
                        );
                        ui.label(RichText::new("·").size(11.5).color(p.muted));
                        ui.label(
                            RichText::new(format!("Local API 127.0.0.1:{}", self.state.port))
                                .size(11.0)
                                .color(p.muted),
                        );
                        let ext_clients = self.state.active_extension_clients();
                        if ext_clients > 0 {
                            ui.label(RichText::new("·").size(11.0).color(p.accent));
                            ui.label(
                                RichText::new(format!("{ext_clients} extension connected"))
                                    .size(11.0)
                                    .color(p.accent),
                            );
                        }

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} · DL max {} · Processing max {}",
                                    p.name,
                                    self.app_settings.max_concurrent,
                                    self.app_settings.max_concurrent_processing
                                ))
                                .size(10.5)
                                .color(p.muted),
                            );
                            if queue_count > 0 {
                                ui.add_space(8.0);
                                if compact_accent_outline_button(
                                    ui,
                                    &p,
                                    &format!("Queue: {queue_count}"),
                                )
                                .clicked()
                                {
                                    self.tab = ActiveTab::Queue;
                                }
                            }
                            if finished_count > 0 {
                                ui.add_space(6.0);
                                if compact_secondary_button(
                                    ui,
                                    &p,
                                    &format!("Finished: {finished_count}"),
                                )
                                .clicked()
                                {
                                    self.tab = ActiveTab::Finished;
                                }
                            }
                        });
                    });
                }
            });
    }
}

// =========================================================================
// TAB 1: DOWNLOADER
// =========================================================================

impl StudioApp {
    fn render_downloader_tab(&mut self, ui: &mut egui::Ui, preview: &CommandPreview) {
        let p = self.palette;

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(
                    RichText::new("LESS TYPING. MORE CONTROL.")
                        .size(10.0)
                        .strong()
                        .color(p.accent),
                );
                ui.label(
                    RichText::new("Your next download, dialed in.")
                        .size(25.0)
                        .strong()
                        .color(p.text),
                );
                ui.label(
                    RichText::new("Configure format & destination on the left. Start, queue, or copy commands on the right.")
                        .size(12.0)
                        .color(p.muted),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if quiet_button(ui, &p, "Reset settings").clicked() {
                    self.settings = DownloadSettings::default();
                    self.active_preset = None;
                    self.mark_dirty();
                    self.toast("Download settings reset.");
                }
            });
        });

        ui.add_space(14.0);

        let avail = ui.available_width();
        if avail >= 860.0 {
            let gap = 18.0;
            let left_w = ((avail - gap) * 0.55).floor();
            let right_w = (avail - gap - left_w).max(320.0);

            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.allocate_ui_with_layout(
                    Vec2::new(left_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(left_w);
                        self.render_card_01_links(ui, preview);
                        ui.add_space(14.0);
                        self.render_card_02_format(ui);
                        ui.add_space(14.0);
                        self.render_card_03_location(ui, preview);
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(right_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(right_w);
                        self.render_card_actions_and_command(ui, preview);
                        ui.add_space(14.0);
                        self.render_card_04_finishing_touches(ui, preview);
                    },
                );
            });
        } else {
            self.render_card_01_links(ui, preview);
            ui.add_space(14.0);
            self.render_card_02_format(ui);
            ui.add_space(14.0);
            self.render_card_03_location(ui, preview);
            ui.add_space(14.0);
            self.render_card_04_finishing_touches(ui, preview);
            ui.add_space(14.0);
            self.render_card_actions_and_command(ui, preview);
        }
    }

    fn render_card_01_links(&mut self, ui: &mut egui::Ui, preview: &CommandPreview) {
        let p = self.palette;
        let mut changed = false;

        card_frame(ui, &p, p.border, |ui| {
            let link_count = preview.urls.len();
            let badge = format!(
                "{link_count} link{}",
                if link_count == 1 { "" } else { "s" }
            );
            section_heading(ui, &p, Some("01"), "Start with a link", Some((&badge, true)));

            let url_err = preview.invalid_fields.contains("urls");
            Frame::new()
                .fill(p.input_bg)
                .stroke(Stroke::new(1.0_f32, if url_err { p.danger } else { p.border }))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    let te = egui::TextEdit::multiline(&mut self.urls_text)
                        .hint_text("Paste a video or playlist URL here…\nAdd multiple links on separate lines.")
                        .font(FontId::monospace((self.app_settings.font_size - 0.5).max(10.0)))
                        .frame(false)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY);
                    if ui.add(te).changed() {
                        changed = true;
                    }
                });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("YouTube and other sites supported by yt-dlp.")
                        .size(10.5)
                        .color(p.muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if link_button(ui, &p, "Clear").clicked() {
                        self.urls_text.clear();
                        changed = true;
                    }
                    if link_button(ui, &p, "Try a sample").clicked() {
                        self.urls_text = "https://www.youtube.com/watch?v=aqz-KE-bpKQ".to_string();
                        changed = true;
                        self.toast("Sample link added. No download has started.");
                    }
                    ui.add_enabled_ui(!preview.urls.is_empty() && !url_err, |ui| {
                        if link_button(ui, &p, "Copy URL").clicked() {
                            let joined = preview.urls.join("\n");
                            let msg = if preview.urls.len() == 1 {
                                "URL copied."
                            } else {
                                "URLs copied."
                            };
                            self.copy_to_clipboard(&joined, msg);
                        }
                    });
                    if link_button(ui, &p, "Paste link").clicked() {
                        self.paste_links_from_clipboard();
                    }
                });
            });

            ui.add_space(6.0);
            Frame::new()
                .fill(Color32::from_rgba_unmultiplied(
                    p.accent.r(),
                    p.accent.g(),
                    p.accent.b(),
                    if p.is_light { 24 } else { 14 },
                ))
                .stroke(Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 55),
                ))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::symmetric(11, 7))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(recognize_source_label(&self.urls_text))
                            .size(11.5)
                            .color(p.accent),
                    );
                });

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);

            let col_w = (ui.available_width() - 14.0) * 0.5;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.label(RichText::new("Playlist behavior").size(12.0).strong());
                    egui::ComboBox::from_id_salt("playlist_mode")
                        .width(col_w)
                        .selected_text(match self.settings.playlist_mode.as_str() {
                            "yes-playlist" => "Entire playlist",
                            "default" => "Let yt-dlp decide",
                            _ => "Single video only",
                        })
                        .show_ui(ui, |ui| {
                            for (val, label) in [
                                ("no-playlist", "Single video only"),
                                ("yes-playlist", "Entire playlist"),
                                ("default", "Let yt-dlp decide"),
                            ] {
                                if ui
                                    .selectable_value(
                                        &mut self.settings.playlist_mode,
                                        val.to_string(),
                                        label,
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                            }
                        });
                });

                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Playlist items").size(12.0).strong());
                        ui.label(RichText::new("optional").size(10.0).color(p.muted));
                    });
                    let playlist_on = self.settings.playlist_mode != "no-playlist";
                    ui.add_enabled_ui(playlist_on, |ui| {
                        if styled_text_input(
                            ui,
                            &p,
                            &mut self.settings.playlist_items,
                            "e.g. 1-5, 8, 12",
                            preview.invalid_fields.contains("playlistItems"),
                        ) {
                            changed = true;
                        }
                    });
                    ui.label(
                        RichText::new("Available when playlists are enabled.")
                            .size(10.5)
                            .color(p.muted),
                    );
                });
            });

            // Playlist fetch bar & interactive fetched items list
            ui.add_space(8.0);
            let can_fetch_playlist = preview.urls.len() == 1 && !url_err && !self.playlist_fetching;
            let single_is_playlist =
                preview.urls.len() == 1 && is_likely_playlist_url(&preview.urls[0]);

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add_enabled_ui(can_fetch_playlist, |ui| {
                    let btn_label = if self.playlist_fetching {
                        "Fetching playlist…"
                    } else if self.has_active_playlist_for_preview(preview) {
                        "Refresh playlist"
                    } else {
                        "Fetch playlist items"
                    };
                    if compact_accent_outline_button(ui, &p, btn_label).clicked() {
                        if let Some(url) = preview.urls.first().cloned() {
                            self.fetch_playlist_async(url, false);
                        }
                    }
                });
                if self.playlist_fetching {
                    ui.spinner();
                    ui.label(
                        RichText::new("Reading playlist entries from yt-dlp…")
                            .size(11.0)
                            .color(p.accent),
                    );
                } else if single_is_playlist && self.playlist_entries.is_empty() {
                    ui.label(
                        RichText::new("Playlist detected — fetch to view all items and download/process in parallel.")
                            .size(10.5)
                            .color(p.muted),
                    );
                } else {
                    ui.label(
                        RichText::new("Lists every video or audio so files download & process in parallel.")
                            .size(10.5)
                            .color(p.muted),
                    );
                }
            });

            if let Some(ref pl_err) = self.playlist_error {
                ui.add_space(6.0);
                Frame::new()
                    .fill(p.danger_bg)
                    .stroke(Stroke::new(1.0_f32, p.danger_border))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(pl_err).size(11.0).color(p.danger));
                    });
            }

            if self.has_active_playlist_for_preview(preview) {
                ui.add_space(8.0);
                let total_entries = self.playlist_entries.len();
                let selected_count = self.playlist_selected.len();
                let is_audio = self.settings.download_mode == "audio-only";
                let media_plural = if is_audio {
                    if total_entries == 1 { "audio" } else { "audios" }
                } else if total_entries == 1 {
                    "video"
                } else {
                    "videos"
                };
                let media_tag = if is_audio { "AUDIO" } else { "VIDEO" };

                Frame::new()
                    .fill(p.surface_raised)
                    .stroke(Stroke::new(1.0_f32, p.border_accent))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());

                        // Playlist header
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(truncate_middle(&self.playlist_title, 44))
                                    .size(12.5)
                                    .strong()
                                    .color(p.text),
                            )
                            .on_hover_text(&self.playlist_title);
                            pill_badge(
                                ui,
                                &p,
                                &format!("{total_entries} {media_plural}"),
                                true,
                            );
                            pill_badge(
                                ui,
                                &p,
                                &format!("{selected_count}/{total_entries} selected"),
                                false,
                            );
                        });

                        if let Some(ref uploader) = self.playlist_uploader {
                            ui.label(
                                RichText::new(format!("Channel / uploader: {uploader}"))
                                    .size(10.5)
                                    .color(p.muted),
                            );
                        }

                        ui.add_space(5.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            if link_button(ui, &p, "Select all").clicked() {
                                self.playlist_selected = (0..total_entries).collect();
                            }
                            if link_button(ui, &p, "Deselect all").clicked() {
                                self.playlist_selected.clear();
                            }
                            if link_button(ui, &p, "Clear list").clicked() {
                                self.clear_playlist_state();
                            }
                        });

                        if total_entries > 6 {
                            ui.add_space(6.0);
                            styled_text_input(
                                ui,
                                &p,
                                &mut self.playlist_filter,
                                "Filter playlist items by title…",
                                false,
                            );
                        }

                        ui.add_space(6.0);
                        let filter_lc = self.playlist_filter.trim().to_ascii_lowercase();
                        let entries_snapshot = self.playlist_entries.clone();
                        let mut toggle_indices: Vec<(usize, bool)> = Vec::new();

                        ScrollArea::vertical()
                            .id_salt("playlist_items_scroll")
                            .max_height(235.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let mut shown = 0usize;
                                for (idx, entry) in entries_snapshot.iter().enumerate() {
                                    if !filter_lc.is_empty()
                                        && !entry.title.to_ascii_lowercase().contains(&filter_lc)
                                        && !entry
                                            .uploader
                                            .as_deref()
                                            .unwrap_or("")
                                            .to_ascii_lowercase()
                                            .contains(&filter_lc)
                                    {
                                        continue;
                                    }
                                    shown += 1;
                                    let mut checked = self.playlist_selected.contains(&idx);
                                    let row_bg = if checked {
                                        Color32::from_rgba_unmultiplied(
                                            p.accent.r(),
                                            p.accent.g(),
                                            p.accent.b(),
                                            if p.is_light { 16 } else { 10 },
                                        )
                                    } else {
                                        p.input_bg
                                    };
                                    Frame::new()
                                        .fill(row_bg)
                                        .stroke(Stroke::new(1.0_f32, p.border))
                                        .corner_radius(CornerRadius::same(6))
                                        .inner_margin(Margin::symmetric(8, 5))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                if ui.checkbox(&mut checked, "").changed() {
                                                    toggle_indices.push((idx, checked));
                                                }
                                                ui.label(
                                                    RichText::new(format!("#{}", entry.index))
                                                        .font(FontId::monospace(10.5))
                                                        .color(p.muted),
                                                );
                                                let title_resp = ui
                                                    .add(
                                                        egui::Label::new(
                                                            RichText::new(truncate_middle(
                                                                &entry.title,
                                                                46,
                                                            ))
                                                            .size(11.5)
                                                            .color(p.text),
                                                        )
                                                        .sense(Sense::click()),
                                                    )
                                                    .on_hover_text(&entry.title);
                                                if title_resp.clicked() {
                                                    toggle_indices.push((idx, !checked));
                                                }
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        ui.label(
                                                            RichText::new(&entry.duration_label)
                                                                .font(FontId::monospace(10.5))
                                                                .color(p.muted),
                                                        );
                                                        colored_badge(
                                                            ui,
                                                            &p,
                                                            media_tag,
                                                            if is_audio { p.blue } else { p.accent },
                                                        );
                                                    },
                                                );
                                            });
                                        });
                                    ui.add_space(3.0);
                                }
                                if shown == 0 {
                                    ui.label(
                                        RichText::new("No playlist items match your filter.")
                                            .size(11.0)
                                            .color(p.muted),
                                    );
                                }
                            });

                        for (idx, now_checked) in toggle_indices {
                            if now_checked {
                                self.playlist_selected.insert(idx);
                            } else {
                                self.playlist_selected.remove(&idx);
                            }
                        }

                        ui.add_space(5.0);
                        ui.label(
                            RichText::new(format!(
                                "Pipeline: DL max {} · Processing max {} — next file starts downloading while previous processes.",
                                self.app_settings.max_concurrent,
                                self.app_settings.max_concurrent_processing
                            ))
                            .size(10.0)
                            .color(p.muted),
                        );

                        ui.add_space(6.0);
                        let sel_now = self.playlist_selected.len();
                        let mut start_inline = false;
                        let mut queue_inline = false;
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.add_enabled_ui(sel_now > 0 && !self.playlist_fetching, |ui| {
                                if primary_button(
                                    ui,
                                    &p,
                                    &format!("Start playlist ({sel_now})"),
                                    None,
                                )
                                .clicked()
                                {
                                    start_inline = true;
                                }
                                if secondary_button(ui, &p, &format!("Add {sel_now} to Queue"))
                                    .clicked()
                                {
                                    queue_inline = true;
                                }
                            });
                            if quiet_button(ui, &p, "Pop-out picker").clicked() {
                                self.playlist_modal_open = true;
                            }
                        });
                        if start_inline {
                            let selected = self.selected_playlist_entries();
                            self.start_playlist_entries(preview, &selected);
                        } else if queue_inline {
                            let selected = self.selected_playlist_entries();
                            self.queue_playlist_entries(preview, &selected);
                        }
                    });
            }
        });

        if changed {
            self.mark_dirty();
        }
    }

    fn render_card_02_format(&mut self, ui: &mut egui::Ui) {
        let p = self.palette;
        let mut changed = false;

        card_frame(ui, &p, p.border, |ui| {
            let save_lbl = self.save_state_label.clone();
            section_heading(ui, &p, Some("02"), "Make it yours", Some((&save_lbl, false)));

            let card_w = ((ui.available_width() - 16.0) / 3.0).max(105.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (val, kind, title, sub) in [
                    ("video-audio", 0u8, "Video + audio", "The complete picture"),
                    ("audio-only", 1u8, "Audio only", "Just the sound"),
                    ("video-only", 2u8, "Video only", "Without an audio track"),
                ] {
                    let selected = self.settings.download_mode == val;
                    let resp = mode_card(ui, &p, card_w, selected, kind, title, sub);
                    if resp.clicked() && !selected {
                        self.settings.download_mode = val.to_string();
                        self.active_preset = None;
                        changed = true;
                    }
                }
            });

            ui.add_space(10.0);
            ui.label(RichText::new("Quick picks").size(10.5).color(p.muted));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (preset, label) in [
                    (Preset::Mp4Compatible, "MP4 compatible"),
                    (Preset::Video4K, "4K video"),
                    (Preset::Mp3Cover, "MP3 + cover"),
                    (Preset::FullHdSubtitles, "1080p + subtitles"),
                ] {
                    let is_active = self.active_preset == Some(preset);
                    if preset_button(ui, &p, label, is_active).clicked() {
                        self.settings.apply_preset(preset);
                        self.active_preset = Some(preset);
                        changed = true;
                        self.toast(format!("Applied {label} settings."));
                    }
                }
            });

            ui.add_space(10.0);

            let col_w = (ui.available_width() - 14.0) * 0.5;
            if self.settings.download_mode == "audio-only" {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    ui.vertical(|ui| {
                        ui.set_width(col_w);
                        ui.label(RichText::new("Audio format").size(12.0).strong());
                        egui::ComboBox::from_id_salt("audio_format")
                            .width(col_w)
                            .selected_text(audio_format_label(&self.settings.audio_format))
                            .show_ui(ui, |ui| {
                                for (val, lbl) in AUDIO_FORMATS {
                                    if ui
                                        .selectable_value(
                                            &mut self.settings.audio_format,
                                            (*val).to_string(),
                                            *lbl,
                                        )
                                        .changed()
                                    {
                                        self.active_preset = None;
                                        changed = true;
                                    }
                                }
                            });
                    });

                    ui.vertical(|ui| {
                        ui.set_width(col_w);
                        ui.label(RichText::new("Audio quality").size(12.0).strong());
                        let lossless = self.settings.is_lossless_audio();
                        ui.add_enabled_ui(!lossless, |ui| {
                            egui::ComboBox::from_id_salt("audio_quality")
                                .width(col_w)
                                .selected_text(audio_quality_label(&self.settings.audio_quality))
                                .show_ui(ui, |ui| {
                                    for (val, lbl) in AUDIO_QUALITIES {
                                        if ui
                                            .selectable_value(
                                                &mut self.settings.audio_quality,
                                                (*val).to_string(),
                                                *lbl,
                                            )
                                            .changed()
                                        {
                                            self.active_preset = None;
                                            changed = true;
                                        }
                                    }
                                });
                        });
                        ui.label(
                            RichText::new("Lossless formats ignore bitrate settings.")
                                .size(10.5)
                                .color(p.muted),
                        );
                    });
                });
            } else {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    ui.vertical(|ui| {
                        ui.set_width(col_w);
                        ui.label(RichText::new("Preferred resolution").size(12.0).strong());
                        egui::ComboBox::from_id_salt("resolution")
                            .width(col_w)
                            .selected_text(resolution_label(&self.settings.resolution))
                            .show_ui(ui, |ui| {
                                for (val, lbl) in RESOLUTIONS {
                                    if ui
                                        .selectable_value(
                                            &mut self.settings.resolution,
                                            (*val).to_string(),
                                            *lbl,
                                        )
                                        .changed()
                                    {
                                        self.active_preset = None;
                                        changed = true;
                                    }
                                }
                            });
                        ui.label(
                            RichText::new("Prefers this size or lower; availability varies.")
                                .size(10.5)
                                .color(p.muted),
                        );
                    });

                    ui.vertical(|ui| {
                        ui.set_width(col_w);
                        ui.label(RichText::new("Video container").size(12.0).strong());
                        egui::ComboBox::from_id_salt("video_container")
                            .width(col_w)
                            .selected_text(container_label(&self.settings.video_container))
                            .show_ui(ui, |ui| {
                                for (val, lbl) in CONTAINERS {
                                    if ui
                                        .selectable_value(
                                            &mut self.settings.video_container,
                                            (*val).to_string(),
                                            *lbl,
                                        )
                                        .changed()
                                    {
                                        self.active_preset = None;
                                        changed = true;
                                    }
                                }
                            });
                        ui.label(
                            RichText::new("Remuxes when needed. Requires FFmpeg.")
                                .size(10.5)
                                .color(p.muted),
                        );
                    });
                });

                ui.add_space(6.0);
                let is_mp4 = self.settings.video_container == "mp4";
                ui.add_enabled_ui(is_mp4, |ui| {
                    if ui
                        .checkbox(
                            &mut self.settings.compatible,
                            "Prefer H.264 + AAC for compatible MP4",
                        )
                        .changed()
                    {
                        self.active_preset = None;
                        changed = true;
                    }
                });
            }
        });

        if changed {
            self.mark_dirty();
        }
    }

    fn render_card_03_location(&mut self, ui: &mut egui::Ui, preview: &CommandPreview) {
        let p = self.palette;
        let mut changed = false;

        card_frame(ui, &p, p.border, |ui| {
            section_heading(ui, &p, Some("03"), "Give it a home", Some(("Auto-saved", false)));

            ui.label(RichText::new("Download folder").size(12.0).strong());
            ui.horizontal(|ui| {
                let input_w = (ui.available_width() - 155.0).max(140.0);
                ui.allocate_ui(Vec2::new(input_w, 30.0), |ui| {
                    if styled_text_input(
                        ui,
                        &p,
                        &mut self.settings.directory,
                        "Leave empty for your current folder",
                        preview.invalid_fields.contains("directory"),
                    ) {
                        changed = true;
                    }
                });
                if secondary_button(ui, &p, "Browse…").clicked() {
                    self.pick_folder_async();
                }
                let can_open = !preview.normalized_directory.is_empty()
                    && std::path::Path::new(&preview.normalized_directory).is_dir();
                ui.add_enabled_ui(can_open, |ui| {
                    if quiet_button(ui, &p, "Open").clicked() {
                        let _ = open::that(&preview.normalized_directory);
                    }
                });
            });
            ui.label(
                RichText::new("Enter a full path, such as C:\\Videos, or use Browse… for the native picker.")
                    .size(10.5)
                    .color(p.muted),
            );

            if !self.recent_folders.is_empty() {
                ui.add_space(4.0);
                let recents = self.recent_folders.clone();
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for dir in recents {
                        let chip = egui::Button::new(RichText::new(&dir).size(10.5).color(p.blue))
                            .fill(p.input_bg)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(CornerRadius::same(5));
                        if ui.add(chip).clicked() {
                            self.settings.directory = dir;
                            changed = true;
                        }
                    }
                });
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Filename template").size(12.0).strong());
                ui.label(RichText::new("optional").size(10.0).color(p.muted));
            });
            if styled_text_input(
                ui,
                &p,
                &mut self.settings.output_template,
                "%(title)s [%(id)s].%(ext)s",
                preview.invalid_fields.contains("outputTemplate"),
            ) {
                changed = true;
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                for (lbl, tpl) in [
                    ("Default", ""),
                    ("Title only", "%(title)s.%(ext)s"),
                    ("Channel + title", "%(uploader)s - %(title)s.%(ext)s"),
                ] {
                    if link_button(ui, &p, lbl).clicked() {
                        self.settings.output_template = tpl.to_string();
                        changed = true;
                    }
                }
            });
        });

        if changed {
            self.mark_dirty();
        }
    }

    fn render_card_04_finishing_touches(&mut self, ui: &mut egui::Ui, preview: &CommandPreview) {
        let p = self.palette;
        let mut changed = false;

        card_frame(ui, &p, p.border, |ui| {
            let header_resp = ui
                .horizontal(|ui| {
                    step_badge(ui, &p, "04");
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.add(
                            egui::Label::new(
                                RichText::new("The finishing touches")
                                    .size(14.5)
                                    .strong()
                                    .color(p.text),
                            )
                            .selectable(false),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new("Metadata, subtitles, clips & browser cookies")
                                    .size(10.5)
                                    .color(p.muted),
                            )
                            .selectable(false),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        icons::chevron_icon(ui, 16.0, p.muted, self.advanced_open);
                    });
                })
                .response
                .interact(Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if header_resp.clicked() {
                self.advanced_open = !self.advanced_open;
                changed = true;
            }

            if self.advanced_open {
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(8.0);

                let audio = self.settings.download_mode == "audio-only";
                egui::Grid::new("advanced_checks")
                    .num_columns(2)
                    .spacing([18.0, 8.0])
                    .show(ui, |ui| {
                        if ui
                            .checkbox(&mut self.settings.thumbnail, "Embed thumbnail")
                            .changed()
                        {
                            self.active_preset = None;
                            changed = true;
                        }
                        if ui
                            .checkbox(&mut self.settings.metadata, "Embed metadata")
                            .changed()
                        {
                            self.active_preset = None;
                            changed = true;
                        }
                        ui.end_row();
                        if ui
                            .checkbox(&mut self.settings.chapters, "Embed chapters")
                            .changed()
                        {
                            self.active_preset = None;
                            changed = true;
                        }
                        ui.add_enabled_ui(!audio, |ui| {
                            if ui
                                .checkbox(&mut self.settings.subtitles, "Embed subtitles")
                                .changed()
                            {
                                self.active_preset = None;
                                changed = true;
                            }
                        });
                        ui.end_row();
                    });

                ui.add_space(4.0);
                if wrapped_checkbox(
                    ui,
                    &mut self.settings.sponsorblock,
                    "Remove sponsored segments (SponsorBlock)",
                ) {
                    self.active_preset = None;
                    changed = true;
                }

                ui.add_space(8.0);
                ui.label(RichText::new("Subtitle languages").size(12.0).strong());
                ui.add_enabled_ui(self.settings.subtitles && !audio, |ui| {
                    if styled_text_input(
                        ui,
                        &p,
                        &mut self.settings.subtitle_lang,
                        "e.g. en.*,en",
                        preview.invalid_fields.contains("subtitleLang"),
                    ) {
                        changed = true;
                    }
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Clip range").size(12.0).strong());
                    ui.label(
                        RichText::new("optional · requires FFmpeg")
                            .size(10.0)
                            .color(p.muted),
                    );
                });
                let half = ((ui.available_width() - 28.0) * 0.5).max(90.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(half);
                        ui.label(RichText::new("Start").size(10.5).color(p.muted));
                        if styled_text_input(
                            ui,
                            &p,
                            &mut self.settings.clip_start,
                            "00:01:30",
                            preview.invalid_fields.contains("clipStart"),
                        ) {
                            changed = true;
                        }
                    });
                    ui.label(RichText::new("-").size(14.0).color(p.muted));
                    ui.vertical(|ui| {
                        ui.set_width(half);
                        ui.label(RichText::new("End").size(10.5).color(p.muted));
                        if styled_text_input(
                            ui,
                            &p,
                            &mut self.settings.clip_end,
                            "00:05:00",
                            preview.invalid_fields.contains("clipEnd"),
                        ) {
                            changed = true;
                        }
                    });
                });

                ui.add_space(8.0);
                ui.label(RichText::new("Read cookies from").size(12.0).strong());
                egui::ComboBox::from_id_salt("cookies_browser")
                    .width(ui.available_width())
                    .selected_text(cookies_label(&self.settings.cookies_browser))
                    .show_ui(ui, |ui| {
                        for (val, lbl) in COOKIE_BROWSERS {
                            if ui
                                .selectable_value(
                                    &mut self.settings.cookies_browser,
                                    (*val).to_string(),
                                    *lbl,
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });

                ui.add_space(6.0);
                if wrapped_checkbox(
                    ui,
                    &mut self.settings.youtube_support,
                    "YouTube compatibility (--remote-components ejs:github)",
                ) {
                    changed = true;
                }
            }
        });

        if changed {
            self.mark_dirty();
        }
    }

    fn render_card_actions_and_command(&mut self, ui: &mut egui::Ui, preview: &CommandPreview) {
        let p = self.palette;
        let mut changed = false;

        card_frame(ui, &p, p.border_accent, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(">_")
                        .font(FontId::monospace(14.5))
                        .strong()
                        .color(p.accent),
                );
                ui.label(RichText::new("Run & Command").size(15.0).strong().color(p.text));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    live_preview_badge(ui, &p);
                });
            });

            ui.add_space(10.0);

            let active_playlist = self.has_active_playlist_for_preview(preview);
            let playlist_sel = self.playlist_selected.len();
            let can_run = preview.errors.is_empty()
                && !preview.urls.is_empty()
                && !self.playlist_fetching
                && (!active_playlist || playlist_sel > 0);
            let gap = 8.0;
            let total_w = ui.available_width();
            let start_w = ((total_w - gap) * 0.56).max(130.0);
            let queue_w = (total_w - gap - start_w).max(115.0);

            let start_label = if self.playlist_fetching {
                "Fetching playlist…".to_string()
            } else if active_playlist {
                format!("Start playlist ({playlist_sel})")
            } else {
                "Start download".to_string()
            };

            let queue_label = if active_playlist {
                format!("Add {playlist_sel} to Queue")
            } else if preview.urls.len() > 1 {
                format!("Add {} to Queue", preview.urls.len())
            } else {
                "Add to Queue".to_string()
            };

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.add_enabled_ui(can_run, |ui| {
                    if download_action_button(ui, &p, &start_label, start_w).clicked() {
                        self.start_download(preview);
                    }
                    if queue_action_button(ui, &p, &queue_label, queue_w).clicked() {
                        self.add_to_queue(preview);
                    }
                });
            });

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);

            Frame::new()
                .fill(p.input_bg)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Terminal").size(11.0).color(p.muted));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            egui::ComboBox::from_id_salt("exec_mode")
                                .width(126.0)
                                .selected_text(if self.settings.exec_mode == "python" {
                                    "python -m yt_dlp"
                                } else {
                                    "yt-dlp"
                                })
                                .show_ui(ui, |ui| {
                                    for (val, lbl) in
                                        [("yt-dlp", "yt-dlp"), ("python", "python -m yt_dlp")]
                                    {
                                        if ui
                                            .selectable_value(
                                                &mut self.settings.exec_mode,
                                                val.to_string(),
                                                lbl,
                                            )
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    }
                                });
                            egui::ComboBox::from_id_salt("shell_mode")
                                .width(114.0)
                                .selected_text(if self.settings.shell == "cmd" {
                                    "Windows CMD"
                                } else {
                                    "PowerShell"
                                })
                                .show_ui(ui, |ui| {
                                    for (val, lbl) in [
                                        ("powershell", "PowerShell"),
                                        ("cmd", "Windows CMD"),
                                    ] {
                                        if ui
                                            .selectable_value(
                                                &mut self.settings.shell,
                                                val.to_string(),
                                                lbl,
                                            )
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    }
                                });
                        });
                    });
                });

            ui.add_space(8.0);
            Frame::new()
                .fill(p.code_bg)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .id_salt("cmd_preview_scroll")
                        .max_height(130.0)
                        .show(ui, |ui| {
                            let mut cmd_display = preview.command_text.clone();
                            ui.add(
                                egui::TextEdit::multiline(&mut cmd_display)
                                    .font(FontId::monospace(
                                        (self.app_settings.font_size - 1.5).max(9.5),
                                    ))
                                    .text_color(p.code_text)
                                    .frame(false)
                                    .interactive(true)
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(3),
                            );
                        });
                });

            let note = if self.settings.shell == "cmd" {
                "Quoted for Windows CMD. Choose PowerShell for % or ! in arguments."
            } else {
                "Quoted for PowerShell. Paste into the selected terminal."
            };
            ui.label(RichText::new(note).size(10.5).color(p.muted));

            let mut all_errors = preview.errors.clone();
            if let Some(ref w) = preview.shell_warning {
                all_errors.push(w.clone());
            }
            if !all_errors.is_empty() {
                ui.add_space(4.0);
                Frame::new()
                    .fill(p.danger_bg)
                    .stroke(Stroke::new(1.0_f32, p.danger_border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(all_errors.join("\n")).size(11.0).color(p.danger));
                    });
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let can_copy = all_errors.is_empty() && !preview.urls.is_empty();
                ui.add_enabled_ui(can_copy, |ui| {
                    let btn_w = (ui.available_width() - 96.0).max(130.0);
                    if primary_button(ui, &p, "Copy command", Some(btn_w)).clicked() {
                        let msg = if self.settings.shell == "cmd" {
                            "Command copied for Windows CMD."
                        } else {
                            "Command copied for PowerShell."
                        };
                        self.copy_to_clipboard(&preview.command_text, msg);
                    }
                });
                ui.add_enabled_ui(preview.bat_disabled_reason.is_none(), |ui| {
                    if secondary_button(ui, &p, "Save .bat").clicked() {
                        self.save_bat_async(preview);
                    }
                });
            });

            ui.add_space(6.0);
            ui.separator();
            let flag_toggle = ui
                .horizontal(|ui| {
                    icons::chevron_icon(ui, 14.0, p.muted, self.flags_open);
                    ui.add(
                        egui::Label::new(
                            RichText::new("What's in this command")
                                .size(11.5)
                                .color(p.muted),
                        )
                        .selectable(false),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let count_str = format!("{} options", preview.breakdown.len());
                        pill_badge(ui, &p, &count_str, false);
                    });
                })
                .response
                .interact(Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if flag_toggle.clicked() {
                self.flags_open = !self.flags_open;
            }
            if self.flags_open {
                ui.add_space(4.0);
                ScrollArea::vertical()
                    .id_salt("flag_breakdown_scroll")
                    .max_height(180.0)
                    .show(ui, |ui| {
                        for item in &preview.breakdown {
                            let flag_line = match &item.value {
                                Some(v) => format!("{} {}", item.flag, v),
                                None => item.flag.clone(),
                            };
                            ui.label(
                                RichText::new(flag_line)
                                    .font(FontId::monospace(10.5))
                                    .color(p.blue),
                            );
                            ui.label(RichText::new(&item.desc).size(10.5).color(p.muted));
                            ui.add_space(4.0);
                        }
                    });
            }
        });

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            icons::info_corner_icon(ui, 16.0, p.accent);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new("FFmpeg handles merging, conversion, and clipping.")
                        .size(11.0)
                        .color(p.muted),
                );
                if link_button(ui, &p, "yt-dlp documentation").clicked() {
                    let _ = open::that("https://github.com/yt-dlp/yt-dlp#installation");
                }
            });
        });

        if changed {
            self.mark_dirty();
        }
    }
}

// =========================================================================
// TAB 2: ACTIVE DOWNLOADS
// =========================================================================

impl StudioApp {
    fn render_view_switcher(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = self.palette;
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (id, label) in [
                ("cards", "Cards"),
                ("grid", "Grid"),
                ("list", "List"),
                ("compact", "Compact"),
            ] {
                let active = self.app_settings.view_mode == id;
                if preset_button(ui, &p, label, active).clicked() && !active {
                    self.app_settings.view_mode = id.to_string();
                    changed = true;
                }
            }
        });
        if changed {
            self.mark_app_settings_dirty(ctx);
        }
    }

    fn render_jobs_in_current_view(
        &mut self,
        ui: &mut egui::Ui,
        jobs: &[JobSnapshot],
        dt: f32,
    ) {
        let mode = self.app_settings.view_mode.clone();
        match mode.as_str() {
            "grid" => {
                let avail = ui.available_width();
                let cols = if avail >= 1120.0 {
                    3
                } else if avail >= 680.0 {
                    2
                } else {
                    1
                };
                let gap = 12.0;
                let col_w = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).max(260.0);
                for chunk in jobs.chunks(cols) {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for job in chunk {
                            ui.allocate_ui_with_layout(
                                Vec2::new(col_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(col_w);
                                    self.render_job_grid_card(ui, job, dt);
                                },
                            );
                        }
                    });
                    ui.add_space(12.0);
                }
            }
            "list" => {
                for job in jobs {
                    self.render_job_list_row(ui, job, dt);
                    ui.add_space(6.0);
                }
            }
            "compact" => {
                let p = self.palette;
                card_frame(ui, &p, p.border, |ui| {
                    // Header row
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("STATUS").size(10.0).strong().color(p.muted));
                        ui.add_space(56.0);
                        ui.label(RichText::new("TITLE & FORMAT").size(10.0).strong().color(p.muted));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new("ACTIONS").size(10.0).strong().color(p.muted));
                            ui.add_space(76.0);
                            ui.label(RichText::new("PROGRESS").size(10.0).strong().color(p.muted));
                        });
                    });
                    ui.separator();
                    for (idx, job) in jobs.iter().enumerate() {
                        if idx > 0 {
                            ui.separator();
                        }
                        self.render_job_compact_row(ui, job, dt);
                    }
                });
            }
            _ => {
                for job in jobs {
                    self.render_job_card(ui, job, dt);
                    ui.add_space(12.0);
                }
            }
        }
    }

    fn render_active_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, dt: f32) {
        let p = self.palette;
        let all_jobs = self.state.list_jobs();
        let all_queue = self.state.list_queue();
        let active_jobs: Vec<JobSnapshot> = all_jobs
            .iter()
            .filter(|j| !j.status.is_terminal())
            .cloned()
            .collect();
        let dl_count = self.state.downloading_count();
        let pp_count = self.state.processing_count();
        let finished_count = self.state.finished_count();

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new("LIVE MONITOR").size(10.0).strong().color(p.accent));
                ui.label(RichText::new("Active Downloads").size(25.0).strong().color(p.text));
                ui.label(
                    RichText::new(format!(
                        "Downloading {dl_count}/{} · Processing {pp_count}/{}",
                        self.app_settings.max_concurrent,
                        self.app_settings.max_concurrent_processing
                    ))
                    .size(12.0)
                    .color(p.muted),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(!active_jobs.is_empty(), |ui| {
                    if compact_danger_button(ui, &p, "Stop All").clicked() {
                        self.state.cancel_all();
                        self.toast("Stopping all active downloads…");
                    }
                });
                ui.add_space(8.0);
                self.render_view_switcher(ui, ctx);
            });
        });

        ui.add_space(14.0);

        if active_jobs.is_empty() {
            card_frame(ui, &p, p.border, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0);
                    ui.label(
                        RichText::new("No downloads running right now")
                            .size(16.0)
                            .strong()
                            .color(p.text),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Start a download from the Downloader tab or Queue. Completed items move automatically to Finished.")
                            .size(12.0)
                            .color(p.muted),
                    );
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let btn_group_w = if finished_count > 0 { 290.0 } else { 150.0 };
                        ui.add_space(((ui.available_width() - btn_group_w) * 0.5).max(0.0));
                        if primary_button(ui, &p, "Go to Downloader", None).clicked() {
                            self.tab = ActiveTab::Downloader;
                        }
                        if finished_count > 0 {
                            if secondary_button(
                                ui,
                                &p,
                                &format!("View Finished ({finished_count})"),
                            )
                            .clicked()
                            {
                                self.tab = ActiveTab::Finished;
                            }
                        }
                    });
                    ui.add_space(28.0);
                });
            });
            return;
        }

        // Group active playlist downloads under one unified Playlist card each;
        // render standalone (non-playlist) active jobs normally.
        let mut playlist_ids_order: Vec<String> = Vec::new();
        let mut seen_pids: HashSet<String> = HashSet::new();
        let mut standalone_active: Vec<JobSnapshot> = Vec::new();
        for job in &active_jobs {
            if let Some(ref pid) = job.playlist_id {
                if seen_pids.insert(pid.clone()) {
                    playlist_ids_order.push(pid.clone());
                }
            } else {
                standalone_active.push(job.clone());
            }
        }

        for pid in &playlist_ids_order {
            self.render_active_playlist_group(ui, pid, &all_jobs, &all_queue, dt);
            ui.add_space(12.0);
        }

        if !standalone_active.is_empty() {
            self.render_jobs_in_current_view(ui, &standalone_active, dt);
        }
    }

    fn render_active_playlist_group(
        &mut self,
        ui: &mut egui::Ui,
        playlist_id: &str,
        all_jobs: &[JobSnapshot],
        all_queue: &[QueueItemSummary],
        dt: f32,
    ) {
        let p = self.palette;

        let mut pl_active: Vec<JobSnapshot> = all_jobs
            .iter()
            .filter(|j| j.playlist_id.as_deref() == Some(playlist_id) && !j.status.is_terminal())
            .cloned()
            .collect();
        pl_active.sort_by_key(|j| j.playlist_index.unwrap_or(usize::MAX));

        let mut pl_queued: Vec<QueueItemSummary> = all_queue
            .iter()
            .filter(|q| q.playlist_id.as_deref() == Some(playlist_id))
            .cloned()
            .collect();
        pl_queued.sort_by_key(|q| q.playlist_index.unwrap_or(usize::MAX));

        let mut pl_terminal: Vec<JobSnapshot> = all_jobs
            .iter()
            .filter(|j| j.playlist_id.as_deref() == Some(playlist_id) && j.status.is_terminal())
            .cloned()
            .collect();
        pl_terminal.sort_by_key(|j| j.playlist_index.unwrap_or(usize::MAX));

        let pl_title = pl_active
            .first()
            .and_then(|j| j.playlist_title.clone())
            .or_else(|| pl_queued.first().and_then(|q| q.playlist_title.clone()))
            .or_else(|| pl_terminal.first().and_then(|j| j.playlist_title.clone()))
            .unwrap_or_else(|| "Playlist".to_string());

        let pl_dir = pl_active
            .first()
            .map(|j| j.directory.clone())
            .or_else(|| pl_queued.first().map(|q| q.directory.clone()))
            .or_else(|| pl_terminal.first().map(|j| j.directory.clone()))
            .unwrap_or_default();

        let pl_format = pl_active
            .first()
            .map(|j| j.format_summary.clone())
            .or_else(|| pl_queued.first().map(|q| q.format_summary.clone()))
            .unwrap_or_default();

        let declared_total = pl_active
            .first()
            .and_then(|j| j.playlist_total)
            .or_else(|| pl_queued.first().and_then(|q| q.playlist_total))
            .or_else(|| pl_terminal.first().and_then(|j| j.playlist_total))
            .unwrap_or(0);

        let dl_cnt = pl_active
            .iter()
            .filter(|j| j.status.is_downloading_phase())
            .count();
        let pp_cnt = pl_active
            .iter()
            .filter(|j| j.status.is_processing_phase())
            .count();
        let done_cnt = pl_terminal
            .iter()
            .filter(|j| j.status == JobStatus::Finished)
            .count();
        let err_cnt = pl_terminal
            .iter()
            .filter(|j| j.status == JobStatus::Error)
            .count();
        let stop_cnt = pl_terminal
            .iter()
            .filter(|j| j.status == JobStatus::Cancelled)
            .count();
        let q_cnt = pl_queued.len();

        let known_count = pl_active.len() + pl_queued.len() + pl_terminal.len();
        let total = known_count.max(declared_total).max(1);

        let mut active_frac_sum = 0.0f32;
        for job in &pl_active {
            let (f, _) = self.smooth_progress(job, dt);
            if job.status.is_processing_phase() {
                active_frac_sum += 0.95;
            } else {
                active_frac_sum += f.clamp(0.0, 1.0);
            }
        }
        let overall_frac = ((done_cnt as f32 + active_frac_sum) / total as f32).clamp(0.0, 1.0);
        let collapse_key = format!("active:{playlist_id}");
        let is_collapsed = self.collapsed_playlists.contains(&collapse_key);

        card_frame(ui, &p, p.border_accent, |ui| {
            // Playlist group header
            ui.horizontal(|ui| {
                if chevron_toggle_button(ui, &p, !is_collapsed).clicked() {
                    if is_collapsed {
                        self.collapsed_playlists.remove(&collapse_key);
                    } else {
                        self.collapsed_playlists.insert(collapse_key.clone());
                    }
                }
                colored_badge(ui, &p, "PLAYLIST", p.accent);
                ui.label(
                    RichText::new(truncate_middle(&pl_title, 52))
                        .size(14.5)
                        .strong()
                        .color(p.text),
                )
                .on_hover_text(&pl_title);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if compact_danger_button(ui, &p, "Stop Playlist").clicked() {
                        let (c, q) = self.state.cancel_playlist(playlist_id);
                        self.toast(format!(
                            "Stopping playlist ({c} active stopped, {q} queued removed)."
                        ));
                    }
                    if !pl_dir.is_empty() && std::path::Path::new(&pl_dir).is_dir() {
                        if compact_secondary_button(ui, &p, "Open Folder").clicked() {
                            let _ = open::that(&pl_dir);
                        }
                    }
                });
            });

            // Subtitle + live status pills
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                pill_badge(ui, &p, &format!("{done_cnt}/{total} done"), done_cnt == total);
                if dl_cnt > 0 {
                    colored_badge(ui, &p, &format!("{dl_cnt} downloading"), p.accent);
                }
                if pp_cnt > 0 {
                    colored_badge(ui, &p, &format!("{pp_cnt} processing"), p.blue);
                }
                if q_cnt > 0 {
                    pill_badge(ui, &p, &format!("{q_cnt} queued"), false);
                }
                if err_cnt > 0 {
                    colored_badge(ui, &p, &format!("{err_cnt} failed"), p.danger);
                }
                if stop_cnt > 0 {
                    colored_badge(ui, &p, &format!("{stop_cnt} stopped"), p.amber);
                }
                if !pl_format.is_empty() {
                    let dir_lbl = if pl_dir.is_empty() {
                        "Current folder"
                    } else {
                        pl_dir.as_str()
                    };
                    ui.label(
                        RichText::new(format!("{pl_format} · {}", truncate_middle(dir_lbl, 42)))
                            .size(10.5)
                            .color(p.muted),
                    );
                }
            });

            // Overall playlist progress bar
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "Overall playlist progress ({} of {} completed)",
                        done_cnt, total
                    ))
                    .size(11.0)
                    .color(p.muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{:.0}%", overall_frac * 100.0))
                            .font(FontId::monospace(11.5))
                            .strong()
                            .color(p.accent),
                    );
                });
            });
            ui.add_space(3.0);
            let bar_w = ui.available_width();
            draw_progress_bar(
                ui,
                &p,
                bar_w,
                8.0,
                overall_frac,
                false,
                true,
                done_cnt == total,
                p.accent,
            );

            if is_collapsed {
                return;
            }

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);

            // 1. Currently Active (Downloading / Processing / Preparing) items inside this playlist
            for job in &pl_active {
                let badge_color = status_color(&p, job.status);
                let known = job.percent.is_some() && job.progress_known;
                let (smooth_frac, _) = self.smooth_progress(job, dt);
                let indeterminate = matches!(
                    job.status,
                    JobStatus::Extracting | JobStatus::Postprocessing | JobStatus::Cancelling
                ) || (job.status == JobStatus::Downloading && !known);
                let badge_txt = match job.status {
                    JobStatus::Extracting => "PREPARING",
                    JobStatus::Downloading => "DOWNLOADING",
                    JobStatus::Postprocessing => "PROCESSING",
                    JobStatus::Cancelling => "STOPPING",
                    _ => "WORKING",
                };
                let pct_txt = match job.status {
                    JobStatus::Downloading if known => {
                        format!("{:.1}%", job.percent.unwrap_or(0.0))
                    }
                    JobStatus::Postprocessing => "FFmpeg…".to_string(),
                    _ => "Working…".to_string(),
                };
                let log_open = self.expanded_logs.contains(&job.job_id);

                Frame::new()
                    .fill(p.surface_raised)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            icons::status_dot(ui, 4.0, badge_color, true);
                            if let Some(pidx) = job.playlist_index {
                                ui.label(
                                    RichText::new(format!("#{pidx}"))
                                        .font(FontId::monospace(10.5))
                                        .color(p.muted),
                                );
                            }
                            ui.label(
                                RichText::new(truncate_middle(&job.title, 56))
                                    .size(12.0)
                                    .strong()
                                    .color(p.text),
                            )
                            .on_hover_text(&job.title);

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                colored_badge(ui, &p, badge_txt, badge_color);
                                if compact_danger_button(ui, &p, "Stop").clicked() {
                                    let _ = self.state.cancel_job(&job.job_id);
                                }
                                if quiet_button(
                                    ui,
                                    &p,
                                    if log_open { "Hide log" } else { "Log" },
                                )
                                .clicked()
                                {
                                    if log_open {
                                        self.expanded_logs.remove(&job.job_id);
                                    } else {
                                        self.expanded_logs.insert(job.job_id.clone());
                                    }
                                }
                            });
                        });

                        ui.add_space(4.0);
                        let sub_bar_w = ui.available_width();
                        draw_progress_bar(
                            ui,
                            &p,
                            sub_bar_w,
                            5.5,
                            smooth_frac,
                            indeterminate,
                            true,
                            false,
                            badge_color,
                        );
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} · {} · {} · ETA {}",
                                    job.phase_label, job.speed, job.size, job.eta
                                ))
                                .size(10.0)
                                .color(p.muted),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(pct_txt)
                                        .font(FontId::monospace(10.5))
                                        .color(badge_color),
                                );
                            });
                        });

                        if log_open && !job.logs.is_empty() {
                            ui.add_space(4.0);
                            Frame::new()
                                .fill(p.code_bg)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(CornerRadius::same(5))
                                .inner_margin(Margin::same(6))
                                .show(ui, |ui| {
                                    ScrollArea::vertical()
                                        .id_salt(format!("pl_act_log_{}", job.job_id))
                                        .max_height(110.0)
                                        .stick_to_bottom(true)
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            let tail: String = job
                                                .logs
                                                .iter()
                                                .rev()
                                                .take(30)
                                                .rev()
                                                .cloned()
                                                .collect::<Vec<_>>()
                                                .join("\n");
                                            ui.label(
                                                RichText::new(tail)
                                                    .font(FontId::monospace(10.0))
                                                    .color(p.code_text),
                                            );
                                        });
                                });
                        }
                    });
                ui.add_space(5.0);
            }

            // 2. Waiting / Queued items belonging to this playlist
            if !pl_queued.is_empty() {
                ui.add_space(2.0);
                ui.label(
                    RichText::new(format!("Waiting in queue ({})", pl_queued.len()))
                        .size(10.5)
                        .strong()
                        .color(p.muted),
                );
                ui.add_space(3.0);
                for qitem in &pl_queued {
                    Frame::new()
                        .fill(p.input_bg)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if let Some(pidx) = qitem.playlist_index {
                                    ui.label(
                                        RichText::new(format!("#{pidx}"))
                                            .font(FontId::monospace(10.0))
                                            .color(p.muted),
                                    );
                                }
                                ui.label(
                                    RichText::new(truncate_middle(&qitem.title, 60))
                                        .size(11.5)
                                        .color(p.text),
                                )
                                .on_hover_text(&qitem.title);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if compact_danger_button(ui, &p, "Remove").clicked() {
                                        self.state.remove_from_queue(&qitem.id);
                                    }
                                    if compact_accent_outline_button(ui, &p, "Start Now").clicked()
                                    {
                                        match self.state.start_queued_now(&qitem.id) {
                                            Ok(_) => self.toast("Started item immediately."),
                                            Err((_, e)) => self.toast(e),
                                        }
                                    }
                                    pill_badge(ui, &p, "QUEUED", false);
                                });
                            });
                        });
                    ui.add_space(3.0);
                }
            }

            // 3. Already Finished / Failed / Stopped items in this playlist
            if !pl_terminal.is_empty() {
                ui.add_space(2.0);
                ui.label(
                    RichText::new(format!("Completed / Finished ({})", pl_terminal.len()))
                        .size(10.5)
                        .strong()
                        .color(p.muted),
                );
                ui.add_space(3.0);
                for job in &pl_terminal {
                    let sc = status_color(&p, job.status);
                    let st_lbl = match job.status {
                        JobStatus::Finished => "DONE",
                        JobStatus::Error => "FAILED",
                        JobStatus::Cancelled => "STOPPED",
                        _ => "DONE",
                    };
                    Frame::new()
                        .fill(p.input_bg)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                icons::status_dot(ui, 3.5, sc, true);
                                if let Some(pidx) = job.playlist_index {
                                    ui.label(
                                        RichText::new(format!("#{pidx}"))
                                            .font(FontId::monospace(10.0))
                                            .color(p.muted),
                                    );
                                }
                                ui.label(
                                    RichText::new(truncate_middle(&job.title, 60))
                                        .size(11.5)
                                        .color(p.muted),
                                )
                                .on_hover_text(&job.title);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    colored_badge(ui, &p, st_lbl, sc);
                                    if job.status == JobStatus::Finished {
                                        if let Some(ref fpath) = job.output_path {
                                            if std::path::Path::new(fpath).is_file()
                                                && compact_accent_outline_button(
                                                    ui,
                                                    &p,
                                                    "Open File",
                                                )
                                                .clicked()
                                            {
                                                let _ = open::that(fpath);
                                            }
                                        }
                                    } else if compact_secondary_button(ui, &p, "Retry").clicked() {
                                        self.request_resume_or_retry(job);
                                    }
                                });
                            });
                        });
                    ui.add_space(3.0);
                }
            }
        });
    }

    fn render_playlist_picker_modal(&mut self, ctx: &egui::Context) {
        if !self.playlist_modal_open || self.playlist_entries.is_empty() {
            return;
        }
        let p = self.palette;
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("playlist_picker_backdrop"))
            .fixed_pos(screen.min)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let (_, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    screen,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(4, 10, 19, 185),
                );
            });

        let total_entries = self.playlist_entries.len();
        let selected_count = self.playlist_selected.len();
        let is_audio = self.settings.download_mode == "audio-only";
        let media_plural = if is_audio {
            if total_entries == 1 { "audio" } else { "audios" }
        } else if total_entries == 1 {
            "video"
        } else {
            "videos"
        };
        let media_tag = if is_audio { "AUDIO" } else { "VIDEO" };

        let mut close_modal = false;
        let mut do_start = false;
        let mut do_queue = false;

        egui::Window::new("Select Playlist Items")
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(640.0)
            .max_width(680.0)
            .order(egui::Order::Foreground)
            .frame(
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.5_f32, p.border_accent))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(18)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    colored_badge(ui, &p, "PLAYLIST", p.accent);
                    ui.label(
                        RichText::new(truncate_middle(&self.playlist_title, 46))
                            .size(16.0)
                            .strong()
                            .color(p.text),
                    )
                    .on_hover_text(&self.playlist_title);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if quiet_button(ui, &p, "Close").clicked() {
                            close_modal = true;
                        }
                    });
                });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    pill_badge(ui, &p, &format!("{total_entries} {media_plural}"), true);
                    pill_badge(
                        ui,
                        &p,
                        &format!("{selected_count}/{total_entries} selected"),
                        false,
                    );
                    if let Some(ref uploader) = self.playlist_uploader {
                        ui.label(
                            RichText::new(format!("by {uploader}"))
                                .size(11.0)
                                .color(p.muted),
                        );
                    }
                });

                ui.add_space(6.0);
                ui.label(
                    RichText::new("Uncheck any files you want to exclude. All selected items will download together under one playlist group using your parallel Download & Processing limits.")
                        .size(11.5)
                        .color(p.muted),
                );

                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    if link_button(ui, &p, "Select all").clicked() {
                        self.playlist_selected = (0..total_entries).collect();
                    }
                    if link_button(ui, &p, "Deselect all").clicked() {
                        self.playlist_selected.clear();
                    }
                    if link_button(ui, &p, "Invert selection").clicked() {
                        let next: HashSet<usize> = (0..total_entries)
                            .filter(|i| !self.playlist_selected.contains(i))
                            .collect();
                        self.playlist_selected = next;
                    }
                });

                if total_entries > 6 {
                    ui.add_space(6.0);
                    styled_text_input(
                        ui,
                        &p,
                        &mut self.playlist_filter,
                        "Filter playlist items by title…",
                        false,
                    );
                }

                ui.add_space(8.0);
                let filter_lc = self.playlist_filter.trim().to_ascii_lowercase();
                let entries_snapshot = self.playlist_entries.clone();
                let mut toggle_indices: Vec<(usize, bool)> = Vec::new();

                ScrollArea::vertical()
                    .id_salt("playlist_modal_scroll")
                    .max_height(320.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let mut shown = 0usize;
                        for (idx, entry) in entries_snapshot.iter().enumerate() {
                            if !filter_lc.is_empty()
                                && !entry.title.to_ascii_lowercase().contains(&filter_lc)
                                && !entry
                                    .uploader
                                    .as_deref()
                                    .unwrap_or("")
                                    .to_ascii_lowercase()
                                    .contains(&filter_lc)
                            {
                                continue;
                            }
                            shown += 1;
                            let mut checked = self.playlist_selected.contains(&idx);
                            let row_bg = if checked {
                                Color32::from_rgba_unmultiplied(
                                    p.accent.r(),
                                    p.accent.g(),
                                    p.accent.b(),
                                    if p.is_light { 16 } else { 10 },
                                )
                            } else {
                                p.input_bg
                            };
                            Frame::new()
                                .fill(row_bg)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        if ui.checkbox(&mut checked, "").changed() {
                                            toggle_indices.push((idx, checked));
                                        }
                                        ui.label(
                                            RichText::new(format!("#{}", entry.index))
                                                .font(FontId::monospace(10.5))
                                                .color(p.muted),
                                        );
                                        let title_resp = ui
                                            .add(
                                                egui::Label::new(
                                                    RichText::new(truncate_middle(
                                                        &entry.title,
                                                        54,
                                                    ))
                                                    .size(11.5)
                                                    .color(if checked { p.text } else { p.muted }),
                                                )
                                                .sense(Sense::click()),
                                            )
                                            .on_hover_text(&entry.title);
                                        if title_resp.clicked() {
                                            toggle_indices.push((idx, !checked));
                                        }
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(&entry.duration_label)
                                                        .font(FontId::monospace(10.5))
                                                        .color(p.muted),
                                                );
                                                colored_badge(
                                                    ui,
                                                    &p,
                                                    media_tag,
                                                    if is_audio { p.blue } else { p.accent },
                                                );
                                            },
                                        );
                                    });
                                });
                            ui.add_space(3.0);
                        }
                        if shown == 0 {
                            ui.label(
                                RichText::new("No playlist items match your filter.")
                                    .size(11.0)
                                    .color(p.muted),
                            );
                        }
                    });

                for (idx, now_checked) in toggle_indices {
                    if now_checked {
                        self.playlist_selected.insert(idx);
                    } else {
                        self.playlist_selected.remove(&idx);
                    }
                }

                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!(
                        "Pipeline: DL max {} · Processing max {} — next file downloads while the previous one processes.",
                        self.app_settings.max_concurrent,
                        self.app_settings.max_concurrent_processing
                    ))
                    .size(10.5)
                    .color(p.muted),
                );

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let sel = self.playlist_selected.len();
                    ui.add_enabled_ui(sel > 0, |ui| {
                        if primary_button(
                            ui,
                            &p,
                            &format!("Start playlist ({sel})"),
                            None,
                        )
                        .clicked()
                        {
                            do_start = true;
                        }
                        if secondary_button(ui, &p, &format!("Add {sel} to Queue")).clicked() {
                            do_queue = true;
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if quiet_button(ui, &p, "Cancel").clicked() {
                            close_modal = true;
                        }
                    });
                });
            });

        if do_start {
            self.playlist_modal_open = false;
            let preview = build_preview(&self.settings, &self.urls_text);
            let selected = self.selected_playlist_entries();
            self.start_playlist_entries(&preview, &selected);
        } else if do_queue {
            self.playlist_modal_open = false;
            let preview = build_preview(&self.settings, &self.urls_text);
            let selected = self.selected_playlist_entries();
            self.queue_playlist_entries(&preview, &selected);
        } else if close_modal {
            self.playlist_modal_open = false;
        }
    }

    fn request_resume_or_retry(&mut self, job: &JobSnapshot) {
        let is_resume = job.status == JobStatus::Cancelled;
        match self.state.retry_job(&job.job_id) {
            Ok(new_id) => {
                self.expanded_logs.insert(new_id);
                self.toast(if is_resume {
                    "Resuming download…"
                } else {
                    "Redownloading…"
                });
                if self.app_settings.auto_switch_to_active {
                    self.tab = ActiveTab::Active;
                }
            }
            Err((409, _)) => {
                self.pending_resume_conflict =
                    Some((job.job_id.clone(), job.title.clone(), is_resume));
            }
            Err((_, e)) => self.toast(e),
        }
    }

    fn render_resume_conflict_modal(&mut self, ctx: &egui::Context) {
        let Some((job_id, job_title, is_resume)) = self.pending_resume_conflict.clone() else {
            return;
        };
        let p = self.palette;
        let active_title = self
            .state
            .primary_process()
            .map(|j| j.title)
            .unwrap_or_else(|| "an active download".to_string());

        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("resume_conflict_backdrop"))
            .fixed_pos(screen.min)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let (_, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    screen,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(4, 10, 19, 175),
                );
            });

        let mut close_modal = false;
        egui::Window::new("Download Slot Is Busy")
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(480.0)
            .max_width(500.0)
            .order(egui::Order::Foreground)
            .frame(
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.5_f32, p.border_accent))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(22)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    icons::status_dot(ui, 5.0, p.amber, true);
                    ui.label(
                        RichText::new("An active download is already running")
                            .size(16.0)
                            .strong()
                            .color(p.text),
                    );
                });
                ui.add_space(10.0);

                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "Currently downloading: {}",
                            truncate_middle(&active_title, 54)
                        ))
                        .size(12.0)
                        .color(p.muted),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "{}: {}",
                            if is_resume { "Selected to resume" } else { "Selected to redownload" },
                            truncate_middle(&job_title, 54)
                        ))
                        .size(12.0)
                        .strong()
                        .color(p.text),
                    )
                    .wrap(),
                );
                ui.add_space(10.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Would you like to add this download to the Queue, or download it now and move the currently active download to the front of the Queue?",
                        )
                        .size(11.5)
                        .color(p.muted),
                    )
                    .wrap(),
                );

                ui.add_space(16.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if primary_button(ui, &p, "Download Now (Move Active to Queue)", None).clicked()
                    {
                        match self.state.swap_active_to_queue_and_start(&job_id) {
                            Ok(new_id) => {
                                self.expanded_logs.insert(new_id);
                                self.toast("Moved active download to Queue and started selected download.");
                                if self.app_settings.auto_switch_to_active {
                                    self.tab = ActiveTab::Active;
                                }
                            }
                            Err((_, e)) => self.toast(e),
                        }
                        close_modal = true;
                    }
                    if secondary_button(ui, &p, "Move to Queue").clicked() {
                        match self.state.move_job_to_queue(&job_id) {
                            Ok(()) => self.toast("Moved download to Queue."),
                            Err(e) => self.toast(e),
                        }
                        close_modal = true;
                    }
                    if quiet_button(ui, &p, "Cancel").clicked() {
                        close_modal = true;
                    }
                });
            });

        if close_modal || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.pending_resume_conflict = None;
        }
    }

    fn delete_single_job_files(&mut self, job_id: &str) {
        match self.state.delete_job_files(job_id) {
            Ok(0) => self.toast("Removed entry (no downloaded or partial files found on disk)."),
            Ok(n) => self.toast(format!("Deleted {n} file(s) from disk.")),
            Err(e) => self.toast(e),
        }
    }

    fn render_finished_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = self.palette;
        let all_finished: Vec<JobSnapshot> = self
            .state
            .list_jobs()
            .into_iter()
            .filter(|j| j.status.is_terminal())
            .collect();

        let ok_cnt = all_finished
            .iter()
            .filter(|j| j.status == JobStatus::Finished)
            .count();
        let err_cnt = all_finished
            .iter()
            .filter(|j| j.status == JobStatus::Error)
            .count();
        let stop_cnt = all_finished
            .iter()
            .filter(|j| j.status == JobStatus::Cancelled)
            .count();

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new("HISTORY").size(10.0).strong().color(p.success));
                ui.label(RichText::new("Finished Downloads").size(25.0).strong().color(p.text));
                ui.label(
                    RichText::new(format!(
                        "{ok_cnt} completed · {err_cnt} failed · {stop_cnt} stopped"
                    ))
                    .size(12.0)
                    .color(p.muted),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(!all_finished.is_empty(), |ui| {
                    if secondary_button(ui, &p, "Clear List").clicked() {
                        self.state.clear_completed_jobs();
                        self.toast("Cleared finished list (files on disk kept).");
                    }
                });
                ui.add_space(8.0);
                self.render_view_switcher(ui, ctx);
            });
        });

        ui.add_space(10.0);

        // Filter bar + Bulk Actions (Resume Stopped, Redownload Failed, Delete Files)
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (flt, lbl) in [
                (FinishedFilter::All, format!("All ({})", all_finished.len())),
                (FinishedFilter::Completed, format!("Completed ({ok_cnt})")),
                (FinishedFilter::Failed, format!("Failed ({err_cnt})")),
                (FinishedFilter::Stopped, format!("Stopped ({stop_cnt})")),
            ] {
                let active = self.finished_filter == flt;
                if preset_button(ui, &p, &lbl, active).clicked() {
                    self.finished_filter = flt;
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let status_target = match self.finished_filter {
                    FinishedFilter::All => None,
                    FinishedFilter::Completed => Some(JobStatus::Finished),
                    FinishedFilter::Failed => Some(JobStatus::Error),
                    FinishedFilter::Stopped => Some(JobStatus::Cancelled),
                };
                let del_label = match self.finished_filter {
                    FinishedFilter::All => "Delete All Files",
                    FinishedFilter::Completed => "Delete Completed Files",
                    FinishedFilter::Failed => "Delete Failed Files",
                    FinishedFilter::Stopped => "Delete Stopped Files",
                };
                let has_target_items = match self.finished_filter {
                    FinishedFilter::All => !all_finished.is_empty(),
                    FinishedFilter::Completed => ok_cnt > 0,
                    FinishedFilter::Failed => err_cnt > 0,
                    FinishedFilter::Stopped => stop_cnt > 0,
                };
                ui.add_enabled_ui(has_target_items, |ui| {
                    if compact_danger_button(ui, &p, del_label).clicked() {
                        let (jobs_rm, files_rm) = self.state.delete_files_by_status(status_target);
                        self.toast(format!(
                            "Removed {jobs_rm} item(s) and deleted {files_rm} file(s) from disk."
                        ));
                    }
                });
                if err_cnt > 0 {
                    if compact_secondary_button(
                        ui,
                        &p,
                        &format!("Redownload Failed ({err_cnt})"),
                    )
                    .clicked()
                    {
                        match self.state.rerun_by_status(JobStatus::Error) {
                            Ok(n) => {
                                self.toast(format!("Redownloading {n} failed download(s)."));
                                if self.app_settings.auto_switch_to_active {
                                    self.tab = ActiveTab::Active;
                                }
                            }
                            Err(e) => self.toast(e),
                        }
                    }
                }
                if stop_cnt > 0 {
                    if compact_accent_outline_button(
                        ui,
                        &p,
                        &format!("Resume Stopped ({stop_cnt})"),
                    )
                    .clicked()
                    {
                        match self.state.rerun_by_status(JobStatus::Cancelled) {
                            Ok(n) => {
                                self.toast(format!("Resuming {n} stopped download(s)."));
                                if self.app_settings.auto_switch_to_active {
                                    self.tab = ActiveTab::Active;
                                }
                            }
                            Err(e) => self.toast(e),
                        }
                    }
                }
            });
        });

        ui.add_space(12.0);

        let filtered: Vec<JobSnapshot> = all_finished
            .into_iter()
            .filter(|j| match self.finished_filter {
                FinishedFilter::All => true,
                FinishedFilter::Completed => j.status == JobStatus::Finished,
                FinishedFilter::Failed => j.status == JobStatus::Error,
                FinishedFilter::Stopped => j.status == JobStatus::Cancelled,
            })
            .collect();

        if filtered.is_empty() {
            card_frame(ui, &p, p.border, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0);
                    ui.label(
                        RichText::new("No finished downloads in this view")
                            .size(16.0)
                            .strong()
                            .color(p.text),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Completed, failed, and stopped downloads will appear here automatically.")
                            .size(12.0)
                            .color(p.muted),
                    );
                    ui.add_space(28.0);
                });
            });
            return;
        }

        // Group finished/failed/stopped playlist jobs under one collapsible Playlist card each
        let mut pl_order: Vec<String> = Vec::new();
        let mut pl_map: HashMap<String, Vec<JobSnapshot>> = HashMap::new();
        let mut standalone_finished: Vec<JobSnapshot> = Vec::new();

        for job in filtered {
            if let Some(ref pid) = job.playlist_id {
                if !pl_map.contains_key(pid) {
                    pl_order.push(pid.clone());
                }
                pl_map.entry(pid.clone()).or_default().push(job);
            } else {
                standalone_finished.push(job);
            }
        }

        for pid in pl_order {
            if let Some(mut items) = pl_map.remove(&pid) {
                items.sort_by_key(|j| j.playlist_index.unwrap_or(usize::MAX));
                self.render_finished_playlist_group(ui, &pid, &items);
                ui.add_space(12.0);
            }
        }

        if !standalone_finished.is_empty() {
            self.render_jobs_in_current_view(ui, &standalone_finished, 0.016);
        }
    }

    fn render_finished_playlist_group(
        &mut self,
        ui: &mut egui::Ui,
        playlist_id: &str,
        items: &[JobSnapshot],
    ) {
        let p = self.palette;
        let pl_title = items
            .first()
            .and_then(|j| j.playlist_title.clone())
            .unwrap_or_else(|| "Playlist".to_string());
        let pl_dir = items
            .first()
            .map(|j| j.directory.clone())
            .unwrap_or_default();
        let ok_cnt = items
            .iter()
            .filter(|j| j.status == JobStatus::Finished)
            .count();
        let err_cnt = items
            .iter()
            .filter(|j| j.status == JobStatus::Error)
            .count();
        let stop_cnt = items
            .iter()
            .filter(|j| j.status == JobStatus::Cancelled)
            .count();

        let collapse_key = format!("finished:{playlist_id}");
        let is_collapsed = self.collapsed_playlists.contains(&collapse_key);
        let border = if err_cnt == 0 && stop_cnt == 0 {
            p.success.linear_multiply(0.75)
        } else {
            p.border_accent
        };

        card_frame(ui, &p, border, |ui| {
            ui.horizontal(|ui| {
                if chevron_toggle_button(ui, &p, !is_collapsed).clicked() {
                    if is_collapsed {
                        self.collapsed_playlists.remove(&collapse_key);
                    } else {
                        self.collapsed_playlists.insert(collapse_key.clone());
                    }
                }
                colored_badge(ui, &p, "PLAYLIST", p.success);
                ui.label(
                    RichText::new(truncate_middle(&pl_title, 48))
                        .size(14.5)
                        .strong()
                        .color(p.text),
                )
                .on_hover_text(&pl_title);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if compact_secondary_button(ui, &p, "Clear").clicked() {
                        let n = self.state.dismiss_playlist_jobs(playlist_id);
                        self.toast(format!("Cleared {n} finished playlist item(s)."));
                    }
                    if compact_danger_button(ui, &p, "Delete Files").clicked() {
                        let (j, f) = self.state.delete_playlist_files(playlist_id);
                        self.toast(format!(
                            "Removed {j} playlist item(s) and deleted {f} file(s) from disk."
                        ));
                    }
                    if err_cnt > 0 && compact_secondary_button(ui, &p, "Retry Failed").clicked() {
                        match self.state.rerun_playlist(playlist_id, Some(JobStatus::Error)) {
                            Ok(n) => self.toast(format!("Retrying {n} failed playlist item(s).")),
                            Err(e) => self.toast(e),
                        }
                    }
                    if stop_cnt > 0
                        && compact_accent_outline_button(ui, &p, "Resume Stopped").clicked()
                    {
                        match self
                            .state
                            .rerun_playlist(playlist_id, Some(JobStatus::Cancelled))
                        {
                            Ok(n) => self.toast(format!("Resuming {n} stopped playlist item(s).")),
                            Err(e) => self.toast(e),
                        }
                    }
                    if !pl_dir.is_empty() && std::path::Path::new(&pl_dir).is_dir() {
                        if compact_secondary_button(ui, &p, "Open Folder").clicked() {
                            let _ = open::that(&pl_dir);
                        }
                    }
                });
            });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                pill_badge(ui, &p, &format!("{} items", items.len()), false);
                if ok_cnt > 0 {
                    colored_badge(ui, &p, &format!("{ok_cnt} completed"), p.success);
                }
                if err_cnt > 0 {
                    colored_badge(ui, &p, &format!("{err_cnt} failed"), p.danger);
                }
                if stop_cnt > 0 {
                    colored_badge(ui, &p, &format!("{stop_cnt} stopped"), p.amber);
                }
                if !pl_dir.is_empty() {
                    ui.label(
                        RichText::new(truncate_middle(&pl_dir, 46))
                            .size(10.5)
                            .color(p.muted),
                    );
                }
            });

            if is_collapsed {
                return;
            }

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(5.0);

            for job in items {
                let sc = status_color(&p, job.status);
                let st_lbl = match job.status {
                    JobStatus::Finished => "COMPLETED",
                    JobStatus::Error => "FAILED",
                    JobStatus::Cancelled => "STOPPED",
                    _ => "DONE",
                };
                Frame::new()
                    .fill(p.input_bg)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            icons::status_dot(ui, 3.5, sc, true);
                            if let Some(pidx) = job.playlist_index {
                                ui.label(
                                    RichText::new(format!("#{pidx}"))
                                        .font(FontId::monospace(10.0))
                                        .color(p.muted),
                                );
                            }
                            ui.label(
                                RichText::new(truncate_middle(&job.title, 54))
                                    .size(11.5)
                                    .color(p.text),
                            )
                            .on_hover_text(&job.title);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if quiet_button(ui, &p, "Dismiss").clicked() {
                                    self.state.dismiss_job(&job.job_id);
                                }
                                if compact_danger_button(ui, &p, "Delete").clicked() {
                                    match self.state.delete_job_files(&job.job_id) {
                                        Ok(n) => self.toast(format!("Deleted {n} file(s).")),
                                        Err(e) => self.toast(e),
                                    }
                                }
                                if job.status == JobStatus::Finished {
                                    if let Some(ref fpath) = job.output_path {
                                        if std::path::Path::new(fpath).is_file()
                                            && compact_accent_outline_button(ui, &p, "Open File")
                                                .clicked()
                                        {
                                            let _ = open::that(fpath);
                                        }
                                    }
                                } else {
                                    let lbl = if job.status == JobStatus::Cancelled {
                                        "Resume"
                                    } else {
                                        "Retry"
                                    };
                                    if compact_secondary_button(ui, &p, lbl).clicked() {
                                        self.request_resume_or_retry(job);
                                    }
                                }
                                colored_badge(ui, &p, st_lbl, sc);
                                if job.size != "—" {
                                    ui.label(
                                        RichText::new(&job.size)
                                            .font(FontId::monospace(10.0))
                                            .color(p.muted),
                                    );
                                }
                            });
                        });
                    });
                ui.add_space(3.0);
            }
        });
    }

    fn render_job_grid_card(&mut self, ui: &mut egui::Ui, job: &JobSnapshot, dt: f32) {
        let p = self.palette;
        let running = !job.status.is_terminal();
        let finished = job.status == JobStatus::Finished;
        let badge_color = status_color(&p, job.status);
        let known = job.percent.is_some() && job.progress_known;
        let (smooth_frac, _) = self.smooth_progress(job, dt);
        let indeterminate = matches!(
            job.status,
            JobStatus::Extracting | JobStatus::Postprocessing | JobStatus::Cancelling
        ) || (job.status == JobStatus::Downloading && !known);

        let border = if finished {
            p.success.linear_multiply(0.7)
        } else if running {
            p.border_accent
        } else {
            p.border
        };

        card_frame(ui, &p, border, |ui| {
            ui.horizontal(|ui| {
                icons::status_dot(ui, 4.0, badge_color, true);
                ui.label(
                    RichText::new(truncate_middle(&job.title, 34))
                        .size(13.0)
                        .strong()
                        .color(p.text),
                )
                .on_hover_text(&job.title);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    colored_badge(ui, &p, job.status.as_str().to_uppercase().as_str(), badge_color);
                });
            });
            ui.label(
                RichText::new(&job.format_summary)
                    .size(10.5)
                    .color(p.muted),
            );
            ui.add_space(6.0);
            draw_progress_bar(
                ui,
                &p,
                ui.available_width(),
                7.0,
                smooth_frac,
                indeterminate,
                running,
                finished,
                badge_color,
            );
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if finished {
                        format!("100% · {}", job.size)
                    } else if running && known {
                        format!("{:.1}% · {}", smooth_frac * 100.0, job.speed)
                    } else {
                        job.phase_label.clone()
                    })
                    .size(10.5)
                    .color(if finished { p.success } else { p.muted }),
                );
            });
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if running {
                    if compact_danger_button(ui, &p, "Stop").clicked() {
                        let _ = self.state.cancel_job(&job.job_id);
                    }
                } else {
                    if let Some(ref fpath) = job.output_path {
                        if finished && std::path::Path::new(fpath).is_file() {
                            if compact_accent_outline_button(ui, &p, "Open File").clicked() {
                                let _ = open::that(fpath);
                            }
                        }
                    }
                    if !job.directory.is_empty() && std::path::Path::new(&job.directory).is_dir() {
                        if compact_secondary_button(ui, &p, "Folder").clicked() {
                            let _ = open::that(&job.directory);
                        }
                    }
                    if job.status == JobStatus::Error || job.status == JobStatus::Cancelled {
                        let lbl = if job.status == JobStatus::Cancelled {
                            "Resume"
                        } else {
                            "Retry"
                        };
                        if compact_secondary_button(ui, &p, lbl).clicked() {
                            self.request_resume_or_retry(job);
                        }
                    }
                    if compact_danger_button(ui, &p, "Delete File").clicked() {
                        self.delete_single_job_files(&job.job_id);
                    }
                    if quiet_button(ui, &p, "Dismiss").clicked() {
                        self.state.dismiss_job(&job.job_id);
                    }
                }
            });
        });
    }

    fn render_job_list_row(&mut self, ui: &mut egui::Ui, job: &JobSnapshot, dt: f32) {
        let p = self.palette;
        let running = !job.status.is_terminal();
        let finished = job.status == JobStatus::Finished;
        let badge_color = status_color(&p, job.status);
        let known = job.percent.is_some() && job.progress_known;
        let (smooth_frac, _) = self.smooth_progress(job, dt);
        let indeterminate = matches!(
            job.status,
            JobStatus::Extracting | JobStatus::Postprocessing | JobStatus::Cancelling
        ) || (job.status == JobStatus::Downloading && !known);

        let border = if finished {
            p.success.linear_multiply(0.55)
        } else if running {
            p.border_accent
        } else {
            p.border
        };

        Frame::new()
            .fill(p.surface)
            .stroke(Stroke::new(1.0_f32, border))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    icons::status_dot(ui, 4.5, badge_color, true);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(
                            RichText::new(truncate_middle(&job.title, 54))
                                .size(12.5)
                                .strong()
                                .color(p.text),
                        )
                        .on_hover_text(&job.title);
                        ui.label(
                            RichText::new(format!(
                                "{} · {} · {}",
                                job.format_summary, job.size, job.speed
                            ))
                            .size(10.5)
                            .color(p.muted),
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if running {
                            if compact_danger_button(ui, &p, "Stop").clicked() {
                                let _ = self.state.cancel_job(&job.job_id);
                            }
                        } else {
                            if quiet_button(ui, &p, "Dismiss").clicked() {
                                self.state.dismiss_job(&job.job_id);
                            }
                            if compact_danger_button(ui, &p, "Delete File").clicked() {
                                self.delete_single_job_files(&job.job_id);
                            }
                            if job.status == JobStatus::Error || job.status == JobStatus::Cancelled {
                                let lbl = if job.status == JobStatus::Cancelled {
                                    "Resume"
                                } else {
                                    "Retry"
                                };
                                if compact_secondary_button(ui, &p, lbl).clicked() {
                                    self.request_resume_or_retry(job);
                                }
                            }
                            if !job.directory.is_empty()
                                && std::path::Path::new(&job.directory).is_dir()
                            {
                                if compact_secondary_button(ui, &p, "Folder").clicked() {
                                    let _ = open::that(&job.directory);
                                }
                            }
                            if let Some(ref fpath) = job.output_path {
                                if finished && std::path::Path::new(fpath).is_file() {
                                    if compact_accent_outline_button(ui, &p, "Open").clicked() {
                                        let _ = open::that(fpath);
                                    }
                                }
                            }
                        }
                        ui.add_space(6.0);
                        let pct_txt = if finished {
                            "100%".to_string()
                        } else if running && known {
                            format!("{:.0}%", smooth_frac * 100.0)
                        } else {
                            job.status.as_str().to_uppercase()
                        };
                        ui.label(
                            RichText::new(pct_txt)
                                .font(FontId::monospace(11.5))
                                .strong()
                                .color(badge_color),
                        );
                        ui.add_space(6.0);
                        draw_progress_bar(
                            ui,
                            &p,
                            130.0,
                            7.0,
                            smooth_frac,
                            indeterminate,
                            running,
                            finished,
                            badge_color,
                        );
                    });
                });
            });
    }

    fn render_job_compact_row(&mut self, ui: &mut egui::Ui, job: &JobSnapshot, dt: f32) {
        let p = self.palette;
        let running = !job.status.is_terminal();
        let finished = job.status == JobStatus::Finished;
        let badge_color = status_color(&p, job.status);
        let known = job.percent.is_some() && job.progress_known;
        let (smooth_frac, _) = self.smooth_progress(job, dt);

        ui.horizontal(|ui| {
            icons::status_dot(ui, 3.5, badge_color, true);
            colored_badge(ui, &p, job.status.as_str().to_uppercase().as_str(), badge_color);
            ui.label(
                RichText::new(truncate_middle(&job.title, 48))
                    .size(11.5)
                    .color(p.text),
            )
            .on_hover_text(&job.title);
            ui.label(RichText::new(&job.format_summary).size(10.5).color(p.muted));

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if running {
                    if compact_danger_button(ui, &p, "Stop").clicked() {
                        let _ = self.state.cancel_job(&job.job_id);
                    }
                } else {
                    if quiet_button(ui, &p, "x").clicked() {
                        self.state.dismiss_job(&job.job_id);
                    }
                    if compact_danger_button(ui, &p, "Del").clicked() {
                        self.delete_single_job_files(&job.job_id);
                    }
                    if job.status == JobStatus::Error || job.status == JobStatus::Cancelled {
                        let lbl = if job.status == JobStatus::Cancelled {
                            "Resume"
                        } else {
                            "Retry"
                        };
                        if compact_secondary_button(ui, &p, lbl).clicked() {
                            self.request_resume_or_retry(job);
                        }
                    }
                    if let Some(ref fpath) = job.output_path {
                        if finished && std::path::Path::new(fpath).is_file() {
                            if compact_accent_outline_button(ui, &p, "Open").clicked() {
                                let _ = open::that(fpath);
                            }
                        }
                    }
                }
                ui.add_space(8.0);
                let stat = if finished {
                    format!("100% · {}", job.size)
                } else if running && known {
                    format!("{:.1}% · {}", smooth_frac * 100.0, job.speed)
                } else {
                    job.phase_label.clone()
                };
                ui.label(
                    RichText::new(stat)
                        .font(FontId::monospace(10.5))
                        .color(badge_color),
                );
            });
        });
    }

    fn render_job_card(&mut self, ui: &mut egui::Ui, job: &JobSnapshot, dt: f32) {
        let p = self.palette;
        let running = !job.status.is_terminal();
        let finished = job.status == JobStatus::Finished;
        let badge_color = status_color(&p, job.status);
        let badge_txt = match job.status {
            JobStatus::Extracting => "PREPARING",
            JobStatus::Downloading => "DOWNLOADING",
            JobStatus::Postprocessing => "PROCESSING",
            JobStatus::Cancelling => "STOPPING",
            JobStatus::Finished => "FINISHED",
            JobStatus::Error => "ERROR",
            JobStatus::Cancelled => "STOPPED",
        };

        let known = job.percent.is_some() && job.progress_known;
        let (smooth_frac, _) = self.smooth_progress(job, dt);
        let indeterminate = matches!(
            job.status,
            JobStatus::Extracting | JobStatus::Postprocessing | JobStatus::Cancelling
        ) || (job.status == JobStatus::Downloading && !known);

        let pct_str = match job.status {
            JobStatus::Finished => "100%".to_string(),
            JobStatus::Error => "Failed".to_string(),
            JobStatus::Cancelled => "Stopped".to_string(),
            JobStatus::Downloading if known => {
                format!("{:.1}%", (smooth_frac * 100.0).clamp(0.0, 100.0))
            }
            JobStatus::Postprocessing => "Processing…".to_string(),
            JobStatus::Cancelling => "Stopping…".to_string(),
            _ => "Working…".to_string(),
        };

        let stage = match job.status {
            JobStatus::Finished => 4,
            JobStatus::Postprocessing => 2,
            JobStatus::Downloading => 1,
            _ => 0,
        };

        let card_border = if finished {
            p.success.linear_multiply(0.7)
        } else if running {
            p.border_accent
        } else {
            p.border
        };

        card_frame(ui, &p, card_border, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.horizontal(|ui| {
                        icons::status_dot(ui, 4.5, badge_color, true);
                        ui.label(
                            RichText::new(truncate_middle(&job.title, 72))
                                .size(14.0)
                                .strong()
                                .color(p.text),
                        )
                        .on_hover_text(&job.title);
                    });
                    let dir_str = if job.directory.is_empty() {
                        "Current folder"
                    } else {
                        job.directory.as_str()
                    };
                    ui.label(
                        RichText::new(format!("{} · {}", job.format_summary, dir_str))
                            .size(11.0)
                            .color(p.muted),
                    );
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    colored_badge(ui, &p, badge_txt, badge_color);
                    if running {
                        if compact_danger_button(ui, &p, "Stop").clicked() {
                            let _ = self.state.cancel_job(&job.job_id);
                        }
                    } else {
                        if quiet_button(ui, &p, "Dismiss").clicked() {
                            self.state.dismiss_job(&job.job_id);
                        }
                        if compact_danger_button(ui, &p, "Delete File").clicked() {
                            self.delete_single_job_files(&job.job_id);
                        }
                        if job.status == JobStatus::Error || job.status == JobStatus::Cancelled {
                            let lbl = if job.status == JobStatus::Cancelled {
                                "Resume"
                            } else {
                                "Redownload"
                            };
                            if compact_secondary_button(ui, &p, lbl).clicked() {
                                self.request_resume_or_retry(job);
                            }
                        }
                    }
                    if !job.directory.is_empty() && std::path::Path::new(&job.directory).is_dir() {
                        if compact_secondary_button(ui, &p, "Open Folder").clicked() {
                            let _ = open::that(&job.directory);
                        }
                    }
                    if let Some(ref fpath) = job.output_path {
                        if finished && std::path::Path::new(fpath).is_file() {
                            if compact_accent_outline_button(ui, &p, "Open File").clicked() {
                                let _ = open::that(fpath);
                            }
                        }
                    }
                });
            });

            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(&job.phase_label)
                        .size(12.5)
                        .color(if finished { p.success } else { p.text }),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(&pct_str)
                            .font(FontId::monospace(14.5))
                            .strong()
                            .color(badge_color),
                    );
                });
            });

            ui.add_space(6.0);

            // 4-step Vector Stage Tracker
            ui.columns(4, |cols| {
                for (i, name) in ["Prepare", "Download", "Process", "Done"].iter().enumerate() {
                    cols[i].horizontal(|ui| {
                        let complete = i < stage;
                        let current = i == stage && running;
                        let failed = i == stage && job.status == JobStatus::Error;
                        let done_col = if finished { p.success } else { p.accent };

                        let (circle_bg, circle_border, text_col) = if complete {
                            (done_col, done_col, done_col)
                        } else if failed {
                            (p.danger_bg, p.danger, p.danger)
                        } else if current {
                            (p.accent_bg, p.accent, p.accent)
                        } else {
                            (Color32::TRANSPARENT, p.border, p.muted)
                        };

                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                        ui.painter().circle(
                            rect.center(),
                            8.5,
                            circle_bg,
                            Stroke::new(1.0_f32, circle_border),
                        );
                        if complete {
                            icons::paint_check(ui.painter(), rect.center(), 10.0, p.accent_text);
                        } else {
                            ui.painter().text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                format!("{}", i + 1),
                                FontId::monospace(9.5),
                                text_col,
                            );
                        }
                        ui.label(RichText::new(*name).size(10.5).color(text_col));
                    });
                }
            });

            ui.add_space(6.0);
            draw_progress_bar(
                ui,
                &p,
                ui.available_width(),
                9.0,
                smooth_frac,
                indeterminate,
                running,
                finished,
                badge_color,
            );

            ui.add_space(8.0);
            ui.columns(4, |cols| {
                metric_cell(&mut cols[0], &p, "Speed", &job.speed);
                metric_cell(&mut cols[1], &p, "Transferred", &job.size);
                metric_cell(&mut cols[2], &p, "Time left", &job.eta);
                let stream_txt = if job.progress_kind.as_deref() == Some("clip") {
                    format!(
                        "{}{}",
                        job.clip_elapsed.as_deref().unwrap_or("0:00"),
                        job.clip_duration
                            .as_deref()
                            .filter(|d| !d.is_empty())
                            .map(|d| format!(" / {d}"))
                            .unwrap_or_default()
                    )
                } else if job.stream_number > 0 {
                    format!("Stream #{}", job.stream_number)
                } else {
                    "—".to_string()
                };
                metric_cell(&mut cols[3], &p, "Stream / Clip", &stream_txt);
            });

            ui.add_space(8.0);
            ui.separator();

            let is_open = self.expanded_logs.contains(&job.job_id);
            ui.horizontal(|ui| {
                let row_resp = ui
                    .horizontal(|ui| {
                        icons::chevron_icon(ui, 14.0, p.muted, is_open);
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("Activity log ({} lines)", job.logs.len()))
                                    .size(11.5)
                                    .color(p.muted),
                            )
                            .selectable(false),
                        );
                    })
                    .response
                    .interact(Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                if row_resp.clicked() {
                    if is_open {
                        self.expanded_logs.remove(&job.job_id);
                    } else {
                        self.expanded_logs.insert(job.job_id.clone());
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if link_button(ui, &p, "Clear").clicked() {
                        self.state.clear_job_logs(&job.job_id);
                    }
                    if link_button(ui, &p, "Copy log").clicked() {
                        let text = job.logs.join("\n");
                        self.copy_to_clipboard(&text, "Activity log copied.");
                    }
                });
            });

            if is_open {
                Frame::new()
                    .fill(p.input_bg)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ScrollArea::vertical()
                            .id_salt(format!("log_{}", job.job_id))
                            .max_height(180.0)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let body = if job.logs.is_empty() {
                                    "No log output yet.".to_string()
                                } else {
                                    job.logs.join("\n")
                                };
                                ui.label(
                                    RichText::new(body)
                                        .font(FontId::monospace(10.5))
                                        .color(p.muted),
                                );
                            });
                    });
            }
        });
    }
}

// =========================================================================
// TAB 3: DOWNLOADS QUEUE (PER-LINK ITEMS + INLINE SETTINGS EDITOR)
// =========================================================================

impl StudioApp {
    fn render_queue_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = self.palette;
        let queue = self.state.list_queue();
        let queue_running = self.state.is_queue_running();
        let dl_cnt = self.state.downloading_count();
        let pp_cnt = self.state.processing_count();
        let max_dl = self.app_settings.max_concurrent;
        let max_pp = self.app_settings.max_concurrent_processing;
        let mut concurrency_changed = false;

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new("BATCH DOWNLOADER").size(10.0).strong().color(p.accent));
                ui.label(RichText::new("Downloads Queue").size(25.0).strong().color(p.text));
                ui.label(
                    RichText::new(format!(
                        "{} queued · Downloading {dl_cnt}/{max_dl} · Processing {pp_cnt}/{max_pp} · Queue is {}",
                        queue.len(),
                        if queue_running { "Running" } else { "Ready" }
                    ))
                    .size(12.0)
                    .color(p.muted),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(!queue.is_empty(), |ui| {
                    if secondary_button(ui, &p, "Clear Queue").clicked() {
                        self.state.clear_queue();
                        self.editing_queue_id = None;
                        self.toast("Download queue cleared.");
                    }
                    if secondary_button(ui, &p, "Apply Downloader Settings to All").clicked() {
                        let tpl = self.settings.to_json_map();
                        match self.state.apply_settings_to_all_queued(&tpl) {
                            Ok(n) => self.toast(format!("Updated settings for {n} queued item(s).")),
                            Err(e) => self.toast(e),
                        }
                    }
                });
                if queue_running {
                    if secondary_button(ui, &p, "Pause Queue").clicked() {
                        self.state.pause_queue();
                        self.toast("Queue paused. Active downloads will finish.");
                    }
                } else {
                    ui.add_enabled_ui(!queue.is_empty(), |ui| {
                        if primary_button(ui, &p, "Start Queue", None).clicked() {
                            self.state.start_queue();
                            self.toast("Queue started.");
                        }
                    });
                }
                ui.add_space(8.0);
                self.render_view_switcher(ui, ctx);
            });
        });

        ui.add_space(12.0);

        // Quick Concurrency Control Bar right inside the Queue tab
        card_frame(ui, &p, p.border, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Downloading at once:")
                            .size(12.0)
                            .strong()
                            .color(p.text),
                    );
                    if number_stepper(ui, &p, &mut self.app_settings.max_concurrent, 1..=32) {
                        concurrency_changed = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Processing (FFmpeg) at once:")
                            .size(12.0)
                            .strong()
                            .color(p.text),
                    );
                    if number_stepper(
                        ui,
                        &p,
                        &mut self.app_settings.max_concurrent_processing,
                        1..=16,
                    ) {
                        concurrency_changed = true;
                    }
                });
            });
        });

        if concurrency_changed {
            self.mark_app_settings_dirty(ctx);
        }

        ui.add_space(12.0);

        // Quick Add to Queue card (splits multiple URLs one-by-one!)
        card_frame(ui, &p, p.border, |ui| {
            ui.label(
                RichText::new("Quick add URL(s) to queue (multiple links are added one by one using current Downloader settings)")
                    .size(12.0)
                    .strong()
                    .color(p.text),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let input_w = (ui.available_width() - 125.0).max(200.0);
                ui.allocate_ui(Vec2::new(input_w, 30.0), |ui| {
                    styled_text_input(
                        ui,
                        &p,
                        &mut self.queue_quick_url,
                        "Paste one or more HTTP/HTTPS URLs…",
                        false,
                    );
                });
                if primary_button(ui, &p, "Add to Queue", Some(115.0)).clicked() {
                    let temp_preview = build_preview(&self.settings, &self.queue_quick_url);
                    if !temp_preview.errors.is_empty() {
                        self.toast(temp_preview.errors.join(" "));
                    } else if temp_preview.urls.is_empty() {
                        self.toast("Enter at least one valid URL to enqueue.");
                    } else {
                        let payload = self.build_current_payload(&temp_preview);
                        match self.state.enqueue_per_link(&payload) {
                            Ok(ids) => {
                                self.queue_quick_url.clear();
                                self.toast(format!("Added {} item(s) to queue.", ids.len()));
                            }
                            Err(e) => self.toast(e),
                        }
                    }
                }
            });
        });

        ui.add_space(14.0);

        if queue.is_empty() {
            card_frame(ui, &p, p.border, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0);
                    ui.label(
                        RichText::new("Your download queue is empty")
                            .size(16.0)
                            .strong()
                            .color(p.text),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Use \"Add to Queue\" on the Downloader tab or Quick Add above. Multiple links are queued individually so you can edit each one.")
                            .size(12.0)
                            .color(p.muted),
                    );
                    ui.add_space(28.0);
                });
            });
            return;
        }

        // Group queued playlist items under one collapsible Playlist card each;
        // render standalone (non-playlist) queued items normally in the active view mode.
        let mut q_pl_order: Vec<String> = Vec::new();
        let mut q_pl_map: HashMap<String, Vec<(usize, QueueItemSummary)>> = HashMap::new();
        let mut standalone_queue: Vec<QueueItemSummary> = Vec::new();

        for (global_idx, item) in queue.iter().enumerate() {
            if let Some(ref pid) = item.playlist_id {
                if !q_pl_map.contains_key(pid) {
                    q_pl_order.push(pid.clone());
                }
                q_pl_map
                    .entry(pid.clone())
                    .or_default()
                    .push((global_idx, item.clone()));
            } else {
                standalone_queue.push(item.clone());
            }
        }

        let total_queue_len = queue.len();
        for pid in q_pl_order {
            if let Some(entries) = q_pl_map.remove(&pid) {
                self.render_queue_playlist_group(ui, &pid, &entries, total_queue_len);
                ui.add_space(12.0);
            }
        }

        if standalone_queue.is_empty() {
            return;
        }
        let queue = standalone_queue;
        let len = queue.len();
        let mode = self.app_settings.view_mode.clone();

        if mode == "grid" {
            let avail = ui.available_width();
            let cols = if avail >= 1120.0 {
                3
            } else if avail >= 680.0 {
                2
            } else {
                1
            };
            let gap = 12.0;
            let col_w = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).max(260.0);
            for (row_idx, chunk) in queue.chunks(cols).enumerate() {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (c_idx, item) in chunk.iter().enumerate() {
                        let idx = row_idx * cols + c_idx;
                        let is_editing = self.editing_queue_id.as_deref() == Some(item.id.as_str());
                        ui.allocate_ui_with_layout(
                            Vec2::new(col_w, 0.0),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_width(col_w);
                                card_frame(
                                    ui,
                                    &p,
                                    if is_editing { p.border_accent } else { p.border },
                                    |ui| {
                                        ui.horizontal(|ui| {
                                            step_badge(ui, &p, &format!("#{}", idx + 1));
                                            ui.label(
                                                RichText::new(truncate_middle(&item.title, 34))
                                                    .size(12.5)
                                                    .strong()
                                                    .color(p.text),
                                            )
                                            .on_hover_text(&item.title);
                                        });
                                        let dir_str = if item.directory.is_empty() {
                                            "Current folder"
                                        } else {
                                            item.directory.as_str()
                                        };
                                        ui.label(
                                            RichText::new(format!(
                                                "{} · {}",
                                                item.format_summary,
                                                truncate_middle(dir_str, 26)
                                            ))
                                            .size(10.5)
                                            .color(p.muted),
                                        );
                                        ui.add_space(8.0);
                                        ui.horizontal_wrapped(|ui| {
                                            if compact_accent_outline_button(ui, &p, "Start")
                                                .clicked()
                                            {
                                                if is_editing {
                                                    self.editing_queue_id = None;
                                                }
                                                match self.state.start_queued_now(&item.id) {
                                                    Ok(_) => self.toast("Started queued download."),
                                                    Err((_, e)) => self.toast(e),
                                                }
                                            }
                                            if compact_secondary_button(
                                                ui,
                                                &p,
                                                if is_editing { "Close" } else { "Edit" },
                                            )
                                            .clicked()
                                            {
                                                self.begin_edit_queue_item(item);
                                            }
                                            if compact_danger_button(ui, &p, "Remove").clicked() {
                                                if is_editing {
                                                    self.editing_queue_id = None;
                                                }
                                                self.state.remove_from_queue(&item.id);
                                            }
                                        });
                                    },
                                );
                            },
                        );
                    }
                });
                ui.add_space(10.0);
            }
            if let Some(ref edit_id) = self.editing_queue_id.clone() {
                card_frame(ui, &p, p.border_accent, |ui| {
                    ui.label(
                        RichText::new("Editing queued download settings")
                            .size(13.5)
                            .strong()
                            .color(p.accent),
                    );
                    ui.add_space(6.0);
                    self.render_queue_item_editor(ui, edit_id);
                });
            }
            return;
        }

        if mode == "compact" {
            card_frame(ui, &p, p.border, |ui| {
                for (idx, item) in queue.iter().enumerate() {
                    if idx > 0 {
                        ui.separator();
                    }
                    let is_editing = self.editing_queue_id.as_deref() == Some(item.id.as_str());
                    ui.horizontal(|ui| {
                        step_badge(ui, &p, &format!("#{}", idx + 1));
                        ui.label(
                            RichText::new(truncate_middle(&item.title, 48))
                                .size(11.5)
                                .color(p.text),
                        )
                        .on_hover_text(&item.title);
                        ui.label(RichText::new(&item.format_summary).size(10.5).color(p.muted));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if quiet_button(ui, &p, "x").clicked() {
                                if is_editing {
                                    self.editing_queue_id = None;
                                }
                                self.state.remove_from_queue(&item.id);
                            }
                            if compact_secondary_button(
                                ui,
                                &p,
                                if is_editing { "Close" } else { "Edit" },
                            )
                            .clicked()
                            {
                                self.begin_edit_queue_item(item);
                            }
                            if compact_accent_outline_button(ui, &p, "Start").clicked() {
                                if is_editing {
                                    self.editing_queue_id = None;
                                }
                                if let Err((_, e)) = self.state.start_queued_now(&item.id) {
                                    self.toast(e);
                                }
                            }
                        });
                    });
                    if is_editing {
                        ui.add_space(6.0);
                        self.render_queue_item_editor(ui, &item.id);
                        ui.add_space(6.0);
                    }
                }
            });
            return;
        }

        for (idx, item) in queue.into_iter().enumerate() {
            let is_editing = self.editing_queue_id.as_deref() == Some(item.id.as_str());
            let inner_pad = if mode == "list" {
                Margin::symmetric(14, 9)
            } else {
                Margin::same(16)
            };
            Frame::new()
                .fill(p.surface)
                .stroke(Stroke::new(
                    1.0_f32,
                    if is_editing { p.border_accent } else { p.border },
                ))
                .corner_radius(CornerRadius::same(if mode == "list" { 9 } else { 13 }))
                .inner_margin(inner_pad)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        step_badge(ui, &p, &format!("#{}", idx + 1));
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(
                                RichText::new(truncate_middle(&item.title, 66))
                                    .size(13.0)
                                    .strong()
                                    .color(p.text),
                            )
                            .on_hover_text(&item.title);
                            let dir_str = if item.directory.is_empty() {
                                "Current folder"
                            } else {
                                item.directory.as_str()
                            };
                            ui.label(
                                RichText::new(format!("{} · {}", item.format_summary, dir_str))
                                    .size(11.0)
                                    .color(p.muted),
                            );
                        });

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if compact_danger_button(ui, &p, "Remove").clicked() {
                                if is_editing {
                                    self.editing_queue_id = None;
                                }
                                self.state.remove_from_queue(&item.id);
                            }
                            ui.add_enabled_ui(idx + 1 < len, |ui| {
                                if compact_secondary_button(ui, &p, "Down").clicked() {
                                    self.state.move_queue_item(&item.id, 1);
                                }
                            });
                            ui.add_enabled_ui(idx > 0, |ui| {
                                if compact_secondary_button(ui, &p, "Up").clicked() {
                                    self.state.move_queue_item(&item.id, -1);
                                }
                            });
                            if compact_secondary_button(
                                ui,
                                &p,
                                if is_editing { "Close Edit" } else { "Edit Settings" },
                            )
                            .clicked()
                            {
                                self.begin_edit_queue_item(&item);
                            }
                            if compact_accent_outline_button(ui, &p, "Start Now").clicked() {
                                if is_editing {
                                    self.editing_queue_id = None;
                                }
                                match self.state.start_queued_now(&item.id) {
                                    Ok(_) => self.toast("Started queued download immediately."),
                                    Err((_, e)) => self.toast(e),
                                }
                            }
                        });
                    });

                    if is_editing {
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(8.0);
                        self.render_queue_item_editor(ui, &item.id);
                    }
                });
            ui.add_space(if mode == "list" { 6.0 } else { 8.0 });
        }
    }

    fn render_queue_playlist_group(
        &mut self,
        ui: &mut egui::Ui,
        playlist_id: &str,
        entries: &[(usize, QueueItemSummary)],
        total_queue_len: usize,
    ) {
        let p = self.palette;
        let pl_title = entries
            .first()
            .and_then(|(_, q)| q.playlist_title.clone())
            .unwrap_or_else(|| "Playlist".to_string());
        let pl_format = entries
            .first()
            .map(|(_, q)| q.format_summary.clone())
            .unwrap_or_default();
        let pl_dir = entries
            .first()
            .map(|(_, q)| q.directory.clone())
            .unwrap_or_default();

        let collapse_key = format!("queue:{playlist_id}");
        let is_collapsed = self.collapsed_playlists.contains(&collapse_key);

        card_frame(ui, &p, p.border_accent, |ui| {
            ui.horizontal(|ui| {
                if chevron_toggle_button(ui, &p, !is_collapsed).clicked() {
                    if is_collapsed {
                        self.collapsed_playlists.remove(&collapse_key);
                    } else {
                        self.collapsed_playlists.insert(collapse_key.clone());
                    }
                }
                colored_badge(ui, &p, "PLAYLIST", p.accent);
                ui.label(
                    RichText::new(truncate_middle(&pl_title, 48))
                        .size(14.5)
                        .strong()
                        .color(p.text),
                )
                .on_hover_text(&pl_title);
                pill_badge(ui, &p, &format!("{} queued", entries.len()), true);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if compact_danger_button(ui, &p, "Remove Playlist").clicked() {
                        let removed = self.state.remove_playlist_from_queue(playlist_id);
                        self.toast(format!("Removed {removed} queued playlist item(s)."));
                    }
                    if compact_accent_outline_button(ui, &p, "Start Playlist").clicked() {
                        self.state.start_playlist_queue(playlist_id);
                        self.toast(format!("Started playlist: {pl_title}"));
                    }
                });
            });

            if !pl_format.is_empty() {
                ui.add_space(3.0);
                let dir_lbl = if pl_dir.is_empty() {
                    "Current folder"
                } else {
                    pl_dir.as_str()
                };
                ui.label(
                    RichText::new(format!("{pl_format} · {}", truncate_middle(dir_lbl, 56)))
                        .size(10.5)
                        .color(p.muted),
                );
            }

            if is_collapsed {
                return;
            }

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(5.0);

            for (global_idx, item) in entries {
                let is_editing = self.editing_queue_id.as_deref() == Some(item.id.as_str());
                let row_border = if is_editing { p.border_accent } else { p.border };
                Frame::new()
                    .fill(p.input_bg)
                    .stroke(Stroke::new(1.0_f32, row_border))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(9, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let badge_num = item.playlist_index.unwrap_or(*global_idx + 1);
                            step_badge(ui, &p, &format!("#{badge_num}"));
                            ui.label(
                                RichText::new(truncate_middle(&item.title, 54))
                                    .size(12.0)
                                    .strong()
                                    .color(p.text),
                            )
                            .on_hover_text(&item.title);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if compact_danger_button(ui, &p, "Remove").clicked() {
                                    if is_editing {
                                        self.editing_queue_id = None;
                                    }
                                    self.state.remove_from_queue(&item.id);
                                }
                                ui.add_enabled_ui(*global_idx + 1 < total_queue_len, |ui| {
                                    if quiet_button(ui, &p, "Down").clicked() {
                                        self.state.move_queue_item(&item.id, 1);
                                    }
                                });
                                ui.add_enabled_ui(*global_idx > 0, |ui| {
                                    if quiet_button(ui, &p, "Up").clicked() {
                                        self.state.move_queue_item(&item.id, -1);
                                    }
                                });
                                if compact_secondary_button(
                                    ui,
                                    &p,
                                    if is_editing { "Close" } else { "Edit" },
                                )
                                .clicked()
                                {
                                    self.begin_edit_queue_item(item);
                                }
                                if compact_accent_outline_button(ui, &p, "Start Now").clicked() {
                                    if is_editing {
                                        self.editing_queue_id = None;
                                    }
                                    match self.state.start_queued_now(&item.id) {
                                        Ok(_) => self.toast("Started queued item."),
                                        Err((_, e)) => self.toast(e),
                                    }
                                }
                            });
                        });

                        if is_editing {
                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(6.0);
                            self.render_queue_item_editor(ui, &item.id);
                        }
                    });
                ui.add_space(4.0);
            }
        });
    }

    fn render_queue_item_editor(&mut self, ui: &mut egui::Ui, item_id: &str) {
        let p = self.palette;

        ui.label(RichText::new("Link URL").size(11.5).strong().color(p.text));
        styled_text_input(
            ui,
            &p,
            &mut self.queue_edit_urls,
            "https://…",
            false,
        );

        ui.add_space(8.0);
        let col_w = ((ui.available_width() - 24.0) / 3.0).max(150.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;

            // Download Mode
            ui.vertical(|ui| {
                ui.set_width(col_w);
                ui.label(RichText::new("Download mode").size(11.5).strong());
                egui::ComboBox::from_id_salt(format!("qe_mode_{item_id}"))
                    .width(col_w)
                    .selected_text(match self.queue_edit_settings.download_mode.as_str() {
                        "audio-only" => "Audio only",
                        "video-only" => "Video only",
                        _ => "Video + audio",
                    })
                    .show_ui(ui, |ui| {
                        for (val, lbl) in [
                            ("video-audio", "Video + audio"),
                            ("audio-only", "Audio only"),
                            ("video-only", "Video only"),
                        ] {
                            ui.selectable_value(
                                &mut self.queue_edit_settings.download_mode,
                                val.to_string(),
                                lbl,
                            );
                        }
                    });
            });

            if self.queue_edit_settings.download_mode == "audio-only" {
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.label(RichText::new("Audio format").size(11.5).strong());
                    egui::ComboBox::from_id_salt(format!("qe_afmt_{item_id}"))
                        .width(col_w)
                        .selected_text(audio_format_label(&self.queue_edit_settings.audio_format))
                        .show_ui(ui, |ui| {
                            for (val, lbl) in AUDIO_FORMATS {
                                ui.selectable_value(
                                    &mut self.queue_edit_settings.audio_format,
                                    (*val).to_string(),
                                    *lbl,
                                );
                            }
                        });
                });
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.label(RichText::new("Audio quality").size(11.5).strong());
                    let lossless = self.queue_edit_settings.is_lossless_audio();
                    ui.add_enabled_ui(!lossless, |ui| {
                        egui::ComboBox::from_id_salt(format!("qe_aq_{item_id}"))
                            .width(col_w)
                            .selected_text(audio_quality_label(
                                &self.queue_edit_settings.audio_quality,
                            ))
                            .show_ui(ui, |ui| {
                                for (val, lbl) in AUDIO_QUALITIES {
                                    ui.selectable_value(
                                        &mut self.queue_edit_settings.audio_quality,
                                        (*val).to_string(),
                                        *lbl,
                                    );
                                }
                            });
                    });
                });
            } else {
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.label(RichText::new("Resolution").size(11.5).strong());
                    egui::ComboBox::from_id_salt(format!("qe_res_{item_id}"))
                        .width(col_w)
                        .selected_text(resolution_label(&self.queue_edit_settings.resolution))
                        .show_ui(ui, |ui| {
                            for (val, lbl) in RESOLUTIONS {
                                ui.selectable_value(
                                    &mut self.queue_edit_settings.resolution,
                                    (*val).to_string(),
                                    *lbl,
                                );
                            }
                        });
                });
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.label(RichText::new("Container").size(11.5).strong());
                    egui::ComboBox::from_id_salt(format!("qe_cont_{item_id}"))
                        .width(col_w)
                        .selected_text(container_label(&self.queue_edit_settings.video_container))
                        .show_ui(ui, |ui| {
                            for (val, lbl) in CONTAINERS {
                                ui.selectable_value(
                                    &mut self.queue_edit_settings.video_container,
                                    (*val).to_string(),
                                    *lbl,
                                );
                            }
                        });
                });
            }
        });

        ui.add_space(8.0);
        // Folder + Template row
        let half_w = ((ui.available_width() - 14.0) * 0.5).max(160.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            ui.vertical(|ui| {
                ui.set_width(half_w);
                ui.label(RichText::new("Download folder").size(11.5).strong());
                ui.horizontal(|ui| {
                    let iw = (half_w - 86.0).max(100.0);
                    ui.allocate_ui(Vec2::new(iw, 28.0), |ui| {
                        styled_text_input(
                            ui,
                            &p,
                            &mut self.queue_edit_settings.directory,
                            "Current folder",
                            false,
                        );
                    });
                    if compact_secondary_button(ui, &p, "Browse…").clicked() {
                        self.pick_queue_folder_async(
                            item_id.to_string(),
                            &self.queue_edit_settings.directory,
                        );
                    }
                });
            });
            ui.vertical(|ui| {
                ui.set_width(half_w);
                ui.label(RichText::new("Filename template").size(11.5).strong());
                styled_text_input(
                    ui,
                    &p,
                    &mut self.queue_edit_settings.output_template,
                    "%(title)s [%(id)s].%(ext)s",
                    false,
                );
            });
        });

        ui.add_space(8.0);
        // Clip + Cookies + Playlist row
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.vertical(|ui| {
                ui.set_width(col_w);
                ui.label(RichText::new("Clip Start / End").size(11.5).strong());
                let cw = (col_w - 16.0) * 0.5;
                ui.horizontal(|ui| {
                    ui.allocate_ui(Vec2::new(cw, 28.0), |ui| {
                        styled_text_input(
                            ui,
                            &p,
                            &mut self.queue_edit_settings.clip_start,
                            "00:00",
                            false,
                        );
                    });
                    ui.label("-");
                    ui.allocate_ui(Vec2::new(cw, 28.0), |ui| {
                        styled_text_input(
                            ui,
                            &p,
                            &mut self.queue_edit_settings.clip_end,
                            "end",
                            false,
                        );
                    });
                });
            });
            ui.vertical(|ui| {
                ui.set_width(col_w);
                ui.label(RichText::new("Cookies browser").size(11.5).strong());
                egui::ComboBox::from_id_salt(format!("qe_cook_{item_id}"))
                    .width(col_w)
                    .selected_text(cookies_label(&self.queue_edit_settings.cookies_browser))
                    .show_ui(ui, |ui| {
                        for (val, lbl) in COOKIE_BROWSERS {
                            ui.selectable_value(
                                &mut self.queue_edit_settings.cookies_browser,
                                (*val).to_string(),
                                *lbl,
                            );
                        }
                    });
            });
            ui.vertical(|ui| {
                ui.set_width(col_w);
                ui.label(RichText::new("Playlist mode").size(11.5).strong());
                egui::ComboBox::from_id_salt(format!("qe_pl_{item_id}"))
                    .width(col_w)
                    .selected_text(match self.queue_edit_settings.playlist_mode.as_str() {
                        "yes-playlist" => "Entire playlist",
                        "default" => "Let yt-dlp decide",
                        _ => "Single video only",
                    })
                    .show_ui(ui, |ui| {
                        for (val, lbl) in [
                            ("no-playlist", "Single video only"),
                            ("yes-playlist", "Entire playlist"),
                            ("default", "Let yt-dlp decide"),
                        ] {
                            ui.selectable_value(
                                &mut self.queue_edit_settings.playlist_mode,
                                val.to_string(),
                                lbl,
                            );
                        }
                    });
            });
        });

        ui.add_space(8.0);
        // Checkboxes row
        let is_audio = self.queue_edit_settings.download_mode == "audio-only";
        let is_mp4 = !is_audio && self.queue_edit_settings.video_container == "mp4";
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            ui.checkbox(&mut self.queue_edit_settings.thumbnail, "Thumbnail");
            ui.checkbox(&mut self.queue_edit_settings.metadata, "Metadata");
            ui.checkbox(&mut self.queue_edit_settings.chapters, "Chapters");
            ui.add_enabled_ui(!is_audio, |ui| {
                ui.checkbox(&mut self.queue_edit_settings.subtitles, "Subtitles");
            });
            ui.checkbox(&mut self.queue_edit_settings.sponsorblock, "SponsorBlock");
            ui.add_enabled_ui(is_mp4, |ui| {
                ui.checkbox(&mut self.queue_edit_settings.compatible, "H.264+AAC MP4");
            });
        });

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if primary_button(ui, &p, "Save Changes", None).clicked() {
                self.save_edit_queue_item(item_id);
            }
            if secondary_button(ui, &p, "Cancel").clicked() {
                self.editing_queue_id = None;
            }
        });
    }
}

// =========================================================================
// TAB 4: APP SETTINGS (THEMES, FONT, SCALE, CUSTOM CONCURRENCY)
// =========================================================================

impl StudioApp {
    fn render_settings_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = self.palette;
        let mut settings_changed = false;

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new("PERSONALIZE").size(10.0).strong().color(p.accent));
                ui.label(RichText::new("App Settings").size(25.0).strong().color(p.text));
                ui.label(
                    RichText::new("Customize themes, typography, UI scaling, spacing, and download/processing concurrency.")
                        .size(12.0)
                        .color(p.muted),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if secondary_button(ui, &p, "Reset to Defaults").clicked() {
                    self.app_settings = AppSettings::default();
                    settings_changed = true;
                    self.toast("App settings restored to defaults.");
                }
            });
        });

        ui.add_space(14.0);

        // SETTINGS SYNC MODE CARD (Synced vs Separate between Desktop .exe and Chrome/Edge Extension)
        card_frame(ui, &p, p.border_accent, |ui| {
            let sync_badge = if self.sync_settings {
                ("Synced", true)
            } else {
                ("Separate", false)
            };
            section_heading(
                ui,
                &p,
                Some("00"),
                "Desktop App & Extension Settings Sync",
                Some(sync_badge),
            );
            ui.label(
                RichText::new("Choose whether the desktop .exe app and the Chrome/Edge extension share the exact same settings or maintain two independent profiles. Both always save automatically on close.")
                    .size(11.5)
                    .color(p.muted),
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if preset_button(
                    ui,
                    &p,
                    "Synced Settings (Same exact settings for App & Extension)",
                    self.sync_settings,
                )
                .clicked()
                    && !self.sync_settings
                {
                    self.sync_settings = true;
                    self.persist_now();
                    self.persist_app_settings_now();
                    if let Err(e) = self.state.set_sync_mode(true) {
                        self.toast(e);
                    } else {
                        self.seen_sync_mode_rev = self.state.snapshot().sync_mode_rev;
                        self.toast("Settings are now synced between Desktop App and Extension.");
                    }
                }
                if preset_button(
                    ui,
                    &p,
                    "Separate Settings (Independent App vs Extension profiles)",
                    !self.sync_settings,
                )
                .clicked()
                    && self.sync_settings
                {
                    self.sync_settings = false;
                    self.persist_now();
                    self.persist_app_settings_now();
                    if let Err(e) = self.state.set_sync_mode(false) {
                        self.toast(e);
                    } else {
                        self.seen_sync_mode_rev = self.state.snapshot().sync_mode_rev;
                        self.toast("Desktop App and Extension now use two separate settings profiles.");
                    }
                }
            });
        });

        ui.add_space(14.0);

        // THEME SELECTOR CARD
        card_frame(ui, &p, p.border, |ui| {
            section_heading(ui, &p, Some("01"), "Theme", Some((p.name, true)));
            ui.label(
                RichText::new("Choose a color palette. Changes apply instantly and are saved automatically.")
                    .size(11.5)
                    .color(p.muted),
            );
            ui.add_space(8.0);

            let avail = ui.available_width();
            let cols = if avail >= 900.0 {
                5
            } else if avail >= 600.0 {
                3
            } else {
                2
            };
            let card_w = ((avail - (cols - 1) as f32 * 10.0) / cols as f32).max(150.0);

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);
                for th in ALL_THEMES {
                    let selected = self.app_settings.theme == th.id;
                    let resp = theme_swatch_card(ui, &p, th, card_w, selected);
                    if resp.clicked() && !selected {
                        self.app_settings.theme = th.id.to_string();
                        settings_changed = true;
                    }
                }
            });
        });

        ui.add_space(14.0);

        let avail = ui.available_width();
        let two_col = avail >= 820.0;
        let col_w = if two_col { (avail - 18.0) * 0.5 } else { avail };

        let render_display_card = |app: &mut Self, ui: &mut egui::Ui, changed: &mut bool| {
            let p = app.palette;
            card_frame(ui, &p, p.border, |ui| {
                section_heading(ui, &p, Some("02"), "Typography & UI Scale", None);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Font size").size(12.5).strong().color(p.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        pill_badge(
                            ui,
                            &p,
                            &format!("{:.1} px", app.app_settings.font_size),
                            true,
                        );
                    });
                });
                if ui
                    .add(
                        egui::Slider::new(&mut app.app_settings.font_size, 10.5..=18.0)
                            .step_by(0.5)
                            .show_value(false),
                    )
                    .changed()
                {
                    *changed = true;
                }
                ui.horizontal_wrapped(|ui| {
                    for (lbl, sz) in [
                        ("Small", 11.5),
                        ("Default", 13.0),
                        ("Large", 15.0),
                        ("XL", 17.0),
                    ] {
                        let active = (app.app_settings.font_size - sz).abs() < 0.1;
                        if preset_button(ui, &p, lbl, active).clicked() {
                            app.app_settings.font_size = sz;
                            *changed = true;
                        }
                    }
                });

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("UI scale (zoom)")
                            .size(12.5)
                            .strong()
                            .color(p.text),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        pill_badge(
                            ui,
                            &p,
                            &format!("{}%", (app.app_settings.ui_scale * 100.0).round() as i32),
                            true,
                        );
                    });
                });
                if ui
                    .add(
                        egui::Slider::new(&mut app.app_settings.ui_scale, 0.85..=1.50)
                            .step_by(0.05)
                            .show_value(false),
                    )
                    .changed()
                {
                    *changed = true;
                }
                ui.horizontal_wrapped(|ui| {
                    for (lbl, sc) in [
                        ("90%", 0.90),
                        ("100%", 1.0),
                        ("115%", 1.15),
                        ("130%", 1.30),
                    ] {
                        let active = (app.app_settings.ui_scale - sc).abs() < 0.02;
                        if preset_button(ui, &p, lbl, active).clicked() {
                            app.app_settings.ui_scale = sc;
                            *changed = true;
                        }
                    }
                });

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);

                ui.label(
                    RichText::new("Layout spacing")
                        .size(12.5)
                        .strong()
                        .color(p.text),
                );
                ui.horizontal_wrapped(|ui| {
                    for (id, lbl) in [
                        ("compact", "Compact"),
                        ("comfortable", "Comfortable"),
                        ("spacious", "Spacious"),
                    ] {
                        let active = app.app_settings.density == id;
                        if preset_button(ui, &p, lbl, active).clicked() {
                            app.app_settings.density = id.to_string();
                            *changed = true;
                        }
                    }
                });
            });
        };

        let render_behavior_card = |app: &mut Self, ui: &mut egui::Ui, changed: &mut bool| {
            let p = app.palette;
            card_frame(ui, &p, p.border, |ui| {
                section_heading(ui, &p, Some("03"), "Downloads & Queue Behavior", None);

                // Custom Max Concurrent Downloads (1..=32)
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Max concurrent downloads")
                            .size(12.5)
                            .strong()
                            .color(p.text),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        pill_badge(
                            ui,
                            &p,
                            &format!("{} downloading", app.app_settings.max_concurrent),
                            true,
                        );
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    for n in [1usize, 2, 3, 4, 8] {
                        let active = app.app_settings.max_concurrent == n;
                        if preset_button(ui, &p, &format!("{n}"), active).clicked() {
                            app.app_settings.max_concurrent = n;
                            *changed = true;
                        }
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new("Custom:").size(11.0).color(p.muted));
                    if number_stepper(ui, &p, &mut app.app_settings.max_concurrent, 1..=32) {
                        *changed = true;
                    }
                });
                ui.label(
                    RichText::new("Maximum active media transfers running at the same time (1–32).")
                        .size(10.5)
                        .color(p.muted),
                );

                ui.add_space(10.0);

                // Custom Max Concurrent Processing / FFmpeg (1..=16)
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Max concurrent processing (FFmpeg)")
                            .size(12.5)
                            .strong()
                            .color(p.text),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        pill_badge(
                            ui,
                            &p,
                            &format!("{} processing", app.app_settings.max_concurrent_processing),
                            true,
                        );
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    for n in [1usize, 2, 3, 4] {
                        let active = app.app_settings.max_concurrent_processing == n;
                        if preset_button(ui, &p, &format!("{n}"), active).clicked() {
                            app.app_settings.max_concurrent_processing = n;
                            *changed = true;
                        }
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new("Custom:").size(11.0).color(p.muted));
                    if number_stepper(
                        ui,
                        &p,
                        &mut app.app_settings.max_concurrent_processing,
                        1..=16,
                    ) {
                        *changed = true;
                    }
                });
                ui.label(
                    RichText::new("Limits how many FFmpeg merge/convert jobs run at once before holding new queue launches (1–16).")
                        .size(10.5)
                        .color(p.muted),
                );

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);

                if wrapped_checkbox(
                    ui,
                    &mut app.app_settings.auto_switch_to_active,
                    "Switch to Active Downloads tab automatically when starting a download",
                ) {
                    *changed = true;
                }
                ui.add_space(4.0);
                if wrapped_checkbox(
                    ui,
                    &mut app.app_settings.keep_running_in_background,
                    "Finish active downloads invisibly in the background when closing the window",
                ) {
                    *changed = true;
                }
            });
        };

        if two_col {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 18.0;
                ui.allocate_ui_with_layout(
                    Vec2::new(col_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(col_w);
                        render_display_card(self, ui, &mut settings_changed);
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(col_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(col_w);
                        render_behavior_card(self, ui, &mut settings_changed);
                    },
                );
            });
        } else {
            render_display_card(self, ui, &mut settings_changed);
            ui.add_space(14.0);
            render_behavior_card(self, ui, &mut settings_changed);
        }

        if settings_changed {
            self.mark_app_settings_dirty(ctx);
        }
    }
}

// =========================================================================
// TAB 5: SETUP & EXTENSION
// =========================================================================

impl StudioApp {
    fn render_setup_tab(&mut self, ui: &mut egui::Ui) {
        let p = self.palette;

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.label(
                RichText::new("ONCE YOU'RE CONNECTED, YOU'RE SET.")
                    .size(10.0)
                    .strong()
                    .color(p.accent),
            );
            ui.label(
                RichText::new("Native Rust Engine & Browser Extension")
                    .size(25.0)
                    .strong()
                    .color(p.text),
            );
            ui.label(
                RichText::new("Zero browser window needed for the desktop app. One-click setup for Chrome & Edge.")
                    .size(12.0)
                    .color(p.muted),
            );
        });

        ui.add_space(14.0);

        let avail = ui.available_width();
        let gap = 18.0;
        let two_col = avail >= 840.0;
        let col_w = if two_col { (avail - gap) * 0.5 } else { avail };

        let render_col1 = |app: &mut Self, ui: &mut egui::Ui| {
            let p = app.palette;
            card_frame(ui, &p, p.border, |ui| {
                section_heading(
                    ui,
                    &p,
                    Some("01"),
                    "Detected tools & local API",
                    Some(("NATIVE RUST", true)),
                );

                ui.label(
                    RichText::new(
                        "yt-dlp Studio runs directly as a native binary with an embedded authenticated HTTP helper for the browser extension.",
                    )
                    .size(11.5)
                    .color(p.muted),
                );
                ui.add_space(10.0);

                tool_row(
                    ui,
                    &p,
                    "yt-dlp",
                    app.tools.ytdlp.as_ref().map(|t| t.display_label.as_str()),
                );
                tool_row(
                    ui,
                    &p,
                    "FFmpeg",
                    app.tools.ffmpeg.as_ref().and_then(|x| x.to_str()),
                );
                tool_row(
                    ui,
                    &p,
                    "ffprobe",
                    app.tools.ffprobe.as_ref().and_then(|x| x.to_str()),
                );
                tool_row(
                    ui,
                    &p,
                    "Deno",
                    app.tools.deno.as_ref().and_then(|x| x.to_str()),
                );

                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    if secondary_button(ui, &p, "Refresh tools").clicked() {
                        app.tools = detect_tools(&app.state.root);
                        app.ext_status =
                            extension_reg::check_status(&app.state.root, &app.state.data_dir);
                        app.toast("Tool status refreshed.");
                    }
                    let dl_script = app.state.root.join("tools").join("download-tools.cmd");
                    if dl_script.is_file() {
                        if primary_button(ui, &p, "Download / update tools", None).clicked() {
                            match std::process::Command::new("cmd")
                                .args(["/C", "start", "", &dl_script.to_string_lossy()])
                                .spawn()
                            {
                                Ok(_) => app.toast("Opened tools\\download-tools.cmd."),
                                Err(e) => app.toast(format!("Could not launch downloader: {e}")),
                            }
                        }
                    }
                });

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);

                ui.label(
                    RichText::new("Local API Connection Key (manual extension fallback)")
                        .size(12.0)
                        .strong()
                        .color(p.text),
                );
                ui.label(
                    RichText::new(format!(
                        "Listening on http://127.0.0.1:{} · {}",
                        app.state.port,
                        truncate_middle(
                            &config::connection_file(&app.state.data_dir).to_string_lossy(),
                            56
                        )
                    ))
                    .size(10.5)
                    .color(p.muted),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let display = if app.show_token {
                        app.state.token.clone()
                    } else {
                        "*".repeat(app.state.token.len().min(32))
                    };
                    Frame::new()
                        .fill(p.input_bg)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(10, 7))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(display)
                                    .font(FontId::monospace(11.0))
                                    .color(p.text),
                            );
                        });
                    if quiet_button(ui, &p, if app.show_token { "Hide" } else { "Show" }).clicked()
                    {
                        app.show_token = !app.show_token;
                    }
                    if secondary_button(ui, &p, "Copy key").clicked() {
                        let tok = app.state.token.clone();
                        app.copy_to_clipboard(
                            &tok,
                            "Connection key copied. Paste it into the extension if needed.",
                        );
                    }
                });
            });
        };

        let render_col2 = |app: &mut Self, ui: &mut egui::Ui| {
            let p = app.palette;
            card_frame(ui, &p, p.border, |ui| {
                let connected =
                    app.ext_status.chrome_registered || app.ext_status.edge_registered;
                section_heading(
                    ui,
                    &p,
                    Some("02"),
                    "Chrome & Edge extension",
                    Some((if connected { "CONNECTED" } else { "OPTIONAL" }, connected)),
                );

                ui.label(
                    RichText::new(
                        "Connect the browser extension via Chrome/Edge Native Messaging so clicking the extension starts background downloads automatically.",
                    )
                    .size(11.5)
                    .color(p.muted),
                );
                ui.add_space(10.0);

                ui.horizontal(|ui| {
                    icons::status_dot(
                        ui,
                        4.0,
                        if app.ext_status.chrome_registered {
                            p.success
                        } else {
                            p.amber
                        },
                        app.ext_status.chrome_registered,
                    );
                    ui.label(RichText::new("Chrome:").size(11.5).color(p.muted));
                    ui.label(
                        RichText::new(if app.ext_status.chrome_registered {
                            "Connected"
                        } else {
                            "Not connected"
                        })
                        .size(11.5)
                        .strong()
                        .color(if app.ext_status.chrome_registered {
                            p.success
                        } else {
                            p.amber
                        }),
                    );
                });
                ui.horizontal(|ui| {
                    icons::status_dot(
                        ui,
                        4.0,
                        if app.ext_status.edge_registered {
                            p.success
                        } else {
                            p.amber
                        },
                        app.ext_status.edge_registered,
                    );
                    ui.label(RichText::new("Edge:").size(11.5).color(p.muted));
                    ui.label(
                        RichText::new(if app.ext_status.edge_registered {
                            "Connected"
                        } else {
                            "Not connected"
                        })
                        .size(11.5)
                        .strong()
                        .color(if app.ext_status.edge_registered {
                            p.success
                        } else {
                            p.amber
                        }),
                    );
                });

                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("Extension ID: {}", app.ext_status.extension_id))
                        .font(FontId::monospace(10.5))
                        .color(p.muted),
                );
                let host_str = app.ext_status.host_exe_path.to_string_lossy();
                ui.label(
                    RichText::new(format!(
                        "Native host: {} ({})",
                        truncate_middle(&host_str, 46),
                        if app.ext_status.host_exe_exists {
                            "ready"
                        } else {
                            "missing"
                        }
                    ))
                    .font(FontId::monospace(10.0))
                    .color(if app.ext_status.host_exe_exists {
                        p.muted
                    } else {
                        p.danger
                    }),
                )
                .on_hover_text(host_str.as_ref());

                ui.add_space(10.0);
                // One-click Add to Chrome / Add to Edge buttons
                ui.label(
                    RichText::new("Add extension to your browser")
                        .size(12.0)
                        .strong()
                        .color(p.text),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if primary_button(ui, &p, "Add to Chrome", None).clicked() {
                        match extension_reg::add_extension_to_browser(
                            &app.state.root,
                            &app.state.data_dir,
                            BrowserKind::Chrome,
                        ) {
                            Ok((ext_dir, msg)) => {
                                app.ext_status = extension_reg::check_status(
                                    &app.state.root,
                                    &app.state.data_dir,
                                );
                                let _ = arboard::Clipboard::new()
                                    .and_then(|mut cb| cb.set_text(ext_dir.to_string_lossy().into_owned()));
                                app.toast(msg);
                            }
                            Err(err) => app.toast(err),
                        }
                    }
                    if primary_button(ui, &p, "Add to Edge", None).clicked() {
                        match extension_reg::add_extension_to_browser(
                            &app.state.root,
                            &app.state.data_dir,
                            BrowserKind::Edge,
                        ) {
                            Ok((ext_dir, msg)) => {
                                app.ext_status = extension_reg::check_status(
                                    &app.state.root,
                                    &app.state.data_dir,
                                );
                                let _ = arboard::Clipboard::new()
                                    .and_then(|mut cb| cb.set_text(ext_dir.to_string_lossy().into_owned()));
                                app.toast(msg);
                            }
                            Err(err) => app.toast(err),
                        }
                    }
                    if secondary_button(ui, &p, "Open Extension Folder").clicked() {
                        match extension_reg::extract_extension_bundle(
                            &app.state.root,
                            &app.state.data_dir,
                        ) {
                            Ok(dir) => {
                                let _ = open::that(&dir);
                                app.toast(format!("Opened {}", dir.display()));
                            }
                            Err(err) => app.toast(err),
                        }
                    }
                });

                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if secondary_button(ui, &p, "Connect Native Host").clicked() {
                        match extension_reg::connect_extension(&app.state.root, &app.state.data_dir)
                        {
                            Ok(msg) => {
                                app.ext_status = extension_reg::check_status(
                                    &app.state.root,
                                    &app.state.data_dir,
                                );
                                app.toast(msg);
                            }
                            Err(err) => app.toast(err),
                        }
                    }
                    if secondary_button(ui, &p, "Disconnect").clicked() {
                        match extension_reg::disconnect_extension(&app.state.data_dir) {
                            Ok(msg) => {
                                app.ext_status = extension_reg::check_status(
                                    &app.state.root,
                                    &app.state.data_dir,
                                );
                                app.toast(msg);
                            }
                            Err(err) => app.toast(err),
                        }
                    }
                    if secondary_button(ui, &p, "Export .zip").clicked() {
                        app.export_extension_async();
                    }
                });

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(RichText::new("Quick setup:").size(12.0).strong());
                for step in [
                    "1. Click Add to Chrome or Add to Edge above (auto-extracts, connects native host, and copies the folder path).",
                    "2. In the browser tab that opens, turn on Developer mode.",
                    "3. Click Load unpacked, paste the copied folder path (Ctrl+V), and select the folder.",
                ] {
                    ui.label(RichText::new(step).size(11.0).color(p.muted));
                }
            });
        };

        if two_col {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.allocate_ui_with_layout(
                    Vec2::new(col_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(col_w);
                        render_col1(self, ui);
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(col_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(col_w);
                        render_col2(self, ui);
                    },
                );
            });
        } else {
            render_col1(self, ui);
            ui.add_space(14.0);
            render_col2(self, ui);
        }
    }
}

// =========================================================================
// REUSABLE THEMED UI PRIMITIVES
// =========================================================================

const RESOLUTIONS: &[(&str, &str)] = &[
    ("best", "Best available"),
    ("2160", "2160p · 4K"),
    ("1440", "1440p · QHD"),
    ("1080", "1080p · Full HD"),
    ("720", "720p · HD"),
    ("480", "480p"),
    ("360", "360p"),
];

const CONTAINERS: &[(&str, &str)] = &[
    ("default", "Automatic"),
    ("mp4", "MP4"),
    ("mkv", "MKV"),
    ("webm", "WebM"),
];

const AUDIO_FORMATS: &[(&str, &str)] = &[
    ("mp3", "MP3"),
    ("m4a", "M4A"),
    ("opus", "Opus"),
    ("flac", "FLAC"),
    ("wav", "WAV"),
    ("aac", "AAC"),
    ("vorbis", "Vorbis"),
    ("alac", "ALAC"),
    ("best", "Keep best audio format"),
];

const AUDIO_QUALITIES: &[(&str, &str)] = &[
    ("default", "Default"),
    ("0", "Best variable bitrate"),
    ("320K", "320 kbps"),
    ("192K", "192 kbps"),
    ("128K", "128 kbps"),
];

const COOKIE_BROWSERS: &[(&str, &str)] = &[
    ("none", "No browser cookies"),
    ("chrome", "Google Chrome"),
    ("edge", "Microsoft Edge"),
    ("firefox", "Mozilla Firefox"),
    ("brave", "Brave"),
];

fn status_color(p: &ThemePalette, status: JobStatus) -> Color32 {
    match status {
        JobStatus::Finished => p.success,
        JobStatus::Postprocessing => p.blue,
        JobStatus::Error => p.danger,
        JobStatus::Cancelled | JobStatus::Cancelling => p.amber,
        _ => p.accent,
    }
}

fn truncate_middle(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars || max_chars < 10 {
        return s.to_string();
    }
    let left = (max_chars - 3) / 2;
    let right = max_chars - 3 - left;
    let head: String = chars[..left].iter().collect();
    let tail: String = chars[chars.len() - right..].iter().collect();
    format!("{head}...{tail}")
}

fn wrapped_checkbox(ui: &mut egui::Ui, value: &mut bool, text: &str) -> bool {
    let mut changed = false;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if ui.checkbox(value, "").changed() {
            changed = true;
        }
        let lbl = ui
            .add(egui::Label::new(text).wrap().selectable(false))
            .interact(Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if lbl.clicked() {
            *value = !*value;
            changed = true;
        }
    });
    changed
}

fn number_stepper(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    value: &mut usize,
    range: std::ops::RangeInclusive<usize>,
) -> bool {
    let min = *range.start();
    let max = *range.end();
    let mut changed = false;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.add_enabled_ui(*value > min, |ui| {
            let btn = egui::Button::new(RichText::new("-").size(13.0).strong().color(p.text))
                .fill(p.secondary_bg)
                .stroke(Stroke::new(1.0_f32, p.secondary_border))
                .corner_radius(CornerRadius::same(6))
                .min_size(Vec2::new(26.0, 26.0));
            if ui.add(btn).clicked() {
                *value = value.saturating_sub(1).max(min);
                changed = true;
            }
        });

        let dv = egui::DragValue::new(value)
            .range(min..=max)
            .speed(0.15)
            .min_decimals(0)
            .max_decimals(0);
        if ui.add_sized(Vec2::new(42.0, 26.0), dv).changed() {
            *value = (*value).clamp(min, max);
            changed = true;
        }

        ui.add_enabled_ui(*value < max, |ui| {
            let btn = egui::Button::new(RichText::new("+").size(13.0).strong().color(p.text))
                .fill(p.secondary_bg)
                .stroke(Stroke::new(1.0_f32, p.secondary_border))
                .corner_radius(CornerRadius::same(6))
                .min_size(Vec2::new(26.0, 26.0));
            if ui.add(btn).clicked() {
                *value = (*value + 1).min(max);
                changed = true;
            }
        });
    });

    changed
}

fn card_frame(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    border: Color32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(13))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
}

fn step_badge(ui: &mut egui::Ui, p: &ThemePalette, num: &str) {
    Frame::new()
        .fill(p.accent_bg)
        .stroke(Stroke::new(1.0_f32, p.border_accent))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(7, 4))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(num)
                        .font(FontId::monospace(10.5))
                        .strong()
                        .color(p.accent),
                )
                .selectable(false),
            );
        });
}

fn pill_badge(ui: &mut egui::Ui, p: &ThemePalette, text: &str, accent: bool) {
    let (bg, border, fg) = if accent {
        (
            p.accent_bg,
            Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 80),
            p.accent,
        )
    } else {
        (p.surface_raised, p.border, p.muted)
    };
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(RichText::new(text).size(10.0).strong().color(fg))
                    .selectable(false),
            );
        });
}

fn live_preview_badge(ui: &mut egui::Ui, p: &ThemePalette) {
    Frame::new()
        .fill(p.accent_bg)
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 80),
        ))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                icons::status_dot(ui, 3.0, p.accent, true);
                ui.add(
                    egui::Label::new(
                        RichText::new("LIVE PREVIEW")
                            .size(9.5)
                            .strong()
                            .color(p.accent),
                    )
                    .selectable(false),
                );
            });
        });
}

fn colored_badge(ui: &mut egui::Ui, p: &ThemePalette, text: &str, color: Color32) {
    Frame::new()
        .fill(p.surface_raised)
        .stroke(Stroke::new(1.0_f32, color.linear_multiply(0.6)))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(RichText::new(text).size(10.0).strong().color(color))
                    .selectable(false),
            );
        });
}

fn section_heading(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    step: Option<&str>,
    title: &str,
    badge: Option<(&str, bool)>,
) {
    ui.horizontal(|ui| {
        if let Some(s) = step {
            step_badge(ui, p, s);
        }
        ui.label(RichText::new(title).size(15.0).strong().color(p.text));
        if let Some((txt, accent)) = badge {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                pill_badge(ui, p, txt, accent);
            });
        }
    });
    ui.add_space(9.0);
}

/// Fully clickable single-surface navigation tab (never selects text on click).
fn nav_tab(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    icon: TabIcon,
    label: &str,
    badge_count: Option<usize>,
    active: bool,
) -> egui::Response {
    let font = FontId::proportional(13.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), p.text);
    let badge_galley = badge_count.map(|n| {
        ui.painter()
            .layout_no_wrap(format!("{n}"), FontId::proportional(10.0), p.accent_text)
    });

    let pad_x = 12.0;
    let icon_w = 15.0;
    let gap = 7.0;
    let badge_w = badge_galley
        .as_ref()
        .map(|g| g.size().x + 14.0 + 6.0)
        .unwrap_or(0.0);
    let total_w = pad_x * 2.0 + icon_w + gap + galley.size().x + badge_w;
    let total_h = 34.0;

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(total_w, total_h), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    let fg = if active {
        p.accent
    } else if resp.hovered() {
        p.text
    } else {
        p.muted
    };

    if resp.hovered() && !active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(7), p.surface_raised);
    } else if active {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(7),
            Color32::from_rgba_unmultiplied(
                p.accent.r(),
                p.accent.g(),
                p.accent.b(),
                if p.is_light { 24 } else { 16 },
            ),
        );
    }

    let cy = rect.center().y;
    let icon_cx = rect.left() + pad_x + icon_w * 0.5;
    icons::paint_tab_icon(ui.painter(), egui::pos2(icon_cx, cy), 14.0, fg, icon);

    let text_x = rect.left() + pad_x + icon_w + gap;
    ui.painter().text(
        egui::pos2(text_x, cy),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        fg,
    );

    if let Some(bg_galley) = badge_galley {
        let bx = text_x + galley.size().x + 7.0;
        let bw = bg_galley.size().x + 12.0;
        let bh = 17.0;
        let brect = egui::Rect::from_min_size(egui::pos2(bx, cy - bh * 0.5), Vec2::new(bw, bh));
        ui.painter().rect_filled(
            brect,
            CornerRadius::same(9),
            if active { p.accent } else { p.accent_bg },
        );
        ui.painter().text(
            brect.center(),
            egui::Align2::CENTER_CENTER,
            format!("{}", badge_count.unwrap()),
            FontId::proportional(10.0),
            if active { p.accent_text } else { p.accent },
        );
    }

    if active {
        ui.painter().line_segment(
            [
                egui::pos2(rect.left() + 6.0, rect.bottom() - 1.0),
                egui::pos2(rect.right() - 6.0, rect.bottom() - 1.0),
            ],
            Stroke::new(2.0_f32, p.accent),
        );
    }

    resp
}

fn primary_button(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    label: &str,
    width: Option<f32>,
) -> egui::Response {
    let mut btn =
        egui::Button::new(RichText::new(label).size(12.5).strong().color(p.accent_text))
            .fill(p.accent)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(8));
    if let Some(w) = width {
        btn = btn.min_size(Vec2::new(w, 35.0));
    } else {
        btn = btn.min_size(Vec2::new(0.0, 34.0));
    }
    ui.add(btn)
}

fn secondary_button(ui: &mut egui::Ui, p: &ThemePalette, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(12.0).strong().color(p.secondary_text))
            .fill(p.secondary_bg)
            .stroke(Stroke::new(1.0_f32, p.secondary_border))
            .corner_radius(CornerRadius::same(8))
            .min_size(Vec2::new(0.0, 34.0)),
    )
}

fn secondary_button_with_arrow(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    label: &str,
    show_arrow: bool,
) -> egui::Response {
    let desired_w = if show_arrow { 108.0 } else { 98.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(desired_w, 32.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let bg = if resp.hovered() {
        p.surface_raised
    } else {
        p.secondary_bg
    };
    let border = if resp.hovered() {
        p.border_hover
    } else {
        p.secondary_border
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(8),
        bg,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    let text_x = if show_arrow {
        rect.center().x - 8.0
    } else {
        rect.center().x
    };
    ui.painter().text(
        egui::pos2(text_x, rect.center().y),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.0),
        p.secondary_text,
    );
    if show_arrow {
        icons::paint_external_arrow(
            ui.painter(),
            egui::pos2(rect.right() - 16.0, rect.center().y),
            12.0,
            p.accent,
        );
    }
    resp
}

fn download_action_button(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    label: &str,
    width: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::click());
    let enabled = ui.is_enabled();
    let resp = if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    let alpha = if enabled { 1.0 } else { 0.45 };
    let bg = p.download_btn_bg.linear_multiply(alpha);
    let border = if resp.hovered() && enabled {
        p.accent
    } else {
        p.download_btn_border.linear_multiply(alpha)
    };
    let fg = p.download_btn_text.linear_multiply(alpha);

    ui.painter().rect(
        rect,
        CornerRadius::same(9),
        bg,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    ui.painter().text(
        egui::pos2(rect.center().x - 10.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::proportional(13.0),
        fg,
    );
    icons::paint_download_arrow(
        ui.painter(),
        egui::pos2(rect.right() - 20.0, rect.center().y),
        14.0,
        fg,
    );
    resp
}

fn queue_action_button(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    label: &str,
    width: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::click());
    let enabled = ui.is_enabled();
    let resp = if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    let alpha = if enabled { 1.0 } else { 0.45 };
    let bg = if resp.hovered() && enabled {
        p.surface_raised
    } else {
        p.secondary_bg
    }
    .linear_multiply(alpha);
    let border = if resp.hovered() && enabled {
        p.accent
    } else {
        p.secondary_border
    }
    .linear_multiply(alpha);
    let fg = p.secondary_text.linear_multiply(alpha);

    ui.painter().rect(
        rect,
        CornerRadius::same(9),
        bg,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    icons::paint_plus(
        ui.painter(),
        egui::pos2(rect.left() + 18.0, rect.center().y),
        13.0,
        p.accent.linear_multiply(alpha),
    );
    ui.painter().text(
        egui::pos2(rect.center().x + 8.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.5),
        fg,
    );
    resp
}

fn compact_secondary_button(ui: &mut egui::Ui, p: &ThemePalette, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(11.0).strong().color(p.secondary_text))
            .fill(p.secondary_bg)
            .stroke(Stroke::new(1.0_f32, p.secondary_border))
            .corner_radius(CornerRadius::same(6))
            .min_size(Vec2::new(0.0, 26.0)),
    )
}

fn compact_accent_outline_button(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    label: &str,
) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(11.0).strong().color(p.accent))
            .fill(p.accent_bg)
            .stroke(Stroke::new(1.0_f32, p.border_accent))
            .corner_radius(CornerRadius::same(6))
            .min_size(Vec2::new(0.0, 26.0)),
    )
}

fn compact_danger_button(ui: &mut egui::Ui, p: &ThemePalette, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(11.0).strong().color(p.danger))
            .fill(p.danger_bg)
            .stroke(Stroke::new(1.0_f32, p.danger_border))
            .corner_radius(CornerRadius::same(6))
            .min_size(Vec2::new(0.0, 26.0)),
    )
}

fn quiet_button(ui: &mut egui::Ui, p: &ThemePalette, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(11.5).color(p.muted))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(6)),
    )
}

fn chevron_toggle_button(ui: &mut egui::Ui, p: &ThemePalette, open: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), p.surface_raised);
    }
    let color = if hovered { p.accent } else { p.muted };
    icons::paint_chevron(ui.painter(), rect.center(), 4.5, color, open);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn link_button(ui: &mut egui::Ui, p: &ThemePalette, label: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(label).size(11.0).color(p.blue)).frame(false))
}

fn preset_button(ui: &mut egui::Ui, p: &ThemePalette, label: &str, active: bool) -> egui::Response {
    let (bg, border, fg) = if active {
        (p.accent_bg, p.accent, p.accent)
    } else {
        (p.surface_raised, p.border, p.muted)
    };
    ui.add(
        egui::Button::new(RichText::new(label).size(11.0).color(fg))
            .fill(bg)
            .stroke(Stroke::new(1.0_f32, border))
            .corner_radius(CornerRadius::same(6)),
    )
}

fn mode_card(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    width: f32,
    selected: bool,
    kind: u8,
    title: &str,
    subtitle: &str,
) -> egui::Response {
    let (bg, border, icon_col) = if selected {
        (p.accent_bg, p.accent, p.accent)
    } else {
        (p.input_bg, p.border, p.muted)
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 86.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let stroke = if resp.hovered() && !selected {
        Stroke::new(1.0_f32, p.border_hover)
    } else {
        Stroke::new(1.0_f32, border)
    };
    ui.painter()
        .rect(rect, CornerRadius::same(9), bg, stroke, StrokeKind::Inside);

    let pad = rect.shrink2(Vec2::new(11.0, 10.0));
    match kind {
        0 => icons::paint_video_audio(ui.painter(), pad.left_top(), 20.0, icon_col),
        1 => icons::paint_audio_only(ui.painter(), pad.left_top(), 20.0, icon_col),
        _ => icons::paint_video_only(ui.painter(), pad.left_top(), 20.0, icon_col),
    }
    ui.painter().text(
        egui::pos2(pad.left(), pad.top() + 28.0),
        egui::Align2::LEFT_TOP,
        title,
        FontId::proportional(12.5),
        p.text,
    );
    ui.painter().text(
        egui::pos2(pad.left(), pad.top() + 47.0),
        egui::Align2::LEFT_TOP,
        subtitle,
        FontId::proportional(10.0),
        p.muted,
    );
    resp
}

fn theme_swatch_card(
    ui: &mut egui::Ui,
    current: &ThemePalette,
    swatch: &ThemePalette,
    width: f32,
    selected: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 92.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let border = if selected {
        Stroke::new(2.0_f32, current.accent)
    } else if resp.hovered() {
        Stroke::new(1.0_f32, current.border_hover)
    } else {
        Stroke::new(1.0_f32, current.border)
    };
    ui.painter()
        .rect(rect, CornerRadius::same(10), swatch.surface, border, StrokeKind::Inside);

    let pad = rect.shrink(10.0);
    for (i, col) in [swatch.bg, swatch.surface_raised, swatch.accent, swatch.blue]
        .iter()
        .enumerate()
    {
        let c = egui::pos2(pad.left() + 8.0 + i as f32 * 18.0, pad.top() + 8.0);
        ui.painter()
            .circle(c, 6.5, *col, Stroke::new(1.0_f32, swatch.border));
    }
    if selected {
        icons::paint_check(
            ui.painter(),
            egui::pos2(pad.right() - 8.0, pad.top() + 8.0),
            12.0,
            swatch.accent,
        );
    }
    ui.painter().text(
        egui::pos2(pad.left(), pad.top() + 28.0),
        egui::Align2::LEFT_TOP,
        swatch.name,
        FontId::proportional(13.0),
        swatch.text,
    );
    ui.painter().text(
        egui::pos2(pad.left(), pad.top() + 48.0),
        egui::Align2::LEFT_TOP,
        truncate_middle(swatch.subtitle, 28),
        FontId::proportional(10.0),
        swatch.muted,
    );
    resp
}

fn styled_text_input(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    value: &mut String,
    hint: &str,
    invalid: bool,
) -> bool {
    let mut changed = false;
    Frame::new()
        .fill(p.input_bg)
        .stroke(Stroke::new(1.0_f32, if invalid { p.danger } else { p.border }))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(9, 6))
        .show(ui, |ui| {
            let te = egui::TextEdit::singleline(value)
                .hint_text(hint)
                .frame(false)
                .desired_width(f32::INFINITY);
            if ui.add(te).changed() {
                changed = true;
            }
        });
    changed
}

/// Smooth 60 FPS animated progress bar with sine-eased indeterminate pulse,
/// glossy shimmer sweep while downloading, and vibrant green glow when finished.
fn draw_progress_bar(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    width: f32,
    height: f32,
    fraction: f32,
    indeterminate: bool,
    running: bool,
    finished: bool,
    color: Color32,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width.max(40.0), height), Sense::hover());
    let radius = CornerRadius::same((height * 0.5).round() as u8);
    let painter = ui.painter();

    painter.rect_filled(rect, radius, p.progress_track);

    let time = ui.ctx().input(|i| i.time);

    if finished {
        // Vibrant green complete bar with soft highlight
        painter.rect_filled(rect, radius, p.success);
        let top_highlight = egui::Rect::from_min_max(
            rect.left_top(),
            egui::pos2(rect.right(), rect.top() + (height * 0.42).max(1.5)),
        );
        painter.rect_filled(
            top_highlight,
            radius,
            Color32::from_rgba_unmultiplied(255, 255, 255, 45),
        );
        return;
    }

    if indeterminate {
        // Smooth cosine-eased back-and-forth sliding bar (never jumps harshly)
        let phase = (time * 2.2).sin() * 0.5 + 0.5; // smooth 0..1..0
        let bar_w = rect.width() * 0.30;
        let max_travel = (rect.width() - bar_w).max(0.0);
        let x0 = rect.left() + max_travel * (phase as f32);
        let fill = egui::Rect::from_min_max(
            egui::pos2(x0, rect.top()),
            egui::pos2((x0 + bar_w).min(rect.right()), rect.bottom()),
        );
        painter.rect_filled(fill, radius, color);

        // Soft inner glow center
        let core = fill.shrink2(Vec2::new(bar_w * 0.25, 0.0));
        if core.width() > 2.0 {
            painter.rect_filled(
                core,
                radius,
                Color32::from_rgba_unmultiplied(255, 255, 255, 55),
            );
        }
    } else if fraction > 0.0 {
        let clamped = fraction.clamp(0.0, 1.0);
        let fill_w = rect.width() * clamped;
        let fill = egui::Rect::from_min_max(
            rect.left_top(),
            egui::pos2(rect.left() + fill_w, rect.bottom()),
        );
        painter.rect_filled(fill, radius, color);

        // Animated glossy shimmer sweep across the filled portion while running
        if running && fill_w > 18.0 {
            let sweep_t = ((time * 0.85) % 1.0) as f32;
            let shimmer_w = (fill_w * 0.35).clamp(24.0, 90.0);
            let sx = rect.left() - shimmer_w + (fill_w + shimmer_w) * sweep_t;
            let srect = egui::Rect::from_min_max(
                egui::pos2(sx.max(fill.left()), fill.top()),
                egui::pos2((sx + shimmer_w).min(fill.right()), fill.bottom()),
            );
            if srect.width() > 2.0 {
                painter.rect_filled(
                    srect,
                    radius,
                    Color32::from_rgba_unmultiplied(255, 255, 255, 52),
                );
            }
        }
    }
}

fn metric_cell(ui: &mut egui::Ui, p: &ThemePalette, label: &str, value: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(RichText::new(label).size(10.0).color(p.muted));
        ui.label(
            RichText::new(value)
                .font(FontId::monospace(11.5))
                .color(p.text),
        );
    });
}

fn tool_row(ui: &mut egui::Ui, p: &ThemePalette, name: &str, path: Option<&str>) {
    Frame::new()
        .fill(p.input_bg)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let found = path.is_some();
                icons::status_dot(ui, 4.0, if found { p.success } else { p.amber }, found);
                ui.label(RichText::new(name).size(12.0).strong().color(p.text));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let full = path.unwrap_or("Not found");
                    let short = truncate_middle(full, 42);
                    ui.label(
                        RichText::new(short)
                            .font(FontId::monospace(10.0))
                            .color(if found { p.muted } else { p.amber }),
                    )
                    .on_hover_text(full);
                });
            });
        });
    ui.add_space(4.0);
}

fn resolution_label(val: &str) -> &'static str {
    RESOLUTIONS
        .iter()
        .find(|(k, _)| *k == val)
        .map(|(_, v)| *v)
        .unwrap_or("Best available")
}

fn container_label(val: &str) -> &'static str {
    CONTAINERS
        .iter()
        .find(|(k, _)| *k == val)
        .map(|(_, v)| *v)
        .unwrap_or("Automatic")
}

fn audio_format_label(val: &str) -> &'static str {
    AUDIO_FORMATS
        .iter()
        .find(|(k, _)| *k == val)
        .map(|(_, v)| *v)
        .unwrap_or("MP3")
}

fn audio_quality_label(val: &str) -> &'static str {
    AUDIO_QUALITIES
        .iter()
        .find(|(k, _)| *k == val)
        .map(|(_, v)| *v)
        .unwrap_or("Default")
}

fn cookies_label(val: &str) -> &'static str {
    if val == "extension" {
        return "Current browser (Extension)";
    }
    COOKIE_BROWSERS
        .iter()
        .find(|(k, _)| *k == val)
        .map(|(_, v)| *v)
        .unwrap_or("No browser cookies")
}
