use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};

use crate::config::{self, SavedPreferences, UiPreferences, APP_ID};
use crate::model::normalize_directory;
use crate::runner::JobManager;
use crate::tools::detect_tools;

const MAX_BODY: usize = 131_072;

pub struct AppState {
    pub root: PathBuf,
    pub data_dir: PathBuf,
    pub port: u16,
    pub token: String,
    pub background_mode: AtomicBool,
    pub exiting: AtomicBool,
    pub window_open: AtomicBool,
    pub open_gui_requested: AtomicBool,
    pub jobs: Arc<JobManager>,
    pub started_at: Instant,
    native_clients: Mutex<HashMap<String, Instant>>,
    pref_sequences: Mutex<HashMap<String, i64>>,
    folder_lock: Mutex<()>,
    closed_since: Mutex<Option<Instant>>,
}

impl AppState {
    pub fn new(root: PathBuf, data_dir: PathBuf, port: u16, token: String, background: bool) -> Self {
        Self {
            jobs: Arc::new(JobManager::new(root.clone())),
            root,
            data_dir,
            port,
            token,
            background_mode: AtomicBool::new(background),
            exiting: AtomicBool::new(false),
            window_open: AtomicBool::new(!background),
            open_gui_requested: AtomicBool::new(false),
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
        if self.jobs.has_active_job() {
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
    let val: Value = serde_json::from_slice(&buf).map_err(|e| (400, format!("Invalid JSON: {e}")))?;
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
            json!({"app": APP_ID, "api": 1}),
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
                    "background": state.background_mode.load(Ordering::SeqCst),
                    "ytdlp": tools.has_ytdlp(),
                    "ffmpeg": tools.has_ffmpeg(),
                    "deno": tools.has_deno(),
                }),
                permitted,
            );
        }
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
            let mut prefs = config::load_preferences(&state.data_dir);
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

                let prefs = SavedPreferences {
                    settings,
                    urls,
                    recent,
                    ui: UiPreferences { advanced_open },
                    job,
                };
                match config::save_preferences(&state.data_dir, &prefs) {
                    Ok(()) => reply_json(req, 200, json!({"ok": true}), permitted),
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
                if !initial.is_empty() && std::path::Path::new(&initial).is_dir() {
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
