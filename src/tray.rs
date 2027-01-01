//! Notification-area icon of the background service. It also shows the notifications.

use std::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Open,
    StartQueue,
    PauseQueue,
    StopAll,
    Quit,
}

#[cfg(windows)]
pub use windows_impl::Tray;

#[cfg(windows)]
mod windows_impl {
    use super::{mpsc, TrayCommand};
    use std::cell::RefCell;
    use std::thread;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_WARNING,
        NIM_ADD, NIM_DELETE, NIM_MODIFY, NIN_BALLOONUSERCLICK, NOTIFYICONDATAW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
        DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW, PostMessageW, PostQuitMessage,
        RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, TrackPopupMenu, IDI_APPLICATION,
        MF_SEPARATOR, MF_STRING, MSG, TPM_NONOTIFY, TPM_RETURNCMD, WM_APP, WM_CLOSE, WM_DESTROY,
        WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW,
    };

    const ICON_ID: u32 = 1;
    /// `winresource` embeds the program icon under this number.
    const ICON_RESOURCE: usize = 1;
    const WM_TRAY: u32 = WM_APP + 1;
    const WM_REQUEST: u32 = WM_APP + 2;

    const MENU: &[(TrayCommand, &str)] = &[
        (TrayCommand::Open, "Open yt-dlp Studio"),
        (TrayCommand::StartQueue, "Start queue"),
        (TrayCommand::PauseQueue, "Pause queue"),
        (TrayCommand::StopAll, "Stop all downloads"),
        (TrayCommand::Quit, "Quit"),
    ];

    enum Request {
        Tooltip(String),
        Notify { title: String, text: String, warning: bool },
    }

    struct State {
        commands: mpsc::Sender<TrayCommand>,
        tooltip: String,
        taskbar_created: u32,
    }

    thread_local! {
        /// Belongs to the tray thread, the only one that runs the window procedure.
        static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// Copies text into a fixed buffer, always leaving room for the terminator.
    fn copy_text(target: &mut [u16], text: &str) {
        let limit = target.len() - 1;
        let mut length = 0;
        for c in text.chars() {
            let mut units = [0u16; 2];
            let units = c.encode_utf16(&mut units);
            if length + units.len() > limit {
                break;
            }
            target[length..length + units.len()].copy_from_slice(units);
            length += units.len();
        }
        target[length] = 0;
    }

    fn icon_data(window: HWND) -> NOTIFYICONDATAW {
        // SAFETY: an all-zero NOTIFYICONDATAW is valid.
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = window;
        data.uID = ICON_ID;
        data
    }

    unsafe fn add_icon(window: HWND, tooltip: &str) {
        let mut data = icon_data(window);
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = LoadIconW(GetModuleHandleW(std::ptr::null()), ICON_RESOURCE as *const u16);
        if data.hIcon.is_null() {
            data.hIcon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
        }
        copy_text(&mut data.szTip, tooltip);
        Shell_NotifyIconW(NIM_ADD, &data);
    }

    unsafe fn handle_request(window: HWND, request: Request) {
        let mut data = icon_data(window);
        match request {
            Request::Tooltip(text) => {
                data.uFlags = NIF_TIP;
                copy_text(&mut data.szTip, &text);
                STATE.with_borrow_mut(|s| {
                    if let Some(s) = s {
                        s.tooltip = text;
                    }
                });
            }
            Request::Notify { title, text, warning } => {
                data.uFlags = NIF_INFO;
                data.dwInfoFlags = if warning { NIIF_WARNING } else { NIIF_INFO };
                copy_text(&mut data.szInfoTitle, &title);
                copy_text(&mut data.szInfo, &text);
            }
        }
        Shell_NotifyIconW(NIM_MODIFY, &data);
    }

    unsafe fn choose_from_menu(window: HWND) -> Option<TrayCommand> {
        let menu = CreatePopupMenu();
        for (i, (command, label)) in MENU.iter().enumerate() {
            if *command == TrayCommand::Quit {
                AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            }
            AppendMenuW(menu, MF_STRING, i + 1, wide(label).as_ptr());
        }
        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);
        // Without this the menu stays open when the user clicks elsewhere.
        SetForegroundWindow(window);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY,
            point.x,
            point.y,
            0,
            window,
            std::ptr::null(),
        );
        DestroyMenu(menu);
        MENU.get((chosen as usize).checked_sub(1)?).map(|(command, _)| *command)
    }

    fn send(command: TrayCommand) {
        STATE.with_borrow(|s| {
            if let Some(s) = s {
                let _ = s.commands.send(command);
            }
        });
    }

    unsafe extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match message {
            WM_TRAY => match lparam as u32 {
                WM_LBUTTONUP | NIN_BALLOONUSERCLICK => send(TrayCommand::Open),
                WM_RBUTTONUP => {
                    if let Some(command) = choose_from_menu(window) {
                        send(command);
                    }
                }
                _ => {}
            },
            WM_REQUEST => handle_request(window, *Box::from_raw(lparam as *mut Request)),
            WM_CLOSE => {
                DestroyWindow(window);
            }
            WM_DESTROY => {
                Shell_NotifyIconW(NIM_DELETE, &icon_data(window));
                PostQuitMessage(0);
            }
            other => {
                // Explorer restarted, so the icon has to be added again.
                let tooltip = STATE.with_borrow(|s| {
                    s.as_ref()
                        .filter(|s| s.taskbar_created == other)
                        .map(|s| s.tooltip.clone())
                });
                match tooltip {
                    Some(tooltip) => add_icon(window, &tooltip),
                    None => return DefWindowProcW(window, message, wparam, lparam),
                }
            }
        }
        0
    }

    pub struct Tray {
        /// The window handle as a number, because raw pointers cannot move between threads.
        window: isize,
        thread: Option<thread::JoinHandle<()>>,
        tooltip: String,
    }

    impl Tray {
        /// Shows the icon. Commands chosen by the user arrive through the receiver.
        pub fn show(tooltip: &str) -> Option<(Self, mpsc::Receiver<TrayCommand>)> {
            let (commands, receiver) = mpsc::channel();
            let (ready, window) = mpsc::channel();
            let text = tooltip.to_string();
            let thread = thread::spawn(move || run(commands, &text, &ready));
            let window = window.recv().ok().filter(|w| *w != 0)?;
            Some((Self { window, thread: Some(thread), tooltip: tooltip.to_string() }, receiver))
        }

        pub fn set_tooltip(&mut self, text: &str) {
            if self.tooltip != text {
                self.tooltip = text.to_string();
                self.request(Request::Tooltip(text.to_string()));
            }
        }

        pub fn notify(&self, title: &str, text: &str, warning: bool) {
            self.request(Request::Notify { title: title.to_string(), text: text.to_string(), warning });
        }

        fn request(&self, request: Request) {
            let raw = Box::into_raw(Box::new(request));
            // SAFETY: the window procedure takes ownership of the box. If the message cannot be
            // posted nobody else has it, so it is freed here.
            unsafe {
                if PostMessageW(self.window as HWND, WM_REQUEST, 0, raw as LPARAM) == 0 {
                    drop(Box::from_raw(raw));
                }
            }
        }
    }

    impl Drop for Tray {
        fn drop(&mut self) {
            // SAFETY: posting to a window that is already gone fails without harm.
            unsafe { PostMessageW(self.window as HWND, WM_CLOSE, 0, 0) };
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn run(commands: mpsc::Sender<TrayCommand>, tooltip: &str, ready: &mpsc::Sender<isize>) {
        // Not the title of the main window, which other code looks up by name.
        let class_name = wide("YtDlpStudioTray");
        // SAFETY: the strings outlive the calls that use them, and the window, its procedure and
        // the message loop all stay on this thread.
        unsafe {
            let taskbar_created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
            STATE.set(Some(State { commands, tooltip: tooltip.to_string(), taskbar_created }));
            let mut class: WNDCLASSW = std::mem::zeroed();
            class.lpfnWndProc = Some(window_proc);
            class.hInstance = GetModuleHandleW(std::ptr::null());
            class.lpszClassName = class_name.as_ptr();
            RegisterClassW(&class);
            let window = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                class.hInstance,
                std::ptr::null(),
            );
            if !window.is_null() {
                add_icon(window, tooltip);
            }
            let _ = ready.send(window as isize);
            if window.is_null() {
                return;
            }
            let mut message: MSG = std::mem::zeroed();
            while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                DispatchMessageW(&message);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::copy_text;

        #[test]
        fn long_text_is_cut_between_characters() {
            let mut buffer = [1u16; 4];
            copy_text(&mut buffer, "ab😀");
            assert_eq!(buffer, [97, 98, 0, 1]);
            copy_text(&mut buffer, "a😀");
            assert_eq!(buffer[3], 0);
            assert_eq!(String::from_utf16(&buffer[..3]).unwrap(), "a😀");
        }
    }
}

/// There is no icon on other systems.
#[cfg(not(windows))]
pub struct Tray;

#[cfg(not(windows))]
impl Tray {
    pub fn show(_tooltip: &str) -> Option<(Self, mpsc::Receiver<TrayCommand>)> {
        None
    }
    pub fn set_tooltip(&mut self, _text: &str) {}
    pub fn notify(&self, _title: &str, _text: &str, _warning: bool) {}
}
