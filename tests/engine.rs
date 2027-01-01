//! Runs the download engine against a fake yt-dlp.

use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use yt_dlp_studio::config::AppSettings;
use yt_dlp_studio::file_ops::PERMANENT_DELETE_ENV;
use yt_dlp_studio::runner::{unix_now, JobManager, JobSnapshot, JobStatus, PlaylistEntry, PlaylistFetchResult};
use yt_dlp_studio::subscriptions::SubscriptionManager;

/// Compiles the fake once for all tests.
fn fake_ytdlp() -> &'static Path {
    static FAKE: OnceLock<PathBuf> = OnceLock::new();
    FAKE.get_or_init(|| {
        // Keeps test files out of the user's Recycle Bin.
        std::env::set_var(PERMANENT_DELETE_ENV, "1");
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_ytdlp.rs");
        let output = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("fake-ytdlp-{}{}", std::process::id(), std::env::consts::EXE_SUFFIX));
        let status = Command::new("rustc").arg(source).arg("-o").arg(&output).status().unwrap();
        assert!(status.success(), "the fake yt-dlp did not compile");
        output
    })
}

struct Setup {
    root: PathBuf,
    jobs: JobManager,
}

impl Setup {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("ytdlp-engine-{}", uuid::Uuid::new_v4()));
        for folder in ["tools", "data", "out"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let name = format!("yt-dlp{}", std::env::consts::EXE_SUFFIX);
        std::fs::copy(fake_ytdlp(), root.join("tools").join(name)).unwrap();
        let jobs = JobManager::new_with_data_dir(root.clone(), Some(root.join("data")));
        Self { root, jobs }
    }

    fn out(&self, name: &str) -> PathBuf {
        self.root.join("out").join(name)
    }

    fn payload(&self, name: &str) -> Map<String, Value> {
        let payload = json!({
            "urls": [format!("https://example.com/{name}")],
            "directory": self.root.join("out").to_string_lossy(),
        });
        payload.as_object().unwrap().clone()
    }

    fn wait_for(&self, what: &str, done: impl Fn(&JobManager) -> bool) {
        let start = Instant::now();
        while !done(&self.jobs) {
            assert!(start.elapsed() < Duration::from_secs(20), "timed out waiting for: {what}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn run(&self, payload: &Map<String, Value>) -> JobSnapshot {
        let id = self.jobs.start_job(payload).unwrap();
        self.finish(&id)
    }

    fn finish(&self, id: &str) -> JobSnapshot {
        self.wait_for("the download", |jobs| {
            jobs.get_snapshot(id, 0).is_some_and(|j| j.status.is_terminal())
        });
        self.jobs.get_snapshot(id, 0).unwrap()
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn deleting_a_download_leaves_other_files_alone() {
    let setup = Setup::new();
    let id = setup.jobs.start_job(&setup.payload("slow")).unwrap();
    setup.wait_for("the download to begin", |_| setup.out("slow.en.vtt").exists());

    // The user saves files in the same folder, and another download runs there.
    let others = ["holiday.jpg", "notes.srt", "other video.mp4.part", "slower.jpg"];
    for name in others {
        std::fs::write(setup.out(name), "mine").unwrap();
    }
    std::fs::write(setup.out("finish"), "").unwrap();
    assert_eq!(setup.finish(&id).status, JobStatus::Finished);

    assert_eq!(setup.jobs.delete_job_files(&id), Ok(2));
    assert!(!setup.out("slow.mp4").exists() && !setup.out("slow.en.vtt").exists());
    for name in others {
        assert!(setup.out(name).exists(), "{name} was deleted");
    }
}

#[test]
fn a_running_download_survives_a_crash() {
    let setup = Setup::new();
    let id = setup.jobs.start_job(&setup.payload("slow")).unwrap();

    // What a fresh start would read if the app were killed right now.
    let after_crash = JobManager::new_with_data_dir(setup.root.clone(), Some(setup.root.join("data")));
    let restored = after_crash.get_snapshot(&id, 0).expect("the download was lost");
    assert_eq!(restored.status, JobStatus::Cancelled);
    assert!(restored.phase_label.contains("Resume"));

    std::fs::write(setup.out("finish"), "").unwrap();
    setup.finish(&id);
}

#[test]
fn temporary_problems_are_retried_and_then_reported() {
    let setup = Setup::new();
    setup.jobs.apply_app_settings(&AppSettings { auto_retries: 1, ..Default::default() });
    let before = unix_now();
    setup.jobs.start_job(&setup.payload("offline")).unwrap();
    setup.wait_for("the retry to be queued", |jobs| jobs.queue_count() == 1);

    assert!(setup.jobs.list_jobs().is_empty());
    let waiting = setup.jobs.list_queue().remove(0);
    assert!(waiting.start_at.unwrap() >= before + 15);
    assert!(waiting.note.unwrap().contains("retry 1 of 1"));
    assert_eq!(setup.jobs.take_finished_report(), None);

    // The time has come, although the queue was never started.
    setup.jobs.schedule_queue_item(&waiting.id, Some(unix_now())).unwrap();
    setup.wait_for("the second failure", |jobs| {
        jobs.list_jobs().first().is_some_and(|j| j.status == JobStatus::Error)
    });
    let job = setup.jobs.list_jobs().remove(0);
    assert_eq!(job.phase_label, "Could not find that website");
    assert!(job.error_hint.unwrap().contains("internet connection"));
    assert_eq!(setup.jobs.queue_count(), 0);
    let report = setup.jobs.take_finished_report().unwrap();
    assert_eq!((report.finished, report.failed), (0, 1));
    assert_eq!(setup.jobs.take_finished_report(), None);
}

#[test]
fn lasting_problems_are_not_retried() {
    let setup = Setup::new();
    setup.jobs.apply_app_settings(&AppSettings { auto_retries: 3, ..Default::default() });
    let job = setup.run(&setup.payload("private"));
    assert_eq!((job.status, job.phase_label.as_str()), (JobStatus::Error, "This video is private"));
    assert_eq!(setup.jobs.queue_count(), 0);
}

#[test]
fn known_items_are_skipped_until_asked_for_again() {
    let setup = Setup::new();
    let mut payload = setup.payload("clip");
    payload.insert("skipDownloaded".into(), json!(true));
    assert!(!setup.run(&payload).skipped);

    let second = setup.run(&payload);
    assert!(second.skipped && second.status == JobStatus::Finished);

    let id = setup.jobs.retry_job(&second.job_id).unwrap();
    assert!(!setup.finish(&id).skipped);

    // Having the video does not count as having its audio.
    payload.insert("downloadMode".into(), json!("audio-only"));
    assert!(!setup.run(&payload).skipped);
}

#[test]
fn the_speed_limit_yields_to_the_users_own() {
    let setup = Setup::new();
    setup.jobs.apply_app_settings(&AppSettings { speed_limit_mb: 2.0, ..Default::default() });
    let mut payload = setup.payload("fast");
    payload.insert("extraArgs".into(), json!("-r 5M"));
    setup.run(&payload);
    let args = std::fs::read_to_string(setup.out("fast.args")).unwrap();
    let args: Vec<&str> = args.lines().collect();
    assert_eq!(args[..2], ["--limit-rate", "2097152"]);
    // yt-dlp uses the last one it is given.
    assert!(args.iter().position(|a| *a == "-r").unwrap() > 1);
}

#[test]
fn scheduled_items_wait_for_their_time() {
    let setup = Setup::new();
    let mut later = setup.payload("later");
    later.insert("startAt".into(), json!(unix_now() + 3600));
    setup.jobs.enqueue_per_link(&later).unwrap();
    setup.jobs.enqueue_per_link(&setup.payload("now")).unwrap();
    assert!(setup.jobs.has_scheduled());

    setup.jobs.process_queue();
    assert_eq!((setup.jobs.queue_count(), setup.jobs.list_jobs().len()), (2, 0));

    // Starting the queue runs the ordinary item, although the scheduled one is first.
    setup.jobs.start_queue();
    setup.wait_for("the ordinary item", |_| setup.out("now.mp4").exists());
    let queue = setup.jobs.list_queue();
    assert_eq!(queue.len(), 1);
    assert!(queue[0].urls[0].ends_with("later") && !queue[0].payload.contains_key("startAt"));

    // The schedule survives a restart.
    let restarted = JobManager::new_with_data_dir(setup.root.clone(), Some(setup.root.join("data")));
    assert!(restarted.has_scheduled());
    setup.wait_for("everything to stop", |jobs| !jobs.has_active_job());
}

fn listing(ids: &[(&str, bool)]) -> PlaylistFetchResult {
    PlaylistFetchResult {
        source_url: "https://example.com/channel".into(),
        title: "My channel".into(),
        uploader: None,
        is_playlist: true,
        entries: ids
            .iter()
            .enumerate()
            .map(|(i, (id, upcoming))| PlaylistEntry {
                index: i + 1,
                id: id.to_string(),
                title: id.to_string(),
                url: format!("https://example.com/{id}"),
                duration: None,
                duration_label: String::new(),
                uploader: None,
                thumbnail: None,
                upcoming: *upcoming,
            })
            .collect(),
    }
}

#[test]
fn subscriptions_download_only_new_videos() {
    let setup = Setup::new();
    let subscriptions = SubscriptionManager::new(setup.root.join("data"), setup.jobs.clone());
    let settings = setup.payload("unused");
    let added = subscriptions.add("https://example.com/channel", &settings, 12).unwrap();
    assert!(subscriptions.add("https://example.com/channel", &settings, 12).is_err());

    assert_eq!(subscriptions.finish_check(&added.id, Ok(listing(&[("old", false)]))), 0);
    assert_eq!(subscriptions.finish_check(&added.id, Err("Offline".into())), 0);
    assert_eq!(subscriptions.list()[0].status, "Offline");

    let now = listing(&[("premiere", true), ("new", false), ("old", false)]);
    assert_eq!(subscriptions.finish_check(&added.id, Ok(now)), 1);
    setup.wait_for("the new video", |_| setup.out("new.mp4").exists());
    assert!(!setup.out("old.mp4").exists());

    // Everything is remembered after a restart, and the premiere counts once it is online.
    setup.wait_for("everything to stop", |jobs| !jobs.has_active_job());
    let restarted = SubscriptionManager::new(setup.root.join("data"), setup.jobs.clone());
    assert_eq!(restarted.list()[0].title, "My channel");
    let later = listing(&[("premiere", false), ("new", false), ("old", false)]);
    assert_eq!(restarted.finish_check(&added.id, Ok(later)), 1);
    setup.wait_for("the premiere", |_| setup.out("premiere.mp4").exists());
    setup.wait_for("everything to stop", |jobs| !jobs.has_active_job());
}

#[test]
fn a_subscription_check_reads_the_channel_and_queues_new_videos() {
    let setup = Setup::new();
    let publish = |names: &[&str]| {
        let entries: Vec<Value> = names
            .iter()
            .map(|n| json!({"_type": "url", "id": n, "title": n, "url": format!("https://example.com/{n}")}))
            .collect();
        let listing = json!({"_type": "playlist", "title": "Channel", "entries": entries});
        std::fs::write(setup.root.join("listing.json"), listing.to_string()).unwrap();
    };
    let subscriptions = SubscriptionManager::new(setup.root.join("data"), setup.jobs.clone());
    let check = || {
        subscriptions.request_check(None).unwrap();
        subscriptions.check_due();
        setup.wait_for("the check", |_| !subscriptions.is_checking());
        subscriptions.list()[0].clone()
    };

    publish(&["old"]);
    subscriptions.add("https://example.com/channel", &setup.payload("unused"), 12).unwrap();
    let first = check();
    assert!(first.ready, "{}", first.status);
    assert_eq!(first.title, "Channel");
    assert!(setup.jobs.list_jobs().is_empty());

    publish(&["new", "old"]);
    assert_eq!(check().status, "Found 1 new");
    setup.wait_for("the download", |jobs| jobs.list_jobs().iter().any(|j| j.status == JobStatus::Finished));
    assert!(setup.out("new.mp4").is_file() && !setup.out("old.mp4").exists());
}
