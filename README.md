# yt-dlp Studio v4.0.0 (Native Rust Edition)

A **100% native Rust** desktop GUI, local authenticated download engine, queue manager, and Chrome/Edge Native Messaging host for [`yt-dlp`](https://github.com/yt-dlp/yt-dlp). Generate PowerShell/CMD commands or run concurrent downloads with live progress, FFmpeg post-processing, clipping, subtitles, SponsorBlock, and browser cookie support—with **zero browser window dependency** and **no Python runtime required for the app**.

## What’s New in v4.0.0

- **Complete Native Rust Rewrite (`egui` / `eframe`):** Replaced the Python backend (`ytdlp_bridge.py`, `studio_launcher.pyw`, `native_host.py`), HTML/JS desktop UI, and all 5 `.NET` helper executables with two fast native binaries (`yt-dlp-studio.exe` and `yt-dlp-studio-native-host.exe`) with embedded Windows icon resources and crisp custom vector-painted icons.
- **6-Tab Workspace:**
  - **Downloader:** Rebalanced 2-column layout with URL recognition, presets (`MP4 compatible`, `4K video`, `MP3 + cover`, `1080p + subtitles`), native Windows folder picker (`rfd`), recent folders, filename templates, collapsible finishing touches, live PowerShell/CMD preview, `.bat` export, and flag breakdown.
  - **Queue:** Per-link queuing (multiple URLs are queued one-by-one without auto-starting), inline **Edit Settings** per queued item, **Apply Downloader Settings to All**, reordering (`Up`/`Down`), **Start Queue** / **Pause Queue**, and **Start Now**.
  - **Active Downloads:** Dedicated live monitor for running downloads with smooth 60 FPS progress bars, 4-stage visual progress tracker, speed/size/ETA/stream metrics, expandable per-job logs, and **Stop All**.
  - **Finished:** Dedicated history tab with `All / Completed / Failed / Stopped` filters, **Open File**, **Open Folder**, **Resume Stopped**, **Redownload Failed**, **Delete File / Delete All Files** (removes final files plus `.part`, `.part-Frag*`, `.ytdl`, `.temp.*`, `.webp`, `.jpg`, `.vtt`, `.srt` including Unicode/Arabic filenames), and **Clear List**.
  - **App Settings:** 5 live themes (**Emerald Dark**, **Midnight Blue**, **Obsidian Violet**, **Amber Studio**, **Clean Light**), customizable **Font Size**, **UI Scale (Zoom)**, **Layout Spacing** (`Compact` / `Comfortable` / `Spacious`), and separate custom concurrency controls for **Max Concurrent Downloads (1–32)** and **Max Concurrent Processing / FFmpeg (1–16)**.
  - **Setup & Extension:** Live tool diagnostics (`yt-dlp`, `FFmpeg`, `ffprobe`, `Deno`), connection key viewer/copy, and one-click **Add to Chrome** / **Add to Edge** / **Open Extension Folder** / **Connect Native Host** / **Disconnect** / **Export `.zip`** actions.
- **4 View Modes:** Switch between **Cards**, **Grid**, **List**, and **Compact** views across **Queue**, **Active Downloads**, and **Finished**.
- **Persistent Live Bottom Process Bar:** Shows the currently active download’s progress, speed, size, ETA, and quick **Stop** / **Active** controls across every tab, and resets cleanly to idle once downloads finish.
- **Smart Resume Conflict Dialog:** Resuming or redownloading an item while a download slot is busy prompts to either **Move to Queue** or **Download Now (Move Active to Queue)**.

## Architecture

```text
Desktop User                                 Chrome / Edge Extension (Manifest V3)
  │                                            │ (Native Messaging stdio)
  ▼                                            ▼
yt-dlp-studio.exe                            yt-dlp-studio-native-host.exe
  │  • Native Rust egui desktop GUI            │   (validates extension_id,
  │  • Single-instance lock (app.lock)         │    spawns --background on demand,
  │  • Queue & split DL/FFmpeg scheduler       │    heartbeats /native/pulse)
  │  • Native folder/save dialogs (rfd)        │
  │  • Embedded HTTP API (127.0.0.1:9876)  ◄───┘
  │  • Option validation & argv builder
  │  • Lossless UTF-8 yt-dlp / FFmpeg runner
  ▼
tools/yt-dlp.exe + tools/ffmpeg.exe + tools/ffprobe.exe + tools/deno.exe
```

## Project Structure

| File / Folder | Purpose |
| --- | --- |
| `Cargo.toml` / `build.rs` | Rust crate configuration and Windows icon resource embedding (`studio.ico`). |
| `src/main.rs` | Main entry point (`yt-dlp-studio.exe`) handling GUI launch, `--background`, `--connect-extension`, and `--disconnect-extension`. |
| `src/bin/native_host.rs` | Console stdio entry point (`yt-dlp-studio-native-host.exe`) invoked by Chrome/Edge Native Messaging. |
| `src/gui.rs` | Native `egui`/`eframe` desktop interface (all 6 tabs, 4 view modes, bottom process bar, modals, and toast banners). |
| `src/theme.rs` | 5 built-in themes + live font size, UI zoom, and layout density engine. |
| `src/icons.rs` | Custom vector-painted `egui::Painter` icons (DPI-independent, zero missing Unicode glyphs). |
| `src/model.rs` | Settings schema, presets, URL recognition, strict validation, argv builder, PowerShell/CMD quoting, and `.bat` script generator. |
| `src/runner.rs` | Multi-job & queue scheduler, split download/FFmpeg concurrency, lossless UTF-8 file tracking (`--print-to-file` + dir snapshot), progress parser, and disk file cleanup. |
| `src/server.rs` | Local authenticated HTTP API (`127.0.0.1:9876`) compatible with the browser extension. |
| `src/config.rs` | Atomic `%LOCALAPPDATA%\yt-dlp-studio\connection.json` storage for tokens, preferences, and app settings. |
| `src/tools.rs` | Automatic discovery of `yt-dlp`, `ffmpeg`, `ffprobe`, and `deno` in `tools\` or on `PATH`. |
| `src/extension_reg.rs` | Chrome & Edge Native Messaging registry registration (`com.ytdlp.studio`) and one-click extension bundle extraction/browser launch. |
| `src/native_host.rs` | Chrome/Edge 4-byte length-prefixed JSON stdio Native Messaging host. |
| `src/lock.rs` | Per-user single-instance file lock and `/open` handoff to an existing running instance. |
| `tests/integration.rs` | Unit, HTTP API, queue, settings, and temp/Unicode file cleanup tests. |
| `yt-dlp-chrome-extension.zip` | Packaged Manifest V3 browser extension (`manifest.json`, `popup.html`, `styles.css`, `app.js`, `icons/`). |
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

This project is licensed under the [MIT License](LICENSE).

Third-party tools bundled in releases (`yt-dlp`, `FFmpeg`, `Deno`) remain under their respective licenses—see `licenses/THIRD-PARTY-NOTICES.txt`.
