@echo off
setlocal DisableDelayedExpansion
chcp 65001 >nul
title yt-dlp Studio Helper
if not exist "%~dp0ytdlp_bridge.py" (
  echo Save ytdlp_bridge.py in the same folder as this launcher.
  pause
  exit /b 1
)
if exist "%~dp0runtime\python.exe" (
  "%~dp0runtime\python.exe" "%~dp0ytdlp_bridge.py"
  goto :done
)
py -3 -c "import sys; assert sys.version_info >= (3,10)" >nul 2>&1
if not errorlevel 1 (
  py -3 "%~dp0ytdlp_bridge.py"
  goto :done
)
python -c "import sys; assert sys.version_info >= (3,10)" >nul 2>&1
if not errorlevel 1 (
  python "%~dp0ytdlp_bridge.py"
  goto :done
)
python3 -c "import sys; assert sys.version_info >= (3,10)" >nul 2>&1
if not errorlevel 1 (
  python3 "%~dp0ytdlp_bridge.py"
  goto :done
)
echo Python 3.10 or later was not found. Install Python and add it to PATH.
:done
echo.
pause
