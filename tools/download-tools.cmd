@echo off
setlocal EnableExtensions DisableDelayedExpansion
chcp 65001 >nul
title yt-dlp Studio - Download Developer Tools

set "TOOLS_DIR=%~dp0"
if "%TOOLS_DIR:~-1%"=="\" set "TOOLS_DIR=%TOOLS_DIR:~0,-1%"
set "ROOT_DIR=%TOOLS_DIR%\.."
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
  echo [ERROR] PowerShell was not found. It is required to download and extract archives.
  goto :fail
)

:: 1. FFmpeg & ffprobe (BtbN official Windows x64 GPL build)
if "%FORCE%"=="0" if exist "%TOOLS_DIR%\ffmpeg.exe" if exist "%TOOLS_DIR%\ffprobe.exe" (
  echo [OK] FFmpeg and ffprobe already exist in tools\ ^(pass --force to re-download^).
  goto :deno
)

echo [1/3] Downloading FFmpeg and ffprobe...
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
:: 2. Deno (official Windows x64 release for YouTube JS challenges)
if "%FORCE%"=="0" if exist "%TOOLS_DIR%\deno.exe" (
  echo [OK] deno.exe already exists in tools\ ^(pass --force to re-download^).
  goto :ytdlp
)

echo [2/3] Downloading Deno...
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

:ytdlp
echo.
:: 3. Python 3.10+ and yt-dlp
echo [3/3] Checking Python 3.10+ and installing/updating yt-dlp...

if exist "%ROOT_DIR%\runtime\python.exe" (
  echo [OK] Bundled Python runtime detected in runtime\ ^(skipping system pip install^).
  goto :success
)

set "PY_CMD="
py -3 -c "import sys; assert sys.version_info >= (3,10)" >nul 2>&1
if not errorlevel 1 set "PY_CMD=py -3"

if not defined PY_CMD (
  python -c "import sys; assert sys.version_info >= (3,10)" >nul 2>&1
  if not errorlevel 1 set "PY_CMD=python"
)

if not defined PY_CMD (
  python3 -c "import sys; assert sys.version_info >= (3,10)" >nul 2>&1
  if not errorlevel 1 set "PY_CMD=python3"
)

if not defined PY_CMD (
  echo [WARN] Python 3.10 or later was not found on PATH.
  echo        Install Python from https://www.python.org/downloads/
  echo        or run: winget install Python.Python.3.12
  echo        Then re-run this script to install yt-dlp.
  goto :fail
)

echo Using %PY_CMD% to install/update yt-dlp...
%PY_CMD% -m pip install --upgrade yt-dlp
if errorlevel 1 (
  echo [ERROR] Failed to install yt-dlp with pip.
  goto :fail
)

:success
echo.
echo ========================================================
echo  All tools are ready!
echo  Run "Launch yt-dlp Studio.exe" or "pythonw studio_launcher.pyw"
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
