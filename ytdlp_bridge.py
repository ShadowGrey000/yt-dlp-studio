"""Local, authenticated yt-dlp helper. Python 3.10+, no server packages required."""
from __future__ import annotations

import hmac
import http.server
import importlib.util
import json
import math
import os
from pathlib import Path
import re
import secrets
import shutil
import signal
import subprocess
import sys
import threading
import time
import urllib.parse
import uuid

ROOT = Path(__file__).resolve().parent
BUNDLED_TOOLS = ROOT / "tools"
if BUNDLED_TOOLS.is_dir():
    os.environ["PATH"] = str(BUNDLED_TOOLS) + os.pathsep + os.environ.get("PATH", "")

PORT = 9876
APP = "ytdlp-studio"
CONFIG = Path(__file__).with_name(".ytdlp-studio.json")
LOCK = threading.RLock()
FOLDER_LOCK = threading.Lock()
JOBS: dict = {}
TOKEN = ""
MAX_BODY = 131072
MAX_LOGS = 500
TERMINAL = {"finished", "error", "cancelled"}


def load_config():
    try:
        data = json.loads(CONFIG.read_text(encoding="utf-8"))
        return data if isinstance(data, dict) else {}
    except (OSError, ValueError):
        return {}


def save_config(data):
    with LOCK:
        merged = {**load_config(), **data}
        temporary = CONFIG.with_suffix(".tmp")
        temporary.write_text(json.dumps(merged), encoding="utf-8")
        temporary.replace(CONFIG)
        try:
            CONFIG.chmod(0o600)
        except OSError:
            pass


def text(data, name, default="", limit=4096):
    value = data.get(name, default)
    if not isinstance(value, str) or len(value) > limit or re.search(r"[\x00-\x1f\x7f]", value):
        raise ValueError(f"Invalid {name}.")
    return value.strip()


def choice(data, name, allowed, default):
    value = text(data, name, default)
    if value not in allowed:
        raise ValueError(f"Unsupported {name}.")
    return value


def enabled(data, name, default=False):
    value = data.get(name, default)
    if not isinstance(value, bool):
        raise ValueError(f"Invalid {name}.")
    return value


def strip_quotes(value):
    return value[1:-1] if len(value) >= 2 and value[0] == value[-1] and value[0] in "\"'" else value


def directory(value):
    value = strip_quotes(value)
    if re.fullmatch(r"[a-zA-Z]:[\\/]+", value):
        return value[0].upper() + ":/"
    if len(value) > 1:
        value = value.rstrip("/\\")
    if '"' in value or re.match(r"[a-zA-Z]:(?![/\\])", value):
        raise ValueError("Invalid download folder path.")
    return value


def seconds(value):
    if not value:
        return None
    if not re.fullmatch(r"\d+(?:\.\d+)?|\d+:\d{2}(?::\d{2})?(?:\.\d+)?", value):
        raise ValueError("Clip times must be seconds, MM:SS or HH:MM:SS.")
    parts = [float(p) for p in value.split(":")]
    if len(parts) > 1 and (parts[-1] >= 60 or len(parts) == 3 and parts[1] >= 60):
        raise ValueError("Clip minutes and seconds must be below 60.")
    result = 0
    for part in parts:
        result = result * 60 + part
    if not math.isfinite(result):
        raise ValueError("Clip time is too large.")
    return result


def build_args(data):
    """Validate every setting and construct argv; never invoke a shell."""
    if not isinstance(data, dict):
        raise ValueError("Expected a JSON object.")
    execution = choice(data, "execMode", {"python", "yt-dlp"}, "yt-dlp")
    args = [sys.executable, "-m", "yt_dlp"] if execution == "python" else ["yt-dlp"]
    args += ["--ignore-config", "--newline", "--no-colors", "--progress", "--progress-delta", "0.3",
             "--progress-template", "download:__YTDLP_PROGRESS__%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s|%(progress.status)s|%(info.id)s|%(info.format_id)s",
             "--progress-template", "postprocess:__YTDLP_POSTPROCESS__%(progress.status)s"]
    playlist = choice(data, "playlistMode", {"no-playlist", "yes-playlist", "default"}, "no-playlist")
    if playlist != "default":
        args.append("--" + playlist)
    items = re.sub(r"\s", "", text(data, "playlistItems"))
    if playlist != "no-playlist" and items:
        if not re.fullmatch(r"\d+(?:-\d+)?(?:,\d+(?:-\d+)?)*", items):
            raise ValueError("Invalid playlist items.")
        for item in items.split(","):
            numbers = list(map(int, item.split("-")))
            if any(n < 1 for n in numbers) or len(numbers) == 2 and numbers[0] > numbers[1]:
                raise ValueError("Invalid playlist range.")
        args += ["--playlist-items", items]
    mode = choice(data, "downloadMode", {"video-audio", "video-only", "audio-only"}, "video-audio")
    if mode == "audio-only":
        fmt = choice(data, "audioFormat", {"mp3", "m4a", "opus", "flac", "wav", "aac", "vorbis", "alac", "best"}, "mp3")
        quality = choice(data, "audioQuality", {"default", "0", "320K", "192K", "128K"}, "default")
        args += ["-x", "--audio-format", fmt]
        if quality != "default" and fmt not in {"flac", "wav", "alac", "best"}:
            args += ["--audio-quality", quality]
    else:
        res = choice(data, "resolution", {"best", "2160", "1440", "1080", "720", "480", "360"}, "best")
        container = choice(data, "videoContainer", {"default", "mp4", "mkv", "webm"}, "default")
        if mode == "video-only":
            args += ["-f", "bestvideo"]
        if enabled(data, "compatible") and container == "mp4":
            args += ["-S", ("" if res == "best" else "res:" + res + ",") + "vcodec:h264,acodec:aac"]
        elif res != "best":
            args += ["-S", "res:" + res]
        if container != "default":
            if mode != "video-only":
                args += ["--merge-output-format", container]
            args += ["--remux-video", container]
    folder = directory(text(data, "directory"))
    if folder:
        args += ["-P", folder]
    template = strip_quotes(text(data, "outputTemplate"))
    if template:
        args += ["-o", template]
    for name, flag in [("thumbnail", "--embed-thumbnail"), ("metadata", "--embed-metadata"), ("chapters", "--embed-chapters")]:
        if enabled(data, name):
            args.append(flag)
    if enabled(data, "subtitles") and mode != "audio-only":
        languages = text(data, "subtitleLang", "en.*,en")
        if not languages:
            raise ValueError("Enter at least one subtitle language.")
        args += ["--write-subs", "--write-auto-subs", "--embed-subs", "--sub-langs", languages]
    if enabled(data, "sponsorblock"):
        args += ["--sponsorblock-remove", "sponsor"]
    start, end = text(data, "clipStart"), text(data, "clipEnd")
    t1, t2 = seconds(start), seconds(end)
    if t2 is not None and t2 <= (t1 or 0):
        raise ValueError("Clip end must come after the start.")
    if start or end:
        args += ["--download-sections", "*" + (start or "0") + "-" + (end or "inf")]
        args += ["--downloader-args", "ffmpeg_o:-progress pipe:1 -nostats"]
    browser = choice(data, "cookiesBrowser", {"none", "chrome", "edge", "firefox", "brave"}, "none")
    if browser != "none":
        args += ["--cookies-from-browser", browser]
    urls = data.get("urls")
    if not isinstance(urls, list) or not 1 <= len(urls) <= 100:
        raise ValueError("Enter between 1 and 100 HTTP or HTTPS links.")
    clean_urls = []
    for url in urls:
        if not isinstance(url, str) or len(url) > 8192 or re.search(r"[\s\x00-\x20\x7f\"'<>]", url):
            raise ValueError("Invalid URL.")
        parsed = urllib.parse.urlsplit(url)
        if parsed.scheme not in {"http", "https"} or not parsed.hostname or parsed.username or parsed.password:
            raise ValueError("Use complete HTTP or HTTPS links.")
        if url not in clean_urls:
            clean_urls.append(url)
    youtube = any(urllib.parse.urlsplit(u).hostname in {'youtu.be', 'youtube.com', 'youtube-nocookie.com'} or urllib.parse.urlsplit(u).hostname.endswith(('.youtube.com', '.youtube-nocookie.com')) for u in clean_urls)
    if youtube and (start or end):
        args += ['--downloader-args', 'ffmpeg_i:-seekable 1 -short_seek_size 1 -rw_timeout 20000000']
    if enabled(data, 'youtubeSupport', True) and youtube:
        args += ['--remote-components', 'ejs:github']
    return args + ["--"] + clean_urls


def log_job(job, line):
    with LOCK:
        job["logs"].append(str(line)[:8192])
        job["cursor"] += 1
        if len(job["logs"]) > MAX_LOGS:
            del job["logs"][:-MAX_LOGS]


def unit_size(value):
    try:
        value = float(value)
        if not math.isfinite(value) or value < 0:
            return "—"
    except (TypeError, ValueError):
        return "—"
    for unit in ["B", "KiB", "MiB", "GiB", "TiB"]:
        if value < 1024 or unit == "TiB":
            return f"{value:.1f} {unit}"
        value /= 1024


def update_progress(job, line):
    field = re.fullmatch(r'(frame|fps|stream_\d+_\d+_q|bitrate|total_size|out_time_us|out_time_ms|out_time|dup_frames|drop_frames|speed|progress)=(.*)', line)
    if field and job.get('clip_requested'):
        name, value = field.groups()
        with LOCK:
            if job['cancel'].is_set():
                return
            progress = job.setdefault('ffmpeg_progress', {})
            progress[name] = value.strip()
            if name == 'progress':
                try:
                    elapsed = max(0, float(progress.get('out_time_us', progress.get('out_time_ms', 0))) / 1000000)
                    duration = job.get('clip_duration_seconds')
                    pct = min(99.9, elapsed / duration * 100) if duration else None
                    try:
                        rate = float(progress.get('speed', '0').rstrip('x'))
                    except ValueError:
                        rate = 0
                    rate = rate if math.isfinite(rate) and rate > 0 else 0
                    eta = max(0, (duration - elapsed) / rate) if duration and rate else None
                    job.update(status='downloading', phase_label='Downloading clip with FFmpeg…', percent=pct,
                               progress_known=bool(duration), progress_kind='clip',
                               clip_elapsed=f'{int(elapsed)//60}:{int(elapsed)%60:02d}',
                               clip_duration=f'{int(duration)//60}:{int(duration)%60:02d}' if duration else '',
                               speed=progress.get('speed', '—'), size=unit_size(progress.get('total_size')),
                               eta=f'{int(eta)//60:02d}:{int(eta)%60:02d}' if eta is not None else '—')
                except (ValueError, TypeError, OverflowError):
                    pass
        return
    if line.startswith("__YTDLP_PROGRESS__"):
        try:
            values = line[len("__YTDLP_PROGRESS__"):].split("|")
            def number(value):
                try:
                    n = float(value)
                    return n if math.isfinite(n) and n >= 0 else 0
                except (ValueError, TypeError):
                    return 0
            downloaded, total, estimate, speed, eta = map(number, values[:5])
            total = total or estimate
            pct = min(100, 100 * downloaded / total) if total else None
            with LOCK:
                if job["cancel"].is_set():
                    return
                stream_key = "|".join(values[6:8]) if len(values) >= 8 else "default"
                if stream_key != job.get("stream_key"):
                    job["stream_key"] = stream_key
                    job["stream_number"] = job.get("stream_number", 0) + 1
                label = "Media stream downloaded · preparing next step…" if len(values) >= 6 and values[5] == "finished" else "Downloading media stream…"
                job.update(status="downloading", phase_label=label, percent=pct, progress_known=bool(total),
                           speed=unit_size(speed) + "/s" if speed else "—",
                           size=unit_size(downloaded) + (" / " + unit_size(total) if total else ""),
                           eta=f"{int(eta) // 60:02d}:{int(eta) % 60:02d}" if values[4] != "NA" else "—")
        except (ValueError, TypeError, KeyError, AttributeError, OverflowError):
            pass
    elif line.startswith("__YTDLP_POSTPROCESS__"):
        with LOCK:
            if not job["cancel"].is_set():
                job.update(status="postprocessing", phase_label="Processing media with FFmpeg…", progress_known=False, speed="—", eta="—")
    else:
        log_job(job, line)
        if job.get('clip_requested') and line.startswith('[download] Destination:'):
            with LOCK:
                if not job['cancel'].is_set():
                    job.update(status='downloading', phase_label='Connecting to clip source…', percent=None, progress_known=False, progress_kind='clip')
        if re.match(r"\[(Merger|ExtractAudio|VideoRemuxer|VideoConvertor|EmbedSubtitle|EmbedThumbnail|Metadata|Fixup\w*|ModifyChapters)\]", line):
            with LOCK:
                if not job["cancel"].is_set():
                    job.update(status="postprocessing", phase_label="Processing media with FFmpeg…", progress_known=False, speed="—", eta="—")


def stop_process(proc):
    if proc is None or proc.poll() is not None:
        return
    try:
        if os.name == "nt":
            subprocess.run(["taskkill", "/PID", str(proc.pid), "/T", "/F"], stdout=subprocess.DEVNULL,
                           stderr=subprocess.DEVNULL, creationflags=subprocess.CREATE_NO_WINDOW, timeout=5)
        else:
            os.killpg(proc.pid, signal.SIGTERM)
        proc.wait(timeout=2)
    except (OSError, subprocess.SubprocessError):
        try:
            if os.name == "nt":
                proc.kill()
            else:
                os.killpg(proc.pid, signal.SIGKILL)
        except OSError:
            pass


def run_job(job_id, args):
    job = JOBS[job_id]
    proc = None
    try:
        with LOCK:
            if job["cancel"].is_set():
                job.update(status="cancelled", phase_label="Download stopped")
                return
            options = {"creationflags": subprocess.CREATE_NEW_PROCESS_GROUP | subprocess.CREATE_NO_WINDOW} if os.name == "nt" else {"start_new_session": True}
            proc = subprocess.Popen(args, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
                                    text=True, encoding="utf-8", errors="replace", **options)
            job["proc"] = proc
        for line in proc.stdout:
            if job["cancel"].is_set():
                stop_process(proc)
                break
            if line.strip():
                update_progress(job, line.strip())
        code = proc.wait()
        with LOCK:
            if job["cancel"].is_set():
                job.update(status="cancelled", phase_label="Download stopped", speed="—", eta="—")
            elif code == 0:
                job.update(status="finished", phase_label="Download complete", percent=100, progress_known=True, speed="—", eta="00:00")
            else:
                job.update(status="error", phase_label=f"yt-dlp exited with code {code}", speed="—", eta="—")
        log_job(job, "Download complete." if job["status"] == "finished" else job["phase_label"])
    except Exception as error:
        log_job(job, str(error))
        with LOCK:
            job.update(status="cancelled" if job["cancel"].is_set() else "error", phase_label="Download stopped" if job["cancel"].is_set() else str(error))
    finally:
        if proc is not None:
            if proc.poll() is None:
                stop_process(proc)
            if proc.stdout:
                proc.stdout.close()
        with LOCK:
            job["proc"] = None


def pick_folder(initial):
    with FOLDER_LOCK:
        picker = BUNDLED_TOOLS / "Choose Folder.exe"
        if os.name == "nt" and picker.is_file():
            result = subprocess.run([str(picker), initial or ""], capture_output=True,
                                    creationflags=subprocess.CREATE_NO_WINDOW)
            if result.returncode:
                raise RuntimeError("Could not open the folder picker.")
            return result.stdout.decode("utf-8").strip()
        import tkinter as tk
        from tkinter import filedialog
        root = tk.Tk()
        try:
            root.withdraw()
            root.attributes("-topmost", True)
            return filedialog.askdirectory(parent=root, initialdir=initial if initial and os.path.isdir(initial) else str(Path.home()), title="Choose download folder")
        finally:
            root.destroy()


class Handler(http.server.BaseHTTPRequestHandler):
    def permitted(self):
        host = self.headers.get("Host", "")
        port = self.server.server_port
        if host not in {f"127.0.0.1:{port}", f"localhost:{port}"}:
            return False
        origin = self.headers.get("Origin", "")
        if not origin or origin == "null" or re.fullmatch(r"chrome-extension://[a-p]{32}", origin):
            return True
        return bool(re.fullmatch(r"http://(?:127\.0\.0\.1|localhost)(?::\d+)?", origin))

    def reply(self, code, data):
        body = json.dumps(data, ensure_ascii=False, allow_nan=False).encode("utf-8")
        self.send_response(code)
        origin = self.headers.get("Origin")
        if origin and self.permitted():
            self.send_header("Access-Control-Allow-Origin", origin)
            self.send_header("Vary", "Origin")
        self.send_header("Access-Control-Allow-Methods", "GET, POST, OPTIONS")
        self.send_header("Access-Control-Allow-Headers", "Content-Type, X-YTDLP-Token")
        self.send_header("Access-Control-Allow-Private-Network", "true")
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.end_headers()
        try:
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def authorized(self):
        if not self.permitted():
            self.reply(403, {"error": "This origin or host is not allowed."})
            return False
        supplied = self.headers.get("X-YTDLP-Token", "")
        if not TOKEN or not hmac.compare_digest(supplied.encode(), TOKEN.encode()):
            self.reply(401, {"error": "Invalid connection key. Copy it from the helper window."})
            return False
        return True

    def do_OPTIONS(self):
        self.reply(200 if self.permitted() else 403, {"ok": self.permitted()})

    def do_GET(self):
        url = urllib.parse.urlsplit(self.path)
        if url.path == "/ping":
            self.reply(200 if self.permitted() else 403, {"app": APP, "api": 1})
            return
        if not self.authorized():
            return
        if url.path == "/session":
            self.reply(200, {"ytdlp": bool(shutil.which("yt-dlp") or importlib.util.find_spec("yt_dlp")), "ffmpeg": bool(shutil.which("ffmpeg"))})
        elif url.path == "/status":
            query = urllib.parse.parse_qs(url.query)
            try:
                cursor = max(0, int(query.get("cursor", ["0"])[0]))
            except ValueError:
                self.reply(400, {"error": "Invalid log cursor."})
                return
            with LOCK:
                job = JOBS.get(query.get("job_id", [""])[0])
                if job is None:
                    self.reply(404, {"error": "Job no longer exists. The helper may have restarted."})
                    return
                snapshot = {k: v for k, v in job.items() if k not in {"proc", "cancel", "logs", "created", "stream_key", "ffmpeg_progress", "clip_duration_seconds", "clip_requested"}}
                base = job["cursor"] - len(job["logs"])
                snapshot["logs"] = list(job["logs"][max(0, cursor - base):])
            self.reply(200, snapshot)
        else:
            self.reply(404, {"error": "Unknown endpoint."})

    def do_POST(self):
        if not self.authorized():
            return
        try:
            size = int(self.headers.get("Content-Length", "0"))
            if not 0 < size <= MAX_BODY:
                self.reply(413, {"error": "Request body is empty or too large."})
                return
            if self.headers.get_content_type() != "application/json":
                self.reply(415, {"error": "Send application/json."})
                return
            data = json.loads(self.rfile.read(size))
            if not isinstance(data, dict):
                raise ValueError("Expected a JSON object.")
            if self.path == "/start":
                args = build_args(data)
                if args[0] == "yt-dlp":
                    executable = shutil.which("yt-dlp")
                    if (ROOT / "runtime/python.exe").is_file() and importlib.util.find_spec("yt_dlp"):
                        args = [str(ROOT / "runtime/python.exe"), "-m", "yt_dlp", *args[1:]]
                        executable = args[0]
                    if not executable:
                        raise ValueError("yt-dlp was not found on PATH. Install it or select python -m yt_dlp.")
                    args[0] = executable
                elif not importlib.util.find_spec("yt_dlp"):
                    raise ValueError("yt_dlp is missing from this Python installation. Run python -m pip install -U yt-dlp.")
                with LOCK:
                    if any(j["status"] not in TERMINAL for j in JOBS.values()):
                        self.reply(409, {"error": "A download is already running. Stop it or wait for it to finish."})
                        return
                    while len(JOBS) >= 30:
                        del JOBS[next(iter(JOBS))]
                    job_id = str(uuid.uuid4())
                    JOBS[job_id] = {"status": "extracting", "phase_label": "Reading media information…", "percent": None, "progress_known": False, "stream_number": 0,
                                    "speed": "—", "size": "—", "eta": "—", "logs": [], "cursor": 0,
                                    "proc": None, "cancel": threading.Event(), "created": time.time()}
                    clip_start = seconds(text(data, 'clipStart')) or 0
                    clip_end = seconds(text(data, 'clipEnd'))
                    JOBS[job_id].update(clip_requested=bool(text(data,'clipStart') or text(data,'clipEnd')), clip_duration_seconds=clip_end-clip_start if clip_end is not None else None)
                    log_job(JOBS[job_id], "Starting yt-dlp. Progress is for the current media stream.")
                    threading.Thread(target=run_job, args=(job_id, args), daemon=True).start()
                self.reply(200, {"job_id": job_id})
            elif self.path == "/cancel":
                with LOCK:
                    job = JOBS.get(text(data, "job_id"))
                    if not job:
                        self.reply(404, {"error": "Job not found."})
                        return
                    if job["status"] not in TERMINAL:
                        job["cancel"].set()
                        job.update(status="cancelling", phase_label="Stopping yt-dlp…")
                    proc = job["proc"]
                stop_process(proc)
                self.reply(200, {"ok": True})
            elif self.path == "/pick-folder":
                initial = directory(text(data, "initial_dir"))
                selected = pick_folder(initial)
                self.reply(200, {"path": os.path.normpath(selected) if selected else "", "cancelled": not bool(selected)})
            else:
                self.reply(404, {"error": "Unknown endpoint."})
        except (ValueError, UnicodeError, OverflowError) as error:
            self.reply(400, {"error": str(error)})
        except Exception as error:
            self.reply(500, {"error": str(error)})

    def log_message(self, *_):
        pass


def main():
    global TOKEN
    config = load_config()
    TOKEN = config.get("token", "")
    if not isinstance(TOKEN, str) or len(TOKEN) < 32:
        TOKEN = secrets.token_urlsafe(32)
        save_config({"token": TOKEN})
    try:
        server = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Handler)
    except OSError as error:
        print(f"Could not start helper: {error}\nClose an existing helper on port {PORT}, then try again.")
        return 1
    print(f"\nyt-dlp Studio helper\nListening at http://127.0.0.1:{PORT}\n\nConnection key:\n{TOKEN}\n\nPaste this key into Studio's Setup & extension screen.\nKeep this window open. Press Ctrl+C to stop.\n")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        print("\nStopping helper and active downloads…")
    finally:
        with LOCK:
            running = [j for j in JOBS.values() if j["status"] not in TERMINAL]
            for job in running:
                job["cancel"].set()
        for job in running:
            stop_process(job["proc"])
        server.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
