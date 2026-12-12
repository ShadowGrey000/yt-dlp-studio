"""On-demand desktop host. No startup entries, service, or helper console."""
import ctypes
import importlib.util
import json
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid

import ytdlp_bridge as bridge


def message(text):
    if os.name == 'nt':
        ctypes.windll.user32.MessageBoxW(None, str(text), 'yt-dlp Studio', 0x40)
    elif sys.stderr:
        print(text, file=sys.stderr)


def find_browser():
    candidates = []
    for variable in ('ProgramFiles(x86)', 'ProgramFiles', 'LOCALAPPDATA'):
        base = os.environ.get(variable)
        if base:
            candidates += [Path(base)/'Microsoft/Edge/Application/msedge.exe', Path(base)/'Google/Chrome/Application/chrome.exe']
    for name in ('msedge', 'chrome'):
        found = shutil.which(name)
        if found:
            candidates.append(Path(found))
    for candidate in candidates:
        if candidate.is_file():
            return candidate
    raise RuntimeError('Microsoft Edge or Google Chrome is required to display the app. Install either browser, then open the launcher again.')


def visible_windows(pid):
    """Count only visible windows owned by our dedicated browser process."""
    if os.name != 'nt':
        return 1
    from ctypes import wintypes
    user = ctypes.windll.user32
    callback_type = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    user.GetWindowThreadProcessId.argtypes = (wintypes.HWND, ctypes.POINTER(wintypes.DWORD))
    user.IsWindowVisible.argtypes = (wintypes.HWND,)
    user.GetWindowTextLengthW.argtypes = (wintypes.HWND,)
    count = [0]
    def visit(hwnd, _):
        owner = wintypes.DWORD()
        user.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == pid and user.IsWindowVisible(hwnd) and user.GetWindowTextLengthW(hwnd) > 0:
            count[0] += 1
        return True
    callback = callback_type(visit)
    user.EnumWindows.argtypes = (callback_type, wintypes.LPARAM)
    user.EnumWindows(callback, 0)
    return count[0]


class Runtime:
    def __init__(self, root, data, port=9876, browser=None, window_counter=visible_windows):
        self.root = Path(root).resolve()
        self.data = Path(data).resolve()
        self.data.mkdir(parents=True, exist_ok=True)
        self.port = port
        self.browser = Path(browser) if browser else find_browser()
        self.window_counter = window_counter
        self.lock = threading.RLock()
        self.exiting = False
        self.closed_since = None
        self.started = time.monotonic()
        self.seen_window = False
        self.process = None
        self.secondary = []
        self.profile = None
        self.preference_sequences = {}
        self.native_clients = {}
        self.background = False
        bridge.CONFIG = self.data/'connection.json'
        config = bridge.load_config()
        bridge.TOKEN = config.get('token', '')
        if not isinstance(bridge.TOKEN, str) or len(bridge.TOKEN) < 32:
            bridge.TOKEN = secrets.token_urlsafe(32)
            bridge.save_config({'token': bridge.TOKEN})
        self.server = bridge.http.server.ThreadingHTTPServer(('127.0.0.1', port), AppHandler)
        self.port = self.server.server_port
        self.server.studio = self
        self.thread = threading.Thread(target=self.server.serve_forever, kwargs={'poll_interval': .2}, daemon=True)

    def start(self):
        self.thread.start()

    def active_jobs(self):
        with bridge.LOCK:
            return any(job['status'] not in bridge.TERMINAL for job in bridge.JOBS.values())

    def preferences(self):
        prefs = bridge.load_config().get('preferences', {})
        if not isinstance(prefs, dict):
            return {}
        result = dict(prefs)
        if result.get('job') not in bridge.JOBS:
            result['job'] = None
        return result

    def save_preferences(self, data):
        settings = data.get('settings', {})
        urls = data.get('urls', '')
        recent = data.get('recent', [])
        job = data.get('job')
        ui = data.get('ui', {})
        if not isinstance(settings, dict) or any(not isinstance(k, str) or not isinstance(v, (str, bool)) for k, v in settings.items()):
            raise ValueError('Invalid settings.')
        if not isinstance(urls, str) or not isinstance(recent, list) or any(not isinstance(p, str) or len(p) > 4096 for p in recent):
            raise ValueError('Invalid saved links or folders.')
        if job is not None and not isinstance(job, str):
            raise ValueError('Invalid saved job.')
        if not isinstance(ui, dict):
            raise ValueError('Invalid interface preferences.')
        client, sequence = data.get('client', ''), data.get('sequence', 0)
        if not isinstance(client, str) or len(client) > 128 or not isinstance(sequence, int) or sequence < 0:
            raise ValueError('Invalid settings revision.')
        with bridge.LOCK:
            if client and sequence <= self.preference_sequences.get(client, -1):
                return
            if client:
                self.preference_sequences[client] = sequence
            bridge.save_config({'preferences': {'settings': settings, 'urls': urls, 'recent': recent[:5], 'ui': {'advancedOpen': ui.get('advancedOpen') is True}, 'job': job}})

    def open_app(self):
        with self.lock:
            if self.exiting:
                raise RuntimeError('The previous app is closing. Open the launcher again in a moment.')
            if self.profile is None:
                sessions = self.data/'sessions'
                sessions.mkdir(exist_ok=True)
                self.profile = Path(tempfile.mkdtemp(prefix='studio-session-', dir=sessions))
            # A stable UI path plus preferences stored by the host preserves settings
            # even though each session uses a fresh, isolated browser profile.
            target = self.data/'Studio.html'
            shutil.copyfile(self.root/'yt_dlp_ui_command_generator_fixed.html', target)
            fragment = urllib.parse.urlencode({'studio-mode': 'app', 'studio-key': bridge.TOKEN, 'studio-port': self.port})
            url = target.as_uri()+'#'+fragment
            args = self.browser_arguments(url)
            flags = subprocess.CREATE_NO_WINDOW if os.name == 'nt' else 0
            process = subprocess.Popen(args, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                       stdin=subprocess.DEVNULL, creationflags=flags)
            if self.process is None or self.process.poll() is not None:
                self.process = process
                self.seen_window = False
                self.started = time.monotonic()
            else:
                self.secondary.append(process)
            self.closed_since = None

    def browser_arguments(self, url):
        return [str(self.browser), '--user-data-dir='+str(self.profile), '--app='+url,
                '--no-first-run', '--no-default-browser-check', '--disable-background-mode',
                '--disable-background-networking', '--window-size=1280,920']

    def ready_to_close(self, now=None):
        now = time.monotonic() if now is None else now
        with self.lock:
            self.native_clients = {k:v for k,v in self.native_clients.items() if now-v < 20}
            if self.native_clients:
                self.closed_since = None
                return False
            process = self.process
            if process is None and (not self.background or now-self.started < 15):
                return False
            windows = self.window_counter(process.pid) if process and process.poll() is None else 0
            if windows:
                self.seen_window = True
                self.closed_since = None
                return False
            if process and not self.seen_window and process.poll() is None and now - self.started < 30:
                return False
            if self.active_jobs():
                self.closed_since = None
                return False
            if self.closed_since is None:
                self.closed_since = now
            return now - self.closed_since >= 2

    def wait(self):
        while True:
            with self.lock:
                if self.ready_to_close():
                    self.exiting = True
                    break
            time.sleep(.35)

    def close(self):
        with self.lock:
            self.exiting = True
        self.server.shutdown()
        self.server.server_close()
        if self.thread.is_alive():
            self.thread.join(timeout=3)
        # Only our dedicated browser process can be stopped; never a user's
        # ordinary Edge/Chrome session. Active downloads have already finished.
        for process in ([self.process] if self.process else []) + self.secondary:
            if process.poll() is None:
                bridge.stop_process(process)
        if self.profile:
            resolved = self.profile.resolve()
            parent = (self.data/'sessions').resolve()
            if resolved.parent == parent and resolved.name.startswith('studio-session-'):
                for attempt in range(5):
                    try:
                        shutil.rmtree(resolved)
                        break
                    except OSError:
                        time.sleep(.25)


class AppHandler(bridge.Handler):
    def do_GET(self):
        path = urllib.parse.urlsplit(self.path).path
        if path not in ('/preferences', '/session'):
            return super().do_GET()
        if not self.authorized():
            return
        if path == '/preferences':
            self.reply(200, self.server.studio.preferences())
        else:
            self.reply(200, {'managed': True, 'background': self.server.studio.background, 'ytdlp': bool(shutil.which('yt-dlp') or importlib.util.find_spec('yt_dlp')), 'ffmpeg': bool(shutil.which('ffmpeg'))})

    def do_POST(self):
        if self.path not in ('/open', '/preferences', '/native/pulse', '/native/release'):
            return super().do_POST()
        if not self.authorized():
            return
        try:
            size = int(self.headers.get('Content-Length', '0'))
            if not 0 < size <= bridge.MAX_BODY:
                self.reply(413, {'error': 'Request is empty or too large.'})
                return
            if self.headers.get_content_type() != 'application/json':
                self.reply(415, {'error': 'Send application/json.'})
                return
            data = json.loads(self.rfile.read(size))
            if not isinstance(data, dict):
                raise ValueError('Expected a JSON object.')
            if self.path.startswith('/native/'):
                client = bridge.text(data, 'client', limit=128)
                if not client:
                    raise ValueError('Missing extension session.')
                with self.server.studio.lock:
                    if self.server.studio.exiting:
                        raise ValueError('App is closing. Reopen the extension.')
                    if self.path == '/native/pulse':
                        self.server.studio.native_clients[client] = time.monotonic()
                    else:
                        self.server.studio.native_clients.pop(client, None)
            elif self.path == '/open':
                self.server.studio.open_app()
            else:
                self.server.studio.save_preferences(data)
            self.reply(200, {'ok': True})
        except (ValueError, UnicodeError) as error:
            self.reply(400, {'error': str(error)})
        except Exception as error:
            self.reply(500, {'error': str(error)})


def open_existing(data, port):
    for attempt in range(40):
        try:
            config = json.loads((data/'connection.json').read_text(encoding='utf-8'))
            token = config.get('token', '')
            request = urllib.request.Request('http://127.0.0.1:'+str(port)+'/open', data=b'{}',
                       headers={'X-YTDLP-Token': token, 'Content-Type': 'application/json'})
            with urllib.request.urlopen(request, timeout=2) as response:
                if json.load(response).get('ok'):
                    return True
        except (OSError, ValueError, urllib.error.URLError):
            time.sleep(.15)
    return False


def main():
    if sys.version_info < (3, 10):
        message('Python 3.10 or later is required. Update Python and open the launcher again.')
        return 1
    data = Path(os.environ.get('YTDLP_STUDIO_DATA') or Path(os.environ.get('LOCALAPPDATA', str(Path.home())))/'yt-dlp-studio').resolve()
    data.mkdir(parents=True, exist_ok=True)
    port = int(os.environ.get('YTDLP_STUDIO_PORT', '9876'))
    # The per-user lock is held for the lifetime of the app host. A second
    # launcher click asks the existing host to open another app window.
    lockfile = open(data/'app.lock', 'a+b')
    lockfile.seek(0, 2)
    if lockfile.tell() == 0:
        lockfile.write(b'0')
        lockfile.flush()
    lockfile.seek(0)
    try:
        if os.name == 'nt':
            import msvcrt
            msvcrt.locking(lockfile.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl
            fcntl.flock(lockfile, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        lockfile.close()
        if '--background' not in sys.argv and not open_existing(data, port):
            message('The app is still opening or closing. Wait a moment and open the launcher again.')
        return 0
    runtime = None
    try:
        runtime = Runtime(Path(__file__).resolve().parent, data, port)
        runtime.background = '--background' in sys.argv
        runtime.start()
        if not runtime.background:
            runtime.open_app()
        runtime.wait()
        return 0
    except Exception as error:
        try:
            (data/'launch-error.txt').write_text(str(error), encoding='utf-8')
        except OSError:
            pass
        message('Could not open yt-dlp Studio.\n\n'+str(error)+'\n\nIf an older helper is running on port '+str(port)+', close it and try again.')
        return 1
    finally:
        if runtime:
            runtime.close()
        lockfile.close()


if __name__ == '__main__':
    raise SystemExit(main())
