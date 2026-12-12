@echo off
setlocal EnableExtensions DisableDelayedExpansion
chcp 65001 >nul
title yt-dlp Studio - Download Bundled Tools

set "TOOLS_DIR=%~dp0"
if "%TOOLS_DIR:~-1%"=="\" set "TOOLS_DIR=%TOOLS_DIR:~0,-1%"
set "FORCE=0"
if /I "%~1"=="--force" set "FORCE=1"
if /I "%~1"=="-f" set "FORCE=1"

echo ========================================================
echo  yt-dlp Studio - Automatic Tool Downloader (Windows x64)
echo ========================================================
echo Target folder: %TOOLS_DIR%
echo.

where powershell >nul 2>&1
if errorlevel 1 (
  echo [ERROR] PowerShell was not found. It is required to download and extract tools.
  goto :fail
)

:: 1. yt-dlp standalone Windows x64 executable (no Python required)
if "%FORCE%"=="0" if exist "%TOOLS_DIR%\yt-dlp.exe" (
  echo [OK] yt-dlp.exe already exists in tools\ ^(pass --force to re-download^).
  goto :ffmpeg
)

echo [1/3] Downloading standalone yt-dlp.exe...
powershell -NoProfile -ExecutionPolicy Bypass -Command ^
  "$ErrorActionPreference = 'Stop';" ^
  "[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12;" ^
  "$url = 'https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe';" ^
  "$dest = Join-Path '%TOOLS_DIR%' 'yt-dlp.exe';" ^
  "Invoke-WebRequest -Uri $url -OutFile $dest -UseBasicParsing;"
if errorlevel 1 (
  echo [ERROR] Failed to download yt-dlp.exe.
  goto :fail
)
echo [OK] Installed yt-dlp.exe.

:ffmpeg
echo.
:: 2. FFmpeg & ffprobe (BtbN official Windows x64 GPL build)
if "%FORCE%"=="0" if exist "%TOOLS_DIR%\ffmpeg.exe" if exist "%TOOLS_DIR%\ffprobe.exe" (
  echo [OK] FFmpeg and ffprobe already exist in tools\ ^(pass --force to re-download^).
  goto :deno
)

echo [2/3] Downloading FFmpeg and ffprobe...
powershell -NoProfile -ExecutionPolicy Bypass -Command ^
  "$ErrorActionPreference = 'Stop';" ^
  "[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12;" ^
  "$tmp = Join-Path $env:TEMP ('ytdlp-studio-ffmpeg-' + [guid]::NewGuid().ToString('N'));" ^
  "$zip = Join-Path $tmp 'ffmpeg.zip';" ^
  "New-Item -ItemType Directory -Path $tmp -Force | Out-Null;" ^
  "try {" ^
  "  $url = 'https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip';" ^
  "  Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing;" ^
  "  Expand-Archive -Path $zip -DestinationPath $tmp -Force;" ^
  "  $bin = Get-ChildItem -Path $tmp -Recurse -Filter 'ffmpeg.exe' | Select-Object -First 1;" ^
  "  if (-not $bin) { throw 'ffmpeg.exe was not found in the downloaded archive.' }" ^
  "  Copy-Item -Path (Join-Path $bin.DirectoryName 'ffmpeg.exe') -Destination '%TOOLS_DIR%' -Force;" ^
  "  Copy-Item -Path (Join-Path $bin.DirectoryName 'ffprobe.exe') -Destination '%TOOLS_DIR%' -Force;" ^
  "} finally { Remove-Item -Path $tmp -Recurse -Force -ErrorAction SilentlyContinue }"
if errorlevel 1 (
  echo [ERROR] Failed to download or extract FFmpeg.
  goto :fail
)
echo [OK] Installed ffmpeg.exe and ffprobe.exe.

:deno
echo.
:: 3. Deno (official Windows x64 release for YouTube JS challenges)
if "%FORCE%"=="0" if exist "%TOOLS_DIR%\deno.exe" (
  echo [OK] deno.exe already exists in tools\ ^(pass --force to re-download^).
  goto :success
)

echo [3/3] Downloading Deno...
powershell -NoProfile -ExecutionPolicy Bypass -Command ^
  "$ErrorActionPreference = 'Stop';" ^
  "[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12;" ^
  "$tmp = Join-Path $env:TEMP ('ytdlp-studio-deno-' + [guid]::NewGuid().ToString('N'));" ^
  "$zip = Join-Path $tmp 'deno.zip';" ^
  "New-Item -ItemType Directory -Path $tmp -Force | Out-Null;" ^
  "try {" ^
  "  $url = 'https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip';" ^
  "  Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing;" ^
  "  Expand-Archive -Path $zip -DestinationPath $tmp -Force;" ^
  "  $bin = Get-ChildItem -Path $tmp -Recurse -Filter 'deno.exe' | Select-Object -First 1;" ^
  "  if (-not $bin) { throw 'deno.exe was not found in the downloaded archive.' }" ^
  "  Copy-Item -Path $bin.FullName -Destination '%TOOLS_DIR%' -Force;" ^
  "} finally { Remove-Item -Path $tmp -Recurse -Force -ErrorAction SilentlyContinue }"
if errorlevel 1 (
  echo [ERROR] Failed to download or extract Deno.
  goto :fail
)
echo [OK] Installed deno.exe.

:success
echo.
echo ========================================================
echo  All tools are ready!
echo  Run "yt-dlp-studio.exe" to launch the native Rust app.
echo ========================================================
echo.
if "%CI%"=="" pause
exit /b 0

:fail
echo.
echo Setup did not complete. See the message above for details.
echo.
if "%CI%"=="" pause
exit /b 1
