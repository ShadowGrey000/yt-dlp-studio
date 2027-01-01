//! Accepts links dragged from a browser onto the window.
//!
//! The window library only accepts files, so this registers its own OLE drop target.

/// Reads links from a dropped shortcut or text file.
fn read_dropped_file(path: &std::path::Path) -> Option<String> {
    const MAX_BYTES: u64 = 1_048_576;
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(extension.as_str(), "url" | "txt") {
        return None;
    }
    if std::fs::metadata(path).ok()?.len() > MAX_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(windows)]
mod ole {
    use super::read_dropped_file;
    use std::cell::Cell;
    use std::ffi::c_void;
    use windows::core::{implement, w, Result};
    use windows::Win32::Foundation::{HWND, POINTL, S_OK};
    use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
    use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::System::Ole::{
        IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, ReleaseStgMedium,
        CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE,
    };
    use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

    #[implement(IDropTarget)]
    pub(super) struct LinkTarget {
        pub(super) on_drop: Box<dyn Fn(String)>,
        pub(super) usable: Cell<bool>,
    }

    fn format(id: u16) -> FORMATETC {
        FORMATETC {
            cfFormat: id,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        }
    }

    fn formats() -> [u16; 3] {
        // SAFETY: the name is a valid, terminated string.
        let url = unsafe { RegisterClipboardFormatW(w!("UniformResourceLocatorW")) };
        [url as u16, CF_UNICODETEXT.0, CF_HDROP.0]
    }

    fn has_usable_format(data: &IDataObject) -> bool {
        // SAFETY: `data` is a live COM object and the format description outlives each call.
        // Compared with S_OK, because S_FALSE also counts as success but means "no".
        formats()
            .into_iter()
            .any(|id| unsafe { data.QueryGetData(&format(id)) } == S_OK)
    }

    pub(super) fn read_text(data: &IDataObject) -> Option<String> {
        formats().into_iter().find_map(|id| {
            // SAFETY: TYMED_HGLOBAL was requested, so on success the medium holds an HGLOBAL,
            // which stays valid until it is released below.
            unsafe {
                let mut medium = data.GetData(&format(id)).ok()?;
                let handle = medium.u.hGlobal;
                let text = if id == CF_HDROP.0 {
                    read_files(HDROP(handle.0))
                } else {
                    let start = GlobalLock(handle) as *const u16;
                    (!start.is_null()).then(|| {
                        let units = std::slice::from_raw_parts(start, GlobalSize(handle) / 2);
                        let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
                        let text = String::from_utf16_lossy(&units[..end]);
                        let _ = GlobalUnlock(handle);
                        text
                    })
                };
                ReleaseStgMedium(&mut medium);
                text.filter(|t| !t.trim().is_empty())
            }
        })
    }

    /// # Safety
    /// `drop` must be a valid HDROP.
    unsafe fn read_files(drop: HDROP) -> Option<String> {
        const COUNT_FILES: u32 = u32::MAX;
        let texts: Vec<String> = (0..DragQueryFileW(drop, COUNT_FILES, None))
            .filter_map(|i| {
                let mut buffer = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
                let length = DragQueryFileW(drop, i, Some(&mut buffer)) as usize;
                read_dropped_file(String::from_utf16_lossy(&buffer[..length]).as_ref())
            })
            .collect();
        (!texts.is_empty()).then(|| texts.join("\n"))
    }

    impl LinkTarget {
        /// Tells the source what happens on a drop, choosing from what it allows.
        ///
        /// # Safety
        /// `effect` must be null or valid, as OLE guarantees.
        unsafe fn answer(&self, effect: *mut DROPEFFECT) {
            if let Some(effect) = effect.as_mut() {
                let allowed = *effect;
                *effect = if !self.usable.get() {
                    DROPEFFECT_NONE
                } else if allowed.0 & DROPEFFECT_COPY.0 != 0 {
                    DROPEFFECT_COPY
                } else {
                    DROPEFFECT(allowed.0 & DROPEFFECT_LINK.0)
                };
            }
        }
    }

    #[allow(non_snake_case)]
    impl IDropTarget_Impl for LinkTarget_Impl {
        fn DragEnter(
            &self,
            data: Option<&IDataObject>,
            _keys: MODIFIERKEYS_FLAGS,
            _point: &POINTL,
            effect: *mut DROPEFFECT,
        ) -> Result<()> {
            self.usable.set(data.is_some_and(has_usable_format));
            // SAFETY: `effect` comes from OLE.
            unsafe { self.answer(effect) };
            Ok(())
        }

        fn DragOver(
            &self,
            _keys: MODIFIERKEYS_FLAGS,
            _point: &POINTL,
            effect: *mut DROPEFFECT,
        ) -> Result<()> {
            // SAFETY: `effect` comes from OLE.
            unsafe { self.answer(effect) };
            Ok(())
        }

        fn DragLeave(&self) -> Result<()> {
            Ok(())
        }

        fn Drop(
            &self,
            data: Option<&IDataObject>,
            _keys: MODIFIERKEYS_FLAGS,
            _point: &POINTL,
            effect: *mut DROPEFFECT,
        ) -> Result<()> {
            let text = data.and_then(read_text);
            self.usable.set(text.is_some());
            // SAFETY: `effect` comes from OLE.
            unsafe { self.answer(effect) };
            if let Some(text) = text {
                (self.on_drop)(text);
            }
            Ok(())
        }
    }

    pub fn register(window: isize, on_drop: Box<dyn Fn(String)>) -> std::result::Result<(), String> {
        let target: IDropTarget = LinkTarget { on_drop, usable: Cell::new(false) }.into();
        // SAFETY: called on the thread that owns `window`. OLE keeps its own reference to `target`.
        unsafe {
            OleInitialize(None).map_err(|e| e.to_string())?;
            RegisterDragDrop(HWND(window as *mut c_void), &target).map_err(|e| e.to_string())
        }
    }
}

/// Calls `on_drop` with the text of anything dropped on the window. Must run on the window's thread,
/// and the window must not accept drops already.
#[cfg(windows)]
pub fn register(window: isize, on_drop: Box<dyn Fn(String)>) -> Result<(), String> {
    ole::register(window, on_drop)
}

#[cfg(all(test, windows))]
mod tests {
    use super::ole::LinkTarget;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use windows::core::{w, Interface};
    use windows::Win32::Foundation::{HGLOBAL, POINTL};
    use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL};
    use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::{IDropTarget, OleInitialize, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE};
    use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
    use windows::Win32::UI::Shell::SHCreateDataObject;

    /// Builds what a browser provides when a link is dragged.
    unsafe fn dragged(format: u16, text: &str) -> IDataObject {
        let data: IDataObject = SHCreateDataObject(None, None, None).unwrap();
        let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
        let memory: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2).unwrap();
        std::ptr::copy_nonoverlapping(units.as_ptr(), GlobalLock(memory) as *mut u16, units.len());
        let _ = GlobalUnlock(memory);
        let description = FORMATETC {
            cfFormat: format,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let medium = STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: memory },
            pUnkForRelease: std::mem::ManuallyDrop::new(None),
        };
        data.SetData(&description, &medium, true).unwrap();
        data
    }

    #[test]
    fn receives_a_link_dragged_from_a_browser() {
        // SAFETY: every COM object is used on this thread only, after OLE is initialised on it.
        unsafe {
            OleInitialize(None).unwrap();
            let received = Rc::new(RefCell::new(Vec::new()));
            let sink = received.clone();
            let target: IDropTarget = LinkTarget {
                on_drop: Box::new(move |text| sink.borrow_mut().push(text)),
                usable: Cell::new(false),
            }
            .into();
            let point = POINTL::default();
            let keys = MODIFIERKEYS_FLAGS(0);

            let url_format = RegisterClipboardFormatW(w!("UniformResourceLocatorW")) as u16;
            let link = dragged(url_format, "https://example.com/v");
            // Browsers offer links as "link" or "copy" depending on what is dragged.
            let mut effect = DROPEFFECT(DROPEFFECT_COPY.0 | DROPEFFECT_LINK.0);
            target.DragEnter(&link, keys, point, &mut effect).unwrap();
            assert_eq!(effect, DROPEFFECT_COPY);
            let mut effect = DROPEFFECT_LINK;
            target.Drop(&link, keys, point, &mut effect).unwrap();
            assert_eq!(effect, DROPEFFECT_LINK);
            assert_eq!(*received.borrow(), ["https://example.com/v"]);

            let other = RegisterClipboardFormatW(w!("yt-dlp Studio test format")) as u16;
            let mut effect = DROPEFFECT_COPY;
            target.DragEnter(&dragged(other, "x"), keys, point, &mut effect).unwrap();
            assert_eq!(effect, DROPEFFECT_NONE);
            assert!(target.cast::<IDropTarget>().is_ok());
        }
    }

    #[test]
    fn reads_internet_shortcuts() {
        let dir = std::env::temp_dir().join(format!("ytdlp-drop-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let shortcut = dir.join("Video.url");
        std::fs::write(&shortcut, "[InternetShortcut]\r\nURL=https://example.com/v\r\n").unwrap();
        let text = super::read_dropped_file(&shortcut).unwrap();
        assert_eq!(crate::model::extract_recognized_links(&text), ["https://example.com/v"]);
        assert_eq!(super::read_dropped_file(&dir.join("movie.mp4")), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
