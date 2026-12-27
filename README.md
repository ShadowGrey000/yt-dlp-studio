# yt-dlp Studio v4.1.1 (Native Rust Edition)

A **100% native Rust** desktop GUI, decoupled headless download engine, queue & playlist manager, and Chrome/Edge Manifest V3 companion extension for [`yt-dlp`](https://github.com/yt-dlp/yt-dlp). Generate PowerShell/CMD commands or run pipelined concurrent downloads & FFmpeg post-processing with playlist selection/grouping, live progress, clipping, subtitles, SponsorBlock, and live browser cookie forwarding—with **zero browser window dependency** and **no Python runtime required for the app**.

<p align="center">
  <img src="Pics/main.png" alt="yt-dlp Studio Desktop App — Downloader Workspace" width="100%">
</p>

## One-command installation (Windows x64)

This downloads v4.1.2-r1, checks its SHA-256 hash and extracts it into `yt-dlp-studio-v4.1.2-r1` in your home folder. It stops if that folder already exists.

**Windows PowerShell**

```powershell
& { $ErrorActionPreference="Stop"; $d="$HOME/yt-dlp-studio-v4.1.2-r1"; $z=[IO.Path]::GetTempFileName(); try { curl.exe -fLsS "https://github.com/ShadowGrey000/yt-dlp-studio/releases/download/v4.1.2-r1/yt-dlp-studio-v4.1.2-windows-x64-portable.zip" -o $z; if ($LASTEXITCODE -or (Get-FileHash -LiteralPath $z).Hash -ne "b69f5da9c345bf795fc5fc5b95938660b78ecc4e508e6280417cbf687dbcb737") { throw "Download or checksum failed" }; New-Item -ItemType Directory -Path $d | Out-Null; tar.exe -xf $z -C $d; if ($LASTEXITCODE) { throw "Extraction failed" }; Invoke-Item -LiteralPath "$d/yt-dlp-studio" } finally { Remove-Item -LiteralPath $z } }
```

Open `yt-dlp-studio.exe` in the folder that opens. Keep the other files alongside it.

## Screenshots

| Chrome / Edge Companion Extension | Finished Downloads (Grouped Playlists) |
| :---: | :---: |
| <img src="Pics/extensions.png" alt="Chrome and Edge Extension Popup" width="100%"> | <img src="Pics/finished%20downloads.png" alt="Finished Downloads with Grouped Playlist Card" width="100%"> |
| **App Settings (Sync, Themes & Limits)** | **Setup & Extension Diagnostics** |
| <img src="Pics/app%20setting.png" alt="App Settings — Themes, Sync, and Concurrency Limits" width="100%"> | <img src="Pics/setup.png" alt="Setup and Extension Native Host Diagnostics" width="100%"> |

## What’s New in v4.1.1

- **Browser cookies stay with their site:** With extension cookies on, a link to a site such as `example.co.uk` also put the cookies of every other `.co.uk` site in the temporary cookie file. Only the cookies of the site itself are passed on now. YouTube links still include Google's cookies, which its sign-in needs.
- **Checked tool downloads:** `tools\download-tools.cmd` compares every download with the SHA-256 that GitHub lists for it.

## What’s New in v4.1.0

- **Interactive Playlist Picker (App & Extension):** Pasting a playlist link and clicking **Start download**, **Add to Queue**, or **Fetch playlist items** runs `yt-dlp --flat-playlist` first and opens a selectable playlist item list/modal so you can check/uncheck individual videos or audios, **Select all / Deselect all / Invert selection**, and filter by title before downloading.
- **Unified Grouped Playlist Cards:** Playlist tracks stay organized under **one collapsible Playlist card** (with a crisp vector chevron toggle) across **Active Downloads** (showing an overall playlist progress bar plus live downloading, FFmpeg processing, queued, and finished tracks together), **Queue**, and **Finished**, with one-click **Stop Playlist**, **Start Playlist**, **Remove Playlist**, **Open Folder**, **Resume Stopped**, **Retry Failed**, **Delete Files**, and **Clear** actions.
- **True Pipelined Download + FFmpeg Processing Limits:** Fixed concurrency scheduling so the moment one file finishes downloading and enters FFmpeg post-processing, the freed download slot immediately starts downloading the next file while the previous one processes (respecting both **Max Concurrent Downloads** and **Max Concurrent Processing** limits).
- **Full 6-Tab Chrome/Edge Extension Parity:** Upgraded the Manifest V3 browser extension (`extension/` & `yt-dlp-chrome-extension.zip`) with all 6 tabs (**Downloader**, **Queue**, **Active**, **Finished**, **Settings**, **Setup**), 5 themes, 4 view modes, inline queue editing, playlist picker & grouped playlist cards, and live browser session cookie forwarding via `chrome.cookies` (works even while Chrome/Edge is open, without writing cookies to persistent storage).
- **Synced or Separate Settings Mode:** Toggle between real-time synced desktop + extension settings or independent settings per surface (`/sync-mode`).
- **Decoupled Background Engine & Session Persistence:** Separated the headless background service (`--background`, `app.lock`) from the desktop GUI client (`gui.lock`, `ServiceClient`) so closing or reopening the desktop window never interrupts running downloads or extension sessions. Queue entries and download history persist across restarts in `session-state.json`.

## Highlights from v4.0.0

- **Complete Native Rust Rewrite (`egui` / `eframe`):** Two fast native binaries (`yt-dlp-studio.exe` and `yt-dlp-studio-native-host.exe`) with embedded Windows icon resources and custom DPI-independent vector-painted icons.
- **6-Tab Workspace & 4 View Modes:** Switch between **Cards**, **Grid**, **List**, and **Compact** views across **Queue**, **Active Downloads**, and **Finished**, plus 5 live themes (**Emerald Dark**, **Midnight Blue**, **Obsidian Violet**, **Warm Amber**, **Daylight Clean**), customizable **Font Size**, **UI Scale**, and **Layout Density**.
- **Lossless Unicode File Cleanup:** **Delete File / Delete All Files** removes final files plus `.part`, `.part-Frag*`, `.ytdl`, `.temp.*`, `.webp`, `.jpg`, `.vtt`, and `.srt` siblings (including Unicode/Arabic filenames).
- **Persistent Live Bottom Process Bar & Smart Resume Conflict Dialog:** Tracks active progress across every tab and offers **Move to Queue** or **Download Now (Move Active to Queue)** when download slots are busy.

## Architecture

```text
Desktop User (gui.lock)                      Chrome / Edge Extension (Manifest V3)
  │                                            │ (Native Messaging stdio)
  ▼                                            ▼
yt-dlp-studio.exe (GUI Client)               yt-dlp-studio-native-host.exe
  │  • Native Rust egui desktop UI             │   (validates extension_id,
  │  • Async HTTP ServiceClient poller         │    spawns --background on demand,
  │  • Native folder/save dialogs (rfd)        │    heartbeats /native/pulse)
  │                                            │
  └──────────────► 127.0.0.1:9876 ◄────────────┘
                         │
                         ▼
          yt-dlp-studio.exe --background (app.lock)
            • Authenticated local HTTP API & session-state.json
            • Playlist fetcher (--flat-playlist) & group metadata
            • Pipelined DL / FFmpeg concurrency & queue scheduler
            • Lossless UTF-8 yt-dlp / FFmpeg runner & temp cookie cleanup
                         │
                         ▼
tools/yt-dlp.exe + tools/ffmpeg.exe + tools/ffprobe.exe + tools/deno.exe
```

## Project Structure

| File / Folder | Purpose |
| --- | --- |
| `Cargo.toml` / `build.rs` | Rust crate configuration (`v4.1.1`) and Windows icon/version resource embedding (`studio.ico`). |
| `src/main.rs` | Main entry point (`yt-dlp-studio.exe`) launching the decoupled GUI client, `--background` service, `--connect-extension`, and `--disconnect-extension`. |
| `src/bin/native_host.rs` | Console stdio entry point (`yt-dlp-studio-native-host.exe`) invoked by Chrome/Edge Native Messaging. |
| `src/gui.rs` | Native `egui`/`eframe` desktop interface (all 6 tabs, playlist picker modal, grouped playlist cards, 4 view modes, bottom process bar, modals, and toasts). |
| `src/service_client.rs` | Background-polled HTTP client connecting the desktop GUI process to the headless local service. |
| `src/theme.rs` | 5 built-in themes + live font size, UI zoom, and layout density engine. |
| `src/icons.rs` | Custom vector-painted `egui::Painter` icons (DPI-independent, zero missing Unicode glyphs). |
| `src/model.rs` | Settings schema, presets, URL & playlist detection, strict validation, argv builder, PowerShell/CMD quoting, and `.bat` script generator. |
| `src/runner.rs` | Multi-job & queue scheduler, pipelined download/FFmpeg concurrency, `--flat-playlist` fetcher, playlist group controls, session persistence, and disk file cleanup. |
| `src/server.rs` | Local authenticated HTTP API (`127.0.0.1:9876`) serving both the desktop GUI and browser extension. |
| `src/config.rs` | Atomic `%LOCALAPPDATA%\yt-dlp-studio\connection.json` storage for tokens, synced/separate preferences, and app settings. |
| `src/tools.rs` | Automatic discovery of `yt-dlp`, `ffmpeg`, `ffprobe`, and `deno` in `tools\` or on `PATH`. |
| `src/extension_reg.rs` | Chrome & Edge Native Messaging registry registration (`com.ytdlp.studio`) and one-click extension bundle extraction/browser launch. |
| `src/native_host.rs` | Chrome/Edge 4-byte length-prefixed JSON stdio Native Messaging host. |
| `src/lock.rs` | Named single-instance file locks (`app.lock`, `gui.lock`) and existing-window focus handoff. |
| `extension/` | Unpacked Manifest V3 browser extension source (`manifest.json`, `popup.html`, `styles.css`, `app.js`, `icons/`). |
| `yt-dlp-chrome-extension.zip` | Packaged Manifest V3 browser extension archive for distribution & one-click setup. |
| `tests/integration.rs` | Unit, HTTP API, playlist parsing/grouping, pipelined concurrency, synced/separate settings, cookie privacy, and cleanup tests. |
| `native-settings.json` | Allowed Chrome/Edge extension ID for Native Messaging. |
| `tools/download-tools.cmd` | Downloads standalone `yt-dlp.exe`, `ffmpeg.exe`, `ffprobe.exe`, and `deno.exe` into `tools\`. |

## Building & Running from Source

### Prerequisites

- **Rust toolchain** (MSVC target on Windows: `x86_64-pc-windows-msvc`)

### 1. Download External Media Tools (Optional)

Run the included script to automatically fetch standalone **`yt-dlp.exe`**, **`ffmpeg.exe`**, **`ffprobe.exe`**, and **`deno.exe`** into `tools\`:

```cmd
tools\download-tools.cmd
```

*(Pass `--force` to re-download tools if they already exist.)*

### 2. Build Release Binaries

```powershell
cargo build --release
```

This builds:
- `target\release\yt-dlp-studio.exe` — Main native desktop app (`--background`, `--connect-extension`, `--disconnect-extension`)
- `target\release\yt-dlp-studio-native-host.exe` — Native Messaging host for Chrome/Edge

Copy both executables next to `native-settings.json` and `tools\` (or run directly with `cargo run --release`).

### 3. Run Tests

```powershell
cargo test
```

### 4. Browser Extension Setup (Optional)

1. Open **yt-dlp Studio** → **Setup & Extension** → click **Add to Chrome** or **Add to Edge**.
   - This automatically extracts `yt-dlp-chrome-extension.zip`, connects the Native Messaging host, copies the folder path to your clipboard, and opens your browser’s Extensions page.
2. Turn on **Developer mode**, click **Load unpacked**, press **`Ctrl+V`**, and select the folder.

## Runtime Data & Security

- User settings, appearance preferences, and the local authentication token are stored in `%LOCALAPPDATA%\yt-dlp-studio\connection.json` (overrideable via `YTDLP_STUDIO_DATA` and `YTDLP_STUDIO_PORT`).
- **Never commit or share `connection.json` or your connection key.**
- The previous Python v3.2.1 edition is preserved on git branch/tag `backup-python-v3.2.1`.

## License

Copyright © 2026 ShadowGrey000. All Rights Reserved. Free for personal, non-commercial use. See [LICENSE](LICENSE) for details.

Third-party tools bundled in releases (`yt-dlp`, `FFmpeg`, `Deno`) remain under their respective licenses—see `licenses/THIRD-PARTY-NOTICES.txt`.
