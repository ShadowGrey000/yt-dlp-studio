#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use yt_dlp_studio::config;
use yt_dlp_studio::extension_reg;
use yt_dlp_studio::gui;
use yt_dlp_studio::lock::{focus_existing_gui_window, SingleInstanceLock};
use yt_dlp_studio::runner::FinishedReport;
use yt_dlp_studio::server::{AppState, RunningServer};
use yt_dlp_studio::service_client::ServiceClient;
use yt_dlp_studio::tray::{Tray, TrayCommand};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
#[cfg(windows)]
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

#[cfg(windows)]
fn show_message_box(text: &str, is_error: bool) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK,
    };

    let wide_text: Vec<u16> = OsStr::new(text).encode_wide().chain(Some(0)).collect();
    let wide_title: Vec<u16> = OsStr::new("yt-dlp Studio")
        .encode_wide()
        .chain(Some(0))
        .collect();
    let flags = MB_OK | if is_error { MB_ICONERROR } else { MB_ICONINFORMATION };
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide_text.as_ptr(),
            wide_title.as_ptr(),
            flags,
        );
    }
}

#[cfg(not(windows))]
fn show_message_box(text: &str, is_error: bool) {
    if is_error {
        eprintln!("{text}");
    } else {
        println!("{text}");
    }
}

fn spawn_detached_self(arg: &str, hidden: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("Could not locate executable: {e}"))?;
    let spawn_once = |breakaway: bool| -> std::io::Result<()> {
        let mut cmd = Command::new(&exe);
        cmd.arg(arg)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            let mut flags = CREATE_NEW_PROCESS_GROUP;
            if hidden {
                flags |= CREATE_NO_WINDOW;
            }
            if breakaway {
                flags |= CREATE_BREAKAWAY_FROM_JOB;
            }
            cmd.creation_flags(flags);
        }
        cmd.spawn().map(|_| ())
    };

    if spawn_once(true).is_err() {
        spawn_once(false).map_err(|e| format!("Could not launch yt-dlp Studio ({arg}): {e}"))?;
    }
    Ok(())
}

fn service_is_ready(data_dir: &Path, port: u16) -> Option<String> {
    let token = config::read_token(data_dir)?;
    let url = format!("http://127.0.0.1:{port}/session");
    let resp = ureq::get(&url)
        .timeout(Duration::from_millis(800))
        .set("X-YTDLP-Token", &token)
        .call()
        .ok()?;
    if resp.status() == 200 {
        Some(token)
    } else {
        None
    }
}

fn ensure_background_service(data_dir: &Path, port: u16) -> Result<String, String> {
    if let Some(tok) = service_is_ready(data_dir, port) {
        return Ok(tok);
    }

    // Ensure token exists before spawning service
    let _ = config::load_or_create_token(data_dir)?;
    spawn_detached_self("--background", true)?;

    for _ in 0..50 {
        if let Some(tok) = service_is_ready(data_dir, port) {
            return Ok(tok);
        }
        thread::sleep(Duration::from_millis(120));
    }

    Err(format!(
        "Could not connect to the local yt-dlp Studio background service on port {port}.\nClose any older helper process and try again."
    ))
}

fn tray_tooltip(state: &AppState) -> String {
    let mut parts = Vec::new();
    for (count, label) in [
        (state.jobs.downloading_count(), "downloading"),
        (state.jobs.processing_count(), "processing"),
        (state.jobs.queue_count(), "in queue"),
    ] {
        if count > 0 {
            parts.push(format!("{count} {label}"));
        }
    }
    if parts.is_empty() {
        "yt-dlp Studio".to_string()
    } else {
        format!("yt-dlp Studio: {}", parts.join(", "))
    }
}

/// Title and text of the notification shown when downloads are done.
fn describe_report(report: &FinishedReport) -> (String, String) {
    match (report.finished, report.failed) {
        (1, 0) => ("Download finished".to_string(), report.last_title.clone()),
        (n, 0) => (format!("{n} downloads finished"), format!("Last: {}", report.last_title)),
        (0, 1) => ("Download failed".to_string(), format!("{}\n{}", report.last_title, report.last_error)),
        (0, n) => (format!("{n} downloads failed"), report.last_error.clone()),
        (n, f) => (format!("{n} finished, {f} failed"), report.last_error.clone()),
    }
}

fn run_background_service(root: std::path::PathBuf, data_dir: std::path::PathBuf, port: u16) {
    // Retry briefly in case a previous background instance is in the middle of shutting down.
    let mut service_lock = None;
    for _ in 0..25 {
        match SingleInstanceLock::try_acquire_named(&data_dir, "app.lock") {
            Ok(Some(lock)) => {
                service_lock = Some(lock);
                break;
            }
            Ok(None) => thread::sleep(Duration::from_millis(100)),
            Err(err) => {
                let _ = std::fs::write(data_dir.join("launch-error.txt"), &err);
                return;
            }
        }
    }
    let Some(_service_lock) = service_lock else {
        return;
    };

    let token = match config::load_or_create_token(&data_dir) {
        Ok(t) => t,
        Err(err) => {
            let _ = std::fs::write(data_dir.join("launch-error.txt"), &err);
            return;
        }
    };

    let state = Arc::new(AppState::new(root, data_dir.clone(), port, token, true));

    let app_settings = config::load_app_settings(&data_dir);
    state.jobs.apply_app_settings(&app_settings);
    state
        .jobs
        .set_auto_start_queue(app_settings.auto_start_queue);

    let mut server = match RunningServer::start(state.clone()) {
        Ok(srv) => srv,
        Err(err) => {
            let _ = std::fs::write(data_dir.join("launch-error.txt"), &err);
            return;
        }
    };

    state.updater.refresh_version();

    const TICK: Duration = Duration::from_millis(250);
    const SUBSCRIPTION_CHECK_EVERY: Duration = Duration::from_secs(20);
    let mut tray = Tray::show("yt-dlp Studio");
    let mut last_subscription_check: Option<Instant> = None;

    // Service loop. Opening or closing the desktop window does not affect it.
    loop {
        let mut quit = false;
        if let Some((tray, commands)) = &mut tray {
            tray.set_tooltip(&tray_tooltip(&state));
            while let Ok(command) = commands.try_recv() {
                match command {
                    TrayCommand::Open => state.open_gui_requested.store(true, Ordering::SeqCst),
                    TrayCommand::StartQueue => state.jobs.start_queue(),
                    TrayCommand::PauseQueue => state.jobs.pause_queue(),
                    TrayCommand::StopAll => state.jobs.cancel_all(),
                    TrayCommand::Quit => quit = true,
                }
            }
            if let Some(report) = state.jobs.take_finished_report() {
                if config::load_app_settings(&state.data_dir).notifications {
                    let (title, text) = describe_report(&report);
                    tray.notify(&title, &text, report.failed > 0);
                }
            }
        }
        if quit {
            state.exiting.store(true, Ordering::SeqCst);
            yt_dlp_studio::lock::close_gui_window();
            state.jobs.cancel_all();
            let deadline = Instant::now() + Duration::from_secs(6);
            while state.jobs.has_active_job() && Instant::now() < deadline {
                thread::sleep(TICK);
            }
            break;
        }

        // Starts scheduled downloads and retries that have become due.
        state.jobs.process_queue();
        if last_subscription_check.is_none_or(|t| t.elapsed() >= SUBSCRIPTION_CHECK_EVERY) {
            last_subscription_check = Some(Instant::now());
            state.subscriptions.check_due();
        }

        if state.open_gui_requested.swap(false, Ordering::SeqCst) {
            if !focus_existing_gui_window() {
                let _ = spawn_detached_self("--gui", false);
            }
        }
        if state.ready_to_close() {
            state.exiting.store(true, Ordering::SeqCst);
            break;
        }
        thread::sleep(TICK);
    }

    drop(tray);
    state.jobs.save_session_state();
    server.stop();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let background = args.iter().any(|a| a == "--background");
    let connect_ext = args.iter().any(|a| a == "--connect-extension");
    let disconnect_ext = args.iter().any(|a| a == "--disconnect-extension");
    let native_host_mode = args.iter().any(|a| a == "--native-host");

    if native_host_mode {
        let code = yt_dlp_studio::native_host::run_stdio_host();
        std::process::exit(code);
    }

    let root = config::app_root_dir();
    let data_dir = config::data_dir();

    if connect_ext {
        match extension_reg::connect_extension(&root, &data_dir) {
            Ok(msg) => show_message_box(&msg, false),
            Err(err) => {
                show_message_box(&err, true);
                std::process::exit(1);
            }
        }
        return;
    }

    if disconnect_ext {
        match extension_reg::disconnect_extension(&data_dir) {
            Ok(msg) => show_message_box(&msg, false),
            Err(err) => {
                show_message_box(&err, true);
                std::process::exit(1);
            }
        }
        return;
    }

    let port = config::configured_port();

    if background {
        run_background_service(root, data_dir, port);
        return;
    }

    // Desktop GUI window process (decoupled from the background download service!).
    let _gui_lock = match SingleInstanceLock::try_acquire_named(&data_dir, "gui.lock") {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            // GUI is already open — just focus it without touching the background service!
            let _ = focus_existing_gui_window();
            return;
        }
        Err(err) => {
            show_message_box(&format!("Could not start yt-dlp Studio:\n\n{err}"), true);
            std::process::exit(1);
        }
    };

    let token = match ensure_background_service(&data_dir, port) {
        Ok(t) => t,
        Err(err) => {
            let _ = std::fs::write(data_dir.join("launch-error.txt"), &err);
            show_message_box(&format!("Could not open yt-dlp Studio:\n\n{err}"), true);
            std::process::exit(1);
        }
    };

    let client = ServiceClient::connect(root, data_dir.clone(), port, token);
    if let Err(err) = gui::run_gui_client(client.clone()) {
        let _ = std::fs::write(data_dir.join("launch-error.txt"), &err);
        show_message_box(&format!("Could not open yt-dlp Studio:\n\n{err}"), true);
    }
    client.release_and_stop();
}
