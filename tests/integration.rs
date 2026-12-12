use serde_json::{json, Value};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

use yt_dlp_studio::config;
use yt_dlp_studio::model::{build_preview, generate_bat_script, DownloadSettings, Preset};
use yt_dlp_studio::server::{AppState, RunningServer};

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    listener.local_addr().unwrap().port()
}

#[test]
fn test_presets_and_bat_generation() {
    let mut settings = DownloadSettings::default();
    settings.apply_preset(Preset::Mp4Compatible);
    settings.output_template = "%(title)s.%(ext)s".to_string();
    settings.directory = r"C:\Videos\".to_string();

    let preview = build_preview(&settings, "https://www.youtube.com/watch?v=aqz-KE-bpKQ");
    assert!(preview.errors.is_empty(), "unexpected errors: {:?}", preview.errors);
    assert_eq!(preview.normalized_directory, r"C:\Videos");
    assert!(preview.command_text.contains("vcodec:h264,acodec:aac"));
    assert!(preview.command_text.contains("--remux-video"));
    assert!(preview.command_text.contains("--remote-components"));

    let bat = generate_bat_script(&preview, "yt-dlp").expect("generate .bat");
    assert!(bat.contains("%%(title)s.%%(ext)s"));
    assert!(bat.contains("@echo off"));
}

#[test]
fn test_http_api_auth_and_endpoints() {
    let port = free_port();
    let temp_dir = std::env::temp_dir().join(format!("ytdlp-studio-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let token = config::load_or_create_token(&temp_dir).unwrap();
    assert!(token.len() >= 32);

    let state = Arc::new(AppState::new(
        config::app_root_dir(),
        temp_dir.clone(),
        port,
        token.clone(),
        true,
    ));
    let mut server = RunningServer::start(state.clone()).expect("start http server");

    let base = format!("http://127.0.0.1:{port}");

    // 1. /ping works without token
    let ping: Value = ureq::get(&format!("{base}/ping"))
        .timeout(Duration::from_secs(2))
        .call()
        .expect("GET /ping")
        .into_json()
        .unwrap();
    assert_eq!(ping["app"], "ytdlp-studio");
    assert_eq!(ping["api"], 1);

    // 2. /session rejects missing token with 401
    let unauth = ureq::get(&format!("{base}/session"))
        .timeout(Duration::from_secs(2))
        .call();
    assert!(matches!(unauth, Err(ureq::Error::Status(401, _))));

    // 3. /session succeeds with valid token
    let session: Value = ureq::get(&format!("{base}/session"))
        .set("X-YTDLP-Token", &token)
        .timeout(Duration::from_secs(2))
        .call()
        .expect("GET /session")
        .into_json()
        .unwrap();
    assert_eq!(session["managed"], true);
    assert_eq!(session["background"], true);

    // 4. /preferences round-trip
    let save_resp: Value = ureq::post(&format!("{base}/preferences"))
        .set("X-YTDLP-Token", &token)
        .set("Content-Type", "application/json")
        .send_json(json!({
            "settings": {"downloadMode": "audio-only", "audioFormat": "flac"},
            "urls": "https://youtu.be/aqz-KE-bpKQ",
            "recent": ["C:\\Music"],
            "ui": {"advancedOpen": true},
            "job": null,
            "client": "test-client",
            "sequence": 1
        }))
        .expect("POST /preferences")
        .into_json()
        .unwrap();
    assert_eq!(save_resp["ok"], true);

    let prefs: Value = ureq::get(&format!("{base}/preferences"))
        .set("X-YTDLP-Token", &token)
        .call()
        .expect("GET /preferences")
        .into_json()
        .unwrap();
    assert_eq!(prefs["settings"]["audioFormat"], "flac");
    assert_eq!(prefs["ui"]["advancedOpen"], true);

    // 5. /native/pulse and /native/release
    let pulse: Value = ureq::post(&format!("{base}/native/pulse"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({"client": "ext-1"}))
        .expect("POST /native/pulse")
        .into_json()
        .unwrap();
    assert_eq!(pulse["ok"], true);
    assert_eq!(state.active_native_clients(), 1);

    let release: Value = ureq::post(&format!("{base}/native/release"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({"client": "ext-1"}))
        .expect("POST /native/release")
        .into_json()
        .unwrap();
    assert_eq!(release["ok"], true);
    assert_eq!(state.active_native_clients(), 0);

    // 6. /start rejects invalid payload with 400
    let bad_start = ureq::post(&format!("{base}/start"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({"urls": ["not-a-url"]}));
    assert!(matches!(bad_start, Err(ureq::Error::Status(400, _))));

    // 7. /status returns 404 for unknown job
    let missing_job = ureq::get(&format!("{base}/status?job_id=does-not-exist&cursor=0"))
        .set("X-YTDLP-Token", &token)
        .call();
    assert!(matches!(missing_job, Err(ureq::Error::Status(404, _))));

    server.stop();
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_app_settings_and_queue_operations() {
    use yt_dlp_studio::config::AppSettings;
    use yt_dlp_studio::model::build_payload_from_gui;
    use yt_dlp_studio::runner::JobManager;

    let temp_dir = std::env::temp_dir().join(format!("ytdlp-studio-settings-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();

    let mut app_cfg = AppSettings::default();
    app_cfg.theme = "midnight".to_string();
    app_cfg.font_size = 15.0;
    app_cfg.ui_scale = 1.15;
    app_cfg.density = "compact".to_string();
    app_cfg.max_concurrent = 10;
    app_cfg.max_concurrent_processing = 5;
    config::save_app_settings(&temp_dir, &app_cfg).unwrap();

    let loaded = config::load_app_settings(&temp_dir);
    assert_eq!(loaded, app_cfg);

    let mgr = JobManager::new(config::app_root_dir());
    let settings = DownloadSettings::default();
    // Adding 2 links at once should create 2 separate queue items and keep them in Queue
    let multi = build_payload_from_gui(
        &settings,
        &[
            "https://youtu.be/aqz-KE-bpKQ".into(),
            "https://youtu.be/dQw4w9WgXcQ".into(),
        ],
    );
    let ids = mgr.enqueue_per_link(&multi).unwrap();
    assert_eq!(ids.len(), 2);
    assert_eq!(mgr.queue_count(), 2);
    assert_eq!(mgr.active_count(), 0);

    // Edit settings of item 1 individually
    let mut audio_settings = DownloadSettings::default();
    audio_settings.download_mode = "audio-only".to_string();
    audio_settings.audio_format = "flac".to_string();
    let updated_p1 = build_payload_from_gui(&audio_settings, &["https://youtu.be/aqz-KE-bpKQ".into()]);
    mgr.update_queue_item(&ids[0], &updated_p1).unwrap();

    let items = mgr.list_queue();
    assert!(items[0].format_summary.contains("FLAC"));
    assert!(items[1].format_summary.contains("Video + audio"));

    mgr.move_queue_item(&ids[1], -1);
    let reordered = mgr.list_queue();
    assert_eq!(reordered[0].id, ids[1]);
    assert_eq!(reordered[1].id, ids[0]);

    mgr.remove_from_queue(&ids[0]);
    assert_eq!(mgr.queue_count(), 1);
    mgr.clear_queue();
    assert_eq!(mgr.queue_count(), 0);

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_delete_temp_and_unicode_files() {
    use yt_dlp_studio::runner::JobManager;

    let temp_dir = std::env::temp_dir().join(format!("ytdlp-studio-cleanup-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();

    let files = [
        "Sample Video.f401.mp4.part",
        "Sample Video.f401.mp4.part-Frag12.part",
        "Sample Video.f251.webm.part",
        "Sample Video.webp",
        "Sample Video.f401.mp4.ytdl",
        "هل تعاطيت مخدرات عنجد؟.f401.mp4.part",
        "unrelated-keep.mp4",
    ];
    for f in &files {
        std::fs::write(temp_dir.join(f), b"dummy").unwrap();
    }

    let deleted = JobManager::remove_disk_files_for_paths(
        &[
            "Sample Video.f401.mp4".to_string(),
            "هل تعاطيت مخدرات عنجد؟.f401.mp4".to_string(),
        ],
        &temp_dir.to_string_lossy(),
        &temp_dir,
    );
    assert_eq!(deleted, 6);
    assert!(temp_dir.join("unrelated-keep.mp4").is_file());
    assert!(!temp_dir.join("Sample Video.f401.mp4.part").exists());
    assert!(!temp_dir.join("Sample Video.webp").exists());
    assert!(!temp_dir.join("هل تعاطيت مخدرات عنجد؟.f401.mp4.part").exists());

    let _ = std::fs::remove_dir_all(&temp_dir);
}
