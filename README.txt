YT-DLP STUDIO — NATIVE RUST EDITION (WINDOWS x64)
Native Rust desktop UI and local download engine for yt-dlp.
No browser window or Python runtime is required to run the desktop app.

QUICK START
1. Keep yt-dlp-studio.exe, yt-dlp-studio-native-host.exe, native-settings.json,
   and the tools\ folder together.
2. Run tools\download-tools.cmd once if tools\yt-dlp.exe, ffmpeg.exe, or deno.exe
   are not already present.
3. Double-click yt-dlp-studio.exe to open the native desktop app.

CHROME / EDGE EXTENSION (OPTIONAL)
1. Extract yt-dlp-chrome-extension.zip and load it via chrome://extensions
   (Developer mode -> Load unpacked).
2. Open yt-dlp Studio -> Setup & extension -> click Connect Extension
   (or run: yt-dlp-studio.exe --connect-extension).
3. To unregister later, click Disconnect Extension
   (or run: yt-dlp-studio.exe --disconnect-extension).

SETTINGS AND BACKGROUND DOWNLOADS
- Settings and your local connection key are stored in %LOCALAPPDATA%\yt-dlp-studio\connection.json.
- Nothing is added to Windows startup.
- If you close the window while downloads or browser extension sessions are active,
  yt-dlp Studio finishes them invisibly in the background and then exits automatically.
- Do not share connection.json or your connection key.
