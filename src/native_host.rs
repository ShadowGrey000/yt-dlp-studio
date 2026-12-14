use serde_json::{json, Value};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crate::config;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
#[cfg(windows)]
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

fn send_message(val: &Value) {
    let Ok(body) = serde_json::to_vec(val) else {
        return;
    };
    let len = (body.len() as u32).to_le_bytes();
    let mut stdout = io::stdout().lock();
    let _ = stdout.write_all(&len);
    let _ = stdout.write_all(&body);
    let _ = stdout.flush();
}

fn read_exact_stdin(count: usize) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; count];
    let mut stdin = io::stdin().lock();
    stdin.read_exact(&mut buf).ok()?;
    Some(buf)
}

fn api_call(port: u16, token: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
    let url = format!("http://127.0.0.1:{port}{path}");
    let resp = if let Some(b) = body {
        ureq::post(&url)
            .timeout(Duration::from_secs(2))
            .set("X-YTDLP-Token", token)
            .set("Content-Type", "application/json")
            .send_json(b.clone())
    } else {
        ureq::get(&url)
            .timeout(Duration::from_secs(2))
            .set("X-YTDLP-Token", token)
            .call()
    };
    let r = resp.map_err(|e| e.to_string())?;
    r.into_json::<Value>().map_err(|e| e.to_string())
}

fn try_ready(data_dir: &Path, port: u16, client_id: &str) -> Option<String> {
    let token = config::read_token(data_dir)?;
    let session = api_call(port, &token, "/session", None).ok()?;
    if !session
        .get("managed")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return None;
    }
    api_call(
        port,
        &token,
        "/native/pulse",
        Some(&json!({"client": client_id})),
    )
    .ok()?;
    Some(token)
}

fn find_studio_exe(root: &Path) -> Option<std::path::PathBuf> {
    let exe_name = if cfg!(windows) {
        "yt-dlp-studio.exe"
    } else {
        "yt-dlp-studio"
    };
    if let Ok(cur) = std::env::current_exe() {
        if let Some(dir) = cur.parent() {
            let sibling = dir.join(exe_name);
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }
    let direct = root.join(exe_name);
    if direct.is_file() {
        return Some(direct);
    }
    None
}

fn connect_or_spawn(root: &Path, data_dir: &Path, port: u16, client_id: &str) -> Result<String, String> {
    if let Some(tok) = try_ready(data_dir, port, client_id) {
        return Ok(tok);
    }

    let studio_exe = find_studio_exe(root).ok_or_else(|| {
        "yt-dlp-studio.exe was not found next to the native host executable.".to_string()
    })?;

    let spawn_once = |breakaway: bool| -> io::Result<()> {
        let mut cmd = Command::new(&studio_exe);
        cmd.arg("--background")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            let flags = CREATE_NO_WINDOW
                | CREATE_NEW_PROCESS_GROUP
                | if breakaway { CREATE_BREAKAWAY_FROM_JOB } else { 0 };
            cmd.creation_flags(flags);
        }
        cmd.spawn().map(|_| ())
    };

    if spawn_once(true).is_err() {
        spawn_once(false).map_err(|e| format!("Could not start background host: {e}"))?;
    }

    for attempt in 0..50 {
        if let Some(tok) = try_ready(data_dir, port, client_id) {
            return Ok(tok);
        }
        // If a previous instance was finishing shutdown on attempt 0, retry spawning once after ~1.6s.
        if attempt == 8 {
            let _ = spawn_once(true).or_else(|_| spawn_once(false));
        }
        thread::sleep(Duration::from_millis(200));
    }

    Err(format!(
        "Could not start background downloads. Close any older helper on port {port} and reopen the extension."
    ))
}

pub fn run_stdio_host() -> i32 {
    let root = config::app_root_dir();
    let data_dir = config::data_dir();
    let port = config::configured_port();
    let client_id = uuid::Uuid::new_v4().to_string();
    let mut token = String::new();

    let result: Result<(), String> = (|| {
        let expected_origin = format!("chrome-extension://{}/", config::read_extension_id(&root));
        let args: Vec<String> = std::env::args().collect();
        if !args.iter().skip(1).any(|a| a == &expected_origin) {
            return Err(
                "This native connection is restricted to the yt-dlp Studio extension.".to_string(),
            );
        }

        let Some(header) = read_exact_stdin(4) else {
            return Ok(());
        };
        let len = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
        if len > 4096 {
            return Err("Native message too large.".to_string());
        }
        let Some(body) = read_exact_stdin(len) else {
            return Err("Unsupported native request.".to_string());
        };
        let msg: Value =
            serde_json::from_slice(&body).map_err(|_| "Unsupported native request.".to_string())?;
        if msg.get("type").and_then(|v| v.as_str()) != Some("connect") {
            return Err("Unsupported native request.".to_string());
        }

        token = connect_or_spawn(&root, &data_dir, port, &client_id)?;
        send_message(&json!({
            "ok": true,
            "key": token,
            "port": port,
        }));

        let closed = Arc::new(AtomicBool::new(false));
        let closed_watch = closed.clone();
        thread::spawn(move || {
            let mut stdin = io::stdin().lock();
            let mut byte = [0u8; 1];
            while matches!(stdin.read(&mut byte), Ok(n) if n > 0) {}
            closed_watch.store(true, Ordering::SeqCst);
        });

        while !closed.load(Ordering::SeqCst) {
            for _ in 0..50 {
                if closed.load(Ordering::SeqCst) {
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
            if !closed.load(Ordering::SeqCst) {
                let _ = api_call(
                    port,
                    &token,
                    "/native/pulse",
                    Some(&json!({"client": client_id})),
                );
            }
        }
        Ok(())
    })();

    if let Err(err) = result {
        send_message(&json!({"ok": false, "error": err}));
    }

    if !token.is_empty() {
        let _ = api_call(
            port,
            &token,
            "/native/release",
            Some(&json!({"client": client_id})),
        );
    }
    0
}
