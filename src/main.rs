#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use yt_dlp_studio::config;
use yt_dlp_studio::extension_reg;
use yt_dlp_studio::gui;
use yt_dlp_studio::lock::{notify_existing_instance, SingleInstanceLock};
use yt_dlp_studio::server::{AppState, RunningServer};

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
        MessageBoxW(std::ptr::null_mut(), wide_text.as_ptr(), wide_title.as_ptr(), flags);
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

    // Acquire single-instance lock; if already running, ask the existing host to show its GUI.
    let _instance_lock = match SingleInstanceLock::try_acquire(&data_dir) {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            if !background && !notify_existing_instance(&data_dir, port) {
                show_message_box(
                    "yt-dlp Studio is still opening or closing. Wait a moment and try again.",
                    false,
                );
            }
            return;
        }
        Err(err) => {
            show_message_box(&format!("Could not start yt-dlp Studio:\n\n{err}"), true);
            std::process::exit(1);
        }
    };

    let token = match config::load_or_create_token(&data_dir) {
        Ok(t) => t,
        Err(err) => {
            show_message_box(&format!("Could not initialize settings:\n\n{err}"), true);
            std::process::exit(1);
        }
    };

    let state = Arc::new(AppState::new(
        root,
        data_dir.clone(),
        port,
        token,
        background,
    ));

    let app_settings = config::load_app_settings(&data_dir);
    state.jobs.set_max_concurrent(app_settings.max_concurrent);
    state
        .jobs
        .set_max_concurrent_processing(app_settings.max_concurrent_processing);
    state
        .jobs
        .set_auto_start_queue(app_settings.auto_start_queue);

    let mut server = match RunningServer::start(state.clone()) {
        Ok(srv) => srv,
        Err(err) => {
            let _ = std::fs::write(data_dir.join("launch-error.txt"), &err);
            show_message_box(
                &format!(
                    "Could not open yt-dlp Studio.\n\n{err}\n\nIf an older helper is running on port {port}, close it and try again."
                ),
                true,
            );
            std::process::exit(1);
        }
    };

    if background {
        // Headless on-demand mode invoked by Chrome/Edge Native Messaging.
        // If the user launches yt-dlp-studio.exe while we're running headless, promote to GUI!
        loop {
            if state.open_gui_requested.swap(false, Ordering::SeqCst) {
                if let Err(err) = gui::run_gui(state.clone()) {
                    let _ = std::fs::write(data_dir.join("launch-error.txt"), &err);
                }
                break;
            }
            if state.ready_to_close() {
                state.exiting.store(true, Ordering::SeqCst);
                break;
            }
            thread::sleep(Duration::from_millis(300));
        }
    } else if let Err(err) = gui::run_gui(state.clone()) {
        let _ = std::fs::write(data_dir.join("launch-error.txt"), &err);
        show_message_box(&format!("Could not open yt-dlp Studio:\n\n{err}"), true);
    }

    state.exiting.store(true, Ordering::SeqCst);
    state.jobs.cancel_all();
    server.stop();
}
