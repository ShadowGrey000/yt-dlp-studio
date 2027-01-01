use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, TextureHandle, Vec2,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use crate::autostart;
use crate::config::{self, AppSettings, SavedPreferences, UiPreferences};
use crate::extension_reg::{self, BrowserKind, ExtensionRegistrationStatus};
use crate::icons::{self, TabIcon};
use crate::media_preview::MediaPreview;
use crate::model::{
    build_payload_from_gui, build_preview, extract_recognized_links, generate_bat_script,
    is_likely_playlist_url, normalize_directory, recognize_source_label, CommandPreview,
    DownloadSettings, Preset, SPONSOR_CATEGORIES,
};
use crate::presets::{self, UserPreset};
use crate::runner::{unix_now, JobSnapshot, JobStatus, PlaylistEntry, PlaylistFetchResult, QueueItemSummary};
use crate::schedule;
use crate::service_client::ServiceClient;
use crate::theme::{self, ThemePalette, ALL_THEMES};
use crate::tools::{detect_tools, ToolStatus};

mod active;
mod dialogs;
mod downloader;
mod finished;
mod job_cards;
mod presets_row;
mod preview_card;
mod process_bar;
mod queue;
mod settings;
mod setup;
mod subscriptions;
mod waiting;
mod widgets;

use finished::FinishedSort;
use widgets::*;

const ICON_BYTES: &[u8] = include_bytes!("../../studio.ico");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Downloader,
    Active,
    Finished,
    Queue,
    Subscriptions,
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
    /// Link and description of the video to preview.
    MediaPreviewed(String, Result<MediaPreview, String>),
    TextDropped(String),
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
        .with_min_inner_size([880.0, 620.0])
        // `drop_target` takes over, because the window library does not accept dragged links.
        .with_drag_and_drop(false);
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
    media_preview: preview_card::PreviewState,
    user_presets: Vec<UserPreset>,
    new_preset_name: String,
    finished_search: String,
    finished_sort: FinishedSort,
    /// Clock time typed for a scheduled start.
    schedule_time: String,
    /// Start time for the items that are being queued right now.
    schedule_at: Option<u64>,
    subscription_url: String,
    subscription_hours: usize,
    autostart: bool,
}

/// Lets the user drag links from a browser onto the window.
fn accept_dropped_links(cc: &eframe::CreationContext<'_>, events: &mpsc::Sender<BgEvent>) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(handle) = cc.window_handle() else {
            return;
        };
        if let RawWindowHandle::Win32(window) = handle.as_raw() {
            let events = events.clone();
            let ctx = cc.egui_ctx.clone();
            let on_drop = move |text| {
                let _ = events.send(BgEvent::TextDropped(text));
                ctx.request_repaint();
            };
            // Pasting still works without this, so a failure is no reason to stop.
            let _ = crate::drop_target::register(window.hwnd.get(), Box::new(on_drop));
        }
    }
    #[cfg(not(windows))]
    let _ = (cc, events);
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
        accept_dropped_links(cc, &bg_tx);
        let user_presets = presets::load(&state.data_dir);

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
            media_preview: Default::default(),
            user_presets,
            new_preset_name: String::new(),
            finished_search: String::new(),
            finished_sort: FinishedSort::Newest,
            schedule_time: "02:00".to_string(),
            schedule_at: None,
            subscription_url: String::new(),
            subscription_hours: 12,
            autostart: autostart::is_enabled(),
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
        let mut payload = build_payload_from_gui(&settings_copy, &preview.urls);
        self.add_start_time(&mut payload);
        payload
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
        self.add_start_time(&mut map);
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
                BgEvent::MediaPreviewed(url, result) => self.media_preview.finish(&url, result),
                BgEvent::TextDropped(text) => self.add_dropped_links(&text),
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
            self.user_presets = presets::load(&self.state.data_dir);
            self.last_tool_check = Instant::now();
        }
    }

    fn add_dropped_links(&mut self, text: &str) {
        let links = extract_recognized_links(text);
        if links.is_empty() {
            self.toast("No HTTP or HTTPS link was found in what you dropped.");
            return;
        }
        let existing = self.urls_text.trim_end();
        self.urls_text = if existing.is_empty() {
            links.join("\n")
        } else {
            format!("{existing}\n{}", links.join("\n"))
        };
        self.tab = ActiveTab::Downloader;
        self.mark_dirty();
        self.toast(format!("Added {} link{}.", links.len(), if links.len() == 1 { "" } else { "s" }));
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
        if !self.app_settings.keep_running_in_background {
            self.state.cancel_all();
        }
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
        any_animating |= self.media_preview.is_loading();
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
                        TabIcon::Subscriptions,
                        "Subscriptions",
                        (!snap.subscriptions.is_empty()).then_some(snap.subscriptions.len()),
                        self.tab == ActiveTab::Subscriptions,
                    )
                    .clicked()
                    {
                        self.tab = ActiveTab::Subscriptions;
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
                        ActiveTab::Subscriptions => self.render_subscriptions_tab(ui),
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
