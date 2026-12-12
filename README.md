# yt-dlp Studio

A local, authenticated desktop UI and Chrome/Edge browser extension for [`yt-dlp`](https://github.com/yt-dlp/yt-dlp). Generate commands or run downloads directly in the background with live progress, FFmpeg post-processing, clipping, subtitles, SponsorBlock, and browser cookie support—without leaving permanent background services or startup entries running.

## Features

- **Visual Command Builder & Downloader** — Configure video/audio format, resolution, container, compatibility (`h264`/`aac`), playlists, clip ranges (`--download-sections`), subtitles, metadata/thumbnails/chapters, SponsorBlock, and browser cookies.
- **On-Demand Local Helper** — Starts invisibly when you open the desktop app or browser extension and exits automatically once windows close and active downloads finish.
- **Local-Only & Authenticated** — Binds strictly to `127.0.0.1:9876`, validates origins, requires a per-user `X-YTDLP-Token`, and builds process arguments directly without invoking a shell.
- **Chrome & Edge Extension** — Manifest V3 extension (`yt-dlp-chrome-extension.zip`) communicating via Native Messaging to start background downloads right from the active tab.
- **Isolated App Window** — Opens in a dedicated Microsoft Edge or Google Chrome `--app` window with a temporary session profile while persisting settings in `%LOCALAPPDATA%\yt-dlp-studio\`.

## Architecture

```text
Desktop User                                 Chrome / Edge Extension (v3.2.1)
  │                                            │ (Native Messaging)
  ▼                                            ▼
Launch yt-dlp Studio.exe                     Studio Native Host.exe ──► native_host.py
  │                                            │   (checks native-settings.json,
  ▼                                            │    heartbeats /native/pulse)
studio_launcher.pyw  ◄─────────────────────────┘
  │  • Single-instance lock & isolated Edge/Chrome --app window
  │  • Loads yt_dlp_ui_command_generator_fixed.html
  │  • Local HTTP API on 127.0.0.1:9876 (extends ytdlp_bridge.py)
  ▼
ytdlp_bridge.py
  │  • Validates options & builds argv (no shell)
  │  • Streams yt-dlp / FFmpeg progress & logs
  ▼
yt-dlp + FFmpeg/ffprobe + Deno + tools/Choose Folder.exe
```

## Project Structure

| File / Folder | Purpose |
| --- | --- |
| `studio_launcher.pyw` | On-demand desktop host: single-instance lock, browser window lifecycle, preferences API, and auto-shutdown. |
| `ytdlp_bridge.py` | Local authenticated HTTP server (`127.0.0.1:9876`) that validates options, executes `yt-dlp`, streams progress/logs, and handles folder picking. |
| `native_host.py` | Chrome/Edge stdio Native Messaging host that launches the background service on demand and relays the connection token. |
| `yt_dlp_ui_command_generator_fixed.html` | Self-contained web UI (HTML/CSS/JS) for command generation, live download monitoring, and extension/helper setup. |
| `yt-dlp-chrome-extension.zip` | Packaged Manifest V3 browser extension (`manifest.json`, `popup.html`, `styles.css`, `app.js`, `icons/`). |
| `native-settings.json` | Allowed Chrome/Edge extension ID for Native Messaging. |
| `Launch yt-dlp Studio.exe` | Windows launcher for the desktop app. |
| `Connect Extension.exe` / `Disconnect Extension.exe` | Registers or removes the browser Native Messaging host entry (keeps saved settings). |
| `Studio Native Host.exe` | Native Messaging wrapper invoked by Chrome/Edge. |
| `tools/Choose Folder.exe` | Native Windows folder selection dialog helper. |
| `start-ytdlp-bridge.bat` | Manual console fallback launcher for `ytdlp_bridge.py`. |
| `licenses/` | Third-party notices and license files for bundled portable releases. |
| `README.txt` | Plain-text usage notes shipped inside the portable Windows ZIP. |

## Running from Source

### Prerequisites

- **Windows** (or Python 3.10+ for running `ytdlp_bridge.py` directly)
- **Python 3.10+** with `yt-dlp` installed:
  ```powershell
  pip install -U yt-dlp
  ```
- **Microsoft Edge** or **Google Chrome** (to render the desktop app window or load the extension)
- **FFmpeg** (recommended for merging streams, audio extraction, remuxing, and clipping) and **Deno** (for YouTube JS challenges) on `PATH`—or placed in a local `tools/` folder.

### Start the Desktop App

```powershell
pythonw studio_launcher.pyw
```

Or run the standalone console helper directly:

```powershell
.\start-ytdlp-bridge.bat
```

### Browser Extension Setup

1. Extract `yt-dlp-chrome-extension.zip` and load it as an unpacked extension in Chrome or Edge (`chrome://extensions` → **Developer mode** → **Load unpacked**).
2. Run `Connect Extension.exe` once to register the Native Messaging host.
3. To unregister later, run `Disconnect Extension.exe` (your saved settings are preserved).

## Portable Windows Build (GitHub Releases)

Heavy third-party binaries (`runtime/` embedded Python and `tools/` FFmpeg/ffprobe/Deno) are excluded from Git via `.gitignore` to keep the repository lightweight. For portable, zero-install Windows packages, bundle `runtime/` and `tools/` alongside this repository's files and distribute the ZIP under **GitHub Releases**.

## Runtime Data & Security

- User settings and the local authentication token are stored in `%LOCALAPPDATA%\yt-dlp-studio\connection.json` (overrideable via `YTDLP_STUDIO_DATA` and `YTDLP_STUDIO_PORT`).
- **Never commit or share `connection.json` or your connection key.**
- The browser extension stores its own settings separately from the desktop app.

## License

This project is licensed under the [MIT License](LICENSE).

Third-party tools bundled in portable releases (Python, yt-dlp, FFmpeg, Deno) remain under their respective licenses—see `licenses/THIRD-PARTY-NOTICES.txt`.
