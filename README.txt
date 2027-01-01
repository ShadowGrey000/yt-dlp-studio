YT-DLP STUDIO v4.2.0 — NATIVE RUST EDITION (WINDOWS x64)
Native Rust desktop UI, decoupled background download engine, playlist picker/grouping,
and Chrome/Edge companion extension for yt-dlp.
No browser window or Python runtime is required to run the desktop app.

QUICK START
1. Keep yt-dlp-studio.exe, yt-dlp-studio-native-host.exe, native-settings.json,
   and the tools\ folder together.
2. Run tools\download-tools.cmd once if tools\yt-dlp.exe, ffmpeg.exe, or deno.exe
   are not already present.
3. Double-click yt-dlp-studio.exe to open the native desktop app.

PLAYLISTS & PIPELINED CONCURRENCY
- Pasting a playlist URL lets you fetch and review every video/audio first so you can
  choose or exclude items before downloading.
- Playlist items download and process in parallel according to your Downloading and
  Processing (FFmpeg) limits while staying grouped under one collapsible Playlist card.

SUBSCRIPTIONS AND SCHEDULED DOWNLOADS
- Subscriptions: follow a channel or playlist to download its new videos automatically.
- "Or start at" in the Downloader starts a download at a set time, such as 02:00.

CHROME / EDGE EXTENSION (OPTIONAL)
1. Extract yt-dlp-chrome-extension.zip and load it via chrome://extensions
   (Developer mode -> Load unpacked).
2. Open yt-dlp Studio -> Setup & Extension -> click Add to Chrome / Add to Edge
   or Connect Native Host (or run: yt-dlp-studio.exe --connect-extension).
3. Right-click a link, page or video and choose "Download with yt-dlp Studio".
4. To unregister later, click Disconnect Extension
   (or run: yt-dlp-studio.exe --disconnect-extension).

SETTINGS AND BACKGROUND DOWNLOADS
- Settings and your local connection key are stored in %LOCALAPPDATA%\yt-dlp-studio\connection.json
  (queue/history state is stored in session-state.json).
- Nothing is added to Windows startup unless you turn on "Start with Windows" in App Settings.
- After you close the window, the background engine finishes active downloads and exits once
  idle. Scheduled downloads and subscriptions keep it running; its tray icon can quit it.
  You can turn off finishing downloads in the background in App Settings.
- Do not share connection.json or your connection key.

Copyright (c) 2026 ShadowGrey000. All Rights Reserved.
Free for personal, non-commercial use. See the full terms at
https://github.com/ShadowGrey000/yt-dlp-studio/blob/main/LICENSE
