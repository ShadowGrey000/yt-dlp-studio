"""Chrome/Edge stdio host; starts the app service only on extension invocation."""
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import threading
import time
import urllib.request
import uuid

ROOT=Path(__file__).resolve().parent
DATA=Path(os.environ.get('YTDLP_STUDIO_DATA') or Path(os.environ.get('LOCALAPPDATA',str(Path.home())))/'yt-dlp-studio')
PORT=int(os.environ.get('YTDLP_STUDIO_PORT','9876'))
TOKEN=''
CLIENT=str(uuid.uuid4())


def api(path,data=None):
    req=urllib.request.Request('http://127.0.0.1:'+str(PORT)+path,
        data=json.dumps(data).encode() if data is not None else None,
        headers={'X-YTDLP-Token':TOKEN,'Content-Type':'application/json'})
    with urllib.request.urlopen(req,timeout=2) as response:
        return json.load(response)


def connect():
    global TOKEN
    def ready():
        global TOKEN
        try:
            TOKEN=json.loads((DATA/'connection.json').read_text(encoding='utf-8'))['token']
            if not api('/session').get('managed'):
                return False
            api('/native/pulse',{'client':CLIENT})
            return True
        except (OSError,ValueError,KeyError):
            return False
    if ready():
        return
    pythonw=Path(sys.executable).with_name('pythonw.exe')
    if not pythonw.is_file():
        raise RuntimeError('Python windowed runtime was not found. Reinstall Python 3.10 or later.')
    args=[str(pythonw),str(ROOT/'studio_launcher.pyw'),'--background']
    flags=subprocess.CREATE_NO_WINDOW | subprocess.CREATE_NEW_PROCESS_GROUP
    try:
        subprocess.Popen(args,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,
                         creationflags=flags | subprocess.CREATE_BREAKAWAY_FROM_JOB,close_fds=True)
    except OSError:
        subprocess.Popen(args,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,
                         creationflags=flags,close_fds=True)
    for attempt in range(50):
        if ready():
            return
        time.sleep(.2)
    raise RuntimeError('Could not start background downloads. Close any older manual helper on port '+str(PORT)+' and reopen the extension.')


def read_exact(count):
    chunks=bytearray()
    while len(chunks)<count:
        part=sys.stdin.buffer.read(count-len(chunks))
        if not part:
            return None
        chunks.extend(part)
    return bytes(chunks)


def send(data):
    body=json.dumps(data).encode('utf-8')
    sys.stdout.buffer.write(struct.pack('<I',len(body))+body)
    sys.stdout.buffer.flush()


def main():
    if os.name=='nt':
        import msvcrt
        msvcrt.setmode(sys.stdin.fileno(),os.O_BINARY)
        msvcrt.setmode(sys.stdout.fileno(),os.O_BINARY)
    try:
        settings=json.loads((ROOT/'native-settings.json').read_text(encoding='utf-8'))
        if len(sys.argv)<2 or sys.argv[1]!='chrome-extension://'+settings['extension_id']+'/':
            raise RuntimeError('This native connection is restricted to the yt-dlp Studio extension.')
        header=read_exact(4)
        if header is None:
            return
        length=struct.unpack('<I',header)[0]
        if length>4096:
            raise ValueError('Native message too large.')
        body=read_exact(length)
        if body is None or json.loads(body).get('type')!='connect':
            raise ValueError('Unsupported native request.')
        connect()
        send({'ok':True,'key':TOKEN,'port':PORT})
        closed=threading.Event()
        def watch():
            try:
                # No further payloads are needed; the open pipe defines the session.
                while sys.stdin.buffer.read(1):
                    pass
            finally:
                closed.set()
        threading.Thread(target=watch,daemon=True).start()
        while not closed.wait(5):
            api('/native/pulse',{'client':CLIENT})
    except Exception as error:
        send({'ok':False,'error':str(error)})
    finally:
        if TOKEN:
            try:api('/native/release',{'client':CLIENT})
            except Exception:pass


if __name__=='__main__':
    main()
