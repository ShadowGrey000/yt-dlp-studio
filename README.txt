PORTABLE WINDOWS x64 EDITION
Python, yt-dlp, FFmpeg/ffprobe, Deno and the YouTube challenge scripts are included.
No separate tool installation or PATH changes are needed. Keep all files together.
Microsoft Edge or Google Chrome is required to display the app/extension.
Extract this whole ZIP and open Launch yt-dlp Studio.exe.
For the extension, run Connect Extension.exe once and load the included extension.
After updates, run Connect Extension.exe again to refresh its bundled tools.
The helper starts invisibly on demand and exits after downloads finish.
See licenses/ for third-party notices and package metadata under runtime/.


SETTINGS AND BACKGROUND DOWNLOADS
Settings are saved in your Windows account. Nothing is added to Windows startup.
Closing the app or extension lets active downloads finish, then the helper exits.
Disconnect Extension.exe removes browser registration and keeps saved settings.

BUNDLED TOOLS
The app uses its private runtime and tools folders without changing Windows PATH.
Both execution choices in the app use bundled Python/yt-dlp when running this edition.
Copied commands are for terminals with yt-dlp available; use Start download for
portable downloads with no separately installed tools.
Internet is required for online downloads. Website changes may require updating yt-dlp.
Replace the complete package to update it; rerun Connect Extension.exe afterward.

TROUBLESHOOTING
If an older manually started helper occupies port 9876, close it and reopen the app.
Do not share connection.json or your connection key. The helper is local and authenticated.
The browser extension has separate saved settings from the desktop app.
