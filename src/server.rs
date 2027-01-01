use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};

use crate::config::{self, AppSettings, SavedPreferences, UiPreferences, APP_ID};
use crate::model::{archive_file, normalize_directory};
use crate::presets;
use crate::runner::{JobManager, JobStatus};
use crate::subscriptions::{SubscriptionChange, SubscriptionManager};
use crate::tools::detect_tools;
use crate::updater::YtDlpUpdater;

const MAX_BODY: usize = 2_097_152;

pub struct AppState {
    pub root: PathBuf,
    pub data_dir: PathBuf,
    pub port: u16,
    pub token: String,
    pub background_mode: AtomicBool,
    pub exiting: AtomicBool,
    pub window_open: AtomicBool,
    pub open_gui_requested: AtomicBool,
    pub app_settings_rev: AtomicU64,
    pub prefs_rev: AtomicU64,
    pub sync_mode_rev: AtomicU64,
    pub jobs: Arc<JobManager>,
    pub subscriptions: SubscriptionManager,
    pub updater: YtDlpUpdater,
    pub started_at: Instant,
    native_clients: Mutex<HashMap<String, Instant>>,
    pref_sequences: Mutex<HashMap<String, i64>>,
    folder_lock: Mutex<()>,
    closed_since: Mutex<Option<Instant>>,
}

impl AppState {
    pub fn new(root: PathBuf, data_dir: PathBuf, port: u16, token: String, background: bool) -> Self {
        let jobs = JobManager::new_with_data_dir(root.clone(), Some(data_dir.clone()));
        Self {
            subscriptions: SubscriptionManager::new(data_dir.clone(), jobs.clone()),
            updater: YtDlpUpdater::new(root.clone()),
            jobs: Arc::new(jobs),
            root,
            data_dir,
            port,
            token,
            background_mode: AtomicBool::new(background),
            exiting: AtomicBool::new(false),
            window_open: AtomicBool::new(!background),
            open_gui_requested: AtomicBool::new(false),
            app_settings_rev: AtomicU64::new(0),
            prefs_rev: AtomicU64::new(0),
            sync_mode_rev: AtomicU64::new(0),
            started_at: Instant::now(),
            native_clients: Mutex::new(HashMap::new()),
            pref_sequences: Mutex::new(HashMap::new()),
            folder_lock: Mutex::new(()),
            closed_since: Mutex::new(None),
        }
    }

    pub fn pulse_native(&self, client: String) -> Result<(), String> {
        if self.exiting.load(Ordering::SeqCst) {
            return Err("App is closing. Reopen the extension.".to_string());
        }
        let mut map = self.native_clients.lock().unwrap_or_else(|e| e.into_inner());
        map.insert(client, Instant::now());
        *self.closed_since.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(())
    }

    pub fn release_native(&self, client: &str) {
        let mut map = self.native_clients.lock().unwrap_or_else(|e| e.into_inner());
        map.remove(client);
    }

    pub fn active_native_clients(&self) -> usize {
        let now = Instant::now();
        let mut map = self.native_clients.lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|_, last| now.duration_since(*last) < Duration::from_secs(20));
        map.len()
    }

    pub fn active_extension_clients(&self) -> usize {
        let now = Instant::now();
        let mut map = self.native_clients.lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|_, last| now.duration_since(*last) < Duration::from_secs(20));
        map.keys().filter(|k| !k.starts_with("gui-")).count()
    }

    pub fn ready_to_close(&self) -> bool {
        if self.active_native_clients() > 0 {
            *self.closed_since.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return false;
        }
        if self.window_open.load(Ordering::SeqCst) {
            *self.closed_since.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return false;
        }
        if self.background_mode.load(Ordering::SeqCst)
            && self.started_at.elapsed() < Duration::from_secs(15)
            && !self.jobs.has_active_job()
        {
            return false;
        }
        // Scheduled downloads and subscriptions only work while this service runs.
        let waiting = self.jobs.has_scheduled() || self.subscriptions.any_enabled();
        if self.jobs.has_active_job()
            || self.jobs.is_queue_running()
            || waiting
            || self.subscriptions.is_checking()
            || self.updater.status().updating
        {
            *self.closed_since.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return false;
        }
        let mut closed = self.closed_since.lock().unwrap_or_else(|e| e.into_inner());
        match *closed {
            None => {
                *closed = Some(Instant::now());
                false
            }
            Some(since) => since.elapsed() >= Duration::from_secs(2),
        }
    }

    pub fn request_open_gui(&self) -> Result<(), String> {
        if self.exiting.load(Ordering::SeqCst) {
            return Err(
                "The previous app is closing. Open the launcher again in a moment.".to_string(),
            );
        }
        self.open_gui_requested.store(true, Ordering::SeqCst);
        *self.closed_since.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(())
    }
}

pub struct RunningServer {
    shutdown: Arc<AtomicBool>,
    server: Arc<Server>,
    handle: Option<thread::JoinHandle<()>>,
}

impl RunningServer {
    pub fn start(state: Arc<AppState>) -> Result<Self, String> {
        let addr = format!("127.0.0.1:{}", state.port);
        let server = Server::http(&addr)
            .map_err(|e| format!("Could not bind local helper on {addr}: {e}"))?;
        let server = Arc::new(server);
        let shutdown = Arc::new(AtomicBool::new(false));

        let srv_clone = server.clone();
        let shut_clone = shutdown.clone();
        let handle = thread::spawn(move || {
            while !shut_clone.load(Ordering::SeqCst) {
                match srv_clone.recv_timeout(Duration::from_millis(200)) {
                    Ok(Some(req)) => {
                        let st = state.clone();
                        thread::spawn(move || handle_request(req, &st));
                    }
                    Ok(None) => continue,
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            shutdown,
            server,
            handle: Some(handle),
        })
    }

    pub fn stop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.server.unblock();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn header_value(req: &Request, name: &str) -> String {
    req.headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str().to_string())
        .unwrap_or_default()
}

fn is_permitted(req: &Request, port: u16) -> bool {
    let host = header_value(req, "Host");
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
        return false;
    }
    let origin = header_value(req, "Origin");
    if origin.is_empty() || origin == "null" {
        return true;
    }
    static EXT_RE: OnceLock<Regex> = OnceLock::new();
    let ext_re = EXT_RE.get_or_init(|| Regex::new(r"^chrome-extension://[a-p]{32}$").unwrap());
    if ext_re.is_match(&origin) {
        return true;
    }
    static LOCAL_RE: OnceLock<Regex> = OnceLock::new();
    let local_re =
        LOCAL_RE.get_or_init(|| Regex::new(r"^http://(?:127\.0\.0\.1|localhost)(?::\d+)?$").unwrap());
    local_re.is_match(&origin)
}

fn reply_json(req: Request, status: u16, data: Value, permitted: bool) {
    let body = serde_json::to_vec(&data).unwrap_or_else(|_| b"{}".to_vec());
    let origin = header_value(&req, "Origin");

    let mut resp = Response::from_data(body).with_status_code(StatusCode(status));
    if !origin.is_empty() && permitted {
        if let Ok(h) = Header::from_bytes(&b"Access-Control-Allow-Origin"[..], origin.as_bytes()) {
            resp.add_header(h);
        }
        if let Ok(h) = Header::from_bytes(&b"Vary"[..], &b"Origin"[..]) {
            resp.add_header(h);
        }
    }
    for (k, v) in [
        ("Access-Control-Allow-Methods", "GET, POST, OPTIONS"),
        ("Access-Control-Allow-Headers", "Content-Type, X-YTDLP-Token"),
        ("Access-Control-Allow-Private-Network", "true"),
        ("Content-Type", "application/json; charset=utf-8"),
        ("Cache-Control", "no-store"),
        ("X-Content-Type-Options", "nosniff"),
    ] {
        if let Ok(h) = Header::from_bytes(k.as_bytes(), v.as_bytes()) {
            resp.add_header(h);
        }
    }
    let _ = req.respond(resp);
}

/// Answers with the value, or with the message as a 400 error.
fn reply_result(req: Request, result: Result<Value, String>, permitted: bool) {
    match result {
        Ok(value) => reply_json(req, 200, value, permitted),
        Err(message) => reply_json(req, 400, json!({"error": message}), permitted),
    }
}

/// Forgets which items were downloaded. The downloaded files stay.
fn clear_download_archive(data_dir: &Path) -> Result<(), String> {
    for audio in [false, true] {
        match std::fs::remove_file(archive_file(data_dir, audio)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("Could not clear the download history: {e}"));
            }
            _ => {}
        }
    }
    Ok(())
}

fn check_auth(req: &Request, state: &AppState) -> Result<(), (u16, Value)> {
    if !is_permitted(req, state.port) {
        return Err((403, json!({"error": "This origin or host is not allowed."})));
    }
    let supplied = header_value(req, "X-YTDLP-Token");
    if state.token.is_empty()
        || !config::constant_time_eq(supplied.as_bytes(), state.token.as_bytes())
    {
        return Err((
            401,
            json!({"error": "Invalid connection key. Copy it from the helper window."}),
        ));
    }
    Ok(())
}

fn read_json_body(req: &mut Request) -> Result<Map<String, Value>, (u16, String)> {
    let ct = header_value(req, "Content-Type");
    let media_type = ct.split(';').next().unwrap_or("").trim();
    if !media_type.eq_ignore_ascii_case("application/json") {
        return Err((415, "Send application/json.".to_string()));
    }
    if let Some(len) = req.body_length() {
        if len == 0 || len > MAX_BODY {
            return Err((413, "Request body is empty or too large.".to_string()));
        }
    }
    let mut buf = Vec::new();
    let mut reader = req.as_reader().take((MAX_BODY + 1) as u64);
    reader
        .read_to_end(&mut buf)
        .map_err(|_| (400, "Could not read request body.".to_string()))?;
    if buf.is_empty() || buf.len() > MAX_BODY {
        return Err((413, "Request body is empty or too large.".to_string()));
    }
    let val: Value =
        serde_json::from_slice(&buf).map_err(|e| (400, format!("Invalid JSON: {e}")))?;
    match val {
        Value::Object(map) => Ok(map),
        _ => Err((400, "Expected a JSON object.".to_string())),
    }
}

fn parse_query(raw_url: &str) -> (&str, HashMap<String, String>) {
    let mut parts = raw_url.splitn(2, '?');
    let path = parts.next().unwrap_or("/");
    let mut params = HashMap::new();
    if let Some(q) = parts.next() {
        for pair in url::form_urlencoded::parse(q.as_bytes()) {
            params.insert(pair.0.into_owned(), pair.1.into_owned());
        }
    }
    (path, params)
}

fn handle_request(mut req: Request, state: &AppState) {
    let permitted = is_permitted(&req, state.port);
    let method = req.method().clone();
    let full_url = req.url().to_string();
    let (path, query) = parse_query(&full_url);

    if method == Method::Options {
        reply_json(
            req,
            if permitted { 200 } else { 403 },
            json!({"ok": permitted}),
            permitted,
        );
        return;
    }

    if method == Method::Get && path == "/ping" {
        reply_json(
            req,
            if permitted { 200 } else { 403 },
            json!({"app": APP_ID, "api": 1, "version": env!("CARGO_PKG_VERSION")}),
            permitted,
        );
        return;
    }

    if let Err((code, body)) = check_auth(&req, state) {
        reply_json(req, code, body, permitted);
        return;
    }

    match (method, path) {
        (Method::Get, "/session") => {
            let tools = detect_tools(&state.root);
            reply_json(
                req,
                200,
                json!({
                    "managed": true,
                    "version": env!("CARGO_PKG_VERSION"),
                    "background": state.background_mode.load(Ordering::SeqCst),
                    "ytdlp": tools.has_ytdlp(),
                    "ffmpeg": tools.has_ffmpeg(),
                    "ffprobe": tools.ffprobe.is_some(),
                    "deno": tools.has_deno(),
                    "ytdlp_path": tools.ytdlp.as_ref().map(|t| t.display_label.as_str()),
                    "ffmpeg_path": tools.ffmpeg.as_ref().and_then(|p| p.to_str()),
                    "ffprobe_path": tools.ffprobe.as_ref().and_then(|p| p.to_str()),
                    "deno_path": tools.deno.as_ref().and_then(|p| p.to_str()),
                }),
                permitted,
            );
        }
        (Method::Get, "/state") => {
            let jobs = state.jobs.list_jobs();
            let queue = state.jobs.list_queue();
            let primary = state.jobs.primary_process();
            let sync_settings = config::load_sync_settings(&state.data_dir);
            reply_json(
                req,
                200,
                json!({
                    "jobs": jobs,
                    "queue": queue,
                    "primary": primary,
                    "active_count": state.jobs.active_count(),
                    "downloading_count": state.jobs.downloading_count(),
                    "processing_count": state.jobs.processing_count(),
                    "finished_count": state.jobs.finished_count(),
                    "queue_count": state.jobs.queue_count(),
                    "queue_running": state.jobs.is_queue_running(),
                    "max_concurrent": state.jobs.max_concurrent(),
                    "max_concurrent_processing": state.jobs.max_concurrent_processing(),
                    "sync_settings": sync_settings,
                    "extension_clients": state.active_extension_clients(),
                    "app_settings_rev": state.app_settings_rev.load(Ordering::SeqCst),
                    "prefs_rev": state.prefs_rev.load(Ordering::SeqCst),
                    "sync_mode_rev": state.sync_mode_rev.load(Ordering::SeqCst),
                    "ytdlp": state.updater.status(),
                    "subscriptions": state.subscriptions.list(),
                    "subscriptions_checking": state.subscriptions.is_checking(),
                }),
                permitted,
            );
        }
        (Method::Get, "/sync-mode") => {
            let synced = config::load_sync_settings(&state.data_dir);
            reply_json(
                req,
                200,
                json!({
                    "syncSettings": synced,
                    "app_settings_rev": state.app_settings_rev.load(Ordering::SeqCst),
                    "prefs_rev": state.prefs_rev.load(Ordering::SeqCst),
                    "sync_mode_rev": state.sync_mode_rev.load(Ordering::SeqCst),
                }),
                permitted,
            );
        }
        (Method::Post, "/sync-mode") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let synced = data
                    .get("syncSettings")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let source = data
                    .get("source")
                    .and_then(|v| v.as_str())
                    .unwrap_or("desktop");
                match config::set_sync_settings_mode(&state.data_dir, synced, source) {
                    Ok(()) => {
                        state.sync_mode_rev.fetch_add(1, Ordering::SeqCst);
                        state.app_settings_rev.fetch_add(1, Ordering::SeqCst);
                        state.prefs_rev.fetch_add(1, Ordering::SeqCst);
                        let cfg = config::load_app_settings_for_scope(&state.data_dir, source);
                        state.jobs.apply_app_settings(&cfg);
                        reply_json(req, 200, json!({"ok": true, "syncSettings": synced}), permitted);
                    }
                    Err(e) => reply_json(req, 500, json!({"error": e}), permitted),
                }
            }
        },
        (Method::Get, "/app-settings") => {
            let scope = query.get("scope").map(|s| s.as_str()).unwrap_or("desktop");
            let settings = config::load_app_settings_for_scope(&state.data_dir, scope);
            let mut val = serde_json::to_value(settings).unwrap_or_else(|_| json!({}));
            if let Some(obj) = val.as_object_mut() {
                obj.insert(
                    "syncSettings".to_string(),
                    Value::Bool(config::load_sync_settings(&state.data_dir)),
                );
            }
            reply_json(req, 200, val, permitted);
        }
        (Method::Post, "/app-settings") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let scope = query.get("scope").map(|s| s.as_str()).unwrap_or("desktop");
                let mut current = config::load_app_settings_for_scope(&state.data_dir, scope);
                let mut merged = serde_json::to_value(&current)
                    .ok()
                    .and_then(|v| v.as_object().cloned())
                    .unwrap_or_default();
                for (k, v) in data {
                    if k != "syncSettings" {
                        merged.insert(k, v);
                    }
                }
                if let Ok(parsed) = serde_json::from_value::<AppSettings>(Value::Object(merged)) {
                    current = parsed;
                }
                current.sanitize();
                state.jobs.apply_app_settings(&current);
                match config::save_app_settings_for_scope(&state.data_dir, scope, &current) {
                    Ok(()) => {
                        if config::load_sync_settings(&state.data_dir)
                            || !scope.eq_ignore_ascii_case("extension")
                        {
                            state.app_settings_rev.fetch_add(1, Ordering::SeqCst);
                        }
                        let mut val = serde_json::to_value(&current).unwrap_or_else(|_| json!({}));
                        if let Some(obj) = val.as_object_mut() {
                            obj.insert(
                                "syncSettings".to_string(),
                                Value::Bool(config::load_sync_settings(&state.data_dir)),
                            );
                        }
                        reply_json(req, 200, val, permitted);
                    }
                    Err(e) => reply_json(req, 500, json!({"error": e}), permitted),
                }
            }
        },
        (Method::Get, "/status") => {
            let cursor = match query.get("cursor") {
                None => 0usize,
                Some(raw) => match raw.parse::<usize>() {
                    Ok(v) => v,
                    Err(_) => {
                        reply_json(req, 400, json!({"error": "Invalid log cursor."}), permitted);
                        return;
                    }
                },
            };
            let job_id = query.get("job_id").map(|s| s.as_str()).unwrap_or("");
            match state.jobs.get_snapshot(job_id, cursor) {
                Some(snap) => {
                    let val = serde_json::to_value(snap).unwrap_or_else(|_| json!({}));
                    reply_json(req, 200, val, permitted);
                }
                None => {
                    reply_json(
                        req,
                        404,
                        json!({"error": "Job no longer exists. The helper may have restarted."}),
                        permitted,
                    );
                }
            }
        }
        (Method::Get, "/preferences") => {
            let scope = query.get("scope").map(|s| s.as_str()).unwrap_or("desktop");
            let mut prefs = config::load_preferences_for_scope(&state.data_dir, scope);
            if let Some(ref jid) = prefs.job {
                if !state.jobs.has_job(jid) {
                    prefs.job = None;
                }
            }
            let val = serde_json::to_value(prefs).unwrap_or_else(|_| json!({}));
            reply_json(req, 200, val, permitted);
        }
        (Method::Post, "/preferences") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let scope = query.get("scope").map(|s| s.as_str()).unwrap_or("desktop");
                let settings = match data.get("settings") {
                    None => Map::new(),
                    Some(Value::Object(m)) => {
                        if m.values().any(|v| !v.is_string() && !v.is_boolean()) {
                            reply_json(req, 400, json!({"error": "Invalid settings."}), permitted);
                            return;
                        }
                        m.clone()
                    }
                    _ => {
                        reply_json(req, 400, json!({"error": "Invalid settings."}), permitted);
                        return;
                    }
                };
                let urls = match data.get("urls") {
                    None => String::new(),
                    Some(Value::String(s)) => s.clone(),
                    _ => {
                        reply_json(
                            req,
                            400,
                            json!({"error": "Invalid saved links or folders."}),
                            permitted,
                        );
                        return;
                    }
                };
                let recent: Vec<String> = match data.get("recent") {
                    None => Vec::new(),
                    Some(Value::Array(arr)) => {
                        let mut out = Vec::new();
                        for item in arr {
                            match item {
                                Value::String(s) if s.len() <= 4096 => out.push(s.clone()),
                                _ => {
                                    reply_json(
                                        req,
                                        400,
                                        json!({"error": "Invalid saved links or folders."}),
                                        permitted,
                                    );
                                    return;
                                }
                            }
                        }
                        out.into_iter().take(5).collect()
                    }
                    _ => {
                        reply_json(
                            req,
                            400,
                            json!({"error": "Invalid saved links or folders."}),
                            permitted,
                        );
                        return;
                    }
                };
                let job = match data.get("job") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(s)) => Some(s.clone()),
                    _ => {
                        reply_json(req, 400, json!({"error": "Invalid saved job."}), permitted);
                        return;
                    }
                };
                let advanced_open = data
                    .get("ui")
                    .and_then(|v| v.as_object())
                    .and_then(|u| u.get("advancedOpen"))
                    .and_then(|b| b.as_bool())
                    .unwrap_or(false);
                let client = data
                    .get("client")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let seq = data.get("sequence").and_then(|v| v.as_i64()).unwrap_or(0);

                if client.len() > 128 || seq < 0 {
                    reply_json(
                        req,
                        400,
                        json!({"error": "Invalid settings revision."}),
                        permitted,
                    );
                    return;
                }

                if !client.is_empty() {
                    let mut seqs = state
                        .pref_sequences
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if seq <= *seqs.get(&client).unwrap_or(&-1) {
                        reply_json(req, 200, json!({"ok": true}), permitted);
                        return;
                    }
                    seqs.insert(client, seq);
                }

                let mut settings = settings;
                if scope.eq_ignore_ascii_case("extension") && !settings.is_empty() {
                    // The extension is updated separately. An older one does not know the newer options and must
                    // not erase them from the synced settings.
                    for (key, value) in config::load_preferences_for_scope(&state.data_dir, scope).settings {
                        settings.entry(key).or_insert(value);
                    }
                }
                let prefs = SavedPreferences {
                    settings,
                    urls,
                    recent,
                    ui: UiPreferences { advanced_open },
                    job,
                };
                match config::save_preferences_for_scope(&state.data_dir, scope, &prefs) {
                    Ok(()) => {
                        if config::load_sync_settings(&state.data_dir)
                            || !scope.eq_ignore_ascii_case("extension")
                        {
                            state.prefs_rev.fetch_add(1, Ordering::SeqCst);
                        }
                        reply_json(req, 200, json!({"ok": true}), permitted);
                    }
                    Err(e) => reply_json(req, 500, json!({"error": e}), permitted),
                }
            }
        },
        (Method::Post, "/start") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => match state.jobs.start_job(&data) {
                Ok(job_id) => reply_json(req, 200, json!({"job_id": job_id}), permitted),
                Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            },
        },
        (Method::Post, "/playlist/fetch") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => match state.jobs.fetch_playlist(&data) {
                Ok(result) => {
                    let val = serde_json::to_value(result).unwrap_or_else(|_| json!({}));
                    reply_json(req, 200, val, permitted);
                }
                Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            },
        },
        (Method::Post, "/preview") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => match state.jobs.preview_media(&data) {
                Ok(preview) => reply_json(req, 200, json!(preview), permitted),
                Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            },
        },
        (Method::Post, "/ytdlp/update") => {
            let result = if state.jobs.has_active_job() {
                Err("Wait for the active downloads to finish, then update yt-dlp.".to_string())
            } else {
                state.updater.start_update()
            };
            reply_result(req, result.map(|()| json!({"ok": true})), permitted);
        }
        (Method::Post, "/archive/clear") => {
            let result = clear_download_archive(&state.data_dir);
            reply_result(req, result.map(|()| json!({"ok": true})), permitted);
        }
        (Method::Get, "/presets") => {
            reply_json(req, 200, json!({"presets": presets::load(&state.data_dir)}), permitted);
        }
        (Method::Post, "/presets/save") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let name = data.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let result = match data.get("settings") {
                    Some(Value::Object(settings)) => presets::save(&state.data_dir, name, settings),
                    _ => Err("Missing settings.".to_string()),
                };
                reply_result(req, result.map(|p| json!({"presets": p})), permitted);
            }
        },
        (Method::Post, "/presets/delete") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let name = data.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let result = presets::delete(&state.data_dir, name);
                reply_result(req, result.map(|p| json!({"presets": p})), permitted);
            }
        },
        (Method::Post, "/subscriptions/add") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                const DEFAULT_INTERVAL_HOURS: u64 = 12;
                let url = data.get("url").and_then(|v| v.as_str()).unwrap_or("");
                let hours = data
                    .get("intervalHours")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(DEFAULT_INTERVAL_HOURS);
                let settings = data.get("settings").and_then(|v| v.as_object()).cloned().unwrap_or_default();
                let result = state.subscriptions.add(url, &settings, hours);
                if result.is_ok() {
                    state.subscriptions.check_due();
                }
                reply_result(req, result.map(|s| json!(s)), permitted);
            }
        },
        (Method::Post, "/subscriptions/update") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let id = data.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let result = serde_json::from_value::<SubscriptionChange>(Value::Object(data))
                    .map_err(|_| "Invalid subscription settings.".to_string())
                    .and_then(|change| state.subscriptions.update(&id, &change));
                reply_result(req, result.map(|()| json!({"ok": true})), permitted);
            }
        },
        (Method::Post, "/subscriptions/remove") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let id = data.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let result = state.subscriptions.remove(id);
                reply_result(req, result.map(|()| json!({"ok": true})), permitted);
            }
        },
        (Method::Post, "/subscriptions/check") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let id = data.get("id").and_then(|v| v.as_str());
                let result = state.subscriptions.request_check(id);
                reply_result(req, result.map(|()| json!({"ok": true})), permitted);
            }
        },
        (Method::Post, "/queue/schedule") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let id = data.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let start_at = data.get("startAt").and_then(|v| v.as_u64());
                let result = state.jobs.schedule_queue_item(id, start_at);
                reply_result(req, result.map(|()| json!({"ok": true})), permitted);
            }
        },
        (Method::Post, "/playlist/cancel") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let pid = data
                    .get("playlist_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let (cancelled, removed_queued) = state.jobs.cancel_playlist(pid);
                reply_json(
                    req,
                    200,
                    json!({"cancelled": cancelled, "removed_queued": removed_queued}),
                    permitted,
                );
            }
        },
        (Method::Post, "/playlist/remove-queue") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let pid = data
                    .get("playlist_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let removed = state.jobs.remove_playlist_from_queue(pid);
                reply_json(req, 200, json!({"removed": removed}), permitted);
            }
        },
        (Method::Post, "/playlist/start-queue") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let pid = data
                    .get("playlist_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                state.jobs.start_playlist_queue(pid);
                reply_json(req, 200, json!({"ok": true}), permitted);
            }
        },
        (Method::Post, "/playlist/dismiss") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let pid = data
                    .get("playlist_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let removed = state.jobs.dismiss_playlist_jobs(pid);
                reply_json(req, 200, json!({"removed": removed}), permitted);
            }
        },
        (Method::Post, "/playlist/delete-files") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let pid = data
                    .get("playlist_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let (jobs_removed, files_deleted) = state.jobs.delete_playlist_files(pid);
                reply_json(
                    req,
                    200,
                    json!({"jobs_removed": jobs_removed, "files_deleted": files_deleted}),
                    permitted,
                );
            }
        },
        (Method::Post, "/playlist/rerun") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let pid = data
                    .get("playlist_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let status = match data.get("status").and_then(|v| v.as_str()).unwrap_or("") {
                    "cancelled" | "stopped" => Some(JobStatus::Cancelled),
                    "error" | "failed" => Some(JobStatus::Error),
                    _ => None,
                };
                match state.jobs.rerun_playlist(pid, status) {
                    Ok(count) => reply_json(req, 200, json!({"count": count}), permitted),
                    Err(msg) => reply_json(req, 400, json!({"error": msg}), permitted),
                }
            }
        },
        (Method::Post, "/start-batch") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => match state.jobs.start_batch(&data) {
                Ok((started_ids, queued)) => reply_json(
                    req,
                    200,
                    json!({
                        "started": started_ids.len(),
                        "queued": queued,
                        "job_ids": started_ids,
                    }),
                    permitted,
                ),
                Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            },
        },
        (Method::Post, "/cancel") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let job_id = data.get("job_id").and_then(|v| v.as_str()).unwrap_or("");
                match state.jobs.cancel_job(job_id) {
                    Ok(()) => reply_json(req, 200, json!({"ok": true}), permitted),
                    Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
                }
            }
        },
        (Method::Post, "/jobs/cancel-all") => {
            state.jobs.cancel_all();
            reply_json(req, 200, json!({"ok": true}), permitted);
        }
        (Method::Post, "/jobs/retry") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let job_id = data.get("job_id").and_then(|v| v.as_str()).unwrap_or("");
                match state.jobs.retry_job(job_id) {
                    Ok(new_id) => reply_json(req, 200, json!({"job_id": new_id}), permitted),
                    Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
                }
            }
        },
        (Method::Post, "/jobs/move-to-queue") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let job_id = data.get("job_id").and_then(|v| v.as_str()).unwrap_or("");
                match state.jobs.move_job_to_queue(job_id) {
                    Ok(()) => reply_json(req, 200, json!({"ok": true}), permitted),
                    Err(msg) => reply_json(req, 400, json!({"error": msg}), permitted),
                }
            }
        },
        (Method::Post, "/jobs/swap-and-start") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let job_id = data.get("job_id").and_then(|v| v.as_str()).unwrap_or("");
                match state.jobs.swap_active_to_queue_and_start(job_id) {
                    Ok(new_id) => reply_json(req, 200, json!({"job_id": new_id}), permitted),
                    Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
                }
            }
        },
        (Method::Post, "/jobs/dismiss") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let job_id = data.get("job_id").and_then(|v| v.as_str()).unwrap_or("");
                state.jobs.dismiss_job(job_id);
                reply_json(req, 200, json!({"ok": true}), permitted);
            }
        },
        (Method::Post, "/jobs/clear-completed") => {
            state.jobs.clear_completed_jobs();
            reply_json(req, 200, json!({"ok": true}), permitted);
        }
        (Method::Post, "/jobs/clear-logs") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let job_id = data.get("job_id").and_then(|v| v.as_str()).unwrap_or("");
                state.jobs.clear_job_logs(job_id);
                reply_json(req, 200, json!({"ok": true}), permitted);
            }
        },
        (Method::Post, "/jobs/delete-file") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let job_id = data.get("job_id").and_then(|v| v.as_str()).unwrap_or("");
                match state.jobs.delete_job_files(job_id) {
                    Ok(deleted) => reply_json(req, 200, json!({"deleted": deleted}), permitted),
                    Err(msg) => reply_json(req, 400, json!({"error": msg}), permitted),
                }
            }
        },
        (Method::Post, "/jobs/delete-files") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let filter = match data.get("status").and_then(|v| v.as_str()).unwrap_or("all") {
                    "finished" | "completed" => Some(JobStatus::Finished),
                    "error" | "failed" => Some(JobStatus::Error),
                    "cancelled" | "stopped" => Some(JobStatus::Cancelled),
                    _ => None,
                };
                let (jobs_removed, files_deleted) = state.jobs.delete_files_by_status(filter);
                reply_json(
                    req,
                    200,
                    json!({"jobs_removed": jobs_removed, "files_deleted": files_deleted}),
                    permitted,
                );
            }
        },
        (Method::Post, "/jobs/rerun") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let status = match data.get("status").and_then(|v| v.as_str()).unwrap_or("") {
                    "cancelled" | "stopped" => JobStatus::Cancelled,
                    "error" | "failed" => JobStatus::Error,
                    _ => {
                        reply_json(req, 400, json!({"error": "Invalid status."}), permitted);
                        return;
                    }
                };
                match state.jobs.rerun_by_status(status) {
                    Ok(count) => reply_json(req, 200, json!({"count": count}), permitted),
                    Err(msg) => reply_json(req, 400, json!({"error": msg}), permitted),
                }
            }
        },
        (Method::Post, "/jobs/open-file") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let job_id = data.get("job_id").and_then(|v| v.as_str()).unwrap_or("");
                if let Some(snap) = state.jobs.get_snapshot(job_id, 0) {
                    if let Some(ref fpath) = snap.output_path {
                        if Path::new(fpath).is_file() {
                            let _ = open::that(fpath);
                            reply_json(req, 200, json!({"ok": true}), permitted);
                            return;
                        }
                    }
                }
                reply_json(req, 404, json!({"error": "File not found on disk."}), permitted);
            }
        },
        (Method::Post, "/jobs/open-folder") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let folder = if let Some(job_id) = data.get("job_id").and_then(|v| v.as_str()) {
                    state
                        .jobs
                        .get_snapshot(job_id, 0)
                        .map(|s| s.directory)
                        .unwrap_or_default()
                } else {
                    data.get("path")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string()
                };
                let target = if !folder.is_empty() && Path::new(&folder).is_dir() {
                    PathBuf::from(folder)
                } else {
                    state.root.clone()
                };
                let _ = open::that(&target);
                reply_json(req, 200, json!({"ok": true}), permitted);
            }
        },
        (Method::Post, "/queue/add") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => match state.jobs.enqueue_per_link(&data) {
                Ok(ids) => reply_json(req, 200, json!({"ids": ids, "count": ids.len()}), permitted),
                Err(msg) => reply_json(req, 400, json!({"error": msg}), permitted),
            },
        },
        (Method::Post, "/queue/start") => {
            state.jobs.start_queue();
            reply_json(req, 200, json!({"ok": true}), permitted);
        }
        (Method::Post, "/queue/pause") => {
            state.jobs.pause_queue();
            reply_json(req, 200, json!({"ok": true}), permitted);
        }
        (Method::Post, "/queue/clear") => {
            state.jobs.clear_queue();
            reply_json(req, 200, json!({"ok": true}), permitted);
        }
        (Method::Post, "/queue/remove") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let id = data.get("id").and_then(|v| v.as_str()).unwrap_or("");
                state.jobs.remove_from_queue(id);
                reply_json(req, 200, json!({"ok": true}), permitted);
            }
        },
        (Method::Post, "/queue/move") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let id = data.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let delta = data.get("delta").and_then(|v| v.as_i64()).unwrap_or(0) as isize;
                state.jobs.move_queue_item(id, delta);
                reply_json(req, 200, json!({"ok": true}), permitted);
            }
        },
        (Method::Post, "/queue/start-now") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let id = data.get("id").and_then(|v| v.as_str()).unwrap_or("");
                match state.jobs.start_queued_now(id) {
                    Ok(job_id) => reply_json(req, 200, json!({"job_id": job_id}), permitted),
                    Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
                }
            }
        },
        (Method::Post, "/queue/update") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let id = data.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let Some(Value::Object(payload)) = data.get("payload") else {
                    reply_json(req, 400, json!({"error": "Missing payload."}), permitted);
                    return;
                };
                match state.jobs.update_queue_item(id, payload) {
                    Ok(()) => reply_json(req, 200, json!({"ok": true}), permitted),
                    Err(msg) => reply_json(req, 400, json!({"error": msg}), permitted),
                }
            }
        },
        (Method::Post, "/queue/apply-all") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let Some(Value::Object(settings)) = data.get("settings") else {
                    reply_json(req, 400, json!({"error": "Missing settings."}), permitted);
                    return;
                };
                match state.jobs.apply_settings_to_all_queued(settings) {
                    Ok(count) => reply_json(req, 200, json!({"updated": count}), permitted),
                    Err(msg) => reply_json(req, 400, json!({"error": msg}), permitted),
                }
            }
        },
        (Method::Post, "/pick-folder") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let raw_initial = data
                    .get("initial_dir")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let initial = match normalize_directory(raw_initial) {
                    Ok(d) => d,
                    Err(e) => {
                        reply_json(req, 400, json!({"error": e}), permitted);
                        return;
                    }
                };
                let _guard = state.folder_lock.lock().unwrap_or_else(|e| e.into_inner());
                let mut dialog = rfd::FileDialog::new().set_title("Choose download folder");
                if !initial.is_empty() && Path::new(&initial).is_dir() {
                    dialog = dialog.set_directory(&initial);
                }
                match dialog.pick_folder() {
                    Some(path) => reply_json(
                        req,
                        200,
                        json!({"path": path.to_string_lossy(), "cancelled": false}),
                        permitted,
                    ),
                    None => reply_json(req, 200, json!({"path": "", "cancelled": true}), permitted),
                }
            }
        },
        (Method::Post, "/open") => match state.request_open_gui() {
            Ok(()) => reply_json(req, 200, json!({"ok": true}), permitted),
            Err(e) => reply_json(req, 400, json!({"error": e}), permitted),
        },
        (Method::Post, "/native/pulse") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let client = data
                    .get("client")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                if client.is_empty() || client.len() > 128 {
                    reply_json(
                        req,
                        400,
                        json!({"error": "Missing extension session."}),
                        permitted,
                    );
                    return;
                }
                match state.pulse_native(client.to_string()) {
                    Ok(()) => reply_json(req, 200, json!({"ok": true}), permitted),
                    Err(e) => reply_json(req, 400, json!({"error": e}), permitted),
                }
            }
        },
        (Method::Post, "/native/release") => match read_json_body(&mut req) {
            Err((code, msg)) => reply_json(req, code, json!({"error": msg}), permitted),
            Ok(data) => {
                let client = data
                    .get("client")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                if !client.is_empty() {
                    state.release_native(client);
                }
                reply_json(req, 200, json!({"ok": true}), permitted);
            }
        },
        _ => reply_json(req, 404, json!({"error": "Unknown endpoint."}), permitted),
    }
}
