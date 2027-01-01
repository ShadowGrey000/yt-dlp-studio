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
    // Keeps test files out of the user's Recycle Bin.
    std::env::set_var(yt_dlp_studio::file_ops::PERMANENT_DELETE_ENV, "1");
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

#[test]
fn test_extension_v4_api_endpoints() {
    let port = free_port();
    let temp_dir = std::env::temp_dir().join(format!("ytdlp-studio-v4api-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let token = config::load_or_create_token(&temp_dir).unwrap();

    let state = Arc::new(AppState::new(
        config::app_root_dir(),
        temp_dir.clone(),
        port,
        token.clone(),
        true,
    ));
    let mut server = RunningServer::start(state.clone()).expect("start http server");
    let base = format!("http://127.0.0.1:{port}");

    // 1. /app-settings GET & POST (live sync + rev bump)
    let saved_settings: Value = ureq::post(&format!("{base}/app-settings"))
        .set("X-YTDLP-Token", &token)
        .set("Content-Type", "application/json")
        .send_json(json!({
            "theme": "obsidian",
            "fontSize": 14.5,
            "uiScale": 1.1,
            "density": "spacious",
            "viewMode": "grid",
            "maxConcurrent": 6,
            "maxConcurrentProcessing": 3
        }))
        .expect("POST /app-settings")
        .into_json()
        .unwrap();
    assert_eq!(saved_settings["theme"], "obsidian");
    assert_eq!(saved_settings["viewMode"], "grid");
    assert_eq!(saved_settings["maxConcurrent"], 6);
    assert_eq!(saved_settings["maxConcurrentProcessing"], 3);
    assert!(state.app_settings_rev.load(std::sync::atomic::Ordering::SeqCst) >= 1);

    // 2. /queue/add adds 2 links individually without auto-starting
    let added: Value = ureq::post(&format!("{base}/queue/add"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({
            "urls": [
                "https://youtu.be/aqz-KE-bpKQ",
                "https://youtu.be/dQw4w9WgXcQ"
            ],
            "downloadMode": "video-audio",
            "resolution": "1080"
        }))
        .expect("POST /queue/add")
        .into_json()
        .unwrap();
    assert_eq!(added["count"], 2);
    let ids = added["ids"].as_array().unwrap();
    let id0 = ids[0].as_str().unwrap().to_string();
    let id1 = ids[1].as_str().unwrap().to_string();

    // 3. /state reflects queue_count = 2, queue_running = false, updated limits
    let snap: Value = ureq::get(&format!("{base}/state"))
        .set("X-YTDLP-Token", &token)
        .call()
        .expect("GET /state")
        .into_json()
        .unwrap();
    assert_eq!(snap["queue_count"], 2);
    assert_eq!(snap["queue_running"], false);
    assert_eq!(snap["active_count"], 0);
    assert_eq!(snap["max_concurrent"], 6);
    assert_eq!(snap["max_concurrent_processing"], 3);

    // 4. /queue/update edits a single queued item
    let upd: Value = ureq::post(&format!("{base}/queue/update"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({
            "id": id0,
            "payload": {
                "urls": ["https://youtu.be/aqz-KE-bpKQ"],
                "downloadMode": "audio-only",
                "audioFormat": "mp3"
            }
        }))
        .expect("POST /queue/update")
        .into_json()
        .unwrap();
    assert_eq!(upd["ok"], true);

    // 5. /queue/move reorders items
    let mv: Value = ureq::post(&format!("{base}/queue/move"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({"id": id1, "delta": -1}))
        .expect("POST /queue/move")
        .into_json()
        .unwrap();
    assert_eq!(mv["ok"], true);

    let snap2: Value = ureq::get(&format!("{base}/state"))
        .set("X-YTDLP-Token", &token)
        .call()
        .expect("GET /state after move")
        .into_json()
        .unwrap();
    let q = snap2["queue"].as_array().unwrap();
    assert_eq!(q[0]["id"], id1);
    assert_eq!(q[1]["id"], id0);
    assert!(q[1]["format_summary"].as_str().unwrap().contains("MP3"));

    // 6. /queue/apply-all updates every queued item
    let apply: Value = ureq::post(&format!("{base}/queue/apply-all"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({
            "settings": {
                "downloadMode": "video-audio",
                "resolution": "720",
                "videoContainer": "mp4"
            }
        }))
        .expect("POST /queue/apply-all")
        .into_json()
        .unwrap();
    assert_eq!(apply["updated"], 2);

    // 7. /queue/remove and /queue/clear
    ureq::post(&format!("{base}/queue/remove"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({"id": id0}))
        .expect("POST /queue/remove");
    assert_eq!(state.jobs.queue_count(), 1);

    ureq::post(&format!("{base}/queue/clear"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({}))
        .expect("POST /queue/clear");
    assert_eq!(state.jobs.queue_count(), 0);

    // 8. /jobs/delete-files returns structured counts
    let del: Value = ureq::post(&format!("{base}/jobs/delete-files"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({"status": "all"}))
        .expect("POST /jobs/delete-files")
        .into_json()
        .unwrap();
    assert_eq!(del["jobs_removed"], 0);
    assert_eq!(del["files_deleted"], 0);

    server.stop();
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_synced_vs_separate_settings_and_session_persistence() {
    use yt_dlp_studio::runner::JobManager;

    let port = free_port();
    let temp_dir = std::env::temp_dir().join(format!("ytdlp-studio-sync-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let token = config::load_or_create_token(&temp_dir).unwrap();

    let state = Arc::new(AppState::new(
        config::app_root_dir(),
        temp_dir.clone(),
        port,
        token.clone(),
        true,
    ));
    let mut server = RunningServer::start(state.clone()).expect("start http server");
    let base = format!("http://127.0.0.1:{port}");

    // 1. Default mode is Synced: extension update updates desktop too
    ureq::post(&format!("{base}/app-settings?scope=extension"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({"theme": "midnight", "fontSize": 14.0}))
        .expect("POST synced extension settings");

    let desktop_synced: Value = ureq::get(&format!("{base}/app-settings?scope=desktop"))
        .set("X-YTDLP-Token", &token)
        .call()
        .expect("GET desktop settings")
        .into_json()
        .unwrap();
    assert_eq!(desktop_synced["theme"], "midnight");
    assert_eq!(desktop_synced["syncSettings"], true);

    // 2. Switch to Separate mode: desktop & extension evolve independently
    ureq::post(&format!("{base}/sync-mode"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({"syncSettings": false, "source": "desktop"}))
        .expect("POST /sync-mode separate");

    ureq::post(&format!("{base}/app-settings?scope=extension"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({"theme": "amber", "fontSize": 12.0}))
        .expect("POST separate extension settings");

    ureq::post(&format!("{base}/app-settings?scope=desktop"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({"theme": "light", "fontSize": 15.5}))
        .expect("POST separate desktop settings");

    let ext_sep: Value = ureq::get(&format!("{base}/app-settings?scope=extension"))
        .set("X-YTDLP-Token", &token)
        .call()
        .unwrap()
        .into_json()
        .unwrap();
    let desk_sep: Value = ureq::get(&format!("{base}/app-settings?scope=desktop"))
        .set("X-YTDLP-Token", &token)
        .call()
        .unwrap()
        .into_json()
        .unwrap();
    assert_eq!(ext_sep["theme"], "amber");
    assert_eq!(desk_sep["theme"], "light");
    assert_eq!(ext_sep["syncSettings"], false);

    // 3. Queue item persists to session-state.json across JobManager restarts
    ureq::post(&format!("{base}/queue/add"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({
            "urls": ["https://youtu.be/aqz-KE-bpKQ"],
            "downloadMode": "audio-only",
            "audioFormat": "flac"
        }))
        .expect("POST /queue/add");

    server.stop();

    // Restart a brand-new JobManager against the same data_dir and verify queue survived!
    let restored = JobManager::new_with_data_dir(config::app_root_dir(), Some(temp_dir.clone()));
    assert_eq!(restored.queue_count(), 1);
    let q = restored.list_queue();
    assert!(q[0].format_summary.contains("FLAC"));

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_extension_cookies_txt_forwarding_and_privacy() {
    use yt_dlp_studio::model::build_execution_spec;
    use yt_dlp_studio::runner::JobManager;

    let mut payload = serde_json::Map::new();
    payload.insert("urls".into(), json!(["https://www.youtube.com/watch?v=aqz-KE-bpKQ"]));
    payload.insert("cookiesBrowser".into(), json!("chrome"));
    payload.insert(
        "cookiesTxt".into(),
        json!("# Netscape HTTP Cookie File\n.youtube.com\tTRUE\t/\tTRUE\t1799999999\tSID\tsecret\n"),
    );

    let spec = build_execution_spec(&payload).expect("valid execution spec with cookiesTxt");
    assert!(spec.cookies_txt.is_some());
    assert!(
        !spec.args.iter().any(|a| a == "--cookies-from-browser"),
        "should not pass --cookies-from-browser when extension cookiesTxt is supplied"
    );

    // Ensure session-state.json never persists raw cookiesTxt to disk
    let temp_dir = std::env::temp_dir().join(format!("ytdlp-studio-cookies-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let mgr = JobManager::new_with_data_dir(config::app_root_dir(), Some(temp_dir.clone()));
    mgr.enqueue_per_link(&payload).unwrap();
    let saved_json = std::fs::read_to_string(temp_dir.join("session-state.json")).unwrap();
    assert!(!saved_json.contains("secret"));
    assert!(!saved_json.contains("cookiesTxt"));

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_pipelined_download_and_processing_limits() {
    use yt_dlp_studio::runner::can_launch_slots;

    // 1 downloading, 1 processing:
    // File #1 downloads (1,0), then enters processing (0,1) -> file #2 MUST immediately start downloading!
    assert!(can_launch_slots(0, 0, 1, 1));
    assert!(!can_launch_slots(1, 0, 1, 1));
    assert!(can_launch_slots(0, 1, 1, 1));
    assert!(!can_launch_slots(1, 1, 1, 1));
    assert!(!can_launch_slots(0, 2, 1, 1));

    // 2 downloading, 1 processing:
    assert!(can_launch_slots(0, 0, 2, 1));
    assert!(can_launch_slots(1, 0, 2, 1));
    assert!(!can_launch_slots(2, 0, 2, 1));
    assert!(can_launch_slots(1, 1, 2, 1));
    assert!(!can_launch_slots(2, 1, 2, 1));
    assert!(!can_launch_slots(0, 2, 2, 1));

    // 1 downloading, 2 processing:
    assert!(can_launch_slots(0, 1, 1, 2));
    assert!(can_launch_slots(0, 2, 1, 2));
    assert!(!can_launch_slots(1, 2, 1, 2));
    assert!(!can_launch_slots(0, 3, 1, 2));

    // 2 downloading, 2 processing:
    assert!(can_launch_slots(1, 1, 2, 2));
    assert!(can_launch_slots(1, 2, 2, 2));
    assert!(!can_launch_slots(2, 2, 2, 2));
    assert!(!can_launch_slots(0, 3, 2, 2));
}

#[test]
fn test_playlist_json_parsing_and_detection() {
    use yt_dlp_studio::model::is_likely_playlist_url;
    use yt_dlp_studio::runner::{format_duration_label, parse_playlist_json};

    assert!(is_likely_playlist_url("https://www.youtube.com/playlist?list=PL123456"));
    assert!(is_likely_playlist_url("https://www.youtube.com/watch?v=abc123&list=PL123456"));
    assert!(is_likely_playlist_url("https://music.youtube.com/playlist?list=OLAK5uy_xyz"));
    assert!(is_likely_playlist_url("https://soundcloud.com/artist/sets/my-mix"));
    assert!(!is_likely_playlist_url("https://www.youtube.com/watch?v=aqz-KE-bpKQ"));

    assert_eq!(format_duration_label(Some(125.0)), "2:05");
    assert_eq!(format_duration_label(Some(3665.0)), "1:01:05");
    assert_eq!(format_duration_label(None), "—");

    let yt_music_json = json!({
        "_type": "playlist",
        "title": "Chill Synthwave Mix",
        "uploader": "Retro Channel",
        "entries": [
            {
                "id": "vid001",
                "title": "Track One",
                "duration": 215.0,
                "ie_key": "Youtube",
                "playlist_index": 1,
                "channel": "Artist A"
            },
            {
                "id": "deleted1",
                "title": "[Deleted video]",
                "ie_key": "Youtube"
            },
            {
                "id": "vid002",
                "title": "Track Two",
                "url": "https://music.youtube.com/watch?v=vid002",
                "duration": 180.0,
                "playlist_index": 3,
                "uploader": "Artist B"
            }
        ]
    });

    let parsed = parse_playlist_json(
        &yt_music_json,
        "https://music.youtube.com/playlist?list=PLsynth",
    );
    assert!(parsed.is_playlist);
    assert_eq!(parsed.title, "Chill Synthwave Mix");
    assert_eq!(parsed.uploader.as_deref(), Some("Retro Channel"));
    assert_eq!(parsed.entries.len(), 2);
    assert_eq!(parsed.entries[0].title, "Track One");
    assert_eq!(parsed.entries[0].url, "https://music.youtube.com/watch?v=vid001");
    assert_eq!(parsed.entries[0].duration_label, "3:35");
    assert_eq!(parsed.entries[1].title, "Track Two");
    assert_eq!(parsed.entries[1].index, 3);

    // Single video fallback
    let single_json = json!({
        "id": "aqz-KE-bpKQ",
        "title": "Big Buck Bunny",
        "webpage_url": "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
        "duration": 634.0
    });
    let single = parse_playlist_json(&single_json, "https://www.youtube.com/watch?v=aqz-KE-bpKQ");
    assert!(!single.is_playlist);
    assert_eq!(single.entries.len(), 1);
    assert_eq!(single.entries[0].title, "Big Buck Bunny");
    assert_eq!(single.entries[0].duration_label, "10:34");
}

#[test]
fn test_playlist_items_queue_titles_and_fetch_endpoint_validation() {
    let port = free_port();
    let temp_dir = std::env::temp_dir().join(format!("ytdlp-studio-plapi-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let token = config::load_or_create_token(&temp_dir).unwrap();

    let state = Arc::new(AppState::new(
        config::app_root_dir(),
        temp_dir.clone(),
        port,
        token.clone(),
        true,
    ));
    let mut server = RunningServer::start(state.clone()).expect("start http server");
    let base = format!("http://127.0.0.1:{port}");

    // 1. /playlist/fetch rejects invalid URL with 400
    let bad_fetch = ureq::post(&format!("{base}/playlist/fetch"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({"url": "not-a-valid-url"}));
    assert!(matches!(bad_fetch, Err(ureq::Error::Status(400, _))));

    // 2. /queue/add with expanded playlist items preserves titles, group metadata & forces no-playlist per item
    let added: Value = ureq::post(&format!("{base}/queue/add"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({
            "playlistMode": "yes-playlist",
            "playlistItems": "1-3",
            "playlistId": "pl-group-001",
            "playlistTitle": "Angelcore Mix",
            "playlistTotal": 2,
            "downloadMode": "video-audio",
            "resolution": "1080",
            "expandedPlaylist": true,
            "items": [
                {"url": "https://www.youtube.com/watch?v=vid1", "title": "Episode 1: Intro", "index": 1},
                {"url": "https://www.youtube.com/watch?v=vid2", "title": "Episode 2: Deep Dive", "index": 2}
            ]
        }))
        .expect("POST /queue/add with playlist items")
        .into_json()
        .unwrap();
    assert_eq!(added["count"], 2);

    let snap: Value = ureq::get(&format!("{base}/state"))
        .set("X-YTDLP-Token", &token)
        .call()
        .unwrap()
        .into_json()
        .unwrap();
    let q = snap["queue"].as_array().unwrap();
    assert_eq!(q.len(), 2);
    assert_eq!(q[0]["title"], "Episode 1: Intro");
    assert_eq!(q[1]["title"], "Episode 2: Deep Dive");
    assert_eq!(q[0]["playlist_id"], "pl-group-001");
    assert_eq!(q[0]["playlist_title"], "Angelcore Mix");
    assert_eq!(q[0]["playlist_index"], 1);
    assert_eq!(q[0]["playlist_total"], 2);
    assert_eq!(q[1]["playlist_id"], "pl-group-001");
    assert_eq!(q[1]["playlist_index"], 2);
    assert_eq!(q[0]["payload"]["playlistMode"], "no-playlist");
    assert_eq!(q[0]["payload"]["playlistItems"], "");

    // 3. /queue/apply-all preserves playlist item titles & playlist group metadata while updating format
    let apply: Value = ureq::post(&format!("{base}/queue/apply-all"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({
            "settings": {
                "downloadMode": "audio-only",
                "audioFormat": "mp3",
                "audioQuality": "320K"
            }
        }))
        .expect("POST /queue/apply-all")
        .into_json()
        .unwrap();
    assert_eq!(apply["updated"], 2);

    let snap2: Value = ureq::get(&format!("{base}/state"))
        .set("X-YTDLP-Token", &token)
        .call()
        .unwrap()
        .into_json()
        .unwrap();
    let q2 = snap2["queue"].as_array().unwrap();
    assert_eq!(q2[0]["title"], "Episode 1: Intro");
    assert_eq!(q2[1]["title"], "Episode 2: Deep Dive");
    assert_eq!(q2[0]["playlist_id"], "pl-group-001");
    assert_eq!(q2[0]["playlist_title"], "Angelcore Mix");
    assert!(q2[0]["format_summary"].as_str().unwrap().contains("MP3"));

    // 4. Add a standalone item alongside the playlist, then remove ONLY the playlist via /playlist/remove-queue
    ureq::post(&format!("{base}/queue/add"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({
            "urls": ["https://www.youtube.com/watch?v=standalone1"],
            "downloadMode": "video-audio"
        }))
        .expect("POST /queue/add standalone");
    assert_eq!(state.jobs.queue_count(), 3);

    let rm_pl: Value = ureq::post(&format!("{base}/playlist/remove-queue"))
        .set("X-YTDLP-Token", &token)
        .send_json(json!({"playlist_id": "pl-group-001"}))
        .expect("POST /playlist/remove-queue")
        .into_json()
        .unwrap();
    assert_eq!(rm_pl["removed"], 2);
    assert_eq!(state.jobs.queue_count(), 1);
    assert_eq!(
        state.jobs.list_queue()[0].urls[0],
        "https://www.youtube.com/watch?v=standalone1"
    );

    server.stop();
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_presets_subscriptions_and_schedule_endpoints() {
    let port = free_port();
    let temp_dir = std::env::temp_dir().join(format!("ytdlp-studio-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let token = config::load_or_create_token(&temp_dir).unwrap();
    // No tools in this folder, so nothing can start by accident.
    let state = Arc::new(AppState::new(temp_dir.clone(), temp_dir.clone(), port, token.clone(), true));
    let mut server = RunningServer::start(state.clone()).expect("start http server");
    let post = |path: &str, body: Value| -> Result<Value, u16> {
        match ureq::post(&format!("http://127.0.0.1:{port}{path}"))
            .set("X-YTDLP-Token", &token)
            .timeout(Duration::from_secs(5))
            .send_json(body)
        {
            Ok(response) => Ok(response.into_json().unwrap()),
            Err(ureq::Error::Status(code, _)) => Err(code),
            Err(e) => panic!("{path}: {e}"),
        }
    };

    // Presets keep the format but not the clip of one particular video.
    let settings = json!({"resolution": "720", "clipStart": "5"});
    assert_eq!(post("/presets/save", json!({"name": " ", "settings": settings})), Err(400));
    post("/presets/save", json!({"name": "Phone", "settings": settings})).unwrap();
    let saved = post("/presets/save", json!({"name": "phone", "settings": settings})).unwrap();
    assert_eq!(saved["presets"].as_array().unwrap().len(), 1);
    assert_eq!(saved["presets"][0]["settings"]["resolution"], "720");
    assert_eq!(saved["presets"][0]["settings"]["clipStart"], "");
    let left = post("/presets/delete", json!({"name": "phone"})).unwrap();
    assert_eq!(left["presets"], json!([]));

    // A queued item can be scheduled and unscheduled.
    let added = post("/queue/add", json!({"urls": ["https://example.com/v"]})).unwrap();
    let id = added["ids"][0].clone();
    post("/queue/schedule", json!({"id": id, "startAt": 4_000_000_000u64})).unwrap();
    assert_eq!(state.jobs.list_queue()[0].start_at, Some(4_000_000_000));
    assert!(!state.ready_to_close());
    post("/queue/schedule", json!({"id": id, "startAt": null})).unwrap();
    assert!(!state.jobs.has_scheduled());
    assert_eq!(post("/queue/schedule", json!({"id": "missing"})), Err(400));

    assert_eq!(post("/subscriptions/add", json!({"url": "file:///c:/x"})), Err(400));
    let sub = post("/subscriptions/add", json!({"url": "https://example.com/c", "intervalHours": 0})).unwrap();
    assert_eq!(sub["interval_hours"], 1);
    post("/subscriptions/update", json!({"id": sub["id"], "enabled": false})).unwrap();
    assert!(!state.subscriptions.any_enabled());
    post("/subscriptions/remove", json!({"id": sub["id"]})).unwrap();
    assert!(state.subscriptions.list().is_empty());

    std::fs::write(temp_dir.join("downloaded-video.txt"), "youtube abc").unwrap();
    post("/archive/clear", json!({})).unwrap();
    assert!(!temp_dir.join("downloaded-video.txt").exists());

    // Options that could run a program never reach yt-dlp.
    let risky = json!({"urls": ["https://example.com/v"], "extraArgs": "--exec calc"});
    assert_eq!(post("/queue/add", risky.clone()), Err(400));
    assert_eq!(post("/start", risky), Err(400));

    server.stop();
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_older_extension_keeps_newer_synced_settings() {
    let port = free_port();
    let temp_dir = std::env::temp_dir().join(format!("ytdlp-studio-oldext-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let token = config::load_or_create_token(&temp_dir).unwrap();
    let state = Arc::new(AppState::new(config::app_root_dir(), temp_dir.clone(), port, token.clone(), true));
    let mut server = RunningServer::start(state).expect("start http server");
    let save = |scope: &str, settings: Value| {
        ureq::post(&format!("http://127.0.0.1:{port}/preferences?scope={scope}"))
            .set("X-YTDLP-Token", &token)
            .send_json(json!({"settings": settings}))
            .expect("save preferences");
    };

    save("desktop", json!({"resolution": "720", "skipDownloaded": true}));
    save("extension", json!({"resolution": "1080"}));

    let settings = config::load_preferences_for_scope(&temp_dir, "desktop").settings;
    assert_eq!(settings["resolution"], "1080");
    assert_eq!(settings["skipDownloaded"], true);

    server.stop();
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_extension_lists_the_same_sponsor_categories() {
    let script = include_str!("../extension/shared.js");
    for (id, label) in yt_dlp_studio::model::SPONSOR_CATEGORIES {
        assert!(script.contains(&format!("['{id}', '{label}']")), "{id} is missing from extension/shared.js");
    }
}
